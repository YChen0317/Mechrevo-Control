//! Session-only controls. No device or firmware endpoints.
use crate::win::{GetModuleHandleW, Handle, Msg, layout};
use std::io;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

#[repr(C)]
#[derive(Clone, Copy)]
struct DevMode {
    name: [u16; 32],
    spec: u16,
    driver: u16,
    size: u16,
    extra: u16,
    fields: u32,
    display: [u32; 4],
    printer: [i16; 5],
    form: [u16; 32],
    log_pixels: u16,
    bits: u32,
    width: u32,
    height: u32,
    flags: u32,
    hz: u32,
    tail: [u32; 8],
}
layout!(
    DevMode,
    220,
    4,
    size = 68,
    fields = 72,
    display = 76,
    bits = 168,
    width = 172,
    height = 176,
    hz = 184,
    tail = 188
);

#[repr(C)]
#[derive(Default)]
struct PowerStatus {
    ac: u8,
    flags: u8,
    percent: u8,
    saver: u8,
    remaining: u32,
    total: u32,
}
layout!(PowerStatus, 12, 4, ac = 0, remaining = 4, total = 8);

#[repr(C)]
struct Key {
    vk: u32,
    scan: u32,
    flags: u32,
    time: u32,
    extra: usize,
}
layout!(
    Key,
    24,
    8,
    vk = 0,
    scan = 4,
    flags = 8,
    time = 12,
    extra = 16
);

type Hook = extern "system" fn(i32, usize, isize) -> isize;
#[link(name = "user32")]
unsafe extern "system" {
    fn EnumDisplaySettingsW(name: *const u16, index: u32, dm: *mut DevMode) -> i32;
    fn ChangeDisplaySettingsExW(
        name: *const u16,
        dm: *mut DevMode,
        hwnd: isize,
        flags: u32,
        param: Handle,
    ) -> i32;
    fn GetMessageW(msg: *mut Msg, hwnd: isize, first: u32, last: u32) -> i32;
    fn PostThreadMessageW(tid: u32, id: u32, w: usize, l: isize) -> i32;
    fn SetWindowsHookExW(id: i32, callback: Hook, module: Handle, thread: u32) -> Handle;
    fn UnhookWindowsHookEx(hook: Handle) -> i32;
    fn CallNextHookEx(hook: Handle, code: i32, w: usize, l: isize) -> isize;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
}

