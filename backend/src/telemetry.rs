use crate::sensors::{PACKAGE, average, convert, fields, health};
use crate::{
    engine::Firmware,
    json::Json,
    pipe::Event,
    policy::Mode,
    protocol::VERSION,
    win::{self, Library, Ptr, layout, wide},
    wmi::{Slow, Wmi},
};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Default)]
struct PowerStatus {
    ac: u8,
    flags: u8,
    percent: u8,
    saver: u8,
    remaining: u32,
    full: u32,
}
layout!(
    PowerStatus,
    12,
    4,
    ac = 0,
    flags = 1,
    percent = 2,
    saver = 3,
    remaining = 4,
    full = 8
);
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemPowerStatus(out: *mut PowerStatus) -> i32;
    fn GetActiveProcessorCount(group: u16) -> u32;
}
impl PowerStatus {
    fn read() -> Self {
        let mut s = Self::default();
        if unsafe { GetSystemPowerStatus(&mut s) } == 0 {
            s = Self {
                ac: 255,
                flags: 255,
                percent: 255,
                ..Self::default()
            };
        }
        s
    }
    fn fields(&self) -> (Option<bool>, Option<u32>, Option<bool>) {
        fields(self.ac, self.flags, self.percent)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Processor {
    number: u32,
    max: u32,
    current: u32,
    limit: u32,
    max_idle: u32,
    idle: u32,
}
layout!(
    Processor,
    24,
    4,
    number = 0,
    max = 4,
    current = 8,
    limit = 12,
    max_idle = 16,
    idle = 20
);
type PowerInfo = unsafe extern "system" fn(u32, Ptr, u32, *mut Processor, u32) -> i32;
fn frequency(lib: Option<&Library>) -> Option<u32> {
    let query: PowerInfo = unsafe { lib?.proc(c"CallNtPowerInformation")? };
    let n = unsafe { GetActiveProcessorCount(u16::MAX) } as usize;
    if !(1..=65536).contains(&n) {
        return None;
    }
    let mut rows = vec![
        Processor {
            number: u32::MAX,
            max: 0,
            current: 0,
            limit: 0,
            max_idle: 0,
            idle: 0
        };
        n
    ];
    let size = size_of_val(rows.as_slice()) as u32;
    if unsafe { query(11, null_mut(), 0, rows.as_mut_ptr(), size) } != 0 {
        return None;
    }
    let rows = &rows[..rows.iter().take_while(|r| r.number != u32::MAX).count()];
    average(rows.iter().map(|r| r.current))
}

// One query, at most one live counter per channel. Some missing instances only
// fail during formatting, after PdhAddEnglishCounterW has succeeded.
const MIN_COLLECT: Duration = Duration::from_secs(1);
const PATHS: [&[&str]; 3] = [
    &[
        r"\Processor Information(_Total)\% Processor Utility",
        r"\Processor(_Total)\% Processor Time",
    ],
    &[r"\Energy Meter(RAPL_Package0_PKG)\Power"],
    &[
        r"\Thermal Zone Information(\_TZ.TZ00)\Temperature",
        r"\Thermal Zone Information(\_TZ.TZ00)\High Precision Temperature",
    ],
];
#[repr(C)]
#[derive(Default)]
struct Formatted {
    status: u32,
    value: f64,
}
layout!(Formatted, 16, 8, status = 0, value = 8);

#[derive(Default)]
struct Backoff {
    failures: u32,
    retry: Option<Instant>,
}
impl Backoff {
    fn ready(&self, now: Instant) -> bool {
        self.retry.is_none_or(|due| now >= due)
    }
    fn failed(&mut self, now: Instant) {
        self.failures = (self.failures + 1).min(6);
        self.retry = Some(now + Duration::from_secs((1 << self.failures).min(60)));
    }
    fn reset(&mut self) {
        *self = Self::default();
    }
}
type Open = unsafe extern "system" fn(*const u16, usize, *mut Ptr) -> u32;
type Add = unsafe extern "system" fn(Ptr, *const u16, usize, *mut Ptr) -> u32;
type Format = unsafe extern "system" fn(Ptr, u32, *mut u32, *mut Formatted) -> u32;
type PdhFn = unsafe extern "system" fn(Ptr) -> u32;
struct Counters {
    _dll: Library,
    query: Ptr,
    handles: [Ptr; 3],
    alt: [bool; 3],
    retry: [Backoff; 3],
    add: Add,
    collect: PdhFn,
    format: Format,
    remove: PdhFn,
    close: PdhFn,
}
impl Drop for Counters {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.query);
        }
    }
}
impl Counters {
    fn open() -> Option<Self> {
        let dll = Library::system("pdh.dll")?;
        unsafe {
            let open: Open = dll.proc(c"PdhOpenQueryW")?;
            let add = dll.proc(c"PdhAddEnglishCounterW")?;
            let collect = dll.proc(c"PdhCollectQueryData")?;
            let format = dll.proc(c"PdhGetFormattedCounterValue")?;
            let remove = dll.proc(c"PdhRemoveCounter")?;
            let close = dll.proc(c"PdhCloseQuery")?;
            let mut query = null_mut();
            if open(null(), 0, &mut query) != 0 || query.is_null() {
                return None;
            }
            Some(Self {
                _dll: dll,
                query,
                handles: [null_mut(); 3],
                alt: [false; 3],
                retry: Default::default(),
                add,
                collect,
                format,
                remove,
                close,
            })
        }
    }
    fn attach(&mut self, i: usize, stop: &Event) {
        if !self.retry[i].ready(Instant::now()) {
            return;
        }
        for _ in PATHS[i] {
            if stop.signaled() {
                return;
            }
            let mut h = null_mut();
            let path = wide(PATHS[i][self.alt[i] as usize]);
            if unsafe { (self.add)(self.query, path.as_ptr(), 0, &mut h) } == 0 && !h.is_null() {
                self.handles[i] = h;
                return;
            }
            self.alt[i] = PATHS[i].len() > 1 && !self.alt[i];
        }
        self.retry[i].failed(Instant::now());
    }
    fn sample(&mut self, stop: &Event) -> Option<[Option<f64>; 3]> {
        let previous = self.handles;
        for (i, h) in previous.iter().enumerate() {
            if h.is_null() {
                self.attach(i, stop);
            }
        }
        if stop.signaled() || unsafe { (self.collect)(self.query) } != 0 {
            return None;
        }
        let mut result = [None; 3];
        for (i, h) in previous.into_iter().enumerate() {
            if stop.signaled() {
                return None;
            }
            if h.is_null() {
                continue;
            }
            let mut v = Formatted::default();
            if unsafe { (self.format)(h, 0x8200, null_mut(), &mut v) } == 0
                && v.status <= 1
                && v.value.is_finite()
            {
                result[i] = convert(i, self.alt[i], v.value);
            }
            if result[i].is_some() {
                self.retry[i].reset();
            } else {
                // On failure the query still owns this counter. Invalidate
                // the whole query so Drop closes it before any further adds.
                if unsafe { (self.remove)(h) } != 0 {
                    return None;
                }
                self.handles[i] = null_mut();
                if i == PACKAGE {
                    self.retry[i].failed(Instant::now());
                } else {
                    self.alt[i] = !self.alt[i];
                }
            }
        }
        Some(result)
    }
}
// The timing gate outlives individual queries. Warmup, reconnects, fallback
// paths and the first subscription wakeup all pass through this one gate.
#[derive(Default)]
struct Pdh {
    counters: Option<Counters>,
    earliest: Option<Instant>,
    reopen: Backoff,
}
impl Pdh {
    fn collect(&mut self, stop: &Event) -> [Option<f64>; 3] {
        if stop.signaled() || !self.reopen.ready(Instant::now()) {
            return [None; 3];
        }
        if let Some(next) = self.earliest
            && stop.wait_until(next)
        {
            return [None; 3];
        }
        if self.counters.is_none() {
            self.counters = Counters::open();
        }
        let values = self.counters.as_mut().and_then(|c| c.sample(stop));
        let now = Instant::now();
        self.earliest = Some(now + MIN_COLLECT);
        if let Some(values) = values {
            self.reopen.reset();
            values
        } else {
            self.counters = None;
            self.reopen.failed(now);
            [None; 3]
        }
    }

