//! Values from the interactive session never grant a firmware capability.
use serde::Serialize;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

#[derive(Default, Clone, Debug, PartialEq, Serialize)]
pub struct Session {
    pub hz: Option<u32>,
    pub rates: Vec<u32>,
    pub resolution: Option<(u32, u32)>,
    pub brightness: Option<u8>,
    pub volume: Option<u8>,
    pub speaker_muted: Option<bool>,
    pub mic_muted: Option<bool>,
    pub camera: Option<bool>,
    pub wifi_connected: Option<bool>,
    #[serde(skip_serializing)]
    pub ssid: Option<String>,
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub bluetooth_present: Option<bool>,
    pub win_locked: Option<bool>,
    pub startup: Option<bool>,
    pub tray: bool,
    pub ac: Option<bool>,
}
impl Session {
    pub fn auto_rate(&self) -> Option<u32> {
        let ac = self.ac?;
        let mut rates = self
            .rates
            .iter()
            .copied()
            .filter(|&v| (60..=1000).contains(&v));
        let min = rates.clone().min()?;
        let max = rates.next().into_iter().chain(rates).max()?;
        (min != max).then_some(if ac { max } else { min })
    }
    pub fn toggled(&self, kind: Switch) -> Option<bool> {
        match kind {
            Switch::Speaker => self.speaker_muted,
            Switch::Mic => self.mic_muted,
            Switch::Wifi => self.wifi,
            Switch::Bluetooth => self.bluetooth,
            Switch::WinKey => self.win_locked,
            Switch::Startup => self.startup,
        }
    }
    pub fn apply_confirmed(&mut self, cmd: Command) {
        match cmd {
            Command::Brightness(v) => self.brightness = Some(v.min(100)),
            Command::Volume(v) => self.volume = Some(v.min(100)),
            Command::Display(v, _) if self.rates.contains(&v) => self.hz = Some(v),
            Command::Display(..) => (),
            Command::Set(kind, v) => match kind {
                Switch::Speaker => self.speaker_muted = Some(v),
                Switch::Mic => self.mic_muted = Some(v),
                Switch::Wifi => {
                    self.wifi = Some(v);
                    self.wifi_connected = if v { None } else { Some(false) };
                    self.ssid = None;
                }
                Switch::Bluetooth => self.bluetooth = Some(v),
                Switch::WinKey => self.win_locked = Some(v),
                Switch::Startup => self.startup = Some(v),
            },
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Speaker,
    Mic,
    Wifi,
    Bluetooth,
    WinKey,
    Startup,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Brightness(u8),
    Volume(u8),
    Display(u32, Option<bool>),
    Set(Switch, bool),
}
impl Command {
    pub fn slot(self) -> usize {
        match self {
            Self::Brightness(_) => 0,
            Self::Volume(_) => 1,
            Self::Display(..) => 2,
            Self::Set(kind, _) => 3 + kind as usize,
        }
    }
    pub fn matches(self, s: &Session) -> bool {
        match self {
            Self::Set(kind, v) => s.toggled(kind) == Some(v),
            Self::Brightness(v) => s.brightness == Some(v),
            Self::Volume(v) => s.volume == Some(v),
            Self::Display(v, _) => s.hz == Some(v),
        }
    }
}
pub fn clean_ssid(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&bytes[..bytes.len().min(32)])
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                format!("\\u{:04X}", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect()
}
pub fn is_camera(name: &str) -> bool {
    !name.trim().is_empty() && !name.to_ascii_lowercase().contains("virtual")
}
/// A foreign command under the same registry value must never be overwritten
/// or reported as a successful removal.
pub fn startup_state(current: Option<&str>, wanted: &str) -> Option<bool> {
    match current {
        None => Some(false),
        Some(s) if !s.is_empty() && s.eq_ignore_ascii_case(wanted) => Some(true),
        Some(_) => None,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Batch {
    pub epoch: u64,
    pub first: u64,
}
struct Completion {
    batch: Batch,
    confirmed: Option<Command>,
}
#[derive(Default)]
pub struct OrderedDeviceWrites {
    sequence: AtomicU64,
    gate: Mutex<Option<Completion>>,
}
impl OrderedDeviceWrites {
    pub fn reserve(&self) -> u64 {
        self.sequence.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub fn current(&self, seq: u64) -> bool {
        self.sequence.load(Ordering::Acquire) == seq
    }
    /// A second drag may arrive after the previous setter ran, but before its
    /// readback reached the UI. Chain only an actual readback in this gesture.
    /// Never reuse a cached result after a refresh, failure or reconnect.
    pub fn run(
        &self,
        seq: u64,
        batch: Batch,
        cmd: Command,
        mut expected: Session,
        action: impl FnOnce(&Session) -> crate::protocol::Result<Command>,
    ) -> Option<crate::protocol::Result<Command>> {
        let Ok(mut last) = self.gate.lock() else {
            return Some(Err("会话写入异常，已停止操作".into()));
        };
        if !self.current(seq) {
            return None;
        }
        if let Some(prev) = last.as_ref().filter(|prev| prev.batch == batch) {
            let Some(c) = prev.confirmed.filter(|c| c.slot() == cmd.slot()) else {
                return Some(Err("上次操作未确认，请刷新后重新选择".into()));
            };
            expected.apply_confirmed(c);
        }
        let result = action(&expected);
        *last = Some(Completion {
            batch,
            // Drivers may quantize brightness. Chain the observed level,
            // never the percentage requested by the previous drag.
            confirmed: result.as_ref().ok().copied(),
        });
        Some(result)
    }
}
/// Non-queuing permits keep abandoned/late radio operations from being replayed.
#[derive(Default, Clone)]
pub struct Permit(Arc<AtomicBool>);
pub struct Held(Arc<AtomicBool>);
impl Permit {
    pub fn try_enter(&self) -> Option<Held> {
        self.0
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Held(self.0.clone()))
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// The caller's timeout and WinRT's terminal completion are distinct. A
/// cancelled setter may still run later, so the callback retains a reference
/// to the radio-specific permit even when the waiting UI worker is gone.
pub struct RadioWait<T> {
    result: std::sync::mpsc::Receiver<crate::protocol::Result<T>>,
    cancel: Option<Box<dyn FnOnce() + Send>>,
}
impl<T: Send + 'static> RadioWait<T> {
    pub fn new(
        permit: Option<Arc<Held>>,
        cancel: impl FnOnce() + Send + 'static,
    ) -> (
        Self,
        impl FnOnce(crate::protocol::Result<T>) + Send + 'static,
    ) {
        let (sender, result) = std::sync::mpsc::channel();
        let complete = move |value| {
            let _held = permit;
            let _ = sender.send(value);
        };
        (
            Self {
                result,
                cancel: Some(Box::new(cancel)),
            },
            complete,
        )
    }
    pub fn wait(
        mut self,
        budget: std::time::Duration,
        valid: &dyn Fn() -> bool,
    ) -> crate::protocol::Result<T> {
        use std::{
            sync::mpsc::RecvTimeoutError,
            time::{Duration, Instant},
        };
        let end = Instant::now() + budget;
        while valid() && Instant::now() < end {
            let remaining = end.saturating_duration_since(Instant::now());
            match self
                .result
                .recv_timeout(remaining.min(Duration::from_millis(30)))
            {
                Ok(result) => {
                    self.cancel = None;
                    if !valid() || Instant::now() > end {
                        break;
                    }
                    return result;
                }
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        Err("无线电操作已撤销或超时，结果未知".into())
    }
}
impl<T> Drop for RadioWait<T> {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel();
        }
    }
}
