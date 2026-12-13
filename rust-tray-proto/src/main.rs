#![cfg_attr(not(test), windows_subsystem = "windows")]

mod gdi;
mod ipc;
mod json;
mod launch;
mod menu;
mod osd;
mod pipe;
mod protocol;
mod session;
mod tray;
mod win;

use json::Json;
use std::env;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::ExitCode;
use std::ptr::null_mut;
use win::{Event, wide};

const DEFAULT_PIPE: &str = "Mechrevo.Control.v1";
const ALREADY_RUNNING: u8 = 4;

struct Config {
    pipe: String,
    ui: Option<PathBuf>,
    no_writes: bool,
    demo: bool,
    allow_elevated: bool,
}
impl Config {
    fn parse(args: impl IntoIterator<Item = String>) -> Option<Self> {
        let mut cfg = Self {
            pipe: DEFAULT_PIPE.into(),
            ui: None,
            no_writes: false,
            demo: false,
            allow_elevated: false,
        };
        for arg in args {
            if let Some(name) = arg.strip_prefix("--pipe=") {
                // Local, flat names only. No path separators or lossy substitutions.
                if name.is_empty()
                    || name.len() > 200
                    || name.starts_with('.')
                    || name.ends_with('.')
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                {
                    return None;
                }
                cfg.pipe = if name.eq_ignore_ascii_case(DEFAULT_PIPE) {
                    DEFAULT_PIPE
                } else {
                    name
                }
                .into();
            } else if let Some(path) = arg.strip_prefix("--ui-exe=") {
                if path.is_empty() || path.contains(['\0', '"']) {
                    return None;
                }
                cfg.ui = Some(PathBuf::from(path));
            } else {
                match arg.as_str() {
                    "--no-writes" => cfg.no_writes = true,
                    "--demo-osd" => cfg.demo = true,
                    "--allow-elevated" => cfg.allow_elevated = true,
                    _ => return None,
                }
            }
        }
        Some(cfg)
    }

    fn names(&self) -> (String, String) {
        let base = r"Local\MechrevoControl.RustTray";
        let key = self.pipe.to_ascii_lowercase();
        (format!("{base}.Mutex.{key}"), format!("{base}.Exit.{key}"))
    }

    fn authorize(&mut self, elevated: bool) -> bool {
        if elevated && !self.allow_elevated {
            return false;
        }
        self.no_writes |= elevated;
        if self.no_writes {
            self.ui = None;
        }
        true
    }
}

struct Settings {
    osd: bool,
    duration: u32,
    auto: bool,
}
impl Settings {
    fn parse(bytes: &[u8]) -> Self {
        let value =
            Json::parse(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).unwrap_or(Json::Null);
        Self {
            osd: value.get("osdEnabled").boolean().unwrap_or(true),
            duration: value
                .get("osdDurationMs")
                .integer()
                .filter(|n| (600..=5000).contains(n))
                .unwrap_or(1800) as u32,
            auto: value.get("autoRefreshByPower").boolean().unwrap_or(false),
        }
    }
    fn load() -> Self {
        let mut bytes = Vec::new();
        if let Some(dir) = env::var_os("APPDATA")
            && let Ok(file) =
                std::fs::File::open(PathBuf::from(dir).join(r"MechrevoControl\settings.json"))
            && file.take(65537).read_to_end(&mut bytes).is_ok()
            && bytes.len() <= 65536
        {
            return Self::parse(&bytes);
        }
        Self::parse(&[])
    }
}

fn acquire(name: &str) -> io::Result<Option<std::os::windows::io::OwnedHandle>> {
    let name = wide(name);
    // Capture ERROR_ALREADY_EXISTS before even releasing the temporary UTF-16 buffer.
    let raw = unsafe { win::CreateMutexW(null_mut(), 0, name.as_ptr()) };
    let already_exists = unsafe { win::GetLastError() } == 183;
    Ok((!already_exists).then_some(unsafe { win::owned(raw)? }))
}