    fn sample(&mut self, stop: &Event, first: bool) -> [Option<f64>; 3] {
        let values = self.collect(stop);
        // On the first sample allow one warmup + read of an alternate CPU
        // or temperature path. Never retry Package0 outside its backoff.
        if first
            && self.counters.as_ref().is_some_and(|c| {
                [0, 2]
                    .into_iter()
                    .any(|i| c.handles[i].is_null() && c.retry[i].ready(Instant::now()))
            })
        {
            self.collect(stop);
            return self.collect(stop);
        }
        values
    }
}

#[derive(Default)]
struct Battery {
    sampled: Option<Instant>,
    design: Option<u32>,
    full: Option<u32>,
    cycles: Option<u32>,
    slow: Slow,
}

pub struct Telemetry<'a> {
    stop: &'a Event,
    power: Option<Library>,
    pdh: Pdh,
    wmi: Option<Wmi<'a>>,
    reconnect: Backoff,
    battery: Battery,
    pub touch_sample: Option<Option<bool>>,
}

impl<'a> Telemetry<'a> {
    pub fn new(stop: &'a Event) -> Self {
        let mut pdh = Pdh::default();
        pdh.collect(stop);
        Self {
            stop,
            power: Library::system("powrprof.dll"),
            pdh,
            wmi: None,
            reconnect: Backoff::default(),
            battery: Battery::default(),
            touch_sample: None,
        }
    }

