//! Durable v1 Daily Smooth record. The directory lease denies rename while
//! checking permissions, creating, verifying and publishing the new file.
use crate::{
    daily::{Backup, Store},
    fault::{Fault, Result},
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
#[cfg(windows)]
#[path = "storage_win.rs"]
mod native;

const NAME: &str = "daily-smooth-backup.json";
static SEQUENCE: AtomicU64 = AtomicU64::new(0);
pub struct FileStore {
    root: Option<PathBuf>,
    #[cfg(windows)]
    protected: bool,
}
impl FileStore {
    #[cfg(windows)]
    pub fn disabled() -> Self {
        Self {
            root: None,
            protected: true,
        }
    }
    #[cfg(windows)]
    pub fn program_data() -> Self {
        Self {
            root: native::program_data(),
            protected: true,
        }
    }
    #[cfg(test)]
    fn fixture(root: PathBuf) -> Self {
        Self {
            root: Some(root),
            #[cfg(windows)]
            protected: false,
        }
    }
    fn lease(&self) -> Result<(&Path, File)> {
        let path = self.root.as_deref().ok_or(Fault::Backup)?;
        #[cfg(windows)]
        let dir = native::directory(path, self.protected)?;
        #[cfg(not(windows))]
        let dir = {
            let meta = fs::symlink_metadata(path).map_err(|_| Fault::Backup)?;
            if !meta.is_dir() {
                return Err(Fault::Backup);
            }
            File::open(path).map_err(|_| Fault::Backup)?
        };
        Ok((path, dir))
    }
    fn checked_file(&self, path: &Path) -> Result<Option<Backup>> {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Ok(m) if m.is_file() && (1..=4096).contains(&m.len()) => {}
            _ => return Err(Fault::Backup),
        }
        let mut opts = OpenOptions::new();
        opts.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            opts.share_mode(1).custom_flags(0x00200000);
        }
        let file = opts.open(path).map_err(|_| Fault::Backup)?;
        #[cfg(windows)]
        native::check(&file, false, self.protected)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if file.metadata().map_err(|_| Fault::Backup)?.nlink() != 1 {
                return Err(Fault::Backup);
            }
        }
        let mut data = Vec::with_capacity(160);
        file.take(4097)
            .read_to_end(&mut data)
            .map_err(|_| Fault::Backup)?;
        Backup::parse(&data).map(Some)
    }
}
impl Store for FileStore {
    fn load(&self) -> Result<Option<Backup>> {
        let (root, _pin) = self.lease()?;
        self.checked_file(&root.join(NAME))
    }
    fn save(&mut self, record: &Backup) -> Result<()> {
        let (root, _pin) = self.lease()?;
        let path = root.join(NAME);
        if self.checked_file(&path)?.is_some() {
            return Err(Fault::Busy);
        }
        let tmp = root.join(format!(
            ".{NAME}.{}.{}.tmp",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)
            .map_err(|_| Fault::Backup)?;
        let result = (|| {
            file.write_all(&record.bytes())
                .and_then(|_| file.sync_all())
                .map_err(|_| Fault::Backup)?;
            drop(file);
            if self.checked_file(&tmp)?.as_ref() != Some(record)
                || self.checked_file(&path)?.is_some()
            {
                return Err(Fault::Backup);
            }
            // Atomic rename within the same directory. Never replace an active
            // v1 recovery record, even if another process appears during flush.
            #[cfg(windows)]
            native::publish(&tmp, &path)?;
            #[cfg(not(windows))]
            fs::rename(&tmp, &path).map_err(|_| Fault::Backup)?;
            if self.checked_file(&path)?.as_ref() != Some(record) {
                return Err(Fault::Backup);
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
    fn remove(&mut self, expected: &Backup) -> Result<()> {
        let (root, _pin) = self.lease()?;
        let path = root.join(NAME);
        if self.checked_file(&path)?.as_ref() != Some(expected) {
            return Err(Fault::Backup);
        }
        fs::remove_file(&path).map_err(|_| Fault::Backup)?;
        if !matches!(fs::symlink_metadata(&path),Err(e) if e.kind()==io::ErrorKind::NotFound) {
            return Err(Fault::Backup);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "mechrevo-store-{}-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
        fn store(&self) -> FileStore {
            FileStore::fixture(self.0.clone())
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    const RECORD: &[u8] =
        br#"{"scheme":"aabbccdd-1234-5678-9101-aabbccddeeff","setting":"PERFEPP","ac":0,"dc":50}"#;
    #[test]
    fn durable_publish_and_delete_only_exact_original() {
        let temp = Temp::new();
        let mut s = temp.store();
        let b = Backup::parse(RECORD).unwrap();
        assert_eq!(s.load(), Ok(None));
        s.save(&b).unwrap();
        assert_eq!(fs::read(temp.0.join(NAME)).unwrap(), RECORD);
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
        assert_eq!(s.load().unwrap().as_ref(), Some(&b));
        let mut other = b.clone();
        other.original.dc += 1;
        assert_eq!(s.save(&other), Err(Fault::Busy));
        assert_eq!(s.remove(&other), Err(Fault::Backup));
        s.remove(&b).unwrap();
        assert_eq!(s.load(), Ok(None));
    }
    #[test]
    fn corrupt_empty_or_oversized_never_replaced() {
        let temp = Temp::new();
        let mut s = temp.store();
        let b = Backup::parse(RECORD).unwrap();
        for bad in [&b""[..], b"{", b"\xef\xbb\xbf{}", &[b' '; 4097]] {
            fs::write(temp.0.join(NAME), bad).unwrap();
            assert_eq!(s.load(), Err(Fault::Backup));
            assert_eq!(s.save(&b), Err(Fault::Backup));
            assert_eq!(s.remove(&b), Err(Fault::Backup));
            assert_eq!(fs::read(temp.0.join(NAME)).unwrap(), bad);
        }
    }
    #[test]
    fn hardlinks_rejected() {
        let t = Temp::new();
        let f = t.0.join("source");
        fs::write(&f, RECORD).unwrap();
        fs::hard_link(&f, t.0.join(NAME)).unwrap();
        assert_eq!(t.store().load(), Err(Fault::Backup));
    }
    #[cfg(unix)]
    #[test]
    fn symbolic_links_rejected() {
        let t = Temp::new();
        let f = t.0.join("source");
        fs::write(&f, RECORD).unwrap();
        std::os::unix::fs::symlink(&f, t.0.join(NAME)).unwrap();
        assert_eq!(t.store().load(), Err(Fault::Backup));
        std::os::unix::fs::symlink(&t.0, t.0.join("link")).unwrap();
        assert_eq!(
            FileStore::fixture(t.0.join("link")).load(),
            Err(Fault::Backup)
        );
    }
}
