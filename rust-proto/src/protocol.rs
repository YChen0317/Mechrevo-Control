use crate::json::Json;

pub const MAX: usize = 4096;
pub const READ_ONLY: &str = "Read-only Rust prototype";
pub const VERSION: &str = "0.1.0-rust-proto";

#[derive(Debug, PartialEq)]
pub enum Method {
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
            Some("setPerformanceMode" | "setPerformancePolicy" | "setDailySmooth") => {
                Err("CapabilityUnavailable")
            }
            _ => Err("InvalidRequest"),
        }
    };
    Request {
        id: id.into(),
        method,
    }
}

pub fn error(id: &Json, code: &str) -> String {
    let message = if code == "CapabilityUnavailable" {
        READ_ONLY
    } else {
        code
    };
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

pub fn capabilities(snapshot: &Json) -> Json {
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
        let readable = if name == "chargeLimit" {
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
        let reason = match name {
            "hotkeys" => Some("OEM hotkey event source unavailable"),
            "policy" | "dailySmooth" => Some(READ_ONLY),
            _ if !readable => Some("Reading unavailable"),
            "mode" => Some(READ_ONLY),
            _ => None,
        };
        caps.push((
            name.to_owned(),
            Json::object([
                ("readable", readable.into()),
                ("writable", false.into()),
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
    fn reject_all_writes_before_parameter_handling() {
        for method in [
            "setPerformancePolicy",
            "setPerformanceMode",
            "setDailySmooth",
        ] {
            let r = parse(request("1", method, r#"a\"b"#).as_bytes());
            let code = r.method.unwrap_err();
            let j = Json::parse(error(&r.id, code).as_bytes()).unwrap();
            assert_eq!(j.get("requestId").text(), Some("a\"b"));
            assert_eq!(
                j.get("error").get("code").text(),
                Some("CapabilityUnavailable")
            );
            assert_eq!(j.get("error").get("message").text(), Some(READ_ONLY));
        }
    }
    #[test]
    fn capabilities_are_always_read_only() {
        let caps = capabilities(&Json::object([
            ("charging", false.into()),
            ("fan1Raw", 0u32.into()),
            ("mode", "balanced".into()),
        ]));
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
}