    fn running(&self) -> Option<()> {
        (!self.stop.signaled()).then_some(())
    }

    pub fn sample(&mut self, instance: &str, revision: u64) -> Option<Json> {
        self.running()?;
        if self.wmi.as_ref().is_none_or(Wmi::needs_rebuild) && self.reconnect.ready(Instant::now())
        {
            // Never carry an identity or cached battery data between sessions.
            self.wmi = None;
            self.battery = Battery::default();
            self.wmi = Wmi::start(self.stop);
        }
        self.running()?;
        let [cpu, watts, temp] = self.pdh.sample(self.stop, revision == 1);
        self.running()?;
        let (ac, percent, charging) = PowerStatus::read().fields();
        self.running()?;
        let freq = frequency(self.power.as_ref());
        self.running()?;
        self.touch_sample = None;
        let wmi = self.wmi.as_ref();
        if let Some(wmi) = wmi
            && self
                .battery
                .sampled
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(30))
        {
            self.battery.design = wmi.battery("BatteryStaticData", "DesignedCapacity");
            self.running()?;
            self.battery.full = wmi.battery("BatteryFullChargedCapacity", "FullChargedCapacity");
            self.running()?;
            self.battery.cycles = wmi.battery("BatteryCycleCount", "CycleCount");
            self.battery.slow = wmi.slow();
            self.touch_sample = Some(self.battery.slow.touch);
            self.battery.sampled = Some(Instant::now());
        }
        self.running()?;
        let rate = wmi.and_then(Wmi::rate);
        self.running()?;
        let raw = wmi.map(Wmi::dove4).unwrap_or_default();
        self.running()?;
        let now = Instant::now();
        if wmi.is_none_or(Wmi::needs_rebuild) {
            if self.reconnect.ready(now) {
                self.reconnect.failed(now);
            }
        } else {
            self.reconnect.reset();
        }
        if wmi.is_some_and(Wmi::broken) {
            self.wmi = None;
            self.battery = Battery::default();
        }
        let model = self.wmi.as_ref().and_then(|w| w.model.as_deref());
        let Battery {
            design,
            full,
            cycles,
            slow,
            ..
        } = self.battery;
        Some(Json::object([
            ("serviceVersion", VERSION.into()),
            ("instanceId", instance.into()),
            ("revision", revision.into()),
            ("timestamp", Json::Str(win::timestamp())),
            ("model", model.into()),
            ("mode", raw.mode.into()),
            (
                "modeError",
                if raw.mode.is_some() {
                    Json::Null
                } else {
                    "Firmware mode unavailable".into()
                },
            ),
            ("ac", ac.into()),
            ("batteryPercent", percent.into()),
            ("charging", charging.into()),
            ("cpuMHz", freq.into()),
            ("cpuPercent", cpu.into()),
            ("packageW", watts.into()),
            ("acpiTempC", temp.into()),
            ("batteryRateW", rate.into()),
            ("fan1Raw", raw.fan1.into()),
            ("fan2Raw", raw.fan2.into()),
            ("ecTempRaw", raw.ec.into()),
            ("typeCVbusRaw", raw.vbus.into()),
            ("batteryDesignMWh", design.into()),
            ("batteryFullMWh", full.into()),
            ("batteryHealthPercent", health(design, full).into()),
            ("batteryCycles", cycles.into()),
            ("policy", Json::Null),
            ("smartOnBattery", Json::Null),
            ("dailySmooth", Json::Null),
            ("chargeLimitMin", slow.minimum.into()),
            ("chargeLimitMax", slow.maximum.into()),
            ("chargeMode", slow.charging_mode.into()),
            ("touchpadEnabled", slow.touch.into()),
            ("fnLockRaw", slow.fn_lock.into()),
            ("keyboardBacklight", Json::Null),
        ]))
    }
}

