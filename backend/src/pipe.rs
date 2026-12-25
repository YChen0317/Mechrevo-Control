//! Byte-mode local pipe. Each connection owns one OVERLAPPED operation at a time.
use crate::win::{Ptr, wide};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

pub const MAX_CONNECTIONS: usize = 32;

#[repr(C)]
struct Security {
    len: u32,
    descriptor: Ptr,
    inherit: i32,
}
#[repr(C)]
struct Overlapped {
    internal: usize,
    bytes: usize,
    offset: u64,
    event: Ptr,
}
crate::win::layout!(Security, 24, 8, len = 0, descriptor = 8, inherit = 16);
crate::win::layout!(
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
    fn CreateEventW(sa: Ptr, manual: i32, initial: i32, name: *const u16) -> Ptr;
    fn SetEvent(event: Ptr) -> i32;
    fn ResetEvent(event: Ptr) -> i32;
    fn WaitForSingleObject(event: Ptr, ms: u32) -> u32;
    fn WaitForMultipleObjects(n: u32, events: *const Ptr, all: i32, ms: u32) -> u32;
    fn SetConsoleCtrlHandler(handler: Option<extern "system" fn(u32) -> i32>, add: i32) -> i32;
    fn CreateNamedPipeW(
        name: *const u16,
        open: u32,
        mode: u32,
        max: u32,
        out: u32,
        input: u32,
        timeout: u32,
        sa: *const Security,
    ) -> Ptr;
    fn ConnectNamedPipe(pipe: Ptr, op: *mut Overlapped) -> i32;
    fn PeekNamedPipe(
        pipe: Ptr,
        buf: Ptr,
        n: u32,
        read: *mut u32,
        available: *mut u32,
        left: *mut u32,
    ) -> i32;
    fn ReadFile(pipe: Ptr, buf: *mut u8, n: u32, read: *mut u32, op: *mut Overlapped) -> i32;
    fn WriteFile(pipe: Ptr, buf: *const u8, n: u32, written: *mut u32, op: *mut Overlapped) -> i32;
    fn GetOverlappedResult(pipe: Ptr, op: *mut Overlapped, n: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(pipe: Ptr, op: *mut Overlapped) -> i32;
    fn LocalFree(memory: Ptr) -> Ptr;
    fn GetCurrentThread() -> Ptr;
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        sddl: *const u16,
        version: u32,
        out: *mut Ptr,
        n: *mut u32,
    ) -> i32;
    fn ImpersonateNamedPipeClient(pipe: Ptr) -> i32;
    fn RevertToSelf() -> i32;
    fn OpenThreadToken(thread: Ptr, rights: u32, as_self: i32, out: *mut Ptr) -> i32;
    fn CheckTokenMembership(token: Ptr, sid: Ptr, out: *mut i32) -> i32;
}

fn handle(h: Ptr) -> io::Result<OwnedHandle> {
    if h.is_null() || h as isize == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(h) })
    }
}
pub struct Event(OwnedHandle);
impl Event {
    pub fn new() -> io::Result<Self> {
        handle(unsafe { CreateEventW(null_mut(), 1, 0, null()) }).map(Self)
    }
    fn raw(&self) -> Ptr {
        self.0.as_raw_handle()
    }
    pub fn set(&self) {
        unsafe {
            SetEvent(self.raw());
        }
    }
    pub fn signaled(&self) -> bool {
        unsafe { WaitForSingleObject(self.raw(), 0) == 0 }
    }
    pub fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.raw(), ms) != 258 }
    }
    pub fn wait_until(&self, deadline: Instant) -> bool {
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            if self.wait(millis(left)) {
                return true;
            }
        }
        self.signaled()
    }
}
fn millis(duration: Duration) -> u32 {
    duration
        .as_nanos()
        .div_ceil(1_000_000)
        .min((u32::MAX - 1) as u128) as u32
}

