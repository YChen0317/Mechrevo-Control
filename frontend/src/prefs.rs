//! Compatible with the tray's 64 KiB, share-none locking protocol.
use crate::protocol::{MAX_RESPONSE, decode};
use serde_json::{Value, json};
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preferences {
    pub osd: bool,
    pub close_to_tray: bool,
    pub frequency: bool,
    pub auto_hz: bool,
    pub duration: u32,
    pub light: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            osd: true,
            close_to_tray: false,
            frequency: true,
            auto_hz: false,
            duration: 1800,
            light: false,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Change {
    Osd(bool),
    Close(bool),
    Frequency(bool),
    AutoHz(bool),
    Duration(u32),
    Light(bool),
}
impl Change {
    fn apply(self, root: &mut Value) -> io::Result<()> {
        match self {
            Self::Osd(v) => root["osdEnabled"] = json!(v),
            Self::Close(v) => root["closeToTray"] = json!(v),
            Self::Frequency(v) => root["showCpuFrequency"] = json!(v),
            Self::AutoHz(v) => root["autoRefreshByPower"] = json!(v),
            Self::Duration(v) if (600..=5000).contains(&v) => root["osdDurationMs"] = json!(v),
            Self::Duration(_) => return Err(ErrorKind::InvalidInput.into()),
            Self::Light(v) => root["theme"] = json!(if v { "light" } else { "dark" }),
        }
        Ok(())
    }
}
impl Preferences {
    fn parse(root: &Value) -> Self {
        Self {
            osd: root["osdEnabled"].as_bool().unwrap_or(true),
            close_to_tray: root["closeToTray"].as_bool().unwrap_or(false),
            frequency: root["showCpuFrequency"].as_bool().unwrap_or(true),
            auto_hz: root["autoRefreshByPower"].as_bool().unwrap_or(false),
            duration: root["osdDurationMs"]
                .as_u64()
                .filter(|v| (600..=5000).contains(v))
                .unwrap_or(1800) as u32,
            light: root["theme"] == "light",
        }
    }
    pub fn local(&mut self, change: Change) {
        match change {
            Change::Osd(v) => self.osd = v,
            Change::Close(v) => self.close_to_tray = v,
            Change::Frequency(v) => self.frequency = v,
            Change::AutoHz(v) => self.auto_hz = v,
            Change::Duration(v) if (600..=5000).contains(&v) => self.duration = v,
            Change::Duration(_) => (),
            Change::Light(v) => self.light = v,
        }
    }
}
fn check(meta: &fs::Metadata, dir: bool) -> io::Result<()> {
    #[cfg(windows)]
    if meta.file_attributes() & (0x400 | 0x40) != 0 {
        return Err(ErrorKind::InvalidData.into());
    }
    if (dir && meta.is_dir()) || (!dir && meta.is_file()) {
        Ok(())
    } else {
        Err(ErrorKind::InvalidData.into())
    }
}
fn exists(path: &Path, dir: bool) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(m) => {
            check(&m, dir)?;
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn open(path: &Path, lock: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(lock).create(lock).truncate(false);
    #[cfg(windows)]
    options
        .custom_flags(0x0020_0000)
        .share_mode(if lock { 0 } else { 1 | 4 });
    let file = options.open(path)?;
    check(&file.metadata()?, false)?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle},
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
            .map_err(io::Error::other)?;
        if info.nNumberOfLinks != 1 {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if file.metadata()?.nlink() != 1 {
            return Err(ErrorKind::InvalidData.into());
        }
        if lock {
            file.try_lock().map_err(io::Error::from)?
        } else {
            file.try_lock_shared().map_err(io::Error::from)?
        }
    }
    Ok(file)
}
fn pin(parent: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    // OPEN_REPARSE_POINT | BACKUP_SEMANTICS. Withhold FILE_SHARE_DELETE so
    // the directory cannot be renamed between checking and replacing a file.
    #[cfg(windows)]
    options.custom_flags(0x0220_0000).share_mode(1 | 2);
    let directory = options.open(parent)?;
    check(&directory.metadata()?, true)?;
    Ok(directory)
}
fn read(path: &Path) -> io::Result<Value> {
    if !exists(path, false)? {
        return Err(ErrorKind::NotFound.into());
    }
    let mut data = Vec::new();
    open(path, false)?
        .take(MAX_RESPONSE as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > MAX_RESPONSE {
        return Err(ErrorKind::InvalidData.into());
    }
    decode(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data))
        .map_err(|_| ErrorKind::InvalidData.into())
}
pub fn path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|x| x.is_absolute())
        .map(|p| p.join("MechrevoControl").join("settings.json"))
}
fn dir(path: &Path) -> io::Result<&Path> {
    path.parent().ok_or(ErrorKind::InvalidInput.into())
}
pub fn load(path: &Path) -> io::Result<Preferences> {
    let parent = dir(path)?;
    if !exists(parent, true)? {
        return Ok(Preferences::default());
    }
    let _directory = pin(parent)?;
    let lock = parent.join("settings.json.lock");
    let _guard = if exists(&lock, false)? {
        Some(open(&lock, false)?)
    } else {
        None
    };
    if !exists(path, false)? {
        let backup = parent.join("settings.json.bak");
        if exists(&backup, false)? {
            return Ok(Preferences::parse(&read(&backup)?));
        }
        return Ok(Preferences::default());
    }
    Ok(Preferences::parse(&read(path)?))
}
#[cfg(windows)]
fn replace(dest: &Path, tmp: &Path, backup: &Path) -> io::Result<()> {
    use windows::{
        Win32::Storage::FileSystem::{REPLACE_FILE_FLAGS, ReplaceFileW},
        core::HSTRING,
    };
    unsafe {
        ReplaceFileW(
            &HSTRING::from(dest),
            &HSTRING::from(tmp),
            &HSTRING::from(backup),
            REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    }
    .map_err(io::Error::other)
}
#[cfg(not(windows))]
fn replace(dest: &Path, tmp: &Path, backup: &Path) -> io::Result<()> {
    fs::hard_link(dest, backup)?;
    fs::rename(tmp, dest)
}
pub fn save(path: &Path, change: Change) -> io::Result<Preferences> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let parent = dir(path)?;
    if !exists(parent, true)? {
        fs::create_dir_all(parent)?;
    }
    check(&parent.symlink_metadata()?, true)?;
    let _directory = pin(parent)?;
    let lock = parent.join("settings.json.lock");
    exists(&lock, false)?;
    let _guard = open(&lock, true)?;
    let backup = parent.join("settings.json.bak");
    if exists(&backup, false)? {
        read(&backup)?;
        if !exists(path, false)? {
            fs::rename(&backup, path)?;
        } else {
            read(path)?;
            fs::remove_file(&backup)?;
        }
    }
    let existed = exists(path, false)?;
    let mut root = if existed { read(path)? } else { json!({}) };
    change.apply(&mut root)?;
    let bytes = serde_json::to_vec(&root)?;
    if bytes.len() > MAX_RESPONSE {
        return Err(ErrorKind::InvalidData.into());
    }
    let tmp = parent.join(format!(
        "settings.{}.{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = File::create_new(&tmp)?;
    let result = (|| {
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        if read(&tmp)? != root {
            return Err(ErrorKind::InvalidData.into());
        }
        if existed {
            replace(path, &tmp, &backup)?
        } else {
            fs::rename(&tmp, path)?;
        }
        if read(path)? != root {
            return Err(ErrorKind::InvalidData.into());
        }
        if existed {
            let _ = fs::remove_file(&backup);
        }
        Ok(Preferences::parse(&root))
    })();
    if result.is_err() {
        if matches!(exists(path, false), Ok(false)) && read(&backup).is_ok() {
            let _ = fs::rename(&backup, path);
        }
        if read(path).is_ok() || !existed {
            let _ = fs::remove_file(tmp);
        }
    }
    result
}
