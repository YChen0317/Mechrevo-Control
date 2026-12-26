use crate::json::Json;

pub const MAX: usize = 4096;
use crate::{fault::Fault, policy::Mode};
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PRODUCTION: &str = "Mechrevo.Control.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Mode(Mode),
    Policy { smart: bool, battery: bool },
    Daily(bool),
}
#[derive(Debug, PartialEq)]
pub enum Method {
    Write(Command),
    Snapshot,
    Capabilities,
    Status,
    Hotkey,
}
pub struct Request {
    pub id: Json,
    pub method: Result<Method, &'static str>,
}

pub fn parse(bytes: &[u8]) -> Request {
    let invalid = Request {
        id: Json::Null,
        method: Err("InvalidRequest"),
    };
    if bytes.len() > MAX {
        return invalid;
    }
    let Some(j) = Json::parse(bytes) else {
        return invalid;
    };
    let Some(id) = j.get("requestId").text() else {
        return invalid;
    };
    if !(1..=128).contains(&id.encode_utf16().count()) {
        return invalid;
    }
    let method = if !matches!(j.get("v"),Json::Number(n) if n=="1") {
        Err("VersionMismatch")
    } else {
        match j.get("method").text() {
            Some("getSnapshot") => Ok(Method::Snapshot),
            Some("getCapabilities") => Ok(Method::Capabilities),
            Some("subscribeStatus") => Ok(Method::Status),
            Some("subscribeHotkey") => Ok(Method::Hotkey),
            Some("setPerformanceMode") => Mode::parse(j.get("mode").text())
                .map(|v| Method::Write(Command::Mode(v)))
                .ok_or("InvalidRequest"),
            Some("setPerformancePolicy") => {
                match (j.get("policy").text(), j.get("smartOnBattery").bool()) {
                    (Some(name @ ("manual" | "smart")), battery)
                        if battery.is_some() || !j.has("smartOnBattery") =>
                    {
                        Ok(Method::Write(Command::Policy {
                            smart: name == "smart",
                            battery: battery.unwrap_or(false),
                        }))
                    }
                    _ => Err("InvalidRequest"),
                }
            }
            Some("setDailySmooth") => j
                .get("enabled")
                .bool()
                .map(|v| Method::Write(Command::Daily(v)))
                .ok_or("InvalidRequest"),
            _ => Err("InvalidRequest"),
        }
    };
    Request {
        id: id.into(),
        method,
    }
}

