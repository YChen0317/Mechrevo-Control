use crate::win::{self, Handle, layout, wide};
use std::env;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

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
    let installed = PathBuf::from(r"C:\Program Files\MechrevoControl").join(EXE);
    if installed.is_file() {
        return Some(installed);
    }
    let local = env::current_exe().ok()?.with_file_name(EXE);
    if local.is_file() {
        return Some(local);
    }
    let desk = PathBuf::from(env::var_os("USERPROFILE")?).join("Desktop");
    [desk.join(r"Mechrevo-Control\app"), desk.join("app")]
        .into_iter()
        .map(|d| d.join(EXE))
        .find(|p| p.is_file())
}

fn command_line(path: &Path, pipe: &str) -> Vec<u16> {
    // The pipe name is a validated flat identifier. Preserve the frontend's
    // per-pipe mutex/activation context even with spaces in the executable path.
    let mut cmd = std::ffi::OsString::from("\"");
    cmd.push(path);
    cmd.push("\" --pipe=");
    cmd.push(pipe);
    wide(cmd)
}

fn permitted(read_only: bool, token: impl FnOnce() -> std::io::Result<bool>) -> bool {
    !read_only && matches!(token(), Ok(false))
}

pub fn open(explicit: Option<&Path>, pipe: &str, read_only: bool) -> bool {
    if !permitted(read_only, win::elevated) {
        return false;
    }
    let Some(path) = resolve(explicit) else {
        return false;
    };
    if !path.is_file()
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    let start = StartupInfo {
        size: size_of::<StartupInfo>() as u32,
        ..Default::default()
    };
    let mut info = ProcessInfo::default();
    let mut cmd = command_line(&path, pipe);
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
        return false;
    }
    unsafe {
        drop(win::owned(info.thread));
        drop(win::owned(info.process));
    }
    true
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
    fn explicit_path_is_one_image_name() {
        let path = Path::new(r"C:\A & B\主窗口.exe");
        assert_eq!(resolve(Some(path)).as_deref(), Some(path));
        assert_eq!(
            command_line(path, "Test.mock"),
            wide(r#""C:\A & B\主窗口.exe" --pipe=Test.mock"#)
        );
    }
}