impl Firmware for Telemetry<'_> {
    fn verified(&self) -> bool {
        self.wmi.as_ref().is_some_and(Wmi::verified)
    }
    fn mode(&self) -> Option<Mode> {
        Mode::parse(self.wmi.as_ref()?.mode())
    }
    fn set_once(&self, target: Mode, valid: &dyn Fn() -> bool) {
        if let Some(wmi) = self.wmi.as_ref() {
            wmi.set_once(target, valid)
        }
    }
    fn pause(&self, delay: Duration) {
        self.stop.wait_until(Instant::now() + delay);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_is_exponential_capped_and_resettable() {
        let mut retry = Backoff::default();
        let mut now = Instant::now();
        for seconds in [2, 4, 8, 16, 32, 60, 60] {
            assert!(retry.ready(now));
            retry.failed(now);
            now += Duration::from_secs(seconds);
            assert!(!retry.ready(now - Duration::from_millis(1)));
        }
        retry.reset();
        retry.failed(now);
        assert!(retry.ready(now + Duration::from_secs(2)));
    }

    #[derive(Default)]
    struct Calls {
        adds: usize,
        collected: Vec<Instant>,
        closes: usize,
        remove_error: u32,
        format_error: u32,
    }

    // The callbacks run synchronously on the test thread. Never dereference
    // synthetic counter handles or share a log between parallel tests.
    thread_local! {
        static CALLS: std::cell::RefCell<Calls> = std::cell::RefCell::default();
    }
    fn fake_pdh(calls: Calls) -> Pdh {
        unsafe extern "system" fn add(_: Ptr, _: *const u16, _: usize, _: *mut Ptr) -> u32 {
            CALLS.with_borrow_mut(|c| c.adds += 1);
            1
        }
        unsafe extern "system" fn collect(_: Ptr) -> u32 {
            CALLS.with_borrow_mut(|c| c.collected.push(Instant::now()));
            0
        }
        unsafe extern "system" fn format(_: Ptr, _: u32, _: *mut u32, _: *mut Formatted) -> u32 {
            CALLS.with_borrow(|c| c.format_error)
        }
        unsafe extern "system" fn remove(_: Ptr) -> u32 {
            CALLS.with_borrow(|c| c.remove_error)
        }
        unsafe extern "system" fn close(_: Ptr) -> u32 {
            CALLS.with_borrow_mut(|c| c.closes += 1);
            0
        }
        CALLS.set(calls);
        let query = std::ptr::dangling_mut();
        let counters = Counters {
            _dll: Library::system("kernel32.dll").unwrap(),
            query,
            handles: [query; 3],
            alt: [false; 3],
            retry: Default::default(),
            add,
            collect,
            format,
            remove,
            close,
        };
        Pdh {
            counters: Some(counters),
            ..Pdh::default()
        }
    }

    #[test]
    fn package_only_uses_package0_and_backs_off_on_failure() {
        assert_eq!(PATHS[PACKAGE], &[r"\Energy Meter(RAPL_Package0_PKG)\Power"]);
        assert_eq!(convert(PACKAGE, true, 0.0), None);
        let stop = Event::new().unwrap();
        let mut pdh = fake_pdh(Calls::default());
        let c = pdh.counters.as_mut().unwrap();
        c.handles[PACKAGE] = null_mut();
        assert_eq!(Json::from(pdh.collect(&stop)[PACKAGE]), Json::Null);
        let c = pdh.counters.as_mut().unwrap();
        c.attach(PACKAGE, &stop);
        assert_eq!(CALLS.with_borrow(|c| c.adds), 1);
        assert!(!c.alt[PACKAGE]);
        assert!(c.handles[PACKAGE].is_null());
        assert!(!c.retry[PACKAGE].ready(Instant::now()));
    }

    #[test]
    fn failed_package_format_cannot_switch_to_another_meter() {
        let stop = Event::new().unwrap();
        let mut pdh = fake_pdh(Calls {
            format_error: 1,
            ..Calls::default()
        });
        assert_eq!(pdh.collect(&stop)[PACKAGE], None);
        let c = pdh.counters.as_mut().unwrap();
        assert!(c.handles[PACKAGE].is_null());
        assert!(!c.alt[PACKAGE]);
        assert!(!c.retry[PACKAGE].ready(Instant::now()));
        c.attach(PACKAGE, &stop);
        assert_eq!(CALLS.with_borrow(|c| c.adds), 0);
    }

    #[test]
    fn removal_failure_drops_entire_query_before_retry() {
        let stop = Event::new().unwrap();
        let mut pdh = fake_pdh(Calls {
            format_error: 1,
            remove_error: 1,
            ..Calls::default()
        });
        assert_eq!(pdh.collect(&stop), [None; 3]);
        assert!(pdh.counters.is_none());
        assert_eq!(CALLS.with_borrow(|c| c.closes), 1);
        assert!(!pdh.reopen.ready(Instant::now()));
        assert_eq!(pdh.collect(&stop), [None; 3]);
        assert_eq!(CALLS.with_borrow(|c| c.collected.len()), 1);
    }

    #[test]
    fn adjacent_samples_are_spaced_and_keep_real_zero_watts() {
        let stop = Event::new().unwrap();
        let mut pdh = fake_pdh(Calls::default());
        for first in [true, false] {
            assert_eq!(
                Json::from(pdh.sample(&stop, first)[PACKAGE]).to_string(),
                "0.0"
            );
        }
        CALLS.with_borrow(|calls| {
            assert_eq!(calls.collected.len(), 2);
            assert!(calls.collected[1] - calls.collected[0] >= Duration::from_millis(1000));
        });
    }

    #[test]
    fn stop_interrupts_pdh_wait_and_prevents_further_sampling() {
        let stop = std::sync::Arc::new(Event::new().unwrap());
        let mut pdh = fake_pdh(Calls::default());
        pdh.earliest = Some(Instant::now() + Duration::from_secs(3));
        let signal = stop.clone();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(25));
            signal.set();
        });
        assert_eq!(pdh.collect(&stop), [None; 3]);
        worker.join().unwrap();
        assert!(CALLS.with_borrow(|c| c.collected.is_empty()));
        assert!(Telemetry::new(&stop).sample("test", 1).is_none());
    }

    #[test]
    fn temperature_units_and_power() {
        assert_eq!(convert(2, false, 300.), convert(2, true, 3000.));
        assert_eq!(convert(2, true, 3001.), Some(27.0));
        assert_eq!(convert(1, false, 12345.), Some(12.345));
        assert_eq!(convert(1, false, 0.), Some(0.));
        assert_eq!(convert(1, false, -1.), None);
        assert_eq!(convert(0, false, 120.), Some(100.));
    }
    #[test]
    fn unknown_power_is_not_offline() {
        assert_eq!(
            PowerStatus::default().fields(),
            (Some(false), Some(0), Some(false))
        );
        assert_eq!(
            PowerStatus {
                ac: 255,
                flags: 255,
                percent: 255,
                ..Default::default()
            }
            .fields(),
            (None, None, None)
        );
        assert_eq!(
            PowerStatus {
                ac: 1,
                flags: 128,
                ..Default::default()
            }
            .fields(),
            (Some(true), None, None)
        );
    }
    #[test]
    fn battery_health_bounds() {
        assert_eq!(health(Some(100), Some(0)), Some(0.0));
        assert_eq!(health(Some(0), Some(0)), None);
        assert_eq!(health(Some(110), Some(120)), Some(109.1));
        assert_eq!(health(None, Some(0)), None);
    }
}
