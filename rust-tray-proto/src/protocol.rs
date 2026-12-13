//! Only the three v1 control methods below can produce a write.
use crate::json::Json;
use std::io::{self, ErrorKind};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn invalid() -> io::Error {
    ErrorKind::InvalidData.into()
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Mode {
    Balanced,
    Performance,
}
impl Mode {
    fn parse(j: &Json) -> Option<Self> {
        match j.text()? {
            "balanced" => Some(Self::Balanced),
            "performance" => Some(Self::Performance),
            _ => None,
        }
    }
    pub fn token(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Balanced => "平衡",
            Self::Performance => "性能",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Mode(Mode),
    Smart(bool),
    Daily(bool),
}

#[derive(Debug, Clone, Copy)]
pub enum Call {
    Capabilities,
    Snapshot,
    Subscribe,
    Write(Control),
}

fn policy(smart: bool) -> &'static str {
    if smart { "smart" } else { "manual" }
}

impl Call {
    pub fn request(self, id: &str, device: &Device) -> io::Result<Vec<u8>> {
        let mut req = Json::object([("v", 1u32.into()), ("requestId", id.into())]);
        let Json::Object(fields) = &mut req else {
            unreachable!()
        };
        let method = match self {
            Self::Capabilities => "getCapabilities",
            Self::Snapshot => "getSnapshot",
            Self::Subscribe => "subscribeHotkey",
            Self::Write(c) => {
                if !device.permits(c) {
                    return Err(ErrorKind::PermissionDenied.into());
                }
                match c {
                    Control::Mode(mode) => {
                        fields.push(("mode".into(), mode.token().into()));
                        "setPerformanceMode"
                    }
                    Control::Smart(enable) => {
                        fields.push(("policy".into(), policy(enable).into()));
                        fields.push((
                            "smartOnBattery".into(),
                            device.battery.ok_or_else(invalid)?.into(),
                        ));
                        "setPerformancePolicy"
                    }
                    Control::Daily(enable) => {
                        fields.push(("enabled".into(), enable.into()));
                        "setDailySmooth"
                    }
                }
            }
        };
        fields.push(("method".into(), method.into()));
        let mut bytes = req.to_string().into_bytes();
        bytes.push(b'\n');
        if bytes.len() > 4096 || id.is_empty() || id.len() > 128 {
            return Err(invalid());
        }
        Ok(bytes)
    }
}

pub fn result<'a>(reply: &'a Json, id: &str) -> io::Result<&'a Json> {
    if reply.get("v").integer() != Some(1) || reply.get("requestId").text() != Some(id) {
        return Err(invalid());
    }
    // v1 success omits error. Explicit null, both branches or neither are invalid.
    if let Some(error) = reply.field("error") {
        if reply.field("result").is_some() || error.get("message").text().is_none() {
            return Err(invalid());
        }
        return Err(match error.get("code").text() {
            Some("CapabilityUnavailable") => ErrorKind::Unsupported.into(),
            Some(_) => io::Error::other("service rejected request"),
            None => invalid(),
        });
    }
    match reply.get("result") {
        out @ Json::Object(_) => Ok(out),
        _ => Err(invalid()),
    }
}

#[derive(Clone, Default, Debug)]
pub struct Caps {
    modes: [bool; 2],
    policies: [bool; 2],
    daily: bool,
}
impl Caps {
    pub fn parse(value: &Json) -> Self {
        let permits = |key: &str, target: &str| {
            let cap = value.get(key);
            cap.get("writable").boolean() == Some(true)
                && match cap.field("values") {
                    None => true,
                    Some(Json::Array(values)) => values.iter().any(|v| v.text() == Some(target)),
                    _ => false,
                }
        };
        Self {
            modes: ["balanced", "performance"].map(|s| permits("mode", s)),
            policies: ["manual", "smart"].map(|s| permits("policy", s)),
            // The boolean dailySmooth switch has no list of string tokens.
            daily: value.get("dailySmooth").get("writable").boolean() == Some(true),
        }
    }
}

fn instance(value: &Json) -> io::Result<&str> {
    let s = value.get("instanceId").text().ok_or_else(invalid)?;
    if s.len() != 36
        || !s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
    {
        return Err(invalid());
    }
    Ok(s)
}

