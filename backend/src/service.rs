//! SCM host. Control callbacks never wait for a COM call or for pipe I/O.
use crate::{
    server::{self, Hub},
    win::{Ptr, layout, wide},
};
use std::{
    io,
    ptr::null_mut,
    sync::{Arc, Mutex, OnceLock},
};
const NAME: &str = "MechrevoControl";
const STOPPED: u32 = 1;
const START_PENDING: u32 = 2;
const STOP_PENDING: u32 = 3;
const RUNNING: u32 = 4;
const SERVICE_ACCEPT_STOP: u32 = 1;
const SERVICE_ACCEPT_SHUTDOWN: u32 = 4;
const SERVICE_ACCEPT_POWEREVENT: u32 = 0x40;
const PBT_APMSUSPEND: u32 = 4;
const PBT_APMRESUMECRITICAL: u32 = 6;
const PBT_APMRESUMESUSPEND: u32 = 7;
const PBT_APMRESUMEAUTOMATIC: u32 = 18;
#[repr(C)]
struct Entry {
    name: *mut u16,
    main: Option<extern "system" fn(u32, *mut *mut u16)>,
}
#[repr(C)]
#[derive(Default)]
struct Status {
    kind: u32,
    state: u32,
    accepted: u32,
    win32_error: u32,
    service_error: u32,
    checkpoint: u32,
    wait_hint: u32,
}
layout!(Entry, 16, 8, name = 0, main = 8);
layout!(
    Status,
    28,
    4,
    kind = 0,
    state = 4,
    accepted = 8,
    win32_error = 12,
    service_error = 16,
    checkpoint = 20,
    wait_hint = 24
);
type Handler = extern "system" fn(u32, u32, Ptr, Ptr) -> u32;
#[link(name = "advapi32")]
unsafe extern "system" {
    fn StartServiceCtrlDispatcherW(table: *const Entry) -> i32;
    fn RegisterServiceCtrlHandlerExW(name: *const u16, handler: Handler, context: Ptr) -> usize;
    fn SetServiceStatus(handle: usize, status: *const Status) -> i32;
    fn OpenSCManagerW(machine: *const u16, db: *const u16, access: u32) -> usize;
    fn OpenServiceW(scm: usize, name: *const u16, access: u32) -> usize;
    fn QueryServiceStatus(service: usize, out: *mut Status) -> i32;
    fn CloseServiceHandle(handle: usize) -> i32;
}
struct Host {
    handle: usize,
    hub: Arc<Hub>,
    state: Mutex<u32>,
}
static HOST: OnceLock<Host> = OnceLock::new();
fn report(handle: usize, state: u32, error: bool) -> bool {
    let pending = matches!(state, START_PENDING | STOP_PENDING);
    let status = Status {
        kind: 0x10,
        state,
        accepted: if state == RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_POWEREVENT
        } else {
            0
        },
        win32_error: if error { 1066 } else { 0 },
        service_error: u32::from(error),
        checkpoint: u32::from(pending),
        wait_hint: if pending { 20000 } else { 0 },
    };
    unsafe { SetServiceStatus(handle, &status) != 0 }
}
impl Host {
    fn transition(&self, next: u32, error: bool) {
        let mut current = self.state.lock().unwrap();
        if *current == STOPPED || (*current == STOP_PENDING && next == RUNNING) {
            return;
        }
        *current = next;
        if !report(self.handle, next, error) && next != STOPPED {
            self.hub.shutdown();
        }
    }
}
fn suspension(event: u32) -> Option<bool> {
    match event {
        PBT_APMSUSPEND => Some(true),
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL => Some(false),
        _ => None,
    }
}
extern "system" fn control(code: u32, event: u32, _data: Ptr, _context: Ptr) -> u32 {
    let Some(host) = HOST.get() else { return 1061 };
    match code {
        1 | 5 => {
            host.transition(STOP_PENDING, false);
            host.hub.shutdown();
        }
        4 => {} // INTERROGATE
        13 => {
            if let Some(suspended) = suspension(event) {
                host.hub.invalidate(suspended)
            }
        }
        _ => return 120,
    }
    0
}
extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let handle = unsafe { RegisterServiceCtrlHandlerExW(wide(NAME).as_ptr(), control, null_mut()) };
    if handle == 0 {
        return;
    }
    if !report(handle, START_PENDING, false) {
        return;
    }
    let Ok(hub) = Hub::service() else {
        report(handle, STOPPED, true);
        return;
    };
    if HOST
        .set(Host {
            handle,
            hub: hub.clone(),
            state: Mutex::new(START_PENDING),
        })
        .is_err()
    {
        report(handle, STOPPED, true);
        return;
    }
    let host = HOST.get().unwrap();
    let result = server::production(hub, || host.transition(RUNNING, false));
    host.transition(STOPPED, result.is_err());
}
pub fn dispatch() -> io::Result<()> {
    let mut name = wide(NAME);
    let table = [
        Entry {
            name: name.as_mut_ptr(),
            main: Some(service_main),
        },
        Entry {
            name: null_mut(),
            main: None,
        },
    ];
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
pub fn query() -> io::Result<&'static str> {
    struct Handle(usize);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
    let open = |h: usize| {
        if h == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Handle(h))
        }
    };
    unsafe {
        let scm = open(OpenSCManagerW(std::ptr::null(), std::ptr::null(), 1))?;
        let svc = open(OpenServiceW(scm.0, wide(NAME).as_ptr(), 4))?;
        let mut status = Status::default();
        if QueryServiceStatus(svc.0, &mut status) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(match status.state {
            STOPPED => "Stopped",
            START_PENDING => "Start pending",
            STOP_PENDING => "Stop pending",
            RUNNING => "Running",
            _ => "Paused or transitioning",
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn power_events_are_exact() {
        for code in 0..=24 {
            assert_eq!(
                suspension(code),
                match code {
                    4 => Some(true),
                    6 | 7 | 18 => Some(false),
                    _ => None,
                }
            );
        }
    }
}