pub fn ac() -> Option<bool> {
    let mut p = PowerStatus::default();
    if unsafe { GetSystemPowerStatus(&mut p) } == 0 {
        return None;
    }
    match p.ac {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

pub fn select_auto(ac: bool, current: Option<u32>, supported: &[u32]) -> Option<u32> {
    let rates = supported
        .iter()
        .copied()
        .filter(|&hz| (60..=1000).contains(&hz));
    let (lo, hi) = (rates.clone().min()?, rates.max()?);
    let target = if ac { hi } else { lo };
    (lo < hi && Some(target) != current).then_some(target)
}

fn mode(index: u32) -> Option<DevMode> {
    let mut dm: DevMode = unsafe { std::mem::zeroed() };
    dm.size = size_of::<DevMode>() as u16;
    (unsafe { EnumDisplaySettingsW(null(), index, &mut dm) } != 0).then_some(dm)
}

#[derive(Default)]
pub struct Display {
    pub current: Option<u32>,
    pub rates: Vec<u32>,
}
impl Display {
    pub fn read() -> Self {
        let Some(current) = mode(u32::MAX) else {
            return Self::default();
        };
        let mut rates = Vec::new();
        for i in 0..4096 {
            let Some(m) = mode(i) else { break };
            if same_output(&m, &current) && (60..=1000).contains(&m.hz) {
                rates.push(m.hz);
            }
        }
        rates.sort_unstable();
        rates.dedup();
        Self {
            current: (current.hz > 1).then_some(current.hz),
            rates,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    Manual(u32),
    Auto(bool),
}
#[derive(Debug, Clone, Copy)]
struct Request {
    seq: u64,
    target: Target,
}

// All changes are serialized off the hook thread. The shared ticket invalidates
// obsolete work before testing, before committing, and before displaying a result.
type Completion = (Request, Result<Option<u32>, ()>);
#[derive(Default)]
struct Queue {
    latest: AtomicU64,
    result: Mutex<Option<Completion>>,
}
impl Queue {
    fn current(&self, r: Request) -> bool {
        self.latest.load(Ordering::Acquire) == r.seq
    }
    fn next(&self, target: Target) -> Request {
        Request {
            seq: self.latest.fetch_add(1, Ordering::AcqRel) + 1,
            target,
        }
    }
}

pub struct Rates {
    queue: Arc<Queue>,
    tx: Option<mpsc::Sender<Request>>,
    thread: Option<thread::JoinHandle<()>>,
    observed: Option<bool>,
    auto_pending: bool,
}
impl Rates {
    pub fn new(notify: impl Fn() + Send + 'static) -> io::Result<Self> {
        let queue = Arc::new(Queue::default());
        let bg = queue.clone();
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("display".into())
            .spawn(move || {
                while let Ok(r) = rx.recv() {
                    if !bg.current(r) {
                        continue;
                    }
                    let result = apply_request(&bg, r);
                    if bg.current(r) {
                        *bg.result.lock().unwrap() = Some((r, result));
                        notify();
                    }
                }
            })?;
        Ok(Self {
            queue,
            tx: Some(tx),
            thread: Some(worker),
            observed: None,
            auto_pending: false,
        })
    }
    fn submit(&mut self, target: Target) {
        self.auto_pending = matches!(target, Target::Auto(_));
        let r = self.queue.next(target);
        if self.tx.as_ref().unwrap().send(r).is_err() {
            self.auto_pending = false;
        }
    }
    pub fn manual(&mut self, hz: u32) {
        self.submit(Target::Manual(hz));
    }
    pub fn cancel_auto(&mut self) {
        if self.auto_pending {
            self.queue.latest.fetch_add(1, Ordering::AcqRel);
            self.auto_pending = false;
        }
    }
    pub fn set_auto(&mut self, enabled: bool, source: impl FnOnce() -> Option<bool>) {
        self.cancel_auto();
        self.observed = None;
        if enabled && let Some(ac) = source() {
            self.observed = Some(ac);
            self.submit(Target::Auto(ac));
        }
    }
    pub fn observe(&mut self, ac: bool) {
        // Consume an AC transition once, even when the driver or readback
        // fails. A repeated notification never authorizes another write.
        if self.observed.replace(ac).is_some_and(|prev| prev != ac) {
            self.submit(Target::Auto(ac));
        }
    }
    pub fn result(&mut self) -> Option<String> {
        let (r, result) = self.queue.result.lock().unwrap().take()?;
        if !self.queue.current(r) {
            return None;
        }
        self.auto_pending = false;
        match result {
            Ok(Some(hz)) => Some(format!("{hz} Hz")),
            Ok(None) => None,
            Err(()) => Some("切换或读回失败".into()),
        }
    }
    pub fn shutdown(&mut self) -> Option<thread::JoinHandle<()>> {
        self.queue.latest.fetch_add(1, Ordering::AcqRel);
        self.tx.take();
        self.thread.take()
    }
}
impl Drop for Rates {
    fn drop(&mut self) {
        if let Some(worker) = self.shutdown() {
            let _ = worker.join();
        }
    }
}

fn apply_request(queue: &Queue, r: Request) -> Result<Option<u32>, ()> {
    // The frontend manual control uses the same session-wide guard. Never queue
    // a stale change behind another process's driver transaction.
    let _guard = crate::acquire(r"Local\MechrevoControl.DisplayChange")
        .map_err(|_| ())?
        .ok_or(())?;
    let display = Display::read();
    let target = match r.target {
        Target::Manual(hz) => hz,
        Target::Auto(on_ac) => {
            if ac() != Some(on_ac) || display.current.is_none() || display.rates.is_empty() {
                return Err(());
            }
            let Some(hz) = select_auto(on_ac, display.current, &display.rates) else {
                return Ok(None);
            };
            hz
        }
    };
    let current = || {
        queue.current(r)
            && match r.target {
                Target::Auto(source) => ac() == Some(source),
                Target::Manual(_) => true,
            }
    };
    if change(target, &display.rates, current, mode, |dm, flags| unsafe {
        ChangeDisplaySettingsExW(null(), dm, 0, flags, null_mut()) == 0
    }) {
        Ok(Some(target))
    } else {
        Err(())
    }
}

fn same_output(a: &DevMode, b: &DevMode) -> bool {
    a.name == b.name && a.bits == b.bits && a.width == b.width && a.height == b.height
}

fn change(
    target: u32,
    rates: &[u32],
    current: impl Fn() -> bool,
    mut read: impl FnMut(u32) -> Option<DevMode>,
    mut apply: impl FnMut(&mut DevMode, u32) -> bool,
) -> bool {
    if !(60..=1000).contains(&target) || !rates.contains(&target) || !current() {
        return false;
    }
    let Some(mut dm) = read(u32::MAX) else {
        return false;
    };
    if dm.hz <= 1 {
        return false;
    }
    if target == dm.hz {
        return current();
    }
    let before = dm;
    // The screen might have changed since the menu was built, or even since
    // auto selection. Re-enumerate the current resolution immediately before use.
    if !(0..4096)
        .map_while(&mut read)
        .any(|m| same_output(&before, &m) && m.hz == target)
    {
        return false;
    }
    dm.fields = 0x00400000; // DM_DISPLAYFREQUENCY only
    dm.hz = target;
    let mut test = dm;
    current()
        && apply(&mut test, 2)
        && read(u32::MAX).is_some_and(|m| same_output(&before, &m) && m.hz == before.hz)
        && current()
        && apply(&mut dm, 0)
        && read(u32::MAX).is_some_and(|m| same_output(&before, &m) && m.hz == target)
}

fn win_key(vk: u32) -> bool {
    matches!(vk, 0x5b | 0x5c)
}
extern "system" fn hook(code: i32, w: usize, l: isize) -> isize {
    unsafe {
        if code == 0 && l != 0 && win_key((*(l as *const Key)).vk) {
            return 1;
        }
        CallNextHookEx(null_mut(), code, w, l)
    }
}

const UNLOCK: u32 = 0x8001;

fn unhook(handle: Handle) -> bool {
    // An invalid handle means the system already retired the hook.
    unsafe { UnhookWindowsHookEx(handle) != 0 || matches!(crate::win::GetLastError(), 6 | 1404) }
}

struct HookThread {
    id: u32,
    thread: thread::JoinHandle<()>,
    released: mpsc::Receiver<bool>,
}
impl HookThread {
    fn start(
        guard: std::os::windows::io::OwnedHandle,
        install: impl FnOnce() -> Handle + Send + 'static,
        remove: impl Fn(Handle) -> bool + Send + 'static,
    ) -> Option<Self> {
        let (started, ready) = mpsc::channel();
        let (tx, released) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("WinKeyHook".into())
            .spawn(move || {
                let _guard = guard;
                let mut msg = Msg::default();
                // Create the thread queue before reporting success. Low-level callbacks
                // are delivered by GetMessage itself. No UI, I/O or display work here.
                unsafe {
                    crate::win::PeekMessageW(&mut msg, 0, 0, 0, 0);
                }
                let handle = install();
                if handle.is_null() {
                    return;
                }
                if started.send(unsafe { GetCurrentThreadId() }).is_ok() {
                    while unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
                        if msg.id == UNLOCK {
                            let gone = remove(handle);
                            let _ = tx.send(gone);
                            if gone {
                                return;
                            }
                        }
                    }
                }
                remove(handle);
            })
            .ok()?;
        let Ok(id) = ready.recv() else {
            let _ = thread.join();
            return None;
        };
        Some(Self {
            id,
            thread,
            released,
        })
    }

    fn release(&self) -> bool {
        if unsafe { PostThreadMessageW(self.id, UNLOCK, 0, 0) } == 0 {
            return self.thread.is_finished();
        }
        self.released.recv().unwrap_or(true)
    }
}

#[derive(Default)]
pub struct WinLock(Option<HookThread>);
impl WinLock {
    pub fn active(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|worker| !worker.thread.is_finished())
    }

    pub fn set(&mut self, target: bool, read_only: bool) -> bool {
        self.set_with(target, read_only, || {
            let guard = crate::acquire(r"Local\MechrevoControl.WinKeyHook").ok()??;
            HookThread::start(
                guard,
                || unsafe { SetWindowsHookExW(13, hook, GetModuleHandleW(null()), 0) },
                unhook,
            )
        })
    }

    fn set_with(
        &mut self,
        target: bool,
        read_only: bool,
        start: impl FnOnce() -> Option<HookThread>,
    ) -> bool {
        if read_only {
            return false;
        }
        if target == self.active() {
            return true;
        }
        if target {
            self.0 = start();
        } else if let Some(worker) = self.0.take() {
            if !worker.release() {
                self.0 = Some(worker);
                return false;
            }
            let _ = worker.thread.join();
        }
        self.active() == target
    }
}
impl Drop for WinLock {
    fn drop(&mut self) {
        if let Some(worker) = self.0.take() {
            if !worker.thread.is_finished()
                && unsafe { PostThreadMessageW(worker.id, 0x12, 0, 0) } == 0
            {
                return;
            }
            let _ = worker.thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enable_evaluates_current_power_once_and_disable_cancels_only_auto() {
        let (tx, rx) = mpsc::channel();
        let mut rates = Rates {
            queue: Arc::new(Queue::default()),
            tx: Some(tx),
            thread: None,
            observed: None,
            auto_pending: false,
        };
        rates.set_auto(true, || Some(false));
        let auto = rx.try_recv().unwrap();
        assert_eq!(auto.target, Target::Auto(false));
        rates.observe(false);
        assert!(rx.try_recv().is_err());
        rates.cancel_auto();
        assert!(!rates.queue.current(auto));
        assert!(rx.try_recv().is_err());
        rates.manual(120);
        let manual = rx.try_recv().unwrap();
        rates.set_auto(false, || panic!("disabled"));
        assert!(rates.queue.current(manual));
    }
    #[test]
    fn power_selects_distinct_extremes_at_least_60() {
        let rates = [120, 48, 60, 90, 60];
        assert_eq!(select_auto(true, None, &rates), Some(120));
        assert_eq!(select_auto(false, Some(120), &rates), Some(60));
        assert_eq!(select_auto(true, Some(120), &rates), None);
        assert_eq!(select_auto(false, Some(60), &rates), None);
        for supported in [&[][..], &[48, 59], &[48, 60, 60], &[120]] {
            assert_eq!(select_auto(true, None, supported), None);
        }
    }
    fn fake(hz: u32) -> DevMode {
        let mut m: DevMode = unsafe { std::mem::zeroed() };
        m.hz = hz;
        m.width = 1920;
        m.height = 1080;
        m
    }
    #[test]
    fn test_commit_then_readback_with_fake_display() {
        for (fail, actual, expected, steps) in [
            (Some(2), 120, false, vec![2]),
            (Some(0), 120, false, vec![2, 0]),
            (None, 60, false, vec![2, 0]),
            (None, 120, true, vec![2, 0]),
        ] {
            let mut flags = vec![];
            let mut reads = 0;
            let ok = change(
                120,
                &[60, 120],
                || true,
                |index| {
                    if index != u32::MAX {
                        return Some(fake(120));
                    }
                    reads += 1;
                    Some(fake(if reads <= 2 { 60 } else { actual }))
                },
                |dm, f| {
                    assert_eq!((dm.fields, dm.hz), (0x400000, 120));
                    flags.push(f);
                    Some(f) != fail
                },
            );
            assert_eq!((ok, flags), (expected, steps));
        }
    }
    #[test]
    fn unsupported_or_changed_resolution_never_commits() {
        for hz in [59, 120, 144] {
            assert!(!change(
                hz,
                &[60, 120],
                || true,
                |i| match i {
                    u32::MAX | 0 => Some(fake(60)),
                    1 => Some(DevMode {
                        width: 2560,
                        ..fake(120)
                    }),
                    _ => None,
                },
                |_, _| panic!("unsupported rate reached driver")
            ));
        }
        let mut reads = 0;
        assert!(!change(
            120,
            &[120],
            || true,
            |_| {
                reads += 1;
                Some(DevMode {
                    width: if reads == 3 { 2560 } else { 1920 },
                    ..fake(if reads == 2 { 120 } else { 60 })
                })
            },
            |_, flags| {
                assert_eq!(flags, 2);
                true
            }
        ));
    }
    #[test]
    fn auto_and_manual_share_order_even_during_driver_test() {
        let q = Queue::default();
        for (first, last) in [
            (Target::Auto(true), Target::Manual(60)),
            (Target::Manual(120), Target::Auto(false)),
        ] {
            let r = q.next(first);
            let mut calls = 0;
            assert!(!change(
                120,
                &[120],
                || q.current(r),
                |index| Some(fake(if index == u32::MAX { 60 } else { 120 })),
                |_, flags| {
                    calls += 1;
                    assert_eq!(flags, 2);
                    q.next(last);
                    true
                }
            ));
            assert_eq!(calls, 1);
            assert!(!q.current(r));
        }
    }
    #[test]
    fn first_valid_power_is_baseline_and_failures_do_not_replay() {
        let (tx, rx) = mpsc::channel();
        let mut rates = Rates {
            queue: Arc::new(Queue::default()),
            tx: Some(tx),
            thread: None,
            observed: None,
            auto_pending: false,
        };
        rates.set_auto(true, || None);
        rates.observe(false);
        assert!(rx.try_recv().is_err());
        for ac in [true, false, true] {
            rates.observe(ac);
            let req = rx.try_recv().unwrap();
            assert_eq!(req.target, Target::Auto(ac));
            *rates.queue.result.lock().unwrap() = Some((req, Err(())));
            assert!(rates.result().is_some());
            for _ in 0..32 {
                rates.observe(ac);
            }
            assert!(
                rx.try_recv().is_err(),
                "replayed unconfirmed display change"
            );
        }
        rates.manual(90);
        assert_eq!(rx.try_recv().unwrap().target, Target::Manual(90));
        rates.observe(true);
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn changed_monitor_depth_or_refresh_during_test_prevents_commit() {
        for drift in 0..3 {
            let mut calls = Vec::new();
            let mut reads = 0;
            assert!(!change(
                120,
                &[60, 120],
                || true,
                |index| {
                    if index != u32::MAX {
                        return Some(fake(120));
                    }
                    reads += 1;
                    let mut dm = fake(60);
                    if reads > 1 {
                        match drift {
                            0 => dm.name[0] = 70,
                            1 => dm.bits = 32,
                            _ => dm.hz = 90,
                        }
                    }
                    Some(dm)
                },
                |_, flags| {
                    calls.push(flags);
                    true
                }
            ));
            assert_eq!(calls, [2]);
        }
    }
    #[test]
    fn identical_rate_is_read_only_and_unknown_rate_fails_closed() {
        for hz in [0, 1, 120] {
            let ok = change(
                120,
                &[60, 120],
                || true,
                |_| Some(fake(hz)),
                |_, _| panic!("unchanged or unknown frequency reached driver"),
            );
            assert_eq!(ok, hz == 120);
        }
    }
    #[test]
    fn dedicated_hook_thread_is_idempotent_and_reports_unhook_failures() {
        let mut lock = WinLock::default();
        assert!(!lock.set_with(true, true, || panic!("observer must not install")));
        let name = format!(r"Local\MechrevoControl.TestHook.{}", std::process::id());
        let guard = || crate::acquire(&name).unwrap().unwrap();
        assert!(!lock.set_with(true, false, || HookThread::start(
            guard(),
            null_mut,
            |_| panic!()
        )));
        let calls = Arc::new(AtomicU64::new(0));
        let count = calls.clone();
        let caller = thread::current().id();
        let (tx, rx) = mpsc::channel();
        assert!(lock.set_with(true, false, || HookThread::start(
            guard(),
            move || {
                tx.send(thread::current().id()).unwrap();
                std::ptr::dangling_mut()
            },
            move |_| {
                assert_ne!(caller, thread::current().id());
                count.fetch_add(1, Ordering::Relaxed) != 0
            }
        )));
        assert_ne!(caller, rx.recv().unwrap());
        assert!(lock.set_with(true, false, || panic!("duplicate install")));
        assert!(!lock.set(false, false));
        assert!(lock.active() && crate::acquire(&name).unwrap().is_none());
        assert!(lock.set(false, false));
        assert!(lock.set(false, false));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert!(!lock.active() && crate::acquire(&name).unwrap().is_some());
    }
    #[test]
    fn only_left_and_right_win_are_filtered() {
        assert_eq!(
            (0..=255).filter(|k| win_key(*k)).collect::<Vec<_>>(),
            [0x5b, 0x5c]
        );
    }
}
