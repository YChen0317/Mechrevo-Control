//! Local byte-mode transport. Exactly one outstanding operation per handle.
use crate::json::Json;
use crate::protocol::invalid;
use crate::win::{self, Event, Handle, layout, wide};
use std::io::{self, ErrorKind};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

#[repr(C)]
pub(super) struct Overlapped {
    internal: usize,
    bytes: usize,
    offset: u64,
    event: Handle,
}
layout!(
    Overlapped,
    32,
    8,
    internal = 0,
    bytes = 8,
    offset = 16,
    event = 24
);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        sa: Handle,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn ReadFile(h: Handle, b: *mut u8, n: u32, read: *mut u32, op: *mut Overlapped) -> i32;
    fn WriteFile(h: Handle, b: *const u8, n: u32, written: *mut u32, op: *mut Overlapped) -> i32;
    fn GetOverlappedResult(h: Handle, op: *mut Overlapped, count: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(h: Handle, op: *mut Overlapped) -> i32;
    fn WaitForMultipleObjects(n: u32, events: *const Handle, all: i32, ms: u32) -> u32;
    fn ResetEvent(h: Handle) -> i32;
}

pub(super) struct Pipe {
    file: OwnedHandle,
    done: Event,
    buffer: Vec<u8>,
}

// Keep the OVERLAPPED and caller's byte buffer alive until completion, including
// timeout, shutdown, and an unsuccessful nested command on the other pipe.
struct Pending {
    h: Handle,
    op: *mut Overlapped,
    active: bool,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if self.active {
            unsafe {
                CancelIoEx(self.h, self.op);
                GetOverlappedResult(self.h, self.op, &mut 0, 1);
            }
        }
    }
}

pub(super) struct Wake<'a> {
    pub event: &'a Event,
    pub handle: &'a mut dyn FnMut() -> io::Result<()>,
}

impl Pipe {
    pub fn connect(name: &str) -> io::Result<Self> {
        #[cfg(test)]
        assert!(
            name.starts_with("MechrevoTray.Test."),
            "test transport requires a private endpoint"
        );
        let path = wide(format!(r"\\.\pipe\{name}"));
        // PipeAccessRights.ReadWrite | Synchronize. No FILE_CREATE_PIPE_INSTANCE.
        const ACCESS: u32 = 0x0012_019b;
        const SQOS_IDENTIFICATION: u32 = 0x0011_0000;
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                ACCESS,
                0,
                null_mut(),
                3,
                0x4000_0000 | SQOS_IDENTIFICATION,
                null_mut(),
            )
        };
        Self::from_handle(unsafe { win::owned(h)? })
    }
    pub(super) fn from_handle(file: OwnedHandle) -> io::Result<Self> {
        Ok(Self {
            file,
            done: Event::new(true, None)?,
            buffer: Vec::new(),
        })
    }

    // start must launch only one overlapped operation and must not retain any
    // pointers past its completion.
    unsafe fn transfer(
        &mut self,
        stop: &Event,
        deadline: Instant,
        wake: &mut Option<Wake<'_>>,
        start: impl FnOnce(Handle, *mut Overlapped) -> i32,
    ) -> io::Result<usize> {
        if stop.wait(0) {
            return Err(ErrorKind::Interrupted.into());
        }
        let h = self.file.as_raw_handle();
        let done = self.done.raw();
        let mut op = Overlapped {
            internal: 0,
            bytes: 0,
            offset: 0,
            event: done,
        };
        let raw = &raw mut op;
        unsafe {
            if ResetEvent(done) == 0 {
                return Err(io::Error::last_os_error());
            }
            let waiting = start(h, raw) == 0;
            if waiting && win::GetLastError() != 997 {
                return Err(io::Error::last_os_error());
            }
            let mut pending = Pending {
                h,
                op: raw,
                active: waiting,
            };
            if waiting {
                let events = [
                    stop.raw(),
                    done,
                    wake.as_ref().map_or(null_mut(), |w| w.event.raw()),
                ];
                let n = if wake.is_some() { 3 } else { 2 };
                loop {
                    let left = deadline
                        .checked_duration_since(Instant::now())
                        .ok_or(ErrorKind::TimedOut)?;
                    match WaitForMultipleObjects(n, events.as_ptr(), 0, left.as_millis() as u32 + 1)
                    {
                        0 => return Err(ErrorKind::Interrupted.into()),
                        1 => break,
                        2 => (wake.as_mut().unwrap().handle)()?,
                        258 => return Err(ErrorKind::TimedOut.into()),
                        _ => return Err(io::Error::last_os_error()),
                    }
                }
            }
            let mut bytes = 0;
            let ok = GetOverlappedResult(h, raw, &mut bytes, 1);
            pending.active = false;
            if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(bytes as usize)
            }
        }
    }

    pub fn send(&mut self, stop: &Event, bytes: &[u8]) -> io::Result<()> {
        let n = unsafe {
            self.transfer(
                stop,
                Instant::now() + Duration::from_secs(3),
                &mut None,
                |h, op| WriteFile(h, bytes.as_ptr(), bytes.len() as u32, null_mut(), op),
            )?
        };
        if n != bytes.len() {
            return Err(ErrorKind::WriteZero.into());
        }
        Ok(())
    }

    pub fn line(&mut self, stop: &Event, ms: u64, mut wake: Option<Wake<'_>>) -> io::Result<Json> {
        let deadline = Instant::now() + Duration::from_millis(ms);
        const LIMIT: usize = 65536;
        let mut chunk = [0u8; 4096];
        loop {
            if stop.wait(0) {
                return Err(ErrorKind::Interrupted.into());
            }
            if let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
                if end > LIMIT {
                    return Err(invalid());
                }
                let value = Json::parse(&self.buffer[..end]).ok_or_else(invalid)?;
                self.buffer.drain(..=end);
                return Ok(value);
            }
            if self.buffer.len() > LIMIT || Instant::now() >= deadline {
                return Err(invalid());
            }
            let n = unsafe {
                self.transfer(stop, deadline, &mut wake, |h, op| {
                    ReadFile(h, chunk.as_mut_ptr(), chunk.len() as u32, null_mut(), op)
                })?
            };
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            self.buffer.extend_from_slice(&chunk[..n]);
        }
    }
}

#[cfg(test)]
#[path = "pipe_tests.rs"]
mod tests;
