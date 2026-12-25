use crate::{
    entry::{Options, authorized},
    protocol::Result,
};
use std::{
    marker::PhantomData,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    rc::Rc,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{Foundation::*, Security::*, System::Threading::*},
    core::{HSTRING, PCWSTR},
};

pub(super) fn err(e: windows::core::Error) -> String {
    e.to_string()
}
pub(super) fn own(handle: HANDLE) -> OwnedHandle {
    // All callers pass a successful Create/Open operation which transfers ownership.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}
pub(super) fn raw(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

pub fn check_token(diagnostic: bool) -> Result<()> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.map_err(err)?;
    let token = own(token);
    let read = |kind| -> Result<u32> {
        let mut value = 0u32;
        let mut size = 0;
        unsafe {
            GetTokenInformation(
                raw(&token),
                kind,
                Some((&raw mut value).cast()),
                4,
                &mut size,
            )
        }
        .map_err(err)?;
        if size != 4 {
            return Err("无法验证进程令牌".into());
        }
        Ok(value)
    };
    let kind = read(TokenElevationType)?;
    let elevated = if kind == 1 {
        Some(read(TokenElevation)? != 0)
    } else {
        None
    };
    if !authorized(kind, elevated, diagnostic) {
        return Err("请用普通用户启动。管理员诊断请显式使用 --allow-elevated（只读）。".into());
    }
    Ok(())
}
pub struct Event(OwnedHandle);
impl Event {
    pub fn new(manual: bool, name: Option<&str>) -> Result<Self> {
        let s = name.map(HSTRING::from);
        let ptr = s.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
        unsafe { CreateEventW(None, manual, false, ptr) }
            .map(|h| Self(own(h)))
            .map_err(err)
    }
    pub fn open(name: &str, modify: bool) -> Option<Self> {
        let access = if modify {
            SYNCHRONIZATION_SYNCHRONIZE | EVENT_MODIFY_STATE
        } else {
            SYNCHRONIZATION_SYNCHRONIZE
        };
        unsafe { OpenEventW(access, false, &HSTRING::from(name)) }
            .ok()
            .map(|h| Self(own(h)))
    }
    pub fn handle(&self) -> HANDLE {
        raw(&self.0)
    }
    pub fn set(&self) -> bool {
        unsafe { SetEvent(self.handle()).is_ok() }
    }
    pub fn reset(&self) -> bool {
        unsafe { ResetEvent(self.handle()).is_ok() }
    }
    pub fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.handle(), ms) == WAIT_OBJECT_0 }
    }
}
pub fn signal(name: &str) -> bool {
    unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(name)) }
        .is_ok_and(|h| Event(own(h)).set())
}
pub fn ready(opt: &Options) -> bool {
    !opt.isolated() && Event::open(&opt.tray("HostReady"), false).is_some_and(|e| e.wait(0))
}
pub fn win_key(opt: &Options) -> Option<bool> {
    if !ready(opt) {
        return None;
    }
    Some(Event::open(&opt.tray("WinKeyActive"), false)?.wait(0))
}
pub fn request_key(opt: &Options, target: bool, stop: &Event) -> Result<()> {
    let fail = || "托盘未确认 Win 键状态".to_string();
    if !ready(opt) || stop.wait(0) {
        return Err(fail());
    }
    let opposite = opt.tray(if target { "WinKeyOff" } else { "WinKeyOn" });
    if let Some(old) = Event::open(&opposite, true)
        && !old.reset()
    {
        return Err(fail());
    }
    let ack = Event::open(&opt.tray("WinKeyAck"), true).ok_or_else(fail)?;
    let request = Event::open(
        &opt.tray(if target { "WinKeyOn" } else { "WinKeyOff" }),
        true,
    )
    .ok_or_else(fail)?;
    if !ack.reset() || stop.wait(0) || win_key(opt) != Some(!target) || !request.set() {
        return Err(fail());
    }
    let deadline = Instant::now() + Duration::from_millis(1800);
    while ready(opt) {
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as u32;
        if left == 0
            || unsafe { WaitForMultipleObjects(&[stop.handle(), ack.handle()], false, left) }.0 != 1
        {
            break;
        }
        if !stop.wait(0) && win_key(opt) == Some(target) {
            return Ok(());
        }
    }
    // Withdraw an unconsumed event so a temporarily hung tray cannot
    // later execute an operation the window has reported as unconfirmed.
    request.reset();
    Err(fail())
}