// UTC ISO 8601, including DateTime.UtcNow.ToString("o")'s seven fractional digits.
// Use the same clock as the local service, independently of either revision counter.
fn timestamp(j: &Json) -> Option<SystemTime> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SystemTimeToFileTime(time: *const [u16; 8], file: *mut [u32; 2]) -> i32;
    }
    let s = j.get("timestamp").text()?.strip_suffix('Z')?;
    let (base, nanos) = if let Some((base, frac)) = s.split_once('.') {
        if !(1..=9).contains(&frac.len()) || !frac.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        (
            base,
            frac.parse::<u32>().ok()? * 10u32.pow(9 - frac.len() as u32),
        )
    } else {
        (s, 0)
    };
    if base.len() != 19
        || !base.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            10 => b == b'T',
            13 | 16 => b == b':',
            _ => b.is_ascii_digit(),
        })
    {
        return None;
    }
    let part = |s: &str| s.parse::<u16>().ok();
    let time = [
        part(&base[..4])?,
        part(&base[5..7])?,
        0,
        part(&base[8..10])?,
        part(&base[11..13])?,
        part(&base[14..16])?,
        part(&base[17..])?,
        0,
    ];
    let mut file = [0; 2];
    if unsafe { SystemTimeToFileTime(&time, &mut file) } == 0 {
        return None;
    }
    let ticks = (u64::from(file[1]) << 32) | u64::from(file[0]);
    let secs = (ticks / 10_000_000).checked_sub(11_644_473_600)?;
    UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