static CONTROL: OnceLock<Weak<Event>> = OnceLock::new();
extern "system" fn control(code: u32) -> i32 {
    if matches!(code, 0 | 1 | 2 | 5 | 6)
        && let Some(stop) = CONTROL.get().and_then(Weak::upgrade)
    {
        stop.set();
        return 1;
    }
    0
}
pub struct Console;
impl Console {
    pub fn listen(stop: &Arc<Event>) -> io::Result<Self> {
        CONTROL
            .set(Arc::downgrade(stop))
            .map_err(|_| io::Error::other("Console handler already set"))?;
        // Children of a console process group can inherit "ignore Ctrl+C".
        if unsafe { SetConsoleCtrlHandler(Some(control), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let guard = Self;
        if unsafe { SetConsoleCtrlHandler(None, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(guard)
    }
}
impl Drop for Console {
    fn drop(&mut self) {
        unsafe {
            SetConsoleCtrlHandler(Some(control), 0);
        }
    }
}

// Impersonation is thread-local. Never move this guard to another thread.
struct ImpersonationGuard(std::marker::PhantomData<*mut ()>);
impl ImpersonationGuard {
    fn enter(pipe: &OwnedHandle) -> Option<Self> {
        (unsafe { ImpersonateNamedPipeClient(pipe.as_raw_handle()) } != 0)
            .then(|| Self(std::marker::PhantomData))
    }
}
impl Drop for ImpersonationGuard {
    fn drop(&mut self) {
        if unsafe { RevertToSelf() } == 0 {
            std::process::abort();
        }
    }
}

pub struct Pipe {
    file: Arc<OwnedHandle>,
    done: Event,
}
impl Pipe {
    pub fn create(name: &str, first: bool) -> io::Result<Self> {
        // Deny network. SYSTEM and owner can create additional instances.
        // IU, LOCAL and BA get ReadWrite|Synchronize, excluding FILE_CREATE_PIPE_INSTANCE.
        let acl = wide(if name.eq_ignore_ascii_case(crate::protocol::PRODUCTION) {
            "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;0x0012019b;;;IU)"
        } else {
            "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;0x12019f;;;OW)(A;;0x12019b;;;IU)(A;;0x12019b;;;S-1-2-0)(A;;0x12019b;;;BA)"
        });
        let mut sa = Security {
            len: size_of::<Security>() as u32,
            descriptor: null_mut(),
            inherit: 0,
        };
        let path = wide(&format!(r"\\.\pipe\{name}"));
        let file = unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                acl.as_ptr(),
                1,
                &mut sa.descriptor,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            // PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_REJECT_REMOTE_CLIENTS
            let open = 0x40000003 | if first { 0x80000 } else { 0 };
            let file = handle(CreateNamedPipeW(
                path.as_ptr(),
                open,
                8,
                MAX_CONNECTIONS as u32,
                8192,
                4096,
                1000,
                &sa,
            ));
            LocalFree(sa.descriptor);
            file?
        };
        Ok(Self {
            file: Arc::new(file),
            done: Event::new()?,
        })
    }
    fn io(
        &mut self,
        stop: &Event,
        timeout: u32,
        start: impl FnOnce(Ptr, *mut Overlapped) -> i32,
    ) -> io::Result<usize> {
        if stop.signaled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let h = self.file.as_raw_handle();
        let mut op = Overlapped {
            internal: 0,
            bytes: 0,
            offset: 0,
            event: self.done.raw(),
        };
        let mut count = 0;
        unsafe {
            if ResetEvent(op.event) == 0 {
                return Err(io::Error::last_os_error());
            }
            let pending = &raw mut op;
            if start(h, pending) == 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() != Some(997) {
                    return Err(err);
                } // ERROR_IO_PENDING
                let events = [stop.raw(), self.done.raw()];
                let wait = WaitForMultipleObjects(2, events.as_ptr(), 0, timeout);
                if wait != 1 {
                    // Cancellation is asynchronous. Drain completion before freeing
                    // either the buffer or the stack-resident OVERLAPPED.
                    CancelIoEx(h, pending);
                    GetOverlappedResult(h, pending, &mut count, 1);
                    if wait == 258 {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    return Err(io::ErrorKind::Interrupted.into());
                }
            }
            if GetOverlappedResult(h, pending, &mut count, 1) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(count as usize)
    }
    pub fn connect(&mut self, stop: &Event) -> io::Result<()> {
        match self.io(stop, u32::MAX, |h, p| unsafe { ConnectNamedPipe(h, p) }) {
            Err(e) if e.raw_os_error() == Some(535) => Ok(()), // ERROR_PIPE_CONNECTED
            r => r.map(|_| ()),
        }
    }
    pub fn read(
        &mut self,
        stop: &Event,
        buf: &mut [u8],
        deadline: Option<Instant>,
    ) -> io::Result<usize> {
        // An idle connection has a separate budget. A partial frame never
        // gets a fresh timeout, even when ReadFile completes synchronously.
        let timeout = match deadline {
            None => 60_000,
            Some(end) => millis(
                end.checked_duration_since(Instant::now())
                    .ok_or(io::ErrorKind::TimedOut)?,
            ),
        };
        let n = self.io(stop, timeout, |h, p| unsafe {
            ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, null_mut(), p)
        })?;
        if deadline.is_some_and(|end| Instant::now() >= end) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(n)
    }
    pub fn link(&self) -> Link {
        Link(self.file.clone())
    }
    pub fn subscription_open(&self) -> bool {
        self.link().open()
    }
    pub fn client() -> io::Result<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new()
            .access_mode(0x0012019b)
            .security_qos_flags(0x00100000 | 0x00010000)
            .custom_flags(0x40000000)
            .open(format!(r"\\.\pipe\{}", crate::protocol::PRODUCTION))?;
        Ok(Self {
            file: Arc::new(file.into()),
            done: Event::new()?,
        })
    }
    pub fn line(&mut self, stop: &Event, s: String) -> io::Result<()> {
        self.line_with_timeout(stop, s, 6000)
    }
    pub fn line_with_timeout(&mut self, stop: &Event, mut s: String, ms: u32) -> io::Result<()> {
        s.push('\n');
        let len = u32::try_from(s.len()).map_err(io::Error::other)?;
        let n = self.io(stop, ms, |h, p| unsafe {
            WriteFile(h, s.as_ptr(), len, null_mut(), p)
        })?;
        if n != s.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        Ok(())
    }

    // Must follow a successful read. OpenAsSelf supports SecurityIdentification.
    pub fn interactive(&self) -> io::Result<bool> {
        unsafe {
            let Some(guard) = ImpersonationGuard::enter(&self.file) else {
                return Ok(false);
            };
            let mut token = null_mut();
            let opened = OpenThreadToken(GetCurrentThread(), 8, 1, &mut token);
            drop(guard);
            if opened == 0 {
                return Ok(false);
            }
            let token = handle(token)?;
            // S-1-5-4: one subauthority, NT_AUTHORITY, SECURITY_INTERACTIVE_RID
            let mut interactive = [0x101u32, 0x05000000, 4];
            let mut member = 0;
            Ok(CheckTokenMembership(
                token.as_raw_handle(),
                interactive.as_mut_ptr().cast(),
                &mut member,
            ) != 0
                && member != 0)
        }
    }
}

// Keep the client alive while the hardware thread checks cancellation.
// Additional queued input is disallowed during a write or subscription.
pub struct Link(Arc<OwnedHandle>);
impl Link {
    pub fn open(&self) -> bool {
        let mut available = 0;
        unsafe {
            PeekNamedPipe(
                self.0.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            ) != 0
                && available == 0
        }
    }
}
