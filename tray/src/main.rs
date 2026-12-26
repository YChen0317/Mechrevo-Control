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
mod settings;
mod surface;
mod tray;
mod win;

use settings::Settings;
use std::env;
use std::io;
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
    open: bool,
    demo: bool,
    allow_elevated: bool,
}
impl Config {
    fn parse(args: impl IntoIterator<Item = String>) -> Option<Self> {
        let mut cfg = Self {
            pipe: DEFAULT_PIPE.into(),
            ui: None,
            no_writes: false,
            open: false,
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
                    "--open" => cfg.open = true,
                    "--no-writes" => cfg.no_writes = true,
                    "--demo-osd" => cfg.demo = true,
                    "--allow-elevated" => cfg.allow_elevated = true,
                    _ => return None,
                }
            }
        }
        Some(cfg)
    }

    fn name(&self, kind: &str) -> String {
        format!(
            r"Local\MechrevoControl.Tray.{kind}.{}",
            self.pipe.to_ascii_lowercase()
        )
    }

    fn authorize(&mut self, elevated: bool) -> bool {
        if elevated && !self.allow_elevated {
            return false;
        }
        self.no_writes |= self.allow_elevated;
        if self.no_writes {
            self.ui = None;
        }
        true
    }
}

struct Signals {
    open: Event,
    reload: Event,
    on: Event,
    off: Event,
    ack: Event,
    active: Event,
    host: Option<Event>,
    frontend: String,
}
impl Signals {
    fn new(cfg: &Config) -> io::Result<Self> {
        // Observers own no named control or readiness endpoints.
        let event = |manual, kind| {
            let name = cfg.name(kind);
            Event::new(manual, (!cfg.no_writes).then_some(name.as_str()))
        };
        let active = event(true, "WinKeyActive")?;
        active.publish(false)?;
        Ok(Self {
            open: event(false, "Open")?,
            reload: event(false, "ReloadSettings")?,
            on: event(false, "WinKeyOn")?,
            off: event(false, "WinKeyOff")?,
            ack: event(false, "WinKeyAck")?,
            active,
            host: if cfg.no_writes {
                None
            } else {
                Some(event(true, "HostReady")?)
            },
            frontend: format!(
                r"Local\MechrevoControl.Frontend.TrayChanged.{}",
                cfg.pipe.to_ascii_lowercase()
            ),
        })
    }

    fn ready(&self, ready: bool) -> io::Result<()> {
        if let Some(host) = &self.host {
            host.publish(ready)?;
            self.notify();
        }
        Ok(())
    }

    fn publish_hook(&self, active: bool, requested: bool) -> io::Result<()> {
        self.active.publish(active)?;
        if requested {
            self.ack.publish(true)?;
        }
        self.notify();
        Ok(())
    }