struct Stamp {
    instance: String,
    generation: Option<u64>,
    revision: u64,
}
#[derive(Clone, Debug)]
struct Overlay {
    stamp: Stamp,
    time: SystemTime,
    mode: Mode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Original {
    instance: String,
    generation: Option<u64>,
    mode: Option<Mode>,
    policy: Option<bool>,
    smart_on_battery: Option<bool>,
    daily_smooth: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct Intent {
    pub control: Control,
    expected: Original,
}
impl Intent {
    pub fn matches(&self, d: &Device) -> bool {
        d.permits(self.control) && self.expected == d.original()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Sample {
    Updated,
    Same,
    Stale,
    Invalid,
}

#[derive(Default, Clone, Debug)]
pub struct Device {
    stamp: Stamp,
    stale: bool,
    pub hotkey_available: bool,
    pub caps: Caps,
    pub mode: Option<Mode>,
    pub smart: Option<bool>,
    battery: Option<bool>,
    pub daily: Option<bool>,
    pub watts: Option<f64>,
    overlay: Option<Overlay>,
    confirmed_at: Option<SystemTime>,
}
impl Device {
    pub fn online(&self) -> bool {
        !self.stale && !self.stamp.instance.is_empty()
    }

    pub fn stale(&self) -> bool {
        self.stale && !self.stamp.instance.is_empty()
    }

    pub fn disconnect(&mut self) {
        self.stale = true;
        self.hotkeys(false);
        self.caps = Caps::default();
    }

    pub fn hotkeys(&mut self, available: bool) {
        self.hotkey_available = available;
        if !available {
            self.overlay = None;
        }
    }

    pub fn display_mode(&self) -> Option<Mode> {
        self.overlay
            .as_ref()
            .filter(|o| self.hotkey_available && o.stamp == self.stamp)
            .map(|o| o.mode)
            .or(self.mode)
    }

    pub fn same_device(&self, other: &Self) -> bool {
        self.stamp.instance == other.stamp.instance
            && self.stamp.generation == other.stamp.generation
    }

    pub fn same_snapshot(&self, other: &Self) -> bool {
        self.stamp == other.stamp
    }

    fn original(&self) -> Original {
        Original {
            instance: self.stamp.instance.clone(),
            generation: self.stamp.generation,
            mode: self.mode,
            policy: self.smart,
            smart_on_battery: self.battery,
            daily_smooth: self.daily,
        }
    }

    pub fn intent(&self, control: Control) -> Option<Intent> {
        self.permits(control).then(|| Intent {
            control,
            expected: self.original(),
        })
    }

    pub fn permits(&self, c: Control) -> bool {
        self.online()
            && self.smart.is_some()
            && self.daily.is_some()
            && match c {
                Control::Mode(m) => {
                    self.caps.modes[usize::from(m == Mode::Performance)] && self.mode.is_some()
                }
                Control::Smart(target) => {
                    self.caps.policies[usize::from(target)]
                        && self.mode.is_some()
                        && self.smart == Some(!target)
                        && self.battery.is_some()
                }
                Control::Daily(target) => self.caps.daily && self.daily == Some(!target),
            }
    }

    pub fn sample(&mut self, j: &Json) -> Sample {
        let (Ok(id), Some(revision), Some(time)) =
            (instance(j), j.get("revision").integer(), timestamp(j))
        else {
            return Sample::Invalid;
        };
        let generation = match j.field("deviceGeneration") {
            None => None,
            Some(n) => match n.integer() {
                Some(g) => Some(g),
                None => return Sample::Invalid,
            },
        };
        let same_instance = id == self.stamp.instance;
        if same_instance && (generation < self.stamp.generation || revision < self.stamp.revision) {
            return Sample::Stale;
        }
        let changed = !same_instance || generation != self.stamp.generation;
        let mode = Mode::parse(j.get("mode"));
        let smart = match j.get("policy").text() {
            Some("smart") => Some(true),
            Some("manual") => Some(false),
            _ => None,
        };
        let battery = j.get("smartOnBattery").boolean();
        let daily = j.get("dailySmooth").boolean();
        if changed {
            self.caps = Caps::default();
            self.hotkeys(false);
        }
        if same_instance && revision == self.stamp.revision {
            // A cached pre-write row can arrive after confirmation. Never authorize
            // a second write from it, or erase the confirmed state/overlay.
            if changed
                || (mode, smart, battery, daily)
                    != (self.mode, self.smart, self.battery, self.daily)
            {
                return Sample::Stale;
            }
            self.stale = false;
            return Sample::Same;
        }
        self.stamp = Stamp {
            instance: id.to_owned(),
            generation,
            revision,
        };
        self.mode = mode;
        self.smart = smart;
        self.battery = battery;
        self.daily = daily;
        self.watts = j.get("packageW").decimal();
        self.stale = false;
        self.overlay = None;
        // PublishState can advance revision without changing the sample timestamp.
        self.confirmed_at = Some(time.max(SystemTime::now()));
        Sample::Updated
    }

    pub fn confirm(&mut self, c: Control, j: &Json) -> io::Result<()> {
        match c {
            Control::Mode(target) if Mode::parse(j.get("mode")) == Some(target) => {
                self.mode = Some(target);
                self.smart = Some(false);
                self.daily = Some(false);
            }
            Control::Smart(target)
                if j.get("policy").text() == Some(policy(target))
                    && Mode::parse(j.get("mode")).is_some()
                    && self.battery.is_some()
                    && j.get("smartOnBattery").boolean() == self.battery =>
            {
                self.smart = Some(target);
                self.mode = Mode::parse(j.get("mode"));
                self.daily = Some(false);
            }
            Control::Daily(target) if j.get("dailySmooth").boolean() == Some(target) => {
                self.daily = Some(target);
                if target {
                    self.smart = Some(false)
                }
            }
            _ => return Err(invalid()),
        }
        self.overlay = None;
        self.confirmed_at = Some(SystemTime::now());
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
pub struct Hotkey {
    pub action: String,
    pub state: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Frame {
    Key(Hotkey),
    Ignore,
    Unavailable,
}

#[derive(Default)]
pub struct Cursor {
    instance: String,
    last: Option<u64>,
}
impl Cursor {
    pub fn resume(&mut self, device: &Device) {
        if self.instance != device.stamp.instance {
            self.instance.clone_from(&device.stamp.instance);
            self.last = None;
        }
    }
    pub fn accept(&mut self, device: &mut Device, j: &Json) -> io::Result<Frame> {
        if j.get("v").integer() != Some(1)
            || instance(j)? != self.instance
            || self.instance != device.stamp.instance
            || !device.hotkey_available
        {
            return Err(invalid());
        }
        let rev = j.get("revision").integer().ok_or_else(invalid)?;
        let data = j.get("data");
        match j.get("event").text() {
            // A heartbeat may share a revision with the next live key.
            Some("hotkeyHeartbeat") => {
                return match data.get("available").boolean() {
                    Some(true) => Ok(Frame::Ignore),
                    Some(false) => Ok(Frame::Unavailable),
                    None => Err(invalid()),
                };
            }
            Some("hotkey") if rev != 0 => {}
            _ => return Err(invalid()),
        }
        let time = timestamp(data).ok_or_else(invalid)?;
        let code = data
            .get("code")
            .integer()
            .and_then(|c| u32::try_from(c).ok())
            .ok_or_else(invalid)?;
        let action = data.get("action").text().ok_or_else(invalid)?;
        let state = match data.field("state") {
            Some(Json::Null) => None,
            Some(Json::Str(s)) => Some(s.as_str()),
            _ => return Err(invalid()),
        };
        if data.get("id").text() != Some(&format!("{}:{rev}", self.instance))
            || time > SystemTime::now()
        {
            return Err(invalid());
        }
        // A confirmed state must agree with the Dove4 code. A null state
        // is an unconfirmed key, never evidence of a new mode.
        let known = match (action, code, state) {
            ("performanceMode", 0x41, None | Some("balanced"))
            | ("performanceMode", 0x42, None | Some("performance"))
            | ("keyboardBacklight", 0x20, None | Some("off"))
            | ("keyboardBacklight", 0x21, None | Some("low"))
            | ("keyboardBacklight", 0x22, None | Some("high"))
            | ("touchpad", 0x30, None | Some("off"))
            | ("touchpad", 0x31, None | Some("on"))
            | ("fnLock", 0x50, None | Some("off"))
            | ("fnLock", 0x51, None | Some("on"))
            | ("microphoneMute", 0xa1, _)
            | ("refreshRate", 0xa2, _) => true,
            (
                "performanceMode" | "keyboardBacklight" | "touchpad" | "fnLock" | "microphoneMute"
                | "refreshRate",
                _,
                _,
            ) => return Err(invalid()),
            _ => false,
        };
        if let Some(last) = self.last {
            if rev <= last {
                return Ok(Frame::Ignore);
            }
            if rev - last > 1 {
                self.last = Some(rev);
                return Err(invalid());
            }
        }
        self.last = Some(rev);
        if !known {
            return Ok(Frame::Ignore);
        }
        if action == "performanceMode" {
            if device.confirmed_at.is_some_and(|t| time <= t)
                || device.overlay.as_ref().is_some_and(|o| time < o.time)
            {
                return Ok(Frame::Ignore);
            }
            device.overlay = Mode::parse(data.get("state")).map(|mode| Overlay {
                stamp: device.stamp.clone(),
                time,
                mode,
            });
        }
        Ok(Frame::Key(Hotkey {
            action: action.to_owned(),
            state: state.map(str::to_owned),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(s: &str) -> Json {
        Json::parse(s.as_bytes()).unwrap()
    }
    const SNAP: &str = r#"{"instanceId":"00000000-0000-4000-8000-000000000001","revision":900,"deviceGeneration":1,"timestamp":"2026-01-01T00:00:00.0000000Z","mode":"balanced","policy":"manual","smartOnBattery":false,"dailySmooth":false,"packageW":0.0}"#;
    fn fixture() -> Device {
        let mut d = Device::default();
        assert_eq!(d.sample(&parse(SNAP)), Sample::Updated);
        d.caps = Caps::parse(&parse(
            r#"{"mode":{"writable":true},"policy":{"writable":true},"dailySmooth":{"writable":true,"values":[]}}"#,
        ));
        d.hotkeys(true);
        d
    }
    #[test]
    fn snapshot_zero_false_null_and_unknown() {
        let mut d = fixture();
        assert_eq!(
            (d.watts, d.daily, d.battery),
            (Some(0.0), Some(false), Some(false))
        );
        assert_eq!(
            d.sample(&parse(
                &SNAP
                    .replace("900", "901")
                    .replace("balanced", "turbo")
                    .replace("false", "null")
                    .replace("0.0}", "null}")
            )),
            Sample::Updated
        );
        assert_eq!((d.watts, d.mode, d.daily), (None, None, None));
        for ctrl in [
            Control::Mode(Mode::Balanced),
            Control::Smart(true),
            Control::Daily(true),
        ] {
            assert!(Call::Write(ctrl).request("1", &d).is_err());
        }
    }
    #[test]
    fn correlate_version_id_and_result() {
        for s in [
            r#"{"v":1,"requestId":"a","error":null,"result":{}}"#,
            r#"{"v":1,"requestId":"a","error":{"code":"CapabilityUnavailable","message":"busy"},"result":{}}"#,
            r#"{"v":2,"requestId":"a","result":{}}"#,
            r#"{"v":1,"requestId":"b","result":{}}"#,
            r#"{"v":1,"requestId":"a","error":{},"result":{}}"#,
        ] {
            assert!(result(&parse(s), "a").is_err())
        }
    }
    #[test]
    fn writes_require_capability_and_matching_readback() {
        let mut d = fixture();
        let c = Control::Smart(true);
        let req = Call::Write(c).request("a", &d).unwrap();
        assert_eq!(req.last(), Some(&b'\n'));
        let j = Json::parse(&req).unwrap();
        assert_eq!(j.get("smartOnBattery").boolean(), Some(false));
        assert_eq!(j.get("policy").text(), Some("smart"));
        assert!(
            d.confirm(c, &parse(r#"{"policy":"smart","smartOnBattery":true}"#))
                .is_err()
        );
        assert_eq!(d.smart, Some(false));
        d.confirm(
            c,
            &parse(r#"{"policy":"smart","smartOnBattery":false,"mode":"performance"}"#),
        )
        .unwrap();
        assert_eq!(d.mode, Some(Mode::Performance));
        assert!(!d.permits(c));
        assert!(d.permits(Control::Smart(false)));
        let daily = Control::Daily(true);
        assert!(d.confirm(daily, &parse(r#"{"dailySmooth":null}"#)).is_err());
        d.confirm(daily, &parse(r#"{"dailySmooth":true}"#)).unwrap();
        assert_eq!((d.smart, d.daily), (Some(false), Some(true)));
        assert!(
            d.confirm(
                Control::Mode(Mode::Performance),
                &parse(r#"{"mode":"balanced"}"#)
            )
            .is_err()
        );
        d.caps = Caps::default();
        for c in [
            Control::Mode(Mode::Balanced),
            Control::Smart(true),
            Control::Daily(false),
        ] {
            assert!(!d.permits(c))
        }
    }
    #[test]
    fn snapshot_order_and_capabilities_are_generation_scoped() {
        let mut d = fixture();
        let c = Control::Smart(true);
        assert_eq!(d.sample(&parse(SNAP)), Sample::Same);
        assert_eq!(d.sample(&parse(&SNAP.replace("900", "899"))), Sample::Stale);
        assert_eq!(
            d.sample(&parse(&SNAP.replace("manual", "smart"))),
            Sample::Stale
        );
        assert_eq!(
            d.sample(&parse(&SNAP.replace(":1,", ":null,"))),
            Sample::Invalid
        );
        assert!(d.permits(c));
        assert_eq!(
            d.sample(&parse(&SNAP.replace("900", "901").replace(":1,", ":2,"))),
            Sample::Updated
        );
        assert!(!d.permits(c));
        assert_eq!(d.sample(&parse(&SNAP.replace("900", "902"))), Sample::Stale);
        assert_eq!(
            d.sample(&parse(&SNAP.replace("000001", "000002"))),
            Sample::Updated
        );
        assert!(!d.permits(c));
    }
    #[test]
    fn values_and_mode_gate_policy_writes() {
        let mut d = fixture();
        d.caps = Caps::parse(&parse(
            r#"{"mode":{"writable":true,"values":["performance"]},"policy":{"writable":true,"values":["manual"]}}"#,
        ));
        assert!(!d.permits(Control::Smart(true)));
        assert!(!d.permits(Control::Mode(Mode::Balanced)));
        assert!(d.permits(Control::Mode(Mode::Performance)));
        d.caps = Caps::parse(&parse(r#"{"policy":{"writable":true,"values":["smart"]}}"#));
        assert!(d.permits(Control::Smart(true)));
        d.mode = None;
        assert!(!d.permits(Control::Smart(true)));
    }
    #[test]
    fn policy_readback_requires_a_recognized_mode() {
        for mode in ["null", r#""turbo""#, "false"] {
            let mut d = fixture();
            let before = d.original();
            let j = parse(&format!(
                r#"{{"policy":"smart","smartOnBattery":false,"mode":{mode}}}"#
            ));
            assert!(d.confirm(Control::Smart(true), &j).is_err());
            assert_eq!(d.original(), before);
        }
    }
    fn event(rev: u64) -> String {
        format!(
            r#"{{"v":1,"event":"hotkey","instanceId":"00000000-0000-4000-8000-000000000001","revision":{rev},"data":{{"id":"00000000-0000-4000-8000-000000000001:{rev}","timestamp":"2026-01-01T01:00:00.1234567Z","action":"performanceMode","state":"performance","code":66}}}}"#
        )
    }
    #[test]
    fn null_state_is_unknown_and_future_actions_consume_revisions() {
        let mut d = fixture();
        d.confirmed_at = timestamp(&parse(SNAP));
        let mut cursor = Cursor::default();
        cursor.resume(&d);
        for rev in [1, 3] {
            let j = parse(&event(rev).replace(r#""performance""#, "null"));
            assert!(matches!(
                cursor.accept(&mut d, &j),
                Ok(Frame::Key(Hotkey { state: None, .. }))
            ));
            assert_eq!(d.display_mode(), Some(Mode::Balanced));
            assert!(d.hotkey_available && d.online());
            let unknown = parse(&event(rev + 1).replace("performanceMode", "futureAction"));
            assert_eq!(cursor.accept(&mut d, &unknown).unwrap(), Frame::Ignore);
        }
    }
    #[test]
    fn malformed_hotkeys_do_not_advance_cursor() {
        let mut d = fixture();
        let mut cursor = Cursor::default();
        cursor.resume(&d);
        for bad in [
            event(1).replace("000001:1", "000001:2"),
            event(1).replace("2026-01-01", "2026-02-30"),
            event(1).replace("1234567Z", "12Z7Z"),
            event(1).replace("66", "65"),
            event(1).replace("66", "4294967296"),
            event(1).replace("66", "null"),
            event(1).replace("timestamp", "bad"),
        ] {
            assert!(cursor.accept(&mut d, &parse(&bad)).is_err());
            assert!(cursor.last.is_none());
        }
    }
    #[test]
    fn events_are_independent_and_heartbeats_do_not_consume_keys() {
        let mut d = fixture();
        d.confirmed_at = timestamp(&parse(SNAP));
        let mut cursor = Cursor::default();
        cursor.resume(&d);
        let beat = parse(
            r#"{"v":1,"event":"hotkeyHeartbeat","instanceId":"00000000-0000-4000-8000-000000000001","revision":4,"data":{"available":true}}"#,
        );
        assert_eq!(cursor.accept(&mut d, &beat).unwrap(), Frame::Ignore);
        assert!(matches!(
            cursor.accept(&mut d, &parse(&event(4))).unwrap(),
            Frame::Key(_)
        ));
        for rev in [4, 3] {
            assert_eq!(
                cursor.accept(&mut d, &parse(&event(rev))).unwrap(),
                Frame::Ignore
            );
        }
        assert_eq!(d.sample(&parse(SNAP)), Sample::Same);
        assert_eq!(
            (d.mode, d.display_mode()),
            (Some(Mode::Balanced), Some(Mode::Performance))
        );
        assert_eq!(
            d.sample(&parse(&SNAP.replace("900", "901"))),
            Sample::Updated
        );
        assert_eq!(d.display_mode(), Some(Mode::Balanced));
        assert_eq!(
            cursor.accept(&mut d, &parse(&event(5))).unwrap(),
            Frame::Ignore
        );
        assert!(cursor.accept(&mut d, &parse(&event(7))).is_err());
    }
    #[test]
    fn write_retires_mode_overlay_and_queued_keys() {
        let mut d = fixture();
        d.confirmed_at = timestamp(&parse(SNAP));
        let mut cursor = Cursor::default();
        cursor.resume(&d);
        cursor.accept(&mut d, &parse(&event(1))).unwrap();
        assert_eq!(d.display_mode(), Some(Mode::Performance));
        d.confirm(Control::Mode(Mode::Balanced), &parse(SNAP))
            .unwrap();
        assert_eq!(
            cursor.accept(&mut d, &parse(&event(2))).unwrap(),
            Frame::Ignore
        );
        assert_eq!(d.display_mode(), Some(Mode::Balanced));
    }
}
