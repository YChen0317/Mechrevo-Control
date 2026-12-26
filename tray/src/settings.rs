use crate::json::Json;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const MAX: usize = 65_536;

#[derive(Debug, PartialEq)]
pub struct Settings {
    pub osd: bool,
    pub light: bool,
    pub duration: u32,
    pub auto: bool,
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join(r"MechrevoControl\settings.json"))
    }

    fn decode(value: &Json) -> Self {
        Self {
            osd: value.get("osdEnabled").boolean().unwrap_or(true),
            light: value.get("theme").text() == Some("light"),
            duration: value
                .get("osdDurationMs")
                .integer()
                .filter(|n| (600..=5000).contains(n))
                .unwrap_or(1800) as u32,
            auto: value.get("autoRefreshByPower").boolean().unwrap_or(false),
        }
    }

    #[cfg(test)]
    pub fn parse(bytes: &[u8]) -> Self {
        Self::decode(&document(bytes).unwrap_or(Json::Null))
    }

    pub fn load(path: Option<&Path>) -> (Self, bool) {
        match path.map(read_shared) {
            Some(Ok(value)) => (Self::decode(&value), false),
            Some(Err(e)) => (
                Self::decode(&Json::Null),
                e.kind() != io::ErrorKind::NotFound,
            ),
            None => (Self::decode(&Json::Null), false),
        }
    }

    pub fn reload(&mut self, path: Option<&Path>) -> io::Result<bool> {
        let previous = self.auto;
        let value = read_shared(path.ok_or(io::ErrorKind::NotFound)?)?;
        *self = Self::decode(&value);
        Ok(previous != self.auto)
    }

    pub fn toggle_osd(&mut self, path: Option<&Path>, read_only: bool) -> io::Result<()> {
        let enabled = !self.osd;
        if !read_only {
            update(path.ok_or(io::ErrorKind::NotFound)?, enabled)?;
        }
        self.osd = enabled;
        Ok(())
    }
}