    fn notify(&self) {
        if self.host.is_some() {
            let _ = Event::signal_existing(&self.frontend);
        }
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
    with_instance(cfg, |cfg, stop, signals| {
        tray::run(cfg, Settings::path(), stop, signals)
    })
}

fn with_instance(
    cfg: Config,
    run: impl FnOnce(Config, Event, Signals) -> io::Result<()>,
) -> io::Result<ExitCode> {
    let Some(_instance) = acquire(&cfg.name("Mutex"))? else {
        if cfg.open && !cfg.no_writes {
            // A concurrent first launch may still be creating the window and endpoints.
            let ready = cfg.name("HostReady");
            for _ in 0..50 {
                if Event::is_set(&ready) {
                    Event::signal_existing(&cfg.name("Open"))?;
                    return Ok(ExitCode::SUCCESS);
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        return Ok(ExitCode::from(ALREADY_RUNNING));
    };
    let stop = Event::new(true, Some(&cfg.name("Exit")))?;
    let signals = Signals::new(&cfg)?;
    if cfg.open && !cfg.no_writes {
        signals.open.publish(true)?;
    }
    let result = run(cfg, stop, signals);
    result?;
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
            cfg.name("Mutex"),
            r"Local\MechrevoControl.Tray.Mutex.test.01_a-b"
        );
        assert_eq!(
            cfg.name("Exit"),
            r"Local\MechrevoControl.Tray.Exit.test.01_a-b"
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
        let cfg = Config::parse([]).unwrap();
        let mut names = std::collections::HashSet::new();
        for kind in [
            "Mutex",
            "Exit",
            "Open",
            "ReloadSettings",
            "HostReady",
            "WinKeyOn",
            "WinKeyOff",
            "WinKeyAck",
            "WinKeyActive",
        ] {
            assert_eq!(
                cfg.name(kind),
                format!(r"Local\MechrevoControl.Tray.{kind}.mechrevo.control.v1")
            );
            for key in [
                DEFAULT_PIPE,
                "Test.X_y-1",
                "Exit.A",
                "Mutex.A",
                "a.b",
                "a_b",
            ] {
                let name = |s: &str| Config::parse([format!("--pipe={s}")]).unwrap().name(kind);
                assert_eq!(name(key), name(&key.to_ascii_uppercase()));
                assert!(names.insert(name(key)));
            }
        }
    }
    #[test]
    fn first_open_is_pending_for_the_resident_and_read_only_cannot_launch() {
        let pipe = format!("MechrevoTray.Test.Open.{}", std::process::id());
        for (args, expected) in [
            (vec!["--open"], true),
            (vec!["--open", "--no-writes"], false),
            (vec![], false),
        ] {
            let mut argv = vec![format!("--pipe={pipe}")];
            argv.extend(args.into_iter().map(String::from));
            let cfg = Config::parse(argv).unwrap();
            let result = with_instance(cfg, |cfg, stop, signals| {
                assert!(acquire(&cfg.name("Mutex"))?.is_none());
                assert_eq!(signals.open.wait(0), expected);
                assert!(!signals.open.wait(0));
                assert_eq!(
                    Event::signal_existing(&cfg.name("ReloadSettings")).is_ok(),
                    !cfg.no_writes
                );
                assert_eq!(signals.reload.wait(0), !cfg.no_writes);
                assert!(!signals.reload.wait(0));
                Event::signal_existing(&cfg.name("Exit"))?;
                assert!(stop.wait(0));
                Ok(())
            })
            .unwrap();
            assert_eq!(result, ExitCode::SUCCESS);
        }
    }

    #[test]
    fn explicit_target_and_frontend_notification_follow_confirmed_hook_only() {
        let pipe = format!("MechrevoTray.Test.Hook.{}", std::process::id());
        let cfg = Config::parse([format!("--pipe={pipe}")]).unwrap();
        let signals = Signals::new(&cfg).unwrap();
        let changed = Event::new(
            false,
            Some(&format!(
                r"Local\MechrevoControl.Frontend.TrayChanged.{}",
                pipe.to_ascii_lowercase()
            )),
        )
        .unwrap();
        let active = Event::new(true, Some(&cfg.name("WinKeyActive"))).unwrap();
        assert!(!active.wait(0));
        for confirmed in [true, true, false] {
            let (name, target) = if confirmed {
                ("WinKeyOn", &signals.on)
            } else {
                ("WinKeyOff", &signals.off)
            };
            Event::signal_existing(&cfg.name(name)).unwrap();
            assert!(target.wait(0));
            assert!(!target.wait(0));
            assert!(!signals.ack.wait(0));
            signals.publish_hook(confirmed, true).unwrap();
            assert!(signals.ack.wait(0));
            assert!(changed.wait(0));
            assert_eq!(active.wait(0), confirmed);
            assert_eq!(active.wait(0), confirmed);
        }
    }

    #[test]
    fn elevated_diagnostics_and_observation_forbid_writes_and_launch() {
        assert!(!Config::parse([]).unwrap().authorize(true));
        for (flag, elevated, restricted) in [
            ("--allow-elevated", true, true),
            ("--allow-elevated", false, true),
            ("--no-writes", false, true),
        ] {
            let mut cfg = Config::parse([flag.into(), "--ui-exe=fake.exe".into()]).unwrap();
            assert!(cfg.authorize(elevated));
            assert_eq!(cfg.no_writes, restricted);
            assert_eq!(cfg.ui.is_none(), restricted);
        }
    }
    #[test]
    fn duplicate_open_requires_a_ready_writable_host() {
        for flag in ["--no-writes", "--allow-elevated", "--open"] {
            let pipe = format!("--pipe=Test.Host.{}", std::process::id());
            let mut cfg = Config::parse([pipe.clone(), flag.into()]).unwrap();
            assert!(cfg.authorize(false));
            let ready = cfg.name("HostReady");
            let duplicate = || {
                with_instance(
                    Config::parse([pipe.clone(), "--open".into()]).unwrap(),
                    |_, _, _| panic!("duplicate resident"),
                )
                .unwrap()
            };
            let status = with_instance(cfg, |cfg, _, signals| {
                assert!(!Event::is_set(&ready));
                signals.ready(true)?;
                assert_eq!(Event::is_set(&ready), !cfg.no_writes);
                assert_eq!(signals.open.wait(0), !cfg.no_writes);
                if cfg.no_writes {
                    assert_eq!(duplicate(), ExitCode::from(ALREADY_RUNNING));
                    assert!(!signals.open.wait(0));
                } else {
                    for _ in 0..2 {
                        assert_eq!(duplicate(), ExitCode::SUCCESS);
                        assert!(signals.open.wait(0));
                    }
                }
                signals.ready(false)?;
                assert!(!Event::is_set(&ready));
                Ok(())
            })
            .unwrap();
            assert_eq!(status, ExitCode::SUCCESS);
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