fn start(cfg: Config) -> io::Result<ExitCode> {
    let (mutex, exit) = cfg.names();
    let Some(_instance) = acquire(&mutex)? else {
        return Ok(ExitCode::from(ALREADY_RUNNING));
    };
    let stop = Event::new(true, Some(&exit))?;
    tray::run(cfg, Settings::load(), stop)?;
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let Ok(elevated) = win::elevated() else {
        return ExitCode::from(3);
    };
    let Some(mut cfg) = Config::parse(env::args().skip(1)) else {
        return ExitCode::from(2);
    };
    if !cfg.authorize(elevated) {
        return ExitCode::from(3);
    }
    start(cfg).unwrap_or(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_names_and_flags() {
        let cfg = Config::parse(
            [
                "--pipe=Test.01_A-b",
                "--ui-exe=C:\\Path With Space\\主窗口.exe",
                "--no-writes",
                "--demo-osd",
            ]
            .map(String::from),
        )
        .unwrap();
        assert_eq!(
            cfg.names(),
            (
                r"Local\MechrevoControl.RustTray.Mutex.test.01_a-b".into(),
                r"Local\MechrevoControl.RustTray.Exit.test.01_a-b".into()
            )
        );
        assert!(cfg.no_writes && cfg.demo && !cfg.allow_elevated);
        assert_eq!(
            cfg.ui.unwrap(),
            PathBuf::from(r"C:\Path With Space\主窗口.exe")
        );
        assert_eq!(Config::parse([]).unwrap().pipe, DEFAULT_PIPE);
        assert!(
            Config::parse(["--allow-elevated".into()])
                .unwrap()
                .allow_elevated
        );
    }
    #[test]
    fn object_keys_are_case_insensitive_and_namespaces_disjoint() {
        let names = |s: &str| Config::parse([format!("--pipe={s}")]).unwrap().names();
        for key in [DEFAULT_PIPE, "RustTray.Test.X_y-1", "Exit.A", "Mutex.A"] {
            assert_eq!(names(key), names(&key.to_ascii_uppercase()));
            assert_ne!(names(key).1, names(&format!("Exit.{key}")).0);
            assert_ne!(names(key).0, names(&format!("Mutex.{key}")).1);
        }
    }
    #[test]
    fn elevated_diagnostics_and_observation_forbid_writes_and_launch() {
        assert!(!Config::parse([]).unwrap().authorize(true));
        for (flag, elevated, restricted) in [
            ("--allow-elevated", true, true),
            ("--allow-elevated", false, false),
            ("--no-writes", false, true),
        ] {
            let mut cfg = Config::parse([flag.into(), "--ui-exe=fake.exe".into()]).unwrap();
            assert!(cfg.authorize(elevated));
            assert_eq!(cfg.no_writes, restricted);
            assert_eq!(cfg.ui.is_none(), restricted);
        }
    }
    #[test]
    fn reject_paths_and_typos() {
        for name in [
            "",
            ".",
            "..",
            "abc.",
            r"\\.\pipe\x",
            "a/b",
            "\\\\server",
            "x:y",
            "x y",
            "x\0y",
            &"p".repeat(201),
        ] {
            assert!(Config::parse([format!("--pipe={name}")]).is_none());
        }
        assert!(Config::parse(["--no-write".into()]).is_none());
        assert!(Config::parse(["--ui-exe=".into()]).is_none());
    }
    #[test]
    fn settings_are_bounded_and_typed() {
        for bytes in [
            b"broken".as_slice(),
            br#"{"osdEnabled":0,"osdDurationMs":599,"autoRefreshByPower":"true"}"#,
            br#"{"osdDurationMs":5001}"#,
        ] {
            let s = Settings::parse(bytes);
            assert!(s.osd && !s.auto);
            assert_eq!(s.duration, 1800);
        }
        for n in [600, 2400, 5000] {
            let s=Settings::parse(format!("\u{feff}{{\"osdEnabled\":false,\"osdDurationMs\":{n},\"autoRefreshByPower\":true}}").as_bytes());
            assert!(!s.osd && s.auto);
            assert_eq!(s.duration, n);
        }
    }
}