fn document(bytes: &[u8]) -> io::Result<Json> {
    Json::parse(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .filter(|v| matches!(v, Json::Object(_)))
        .ok_or(io::ErrorKind::InvalidData.into())
}

const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

fn regular(attributes: u32, directory: bool) -> bool {
    // FILE_ATTRIBUTE_REPARSE_POINT, DEVICE, DIRECTORY.
    attributes & (0x400 | 0x40) == 0 && (attributes & 0x10 != 0) == directory
}

fn validate(meta: &fs::Metadata, directory: bool) -> io::Result<()> {
    if !regular(meta.file_attributes(), directory) || (!directory && !meta.is_file()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn lock_path(path: &Path) -> io::Result<PathBuf> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    validate(&fs::symlink_metadata(parent)?, true)?;
    let mut lock = path.as_os_str().to_owned();
    lock.push(".lock");
    Ok(lock.into())
}

fn open_regular(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    let file = options.custom_flags(OPEN_REPARSE_POINT).open(path)?;
    validate(&file.metadata()?, false)?;
    Ok(file)
}

fn read_shared(path: &Path) -> io::Result<Json> {
    let lock = lock_path(path)?;
    // Observers never create a file. An active writer makes this read retryable.
    let _guard = match open_regular(&lock, OpenOptions::new().read(true)) {
        Ok(file) => Some(file),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    read(path)
}

fn read(path: &Path) -> io::Result<Json> {
    let mut bytes = Vec::new();
    open_regular(path, OpenOptions::new().read(true))?
        .take(MAX as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    document(&bytes)
}

fn update(path: &Path, enabled: bool) -> io::Result<()> {
    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let _guard = open_regular(
        &lock_path(path)?,
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0),
    )?;
    let mut root = match read(path) {
        Ok(json) => json,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // A crashed File.Replace may have left the only complete document in
            // the WPF backup. Never mask it with a new one-field settings file.
            let mut backup = path.as_os_str().to_owned();
            backup.push(".bak");
            match fs::symlink_metadata(backup) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Json::Object(Vec::new()),
                Err(e) => return Err(e),
                Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
            }
        }
        Err(e) => return Err(e),
    };
    let Json::Object(fields) = &mut root else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    if let Some((_, value)) = fields.iter_mut().find(|(k, _)| k == "osdEnabled") {
        *value = Json::Bool(enabled);
    } else {
        fields.push(("osdEnabled".into(), Json::Bool(enabled)));
    }
    let bytes = root.to_string();
    if bytes.len() > MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = File::create_new(&tmp)?;
    let result = (|| {
        file.write_all(bytes.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let dir = env::temp_dir().join(format!(
                "MechrevoTray-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir.join("settings.json"))
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_file(lock_path(&self.0).unwrap());
            let _ = fs::remove_file(&self.0);
            fs::remove_dir(self.0.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn reload_updates_all_fields_and_reports_only_power_transitions() {
        let temp = Temp::new();
        let path = Some(temp.0.as_path());
        let mut s = Settings::load(path).0;
        fs::write(
            &temp.0,
            br#"{"theme":"light","osdEnabled":false,"osdDurationMs":2500,"autoRefreshByPower":true}"#,
        )
        .unwrap();
        assert!(s.reload(path).unwrap());
        assert_eq!(
            s,
            Settings {
                osd: false,
                light: true,
                duration: 2500,
                auto: true
            }
        );
        fs::write(&temp.0, br#"{"theme":"dark","autoRefreshByPower":true}"#).unwrap();
        assert!(!s.reload(path).unwrap());
        assert!(!s.light);
        fs::write(&temp.0, b"broken").unwrap();
        assert!(s.reload(path).is_err());
        assert!(s.auto);
        fs::write(&temp.0, b"{}").unwrap();
        assert!(s.reload(path).unwrap());
        assert_eq!(
            s,
            Settings {
                osd: true,
                light: false,
                duration: 1800,
                auto: false
            }
        );
    }

    #[test]
    fn osd_replaces_only_one_key_preserving_unknown_numbers_and_nulls() {
        let temp = Temp::new();
        let path = Some(temp.0.as_path());
        let mut s = Settings::load(path).0;
        s.toggle_osd(path, false).unwrap();
        assert!(!Settings::load(path).0.osd);
        fs::write(&temp.0,br#"{"theme":"light","closeToTray":false,"showCpuFrequency":true,"other":[null,0,0.0],"osdEnabled":false}"#).unwrap();
        let old = File::open(&temp.0).unwrap();
        s.toggle_osd(path, false).unwrap();
        assert!(s.osd);
        assert_eq!(
            fs::read_to_string(&temp.0).unwrap(),
            r#"{"theme":"light","closeToTray":false,"showCpuFrequency":true,"other":[null,0,0.0],"osdEnabled":true}"#
        );
        assert!(
            io::read_to_string(old)
                .unwrap()
                .ends_with(r#""osdEnabled":false}"#)
        );
    }

    #[test]
    fn persistent_lock_contention_preserves_state_until_a_read_only_retry() {
        let temp = Temp::new();
        let path = Some(temp.0.as_path());
        let mut s = Settings::load(path).0;
        s.toggle_osd(path, false).unwrap();
        let lock = lock_path(&temp.0).unwrap();
        assert!(lock.is_file());
        let guard = OpenOptions::new()
            .write(true)
            .share_mode(0)
            .open(&lock)
            .unwrap();
        fs::write(&temp.0, br#"{"autoRefreshByPower":true}"#).unwrap();
        assert!(s.reload(path).is_err());
        assert!(s.toggle_osd(path, false).is_err());
        assert!(Settings::load(path).1);
        assert!(!s.auto && !s.osd);
        drop(guard);
        assert!(s.reload(path).unwrap());
        assert!(s.auto && lock.is_file());
    }

    #[test]
    fn interrupted_frontend_replace_cannot_be_masked_by_osd_write() {
        let temp = Temp::new();
        let backup = temp.0.with_extension("json.bak");
        fs::write(&backup, br#"{"closeToTray":false}"#).unwrap();
        assert!(update(&temp.0, false).is_err());
        assert!(!temp.0.exists());
        assert_eq!(
            fs::read_to_string(&backup).unwrap(),
            r#"{"closeToTray":false}"#
        );
        fs::remove_file(backup).unwrap();
    }

    #[test]
    fn reject_redirected_directories_devices_and_non_files() {
        assert!(regular(0x10, true));
        assert!(regular(0x80, false));
        for attr in [0x410, 0x400, 0x40] {
            assert!(!regular(attr, true) && !regular(attr, false));
        }
        let temp = Temp::new();
        let lock = lock_path(&temp.0).unwrap();
        fs::create_dir(&lock).unwrap();
        assert!(update(&temp.0, true).is_err());
        fs::remove_dir(&lock).unwrap();
        fs::create_dir(&temp.0).unwrap();
        assert!(update(&temp.0, false).is_err());
        fs::remove_dir(&temp.0).unwrap();
    }

    #[test]
    fn observation_and_invalid_or_locked_documents_never_overwrite() {
        let temp = Temp::new();
        let path = Some(temp.0.as_path());
        let mut s = Settings::load(path).0;
        s.toggle_osd(path, true).unwrap();
        assert!(!temp.0.exists());
        for bytes in [b"invalid".to_vec(), b"[]".to_vec(), vec![b' '; MAX + 1]] {
            fs::write(&temp.0, &bytes).unwrap();
            assert!(s.toggle_osd(path, false).is_err());
            assert_eq!(fs::read(&temp.0).unwrap(), bytes);
            assert!(!s.osd);
        }
        fs::write(&temp.0, b"{}").unwrap();
        let _guard = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&temp.0)
            .unwrap();
        assert!(s.toggle_osd(path, false).is_err());
        assert_eq!(fs::read(&temp.0).unwrap(), b"{}");
    }
}