pub fn error(id: &Json, code: &str) -> String {
    failure(id, code, code)
}
pub fn fault(id: &Json, reason: Fault) -> String {
    failure(id, reason.code(), reason.message())
}
fn failure(id: &Json, code: &str, message: &str) -> String {
    let err = Json::object([("code", code.into()), ("message", message.into())]);
    format!(r#"{{"v":1,"requestId":{id},"error":{err}}}"#)
}

pub fn result(id: &Json, data: &Json) -> String {
    format!(r#"{{"v":1,"requestId":{id},"result":{data}}}"#)
}

pub fn event(name: &str, instance: &str, rev: u64, data: &Json) -> String {
    let (name, instance) = (Json::from(name), Json::from(instance));
    format!(r#"{{"v":1,"event":{name},"instanceId":{instance},"revision":{rev},"data":{data}}}"#)
}

#[derive(Default, Clone, Copy)]
pub struct Access {
    pub verified: bool,
    pub interactive: bool,
    pub daily: bool,
    pub hotkeys: bool,
}
/// A sample or Smart decision can complete while a user's request is queued.
/// Sensor refreshes alone are harmless. A change to the control baseline
/// requires a fresh client decision before any setter may run.
pub fn same_controls(before: &Json, now: &Json) -> bool {
    [
        "instanceId",
        "deviceGeneration",
        "mode",
        "policy",
        "smartOnBattery",
        "dailySmooth",
    ]
    .into_iter()
    .all(|name| before.get(name) == now.get(name))
}
impl Access {
    pub fn authorize(&self, cmd: Command, snapshot: &Json) -> crate::fault::Result<()> {
        if !self.interactive {
            return Err(Fault::Denied);
        }
        let restoring =
            cmd == Command::Daily(false) && snapshot.get("dailySmooth").bool() == Some(true);
        if !self.verified && !restoring {
            return Err(Fault::Unavailable);
        }
        match cmd {
            Command::Daily(_) if !self.daily => Err(Fault::Backup),
            Command::Mode(_) | Command::Policy { .. }
                if Mode::parse(snapshot.get("mode").text()).is_none() =>
            {
                Err(Fault::Unavailable)
            }
            _ => Ok(()),
        }
    }
}
pub fn capabilities(snapshot: &Json, access: Access) -> Json {
    let mut caps = Vec::new();
    for name in [
        "mode",
        "ac",
        "batteryPercent",
        "charging",
        "packageW",
        "cpuMHz",
        "cpuPercent",
        "batteryRateW",
        "fan1Raw",
        "fan2Raw",
        "ecTempRaw",
        "acpiTempC",
        "typeCVbusRaw",
        "batteryDesignMWh",
        "batteryFullMWh",
        "batteryHealthPercent",
        "batteryCycles",
        "chargeLimit",
        "touchpadEnabled",
        "fnLockRaw",
        "keyboardBacklight",
        "policy",
        "dailySmooth",
        "hotkeys",
    ] {
        let readable = if name == "hotkeys" {
            access.hotkeys
        } else if name == "chargeLimit" {
            ["chargeLimitMin", "chargeLimitMax", "chargeMode"]
                .iter()
                .any(|k| snapshot.get(k) != &Json::Null)
        } else {
            snapshot.get(name) != &Json::Null
        };
        let values: &[&str] = match name {
            "mode" => &["balanced", "performance"],
            "policy" => &["manual", "smart"],
            "keyboardBacklight" => &["off", "low", "high"],
            _ => &[],
        };
        let guard = match name {
            "mode" => Some(Command::Mode(Mode::Balanced)),
            "policy" => Some(Command::Policy {
                smart: false,
                battery: false,
            }),
            "dailySmooth" => Some(Command::Daily(false)),
            _ => None,
        };
        let denial = guard.and_then(|cmd| access.authorize(cmd, snapshot).err());
        let writable = guard.is_some() && readable && denial.is_none();
        let reason = match name {
            "chargeLimit" => {
                Some("KEEP_READ_ONLY: WMDA has no zero guard. Charge mode is read-only.")
            }
            "touchpadEnabled" => Some("KEEP_READ_ONLY: touchpad persistence unverified"),
            "fnLockRaw" => Some("KEEP_READ_ONLY: polarity unverified"),
            "keyboardBacklight" => {
                Some("KEEP_READ_ONLY: hotkey events only. The getter mutates EC state.")
            }
            "dailySmooth" if writable && !access.verified => {
                Some("Restore saved power settings only")
            }
            "hotkeys" if !readable => Some("OEM hotkey event source unavailable"),
            "mode" if snapshot.get("modeError").text().is_some() => {
                snapshot.get("modeError").text()
            }
            _ if denial.is_some() => denial.map(Fault::message),
            _ if !readable => Some("Reading unavailable"),
            _ => None,
        };
        caps.push((
            name.to_owned(),
            Json::object([
                ("readable", readable.into()),
                ("writable", writable.into()),
                (
                    "values",
                    Json::Array(values.iter().copied().map(Json::from).collect()),
                ),
                ("reason", reason.into()),
            ]),
        ));
    }
    Json::Object(caps)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_control_or_identity_drift_invalidates_a_queued_transaction() {
        let row = Json::object([
            ("instanceId", "A".into()),
            ("deviceGeneration", 2u64.into()),
            ("revision", 5u64.into()),
            ("mode", "balanced".into()),
            ("policy", "manual".into()),
            ("smartOnBattery", false.into()),
            ("dailySmooth", false.into()),
        ]);
        let mut next = row.clone();
        next.set("revision", 6u64);
        next.set("cpuPercent", 0.);
        next.set("batteryPercent", 0u32);
        assert!(same_controls(&row, &next));
        for key in [
            "instanceId",
            "deviceGeneration",
            "mode",
            "policy",
            "smartOnBattery",
            "dailySmooth",
        ] {
            let mut stale = next.clone();
            stale.set(key, Json::Null);
            assert!(!same_controls(&row, &stale), "{key}");
        }
    }
    fn request(v: &str, method: &str, id: &str) -> String {
        format!(r#"{{"v":{v},"method":"{method}","requestId":"{id}"}}"#)
    }

    #[test]
    fn request_length_is_in_bytes() {
        let mut s = request("1", "getSnapshot", "雪");
        s.push_str(&" ".repeat(MAX - s.len()));
        assert_eq!(parse(s.as_bytes()).method, Ok(Method::Snapshot));
        s.push(' ');
        assert_eq!(parse(s.as_bytes()).method, Err("InvalidRequest"));
    }
    #[test]
    fn bad_requests() {
        for s in [
            "[]".to_string(),
            "{".to_string(),
            request("1", "bad", "i"),
            request("1", "getSnapshot", ""),
            request("1", "getSnapshot", &"😀".repeat(65)),
        ] {
            assert_eq!(parse(s.as_bytes()).method, Err("InvalidRequest"));
        }
    }
    #[test]
    fn strict_version() {
        for v in ["2", "1.0", r#""1""#, "false", "null"] {
            assert_eq!(
                parse(request(v, "getSnapshot", "1").as_bytes()).method,
                Err("VersionMismatch")
            );
        }
    }
    #[test]
    fn reject_missing_arguments_and_escape_id() {
        for method in [
            "setPerformanceMode",
            "setPerformancePolicy",
            "setDailySmooth",
        ] {
            let r = parse(request("1", method, r#"a\"b"#).as_bytes());
            assert_eq!(r.method, Err("InvalidRequest"));
            let j = Json::parse(error(&r.id, "InvalidRequest").as_bytes()).unwrap();
            assert_eq!(j.get("requestId").text(), Some("a\"b"));
        }
    }
    #[test]
    fn exact_write_arguments() {
        let check = |method: &str, args: &str| {
            parse(format!(r#"{{"v":1,"requestId":"a","method":"{method}",{args}}}"#).as_bytes())
                .method
        };
        for (value, mode) in [
            ("balanced", Mode::Balanced),
            ("performance", Mode::Performance),
        ] {
            assert_eq!(
                check("setPerformanceMode", &format!(r#""mode":"{value}""#)),
                Ok(Method::Write(Command::Mode(mode)))
            );
        }
        assert_eq!(
            check("setPerformancePolicy", r#""policy":"smart""#),
            Ok(Method::Write(Command::Policy {
                smart: true,
                battery: false
            }))
        );
        assert_eq!(
            check(
                "setPerformancePolicy",
                r#""policy":"manual","smartOnBattery":true"#
            ),
            Ok(Method::Write(Command::Policy {
                smart: false,
                battery: true
            }))
        );
        assert_eq!(
            check("setDailySmooth", r#""enabled":false"#),
            Ok(Method::Write(Command::Daily(false)))
        );
        for (method, args) in [
            ("setPerformanceMode", r#""mode":"Performance""#),
            (
                "setPerformancePolicy",
                r#""policy":"smart","smartOnBattery":null"#,
            ),
            ("setPerformancePolicy", r#""policy":"Manual""#),
            ("setDailySmooth", r#""enabled":0"#),
            ("setDailySmooth", r#""enabled":false,"enabled":true"#),
        ] {
            assert_eq!(check(method, args), Err("InvalidRequest"));
        }
    }
    #[test]
    fn capabilities_are_always_read_only_without_verified_identity() {
        let caps = capabilities(
            &Json::object([
                ("charging", false.into()),
                ("fan1Raw", 0u32.into()),
                ("mode", "balanced".into()),
            ]),
            Access::default(),
        );
        let Json::Object(fields) = &caps else {
            panic!()
        };
        assert_eq!(fields.len(), 24);
        for (_, cap) in fields {
            assert_eq!(cap.get("writable"), &Json::Bool(false));
        }
        for name in ["charging", "fan1Raw", "mode"] {
            assert_eq!(caps.get(name).get("readable"), &Json::Bool(true));
        }
        assert_eq!(
            caps.get("batteryCycles").get("readable"),
            &Json::Bool(false)
        );
    }
    #[test]
    fn only_three_keys_can_be_writable() {
        let row = Json::object([
            ("mode", "balanced".into()),
            ("policy", "manual".into()),
            ("dailySmooth", false.into()),
            ("keyboardBacklight", "high".into()),
            ("chargeMode", 0u32.into()),
            ("touchpadEnabled", false.into()),
            ("fnLockRaw", 1u32.into()),
        ]);
        for verified in [false, true] {
            for interactive in [false, true] {
                for daily in [false, true] {
                    let Json::Object(fields) = capabilities(
                        &row,
                        Access {
                            verified,
                            interactive,
                            daily,
                            hotkeys: true,
                        },
                    ) else {
                        panic!()
                    };
                    for (name, value) in fields {
                        let open = matches!(name.as_str(), "mode" | "policy")
                            || (name == "dailySmooth" && daily);
                        assert_eq!(
                            value.get("writable").bool(),
                            Some(open && verified && interactive),
                            "{name}"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn phase_four_commands_do_not_exist() {
        for method in [
            "WMDA",
            "WMBE",
            "STPS",
            "SFLS",
            "GKBT",
            "SKBT",
            "WMBD",
            "WMBF",
            "GWLS",
            "SWLS",
            "WMAF",
            "setBatteryChargeLimit",
            "setFan",
            "setWinKeyLock",
            "setTouchpad",
            "setFnLock",
            "setKeyboardBacklight",
        ] {
            assert_eq!(
                parse(request("1", method, "x").as_bytes()).method,
                Err("InvalidRequest")
            );
        }
    }
}