fn marker(name: &str) -> Result<(OwnedHandle, bool)> {
    let name = HSTRING::from(name);
    let h = unsafe { CreateMutexW(None, false, &name) }.map_err(err)?;
    let created = unsafe { GetLastError() } != ERROR_ALREADY_EXISTS;
    Ok((own(h), created))
}
/// A Windows mutex must be released by the thread that acquired it.
pub struct Lock(OwnedHandle, PhantomData<Rc<()>>);
impl Lock {
    pub fn acquire(name: &str, timeout: u32) -> Result<Self> {
        let (h, _) = marker(name)?;
        match unsafe { WaitForSingleObject(raw(&h), timeout) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(h, PhantomData)),
            _ => Err("另一端正在执行操作，请稍候".into()),
        }
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(raw(&self.0));
        }
    }
}

pub struct Instance {
    _owner: OwnedHandle,
    _version: Event,
    pub closing: Event,
    pub activate: Event,
    pub activated: Event,
    pub exit: Event,
    pub changed: Option<Event>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Notice {
    Activate,
    Exit,
    TrayChanged,
}
impl Instance {
    pub fn claim(opt: &Options) -> Result<Option<Arc<Self>>> {
        let deadline = Instant::now() + Duration::from_secs(3);
        let _gate = Lock::acquire(&opt.frontend("Entry"), 3000)?;
        let hosted = opt.hosted(ready(opt));
        if hosted && let Some(old) = opt.legacy_suffix() {
            let prefix = r"Local\MechrevoControl.Frontend.";
            let mut sent = false;
            while Instant::now() < deadline {
                let h = unsafe {
                    OpenMutexW(
                        SYNCHRONIZATION_SYNCHRONIZE,
                        false,
                        &HSTRING::from(format!("{prefix}{old}")),
                    )
                };
                let h = match h {
                    Ok(h) => h,
                    Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => break,
                    Err(_) => return Err("无法核对旧版主窗口实例".into()),
                };
                drop(own(h));
                if Event::open(&format!("{prefix}V11.{old}"), false).is_some() {
                    break;
                }
                if !sent {
                    sent = signal(&format!("{prefix}Exit.{old}"))
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
        let mut signalled = false;
        while Instant::now() < deadline {
            let (owner, created) =
                marker(&format!(r"Local\MechrevoControl.Frontend.{}", opt.suffix()))?;
            if created {
                let event = |name: &str, manual| Event::new(manual, Some(&opt.frontend(name)));
                let instance = Arc::new(Self {
                    _owner: owner,
                    activate: event("Activate", false)?,
                    activated: event("Activated", false)?,
                    closing: event("Closing", true)?,
                    exit: event("Exit", false)?,
                    changed: if opt.isolated() {
                        None
                    } else {
                        Some(event("TrayChanged", false)?)
                    },
                    _version: event("V11", true)?,
                });
                if !instance.closing.reset() || !instance._version.set() {
                    return Err("无法建立主窗口交接事件".into());
                }
                return Ok(Some(instance));
            }
            drop(owner);
            if Event::open(&opt.frontend("V11"), false).is_none() {
                if !hosted && signal(&opt.frontend("Activate")) {
                    return Ok(None);
                }
                if hosted && !signalled {
                    signalled = signal(&opt.frontend("Exit"))
                }
            } else if let (Some(end), Some(ack)) = (
                Event::open(&opt.frontend("Closing"), false),
                Event::open(&opt.frontend("Activated"), true),
            ) && !end.wait(0)
                && ack.reset()
                && signal(&opt.frontend("Activate"))
                && unsafe {
                    WaitForMultipleObjects(
                        &[end.handle(), ack.handle()],
                        false,
                        deadline
                            .saturating_duration_since(Instant::now())
                            .as_millis()
                            .min(500) as u32,
                    )
                }
                .0 == 1
                && !end.wait(0)
            {
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(20));
        }
        Err("主窗口未确认激活或旧版未能退出".into())
    }
    pub fn listen(&self, stop: &Event, mut notify: impl FnMut(Notice)) {
        let mut handles = vec![stop.handle(), self.exit.handle(), self.activate.handle()];
        if let Some(e) = &self.changed {
            handles.push(e.handle())
        }
        loop {
            match unsafe { WaitForMultipleObjects(&handles, false, INFINITE) }.0 {
                1 => {
                    notify(Notice::Exit);
                    return;
                }
                2 => notify(Notice::Activate),
                3 => notify(Notice::TrayChanged),
                _ => return,
            }
        }
    }
    pub fn opened(opt: &Options) {
        if let Some(name) = opt.opened() {
            signal(&name);
        }
    }
}
