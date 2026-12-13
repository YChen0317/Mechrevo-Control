//! Session-only controls. No device or firmware endpoints.
use crate::win::{GetModuleHandleW, Handle, layout};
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
    fn SetWindowsHookExW(id: i32, callback: Hook, module: Handle, thread: u32) -> Handle;
    fn UnhookWindowsHookEx(hook: Handle) -> i32;
    fn CallNextHookEx(hook: Handle, code: i32, w: usize, l: isize) -> isize;
}
#[link(name = "kernel32")]
unsafe extern "system" {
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
    let rates = supported.iter().copied().filter(|&hz| hz >= 60);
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
        for i in 0..u32::MAX {
            let Some(m) = mode(i) else { break };
            if (m.width, m.height) == (current.width, current.height) && m.hz >= 60 {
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

#[derive(Default)]
struct Power {
    observed: Option<bool>,
    applied: Option<bool>,
    retry: bool,
}
impl Power {
    fn observe(&mut self, ac: bool) -> bool {
        // The first valid sample is a baseline, even if startup returned unknown.
        let Some(previous) = self.observed.replace(ac) else {
            return false;
        };
        if previous != ac {
            self.retry = false;
            return true;
        }
        self.retry
    }
    fn complete(&mut self, target: Target, ok: bool) {
        match target {
            Target::Auto(ac) => {
                self.retry = !ok;
                if ok {
                    self.applied = Some(ac);
                }
            }
            Target::Manual(_) => {
                self.applied = None;
                self.retry = false;
            }
        }
    }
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
    power: Power,
}
impl Rates {
    pub fn new(baseline: Option<bool>, notify: impl Fn() + Send + 'static) -> io::Result<Self> {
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
            power: Power {
                observed: baseline,
                ..Default::default()
            },
        })
    }
    fn submit(&mut self, target: Target) {
        self.power.retry = false;
        let r = self.queue.next(target);
        if self.tx.as_ref().unwrap().send(r).is_err() {
            self.power.complete(target, false);
        }
    }
    pub fn manual(&mut self, hz: u32) {
        self.submit(Target::Manual(hz));
    }
    pub fn observe(&mut self, ac: bool) {
        if self.power.observe(ac) {
            self.submit(Target::Auto(ac));
        }
    }
    pub fn result(&mut self) -> Option<String> {
        let (r, result) = self.queue.result.lock().unwrap().take()?;
        if !self.queue.current(r) {
            return None;
        }
        self.power.complete(r.target, result.is_ok());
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

fn change(
    target: u32,
    rates: &[u32],
    current: impl Fn() -> bool,
    mut read: impl FnMut(u32) -> Option<DevMode>,
    mut apply: impl FnMut(&mut DevMode, u32) -> bool,
) -> bool {
    if target < 60 || !rates.contains(&target) || !current() {
        return false;
    }
    let Some(mut dm) = read(u32::MAX) else {
        return false;
    };
    let resolution = (dm.width, dm.height);
    // The screen might have changed since the menu was built, or even since
    // auto selection. Re-enumerate the current resolution immediately before use.
    if !(0..u32::MAX)
        .map_while(&mut read)
        .any(|m| (m.width, m.height) == resolution && m.hz == target)
    {
        return false;
    }
    dm.fields = 0x00400000; // DM_DISPLAYFREQUENCY only
    dm.hz = target;
    let mut test = dm;
    current()
        && apply(&mut test, 2)
        && read(u32::MAX).is_some_and(|m| (m.width, m.height) == resolution)
        && current()
        && apply(&mut dm, 0)
        && read(u32::MAX).is_some_and(|m| (m.width, m.height) == resolution && m.hz == target)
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

#[derive(Default)]
pub struct WinLock(Handle);
impl WinLock {
    pub fn active(&self) -> bool {
        !self.0.is_null()
    }
    fn release(&mut self) {
        if self.active() {
            let ok = unsafe { UnhookWindowsHookEx(self.0) } != 0;
            let error = if ok {
                0
            } else {
                unsafe { crate::win::GetLastError() }
            };
            self.unhooked(ok, error);
        }
    }
    fn unhooked(&mut self, ok: bool, error: u32) {
        // ERROR_INVALID_HANDLE / ERROR_INVALID_HOOK_HANDLE mean it is gone.
        if ok || matches!(error, 6 | 1404) {
            self.0 = null_mut();
        }
    }
    pub fn toggle(&mut self, read_only: bool) -> bool {
        if read_only {
            return false;
        }
        let was = self.active();
        if was {
            self.release()
        } else {
            self.0 = unsafe { SetWindowsHookExW(13, hook, GetModuleHandleW(null()), 0) };
        }
        self.active() != was
    }
}
impl Drop for WinLock {
    fn drop(&mut self) {
        self.release()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            let ok = change(
                120,
                &[60, 120],
                || true,
                |index| Some(fake(if index == u32::MAX { actual } else { 120 })),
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
                    ..fake(120)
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
                |_| Some(fake(120)),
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
    fn first_valid_power_is_baseline_failures_can_retry_and_manual_wins() {
        let mut p = Power::default();
        assert!(!p.observe(false));
        assert!(!p.observe(false));
        assert!(p.observe(true));
        p.complete(Target::Auto(true), false);
        assert_eq!(p.applied, None);
        assert!(p.observe(true));
        p.complete(Target::Auto(true), true);
        assert_eq!(p.applied, Some(true));
        assert!(!p.observe(true));
        assert!(p.observe(false));
        p.complete(Target::Auto(false), false);
        assert_eq!(p.applied, Some(true));
        assert!(p.observe(false));
        p.complete(Target::Manual(90), true);
        assert!(!p.observe(false));
        assert!(p.observe(true));
    }
    #[test]
    fn invalid_hook_is_retired_other_failures_retain_ownership() {
        let mut lock = WinLock::default();
        assert!(!lock.toggle(true));
        for e in [6, 1404] {
            lock.0 = std::ptr::dangling_mut();
            lock.unhooked(false, 5);
            assert!(lock.active());
            lock.unhooked(false, e);
            assert!(!lock.active());
        }
    }
    #[test]
    fn only_left_and_right_win_are_filtered() {
        assert_eq!(
            (0..=255).filter(|k| win_key(*k)).collect::<Vec<_>>(),
            [0x5b, 0x5c]
        );
    }
}
