use crate::win::{self, Handle, layout, wide};
use std::env;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Default)]
struct StartupInfo {
    size: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    cols: u32,
    rows: u32,
    fill: u32,
    flags: u32,
    show: u16,
    reserved_len: u16,
    reserved_data: Handle,
    stdin: Handle,
    stdout: Handle,
    stderr: Handle,
}
layout!(
    StartupInfo,
    104,
    8,
    size = 0,
    reserved = 8,
    flags = 60,
    show = 64,
    reserved_data = 72,
    stdin = 80,
    stderr = 96
);

#[repr(C)]
#[derive(Default)]
struct ProcessInfo {
    process: Handle,
    thread: Handle,
    pid: u32,
    tid: u32,
}
layout!(
    ProcessInfo,
    24,
    8,
    process = 0,
    thread = 8,
    pid = 16,
    tid = 20
);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateProcessW(
        app: *const u16,
        cmd: *mut u16,
        process: Handle,
        thread: Handle,
        inherit: i32,
        flags: u32,
        env: Handle,
        dir: *const u16,
        start: *const StartupInfo,
        out: *mut ProcessInfo,
    ) -> i32;
}

fn resolve(explicit: Option<&Path>) -> Option<PathBuf> {
    const EXE: &str = "MechrevoControl.exe";
    if let Some(p) = explicit {
        return std::path::absolute(p).ok();
    }
    // Never pick an older standalone frontend from an unrelated installation.
    Some(env::current_exe().ok()?.with_file_name(EXE))
}

fn command_line(path: &Path, pipe: &str, token: &str) -> Vec<u16> {
    // The pipe name is a validated flat identifier. Preserve the frontend's
    // per-pipe mutex/activation context even with spaces in the executable path.
    let mut cmd = std::ffi::OsString::from("\"");
    cmd.push(path);
    cmd.push("\" --window-only");
    if !pipe.eq_ignore_ascii_case(crate::DEFAULT_PIPE) {
        cmd.push(" --pipe=");
        cmd.push(pipe);
    }
    cmd.push(" --open-token=");
    cmd.push(token);
    wide(cmd)
}

fn permitted(read_only: bool, token: impl FnOnce() -> std::io::Result<bool>) -> bool {
    !read_only && matches!(token(), Ok(false))
}

pub struct Pending {
    ack: win::Event,
    child: OwnedHandle,
    started: Instant,
}
impl Pending {
    pub fn result(&self) -> Option<bool> {
        let exited = unsafe { win::WaitForSingleObject(self.child.as_raw_handle(), 0) } != 258;
        if self.ack.wait(0) {
            Some(true)
        } else if exited || self.started.elapsed() >= Duration::from_secs(10) {
            Some(false)
        } else {
            None
        }
    }
}

pub fn open(explicit: Option<&Path>, pipe: &str, read_only: bool) -> Option<Pending> {
    if !permitted(read_only, win::elevated) {
        return None;
    }
    let path = resolve(explicit)?;
    if !path.is_file()
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return None;
    }
    let parent = path.parent()?;
    // A separate acknowledgement for each CreateProcess avoids stale or concurrent opens.
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let token = format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let ack = win::Event::new(
        false,
        Some(&format!(r"Local\MechrevoControl.Frontend.Opened.{token}")),
    )
    .ok()?;
    let start = StartupInfo {
        size: size_of::<StartupInfo>() as u32,
        ..Default::default()
    };
    let mut info = ProcessInfo::default();
    let mut cmd = command_line(&path, pipe, &token);
    // Explicit image and working directory, no shell or inherited handles.
    let ok = unsafe {
        CreateProcessW(
            wide(&path).as_ptr(),
            cmd.as_mut_ptr(),
            null_mut(),
            null_mut(),
            0,
            0x08000000,
            null_mut(),
            wide(parent).as_ptr(),
            &start,
            &mut info,
        )
    };
    if ok == 0 {
        return None;
    }
    unsafe {
        drop(win::owned(info.thread));
        Some(Pending {
            ack,
            child: win::owned(info.process).ok()?,
            started: Instant::now(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launch_requires_a_writable_session_and_verified_normal_token() {
        assert!(!permitted(true, || panic!("read-only must short circuit")));
        assert!(!permitted(false, || Ok(true)));
        assert!(!permitted(false, || Err(
            std::io::ErrorKind::PermissionDenied.into()
        )));
        assert!(permitted(false, || Ok(false)));
    }
    #[test]
    fn launch_success_requires_window_confirmation_even_if_child_exits_cleanly() {
        use std::os::windows::io::BorrowedHandle;
        let child = win::Event::new(true, None).unwrap();
        let mut pending = Pending {
            ack: win::Event::new(false, None).unwrap(),
            child: unsafe { BorrowedHandle::borrow_raw(child.raw()) }
                .try_clone_to_owned()
                .unwrap(),
            started: Instant::now(),
        };
        assert_eq!(pending.result(), None);
        pending.started -= Duration::from_secs(11);
        assert_eq!(pending.result(), Some(false));
        pending.started = Instant::now();
        child.set();
        assert_eq!(pending.result(), Some(false));
        pending.ack.set();
        assert_eq!(pending.result(), Some(true));
    }

    #[test]
    fn explicit_path_is_one_image_name() {
        let path = Path::new(r"C:\A & B\主窗口.exe");
        assert_eq!(resolve(Some(path)).as_deref(), Some(path));
        assert_eq!(
            command_line(path, "Test.mock", "1-2"),
            wide(r#""C:\A & B\主窗口.exe" --window-only --pipe=Test.mock --open-token=1-2"#)
        );
        assert_eq!(
            command_line(path, crate::DEFAULT_PIPE, "1-2"),
            wide(r#""C:\A & B\主窗口.exe" --window-only --open-token=1-2"#)
        );
    }
}
