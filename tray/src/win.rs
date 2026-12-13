//! Shared x64 Win32 types and kernel handle ownership.
use std::ffi::{OsStr, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};

pub type Handle = *mut c_void;
pub type Hwnd = isize;
pub type Proc = extern "system" fn(Hwnd, u32, usize, isize) -> isize;

macro_rules! layout {
    ($ty:ty, $size:literal, $align:literal, $($field:tt = $offset:literal),+ $(,)?) => {
        const _: () = {
            assert!(size_of::<$ty>() == $size);
            assert!(align_of::<$ty>() == $align);
            $(assert!(std::mem::offset_of!($ty, $field) == $offset);)+
        };
    };
}
pub(crate) use layout;

#[repr(C)]
#[derive(Default, Copy, Clone)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
layout!(Point, 8, 4, x = 0, y = 4);
#[repr(C)]
#[derive(Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
layout!(Rect, 16, 4, left = 0, top = 4, right = 8, bottom = 12);

#[repr(C)]
#[derive(Default)]
pub struct Msg {
    hwnd: Hwnd,
    pub id: u32,
    w: usize,
    l: isize,
    time: u32,
    pt: Point,
    private: u32,
}
layout!(
    Msg,
    48,
    8,
    hwnd = 0,
    id = 8,
    w = 16,
    l = 24,
    time = 32,
    pt = 36,
    private = 44
);

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> Handle;
    pub fn GetLastError() -> u32;
    pub fn CreateMutexW(sa: Handle, owner: i32, name: *const u16) -> Handle;
    fn CreateEventW(sa: Handle, manual: i32, on: i32, name: *const u16) -> Handle;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn SetEvent(event: Handle) -> i32;
    fn ResetEvent(event: Handle) -> i32;
    pub fn WaitForSingleObject(event: Handle, ms: u32) -> u32;
    fn WaitForMultipleObjects(n: u32, events: *const Handle, all: i32, ms: u32) -> u32;
    pub fn ReleaseMutex(mutex: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        info: *mut u32,
        len: u32,
        out: *mut u32,
    ) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    pub fn PeekMessageW(msg: *mut Msg, hwnd: Hwnd, first: u32, last: u32, remove: u32) -> i32;
    pub fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Hwnd,
        menu: Handle,
        instance: Handle,
        param: Handle,
    ) -> Hwnd;
    pub fn DestroyWindow(hwnd: Hwnd) -> i32;
    pub fn SetTimer(hwnd: Hwnd, id: usize, ms: u32, callback: Handle) -> usize;
    pub fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
    pub fn PostMessageW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> i32;
}
/// # Safety
/// Except for NULL and INVALID_HANDLE_VALUE, h must be a newly owned kernel
/// handle, releasable with CloseHandle, with no other owner.
pub unsafe fn owned(h: Handle) -> io::Result<OwnedHandle> {
    if h.is_null() || h as isize == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(h) })
    }
}

pub fn elevated() -> io::Result<bool> {
    unsafe {
        let mut h = null_mut();
        if OpenProcessToken(GetCurrentProcess(), 8, &mut h) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = owned(h)?;
        let (mut kind, mut len) = (0, 0);
        // TokenElevationType = 18, TokenElevationTypeFull = 2.
        if GetTokenInformation(token.as_raw_handle(), 18, &mut kind, 4, &mut len) == 0
            || len != 4
            || !(1..=3).contains(&kind)
        {
            return Err(io::Error::last_os_error());
        }
        if kind != 1 {
            return Ok(kind == 2);
        }
        // A default (unsplit) token may still be elevated when UAC is disabled.
        let mut full = 0;
        if GetTokenInformation(token.as_raw_handle(), 20, &mut full, 4, &mut len) == 0 || len != 4 {
            return Err(io::Error::last_os_error());
        }
        Ok(full != 0)
    }
}

pub struct Event(OwnedHandle);
impl Event {
    pub fn new(manual: bool, name: Option<&str>) -> io::Result<Self> {
        let name = name.map(wide);
        unsafe {
            owned(CreateEventW(
                null_mut(),
                manual.into(),
                0,
                name.as_ref().map_or(null(), |s| s.as_ptr()),
            ))
        }
        .map(Self)
    }
    pub fn raw(&self) -> Handle {
        self.0.as_raw_handle()
    }
    pub fn is_set(name: &str) -> bool {
        let Ok(event) = (unsafe { owned(OpenEventW(0x0010_0000, 0, wide(name).as_ptr())) }) else {
            return false;
        };
        unsafe { WaitForSingleObject(event.as_raw_handle(), 0) == 0 }
    }
    pub fn signal_existing(name: &str) -> io::Result<()> {
        // EVENT_MODIFY_STATE only. Never create a peer's endpoint.
        let event = Self(unsafe { owned(OpenEventW(2, 0, wide(name).as_ptr()))? });
        event.publish(true)
    }
    pub fn publish(&self, active: bool) -> io::Result<()> {
        let ok = unsafe {
            if active {
                SetEvent(self.raw())
            } else {
                ResetEvent(self.raw())
            }
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
    pub fn set(&self) {
        let _ = self.publish(true);
    }
    pub fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.raw(), ms) != 258 }
    }
    pub fn wait_for_wake(&self, wake: &Event, ms: u32) -> bool {
        let events = [self.raw(), wake.raw()];
        unsafe { WaitForMultipleObjects(2, events.as_ptr(), 0, ms) == 1 }
    }
}
