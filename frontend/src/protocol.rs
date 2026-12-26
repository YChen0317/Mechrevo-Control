//! Typed IPC v1 boundary. No stringly typed arbitrary write method is exposed.
use crate::clock;
use serde::{
    Deserialize, Serialize,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt};

pub type Result<T> = std::result::Result<T, String>;
pub const PIPE: &str = "Mechrevo.Control.v1";
pub const MAX_RESPONSE: usize = 65536;
pub const MAX_REQUEST: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Balanced,
    Performance,
}
impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Balanced => "平衡",
            Self::Performance => "性能",
        }
    }
    pub fn token(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Manual,
    Smart,
}
impl Policy {
    pub fn token(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Smart => "smart",
        }
    }
}
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub service_version: Option<String>,
    pub instance_id: String,
    pub device_generation: Option<u64>,
    pub revision: u64,
    pub timestamp: String,
    pub model: Option<String>,
    pub mode: Option<Mode>,
    pub mode_error: Option<String>,
    pub policy: Option<Policy>,
    pub smart_on_battery: Option<bool>,
    pub daily_smooth: Option<bool>,
    pub ac: Option<bool>,
    pub battery_percent: Option<u8>,
    pub charging: Option<bool>,
    pub package_w: Option<f64>,
    #[serde(rename = "cpuMHz")]
    pub cpu_mhz: Option<f64>,
    pub cpu_percent: Option<f64>,
    pub battery_rate_w: Option<f64>,
    pub fan1_raw: Option<u16>,
    pub fan2_raw: Option<u16>,
    pub ec_temp_raw: Option<u8>,
    pub acpi_temp_c: Option<f64>,
    #[serde(rename = "typeCVbusRaw")]
    pub type_c_vbus_raw: Option<u8>,
    #[serde(rename = "batteryDesignMWh")]
    pub battery_design_mwh: Option<u32>,
    #[serde(rename = "batteryFullMWh")]
    pub battery_full_mwh: Option<u32>,
    pub battery_health_percent: Option<f64>,
    pub battery_cycles: Option<u32>,
    pub charge_limit_min: Option<u8>,
    pub charge_limit_max: Option<u8>,
    pub charge_mode: Option<u8>,
    pub touchpad_enabled: Option<bool>,
    pub fn_lock_raw: Option<u8>,
    pub keyboard_backlight: Option<String>,
}
fn valid_id(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
}
fn invalid() -> String {
    "IPC v1 数据无效".into()
}
impl Snapshot {
    pub fn parse(value: Value) -> Result<Self> {
        let s: Self = serde_json::from_value(value).map_err(|_| invalid())?;
        if !valid_id(&s.instance_id)
            || s.revision == 0
            || clock::parse(&s.timestamp).is_none()
            || s.cpu_percent.is_some_and(|v| !(0.0..=100.0).contains(&v))
            || s.battery_percent.is_some_and(|v| v > 100)
            || s.cpu_mhz.is_some_and(|v| v < 0.)
            || s.package_w.is_some_and(|v| v < 0.)
            || s.keyboard_backlight
                .as_deref()
                .is_some_and(|v| !matches!(v, "off" | "low" | "high"))
        {
            return Err(invalid());
        }
        Ok(s)
    }
    pub fn same_device(&self, b: &Self) -> bool {
        self.instance_id == b.instance_id && self.device_generation == b.device_generation
    }
    // subscribeStatus carries readings, not a copy of getCapabilities.
    // Only transitions to/from missing data can change sensor readability.
    pub(crate) fn same_capabilities(&self, other: &Self) -> bool {
        let readings = |s: &Self| {
            [
                s.ac.is_some(),
                s.battery_percent.is_some(),
                s.charging.is_some(),
                s.package_w.is_some(),
                s.cpu_mhz.is_some(),
                s.cpu_percent.is_some(),
                s.battery_rate_w.is_some(),
                s.fan1_raw.is_some(),
                s.fan2_raw.is_some(),
                s.ec_temp_raw.is_some(),
                s.acpi_temp_c.is_some(),
                s.type_c_vbus_raw.is_some(),
                s.battery_design_mwh.is_some(),
                s.battery_full_mwh.is_some(),
                s.battery_health_percent.is_some(),
                s.battery_cycles.is_some(),
                s.charge_limit_min.is_some()
                    || s.charge_limit_max.is_some()
                    || s.charge_mode.is_some(),
                s.touchpad_enabled.is_some(),
                s.fn_lock_raw.is_some(),
                s.keyboard_backlight.is_some(),
            ]
        };
        self.same_controls(other)
            && self.mode_error == other.mode_error
            && self.model == other.model
            && readings(self) == readings(other)
    }
    pub fn same_controls(&self, b: &Self) -> bool {
        self.same_device(b)
            && self.mode == b.mode
            && self.policy == b.policy
            && self.smart_on_battery == b.smart_on_battery
            && self.daily_smooth == b.daily_smooth
    }
}

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Capability {
    pub readable: bool,
    pub writable: bool,
    #[serde(default)]
    pub values: Option<Vec<String>>,
    pub reason: Option<String>,
}
impl Capability {
    pub fn restore_only(&self) -> bool {
        self.reason.as_deref() == Some("Restore saved power settings only")
    }
}
pub type Caps = BTreeMap<String, Capability>;
pub fn capabilities(value: Value) -> Result<Caps> {
    let mut map: Caps = serde_json::from_value(value).map_err(|_| invalid())?;
    for (name, cap) in &mut map {
        cap.writable &= cap.readable && matches!(name.as_str(), "mode" | "policy" | "dailySmooth");
    }
    Ok(map)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Mode(Mode),
    Policy(Policy, bool),
    Daily(bool),
}
impl Control {
    pub fn key(self) -> &'static str {
        match self {
            Self::Mode(_) => "mode",
            Self::Policy(..) => "policy",
            Self::Daily(_) => "dailySmooth",
        }
    }
    pub fn permits(self, s: &Snapshot, caps: &Caps) -> bool {
        let Some(cap) = caps.get(self.key()).filter(|c| c.readable && c.writable) else {
            return false;
        };
        let allowed = |v: &str| {
            cap.values
                .as_ref()
                .is_none_or(|list| list.iter().any(|x| x == v))
        };
        match self {
            Self::Mode(m) => {
                s.mode.is_some()
                    && allowed(m.token())
                    && (s.policy.is_some() && s.daily_smooth.is_some()
                        || (!caps.contains_key("policy") && !caps.contains_key("dailySmooth")))
            }
            Self::Policy(p, bat) => {
                s.mode.is_some()
                    && s.smart_on_battery.is_some()
                    && s.policy.is_some()
                    && s.daily_smooth.is_some()
                    && allowed(p.token())
                    && (s.policy != Some(p) || s.smart_on_battery != Some(bat))
            }
            Self::Daily(on) => {
                s.daily_smooth == Some(!on) && s.policy.is_some() && (!on || !cap.restore_only())
            }
        }
    }
    pub fn confirmed(self, result: &Value) -> bool {
        match self {
            Self::Mode(m) => result["mode"] == m.token(),
            Self::Policy(p, bat) => {
                result["policy"] == p.token()
                    && result["smartOnBattery"] == bat
                    && matches!(result["mode"].as_str(), Some("balanced" | "performance"))
            }
            Self::Daily(on) => result["dailySmooth"] == on,
        }
    }
    pub fn read_back(self, before: &Snapshot, s: &Snapshot, ack: &Value) -> bool {
        match self {
            Self::Mode(m) => {
                // A 0.3.1 server never reports these controls. Never silently
                // downgrade a modern response to the legacy contract.
                s.mode == Some(m)
                    && s.policy == before.policy.map(|_| Policy::Manual)
                    && s.daily_smooth == before.daily_smooth.map(|_| false)
            }
            Self::Policy(p, b) => {
                s.policy == Some(p)
                    && s.smart_on_battery == Some(b)
                    && s.daily_smooth == Some(false)
                    && s.mode.is_some_and(|mode| ack["mode"] == mode.token())
            }
            Self::Daily(on) => {
                s.daily_smooth == Some(on) && (!on || s.policy == Some(Policy::Manual))
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Snapshot,
    Capabilities,
    Status,
    Hotkeys,
    Write(Control),
}
impl Call {
    pub fn encode(self, id: &str) -> Result<Vec<u8>> {
        if !(1..=128).contains(&id.encode_utf16().count()) {
            return Err(invalid());
        }
        let mut obj = json!({"v":1,"requestId":id});
        let method = match self {
            Self::Snapshot => "getSnapshot",
            Self::Capabilities => "getCapabilities",
            Self::Status => "subscribeStatus",
            Self::Hotkeys => "subscribeHotkey",
            Self::Write(Control::Mode(m)) => {
                obj["mode"] = json!(m);
                "setPerformanceMode"
            }
            Self::Write(Control::Policy(p, bat)) => {
                obj["policy"] = json!(p);
                obj["smartOnBattery"] = json!(bat);
                "setPerformancePolicy"
            }
            Self::Write(Control::Daily(on)) => {
                obj["enabled"] = json!(on);
                "setDailySmooth"
            }
        };
        obj["method"] = json!(method);
        let mut data = serde_json::to_vec(&obj).map_err(|_| invalid())?;
        data.push(b'\n');
        if data.len() > MAX_REQUEST {
            return Err(invalid());
        }
        Ok(data)
    }
}

// Reject ambiguous duplicate object keys at every level, including settings and capability flags.
struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: de::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct ReadValue;
        impl<'de> Visitor<'de> for ReadValue {
            type Value = Unique;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON value with unique keys")
            }
            fn visit_map<M: MapAccess<'de>>(
                self,
                mut input: M,
            ) -> std::result::Result<Unique, M::Error> {
                let mut map = serde_json::Map::new();
                while let Some((key, Unique(value))) = input.next_entry::<String, Unique>()? {
                    if map.insert(key, value).is_some() {
                        return Err(de::Error::custom("duplicate key"));
                    }
                }
                Ok(Unique(Value::Object(map)))
            }
            fn visit_seq<S: SeqAccess<'de>>(
                self,
                mut input: S,
            ) -> std::result::Result<Unique, S::Error> {
                let mut seq = Vec::new();
                while let Some(Unique(val)) = input.next_element()? {
                    seq.push(val)
                }
                Ok(Unique(Value::Array(seq)))
            }
            fn visit_bool<E>(self, v: bool) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_unit<E>(self) -> std::result::Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
            fn visit_str<E>(self, v: &str) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_i64<E>(self, v: i64) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_u64<E>(self, v: u64) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_f64<E>(self, v: f64) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
        }
        d.deserialize_any(ReadValue)
    }
}
pub fn decode(bytes: &[u8]) -> Result<Value> {
    if bytes.len() > MAX_RESPONSE {
        return Err(invalid());
    }
    let Unique(value) = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if !value.is_object() {
        return Err(invalid());
    }
    Ok(value)
}
pub fn response(mut value: Value, id: &str) -> Result<Value> {
    if value["v"] != 1 || value["requestId"] != id || value.get("event").is_some() {
        return Err(invalid());
    }
    match (value.get("error"), value.get("result")) {
        (None, Some(Value::Object(_))) => Ok(value["result"].take()),
        (Some(err), None) => {
            let code = err["code"].as_str().ok_or_else(invalid)?;
            let reason = err["message"].as_str().ok_or_else(invalid)?;
            Err(if code == reason {
                code.to_owned()
            } else {
                format!("{code} · {reason}")
            })
        }
        _ => Err(invalid()),
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hotkey {
    pub id: String,
    pub timestamp: String,
    pub action: String,
    pub state: Option<String>,
    pub code: u8,
}
pub const KEYS: [(u8, &str, Option<&str>); 11] = [
    (0x20, "keyboardBacklight", Some("off")),
    (0x21, "keyboardBacklight", Some("low")),
    (0x22, "keyboardBacklight", Some("high")),
    (0x30, "touchpad", Some("off")),
    (0x31, "touchpad", Some("on")),
    (0x41, "performanceMode", Some("balanced")),
    (0x42, "performanceMode", Some("performance")),
    (0x50, "fnLock", Some("off")),
    (0x51, "fnLock", Some("on")),
    (0xA1, "microphoneMute", None),
    (0xA2, "refreshRate", None),
];
#[derive(Debug, PartialEq)]
pub enum Frame {
    Status(Box<Snapshot>),
    Hotkey(String, u64, Hotkey),
    Heartbeat(String, bool),
}
impl Frame {
    pub fn parse(mut value: Value) -> Result<Self> {
        let id = value["instanceId"]
            .as_str()
            .filter(|s| valid_id(s))
            .ok_or_else(invalid)?
            .to_owned();
        let rev = value["revision"].as_u64().ok_or_else(invalid)?;
        if value["v"] != 1
            || ["requestId", "result", "error"]
                .iter()
                .any(|k| value.get(*k).is_some())
        {
            return Err(invalid());
        }
        let data = value["data"].take();
        match value["event"].as_str() {
            Some("status") => {
                let s = Snapshot::parse(data)?;
                if s.instance_id != id || s.revision != rev {
                    return Err(invalid());
                }
                Ok(Self::Status(Box::new(s)))
            }
            Some("hotkey") if rev != 0 && data.get("state").is_some() => {
                let key: Hotkey = serde_json::from_value(data).map_err(|_| invalid())?;
                if key.id != format!("{id}:{rev}")
                    || clock::parse(&key.timestamp).is_none()
                    || !KEYS.iter().any(|&(code, action, state)| {
                        code == key.code
                            && key.action == action
                            && (key.state.is_none() || key.state.as_deref() == state)
                    })
                {
                    return Err(invalid());
                }
                Ok(Self::Hotkey(id, rev, key))
            }
            Some("hotkeyHeartbeat") => Ok(Self::Heartbeat(
                id,
                data["available"].as_bool().ok_or_else(invalid)?,
            )),
            _ => Err(invalid()),
        }
    }
}
