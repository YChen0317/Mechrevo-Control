use mechrevo_control::{
    clock,
    device::{self, *},
    protocol::*,
};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::VecDeque,
    time::{Duration, SystemTime},
};

const ID: &str = "00000000-0000-4000-8000-000000000001";
const NEW: &str = "00000000-0000-4000-8000-000000000002";
fn snapshot() -> Value {
    json!({"instanceId":ID,"deviceGeneration":0,"revision":1,"timestamp":"2026-01-01T00:00:00.0000000Z","mode":"balanced","policy":"manual","smartOnBattery":false,"dailySmooth":false})
}
fn sample() -> Snapshot {
    Snapshot::parse(snapshot()).unwrap()
}
fn caps() -> Value {
    json!({
        "mode":{"readable":true,"writable":true,"values":["balanced","performance"]},
        "policy":{"readable":true,"writable":true,"values":["manual","smart"]},
        "dailySmooth":{"readable":true,"writable":true,"values":[]}
    })
}
#[test]
fn exactly_seven_v1_verbs() {
    let schema: Value = serde_json::from_str(include_str!("../../contracts/v1.json")).unwrap();
    assert_eq!(schema["pipe"], PIPE);
    let mut calls = vec![];
    for call in [
        Call::Snapshot,
        Call::Capabilities,
        Call::Write(Control::Mode(Mode::Performance)),
        Call::Status,
        Call::Hotkeys,
        Call::Write(Control::Policy(Policy::Smart, false)),
        Call::Write(Control::Daily(false)),
    ] {
        let frame = call.encode("汉字\"\n").unwrap();
        assert!(frame.starts_with(b"{") && frame.ends_with(b"\n"));
        assert_eq!(frame.iter().filter(|&&b| b == 10).count(), 1);
        assert!(frame.len() <= 4096);
        let data = decode(&frame).unwrap();
        assert_eq!(data["v"], 1);
        assert_eq!(data["requestId"], "汉字\"\n");
        calls.push(data["method"].clone());
    }
    assert_eq!(schema["request"]["method"], Value::Array(calls));
}
#[test]
fn request_id_utf16_boundary() {
    for (id, ok) in [
        (String::new(), false),
        ("a".repeat(128), true),
        ("a".repeat(129), false),
        ("🌒".repeat(64), true),
        ("🌒".repeat(65), false),
    ] {
        assert_eq!(Call::Snapshot.encode(&id).is_ok(), ok);
    }
}
#[test]
fn strict_json_boundary() {
    for data in [
        b"".as_slice(),
        b"{}",
        b"[]",
        b"\xef\xbb\xbf{}",
        b"\xff",
        b"{}{}",
        br#"{"a":1,"\u0061":2}"#,
        br#"{"a":{"writable":false,"writable":true}}"#,
    ] {
        assert_eq!(decode(data).is_ok(), data == b"{}");
    }
    let mut data = b"{}".to_vec();
    data.resize(MAX_RESPONSE, b' ');
    assert!(decode(&data).is_ok());
    data.push(32);
    assert!(decode(&data).is_err());
}
#[test]
fn strict_response_envelope() {
    let good = json!({"v":1,"requestId":"X","result":{}});
    assert!(response(good.clone(), "X").is_ok());
    assert!(response(good.clone(), "x").is_err());
    for (name, val) in [
        ("v", json!("1")),
        ("v", json!(2)),
        ("requestId", json!(1)),
        ("event", json!("status")),
        ("error", Value::Null),
        ("result", json!([])),
        ("error", json!({"code":"Busy","message":"Busy"})),
    ] {
        let mut bad = good.clone();
        bad[name] = val;
        assert!(response(bad, "X").is_err());
    }
    assert_eq!(
        response(
            json!({"v":1,"requestId":"X","error":{"code":"Busy","message":"Busy"}}),
            "X"
        )
        .unwrap_err(),
        "Busy"
    );
}
#[test]
fn null_zero_and_raw_preserved() {
    let empty = sample();
    assert_eq!(empty.battery_percent, None);
    assert_eq!(empty.package_w, None);
    let mut data = snapshot();
    for field in [
        "cpuMHz",
        "batteryPercent",
        "cpuPercent",
        "batteryRateW",
        "packageW",
        "batteryCycles",
        "batteryDesignMWh",
        "batteryFullMWh",
        "chargeLimitMin",
        "chargeMode",
        "fnLockRaw",
    ] {
        data[field] = json!(0);
    }
    for field in ["touchpadEnabled", "charging", "ac"] {
        data[field] = json!(false);
    }
    for field in ["ecTempRaw", "typeCVbusRaw"] {
        data[field] = json!(255);
    }
    for field in ["fan1Raw", "fan2Raw"] {
        data[field] = json!(65535);
    }
    let s = Snapshot::parse(data).unwrap();
    assert_eq!(s.cpu_mhz, Some(0.));
    assert_eq!(s.package_w, Some(0.));
    assert_eq!(s.ac, Some(false));
    assert_eq!(
        (s.battery_design_mwh, s.battery_full_mwh),
        (Some(0), Some(0))
    );
    assert_eq!(s.touchpad_enabled, Some(false));
    assert_eq!(s.fan1_raw, Some(65535));
    assert_eq!(s.fan2_raw, Some(65535));
    assert_eq!(s.ec_temp_raw, Some(255));
    assert_eq!(s.type_c_vbus_raw, Some(255));
}
#[test]
fn malformed_snapshot_boundaries() {
    for (field, value) in [
        ("mode", json!("BALANCED")),
        ("policy", json!("Smart")),
        ("ac", json!(0)),
        ("revision", json!(-1)),
        ("revision", json!(0)),
        ("timestamp", json!("yesterday")),
        ("instanceId", json!("id")),
        ("deviceGeneration", json!(-1)),
        ("batteryPercent", json!(101)),
        ("cpuPercent", json!(100.1)),
        ("packageW", json!(-1)),
        ("cpuMHz", json!(-1)),
        ("keyboardBacklight", json!("High")),
        ("fan2Raw", json!(65536)),
        ("typeCVbusRaw", json!(256)),
    ] {
        let mut s = snapshot();
        s[field] = value;
        assert!(Snapshot::parse(s).is_err(), "{field}");
    }
}
#[test]
fn all_unsafe_control_claims_are_downgraded() {
    let mut map = caps();
    for key in [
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
        "keyboardBacklight",
        "chargeLimit",
        "touchpadEnabled",
        "fnLockRaw",
        "Mode",
        "performance",
    ] {
        map[key] = json!({"readable":true,"writable":true});
    }
    let checked = capabilities(map).unwrap();
    assert_eq!(checked.values().filter(|c| c.writable).count(), 3);
    for (k, v) in checked {
        assert_eq!(
            v.writable,
            matches!(k.as_str(), "mode" | "policy" | "dailySmooth")
        )
    }
}
#[test]
fn values_list_and_write_permission() {
    let mut c = caps();
    c["mode"]["values"] = json!(["performance"]);
    let parsed = capabilities(c.clone()).unwrap();
    assert!(!Control::Mode(Mode::Balanced).permits(&sample(), &parsed));
    assert!(Control::Mode(Mode::Performance).permits(&sample(), &parsed));
    c["mode"]["readable"] = json!(false);
    assert!(!Control::Mode(Mode::Performance).permits(&sample(), &capabilities(c).unwrap()));
}
fn status_event() -> Value {
    json!({"v":1,"event":"status","instanceId":ID,"revision":1,"data":snapshot()})
}
#[test]
fn status_envelope_is_consistent() {
    let good = status_event();
    assert!(matches!(Frame::parse(good.clone()), Ok(Frame::Status(_))));
    for (name, value) in [
        ("event", json!("Status")),
        ("instanceId", json!(NEW)),
        ("revision", json!(2)),
        ("v", json!("1")),
        ("requestId", json!("R")),
        ("data", Value::Null),
    ] {
        let mut bad = good.clone();
        bad[name] = value;
        assert!(Frame::parse(bad).is_err(), "{name}");
    }
}
fn event(code: u8, action: &str, state: Option<&str>) -> Value {
    json!({"v":1,"event":"hotkey","instanceId":ID,"revision":1,"data":{
        "id":format!("{ID}:1"),"timestamp":clock::now(),"action":action,"state":state,"code":code
    }})
}
#[test]
fn force_event_matrix() {
    for (code, action, state) in KEYS {
        for allowed in [state, None] {
            assert!(matches!(
                Frame::parse(event(code, action, allowed)),
                Ok(Frame::Hotkey(_, 1, _))
            ));
        }
        assert!(Frame::parse(event(code, action, Some("unsafe"))).is_err());
        assert!(Frame::parse(event(code, &action.to_uppercase(), state)).is_err());
        let mut f = event(code, action, state);
        f["data"]["id"] = json!("invalid");
        assert!(Frame::parse(f).is_err());
    }
    assert!(Frame::parse(event(0xff, "touchpad", Some("on"))).is_err());
}
#[test]
fn tracker_restarts_and_gaps() {
    let mut t = RevisionTracker::default();
    let mut s = sample();
    assert_eq!(t.status(&s, true), Update::Refresh);
    assert_eq!(t.status(&s, false), Update::Ignore);
    s.revision = 2;
    assert_eq!(t.status(&s, false), Update::Apply);
    s.revision = 4;
    assert_eq!(t.status(&s, false), Update::Refresh);
    s.revision = 3;
    assert_eq!(t.status(&s, false), Update::Ignore);
    s.device_generation = Some(1);
    s.revision = 5;
    assert_eq!(t.status(&s, false), Update::Refresh);
    s.device_generation = None;
    s.revision = 8;
    assert_eq!(t.status(&s, false), Update::Ignore);
    s.device_generation = Some(0);
    assert_eq!(t.status(&s, true), Update::Ignore);
    s.instance_id = NEW.into();
    s.revision = 1;
    assert_eq!(t.status(&s, false), Update::Refresh);
    assert_eq!(t.status(&s, true), Update::Refresh);
    assert_eq!(t.status(&sample(), false), Update::Refresh);
    assert_eq!(t.status(&s, false), Update::Ignore);
}
#[test]
fn heartbeat_does_not_consume_next_key() {
    let mut t = RevisionTracker::default();
    t.status(&sample(), true);
    assert_eq!(t.heartbeat(ID), Update::Apply);
    assert_eq!(t.key(ID, 12), Update::Apply);
    assert_eq!(t.heartbeat(ID), Update::Apply);
    assert_eq!(t.key(ID, 13), Update::Apply);
    assert_eq!(t.key(ID, 13), Update::Ignore);
    assert_eq!(t.key(ID, 10), Update::Ignore);
    assert_eq!(t.key(ID, 16), Update::Refresh);
    assert_eq!(t.key(NEW, 1), Update::Refresh);
}
#[test]
fn old_hotkey_is_not_replayed() {
    let mut d = Device::default();
    d.confirm(sample(), capabilities(caps()).unwrap());
    let now = SystemTime::now();
    let mut key = Hotkey {
        id: format!("{ID}:1"),
        action: "touchpad".into(),
        state: Some("on".into()),
        timestamp: clock::utc(now - Duration::from_secs(24)),
        code: 0x31,
    };
    assert_eq!(d.key(ID, 1, key.clone(), now), Update::Refresh);
    assert!(d.last_key.is_none());
    key.timestamp = clock::utc(now);
    assert_eq!(d.key(ID, 2, key, now), Update::Apply);
    assert!(d.last_key.is_some());
}
#[test]
fn offline_freezes_last_sample_until_confirmed() {
    let mut d = Device::default();
    let c = Control::Daily(true);
    d.confirm(sample(), capabilities(caps()).unwrap());
    assert!(d.can_write(c));
    d.disconnected("lost".into());
    assert!(!d.can_write(c));
    assert_eq!(d.snapshot.as_ref(), Some(&sample()));
    let mut s = sample();
    s.revision = 2;
    assert_eq!(d.observe(s.clone()), Update::Refresh);
    assert!(!d.can_write(c));
    d.confirm(s.clone(), capabilities(caps()).unwrap());
    assert!(d.can_write(c));
    s.revision = 9;
    assert_eq!(d.observe(s), Update::Refresh);
    assert!(!d.can_write(c));
}
#[test]
fn same_revision_never_changes_control_baseline() {
    let mut d = Device::default();
    d.confirm(sample(), capabilities(caps()).unwrap());
    let mut tampered = sample();
    tampered.mode = Some(Mode::Performance);
    assert!(!d.confirm(tampered, capabilities(caps()).unwrap()));
    assert_eq!(d.snapshot, Some(sample()));
}
struct Mock {
    log: Vec<Call>,
    results: VecDeque<Result<Value>>,
}
impl Rpc for Mock {
    fn call(&mut self, c: Call) -> Result<Value> {
        self.log.push(c);
        self.results.pop_front().expect("unexpected RPC or retry")
    }
}
const MODE: Control = Control::Mode(Mode::Performance);
fn mock() -> Mock {
    let mut after = snapshot();
    after["mode"] = json!("performance");
    after["revision"] = json!(2);
    Mock {
        log: vec![],
        results: [
            Ok(caps()),
            Ok(snapshot()),
            Ok(json!({"mode":"performance"})),
            Ok(after),
        ]
        .into(),
    }
}
#[test]
fn preflight_and_readback_order() {
    let mut m = mock();
    let result = device::write(&mut m, &sample(), MODE, || true).unwrap();
    assert_eq!(result.mode, Some(Mode::Performance));
    assert_eq!(
        m.log,
        [
            Call::Capabilities,
            Call::Snapshot,
            Call::Write(MODE),
            Call::Snapshot
        ]
    );
}
#[test]
fn preflight_drift_never_writes() {
    for (field, value) in [
        ("instanceId", json!(NEW)),
        ("deviceGeneration", json!(1)),
        ("mode", json!("performance")),
        ("policy", json!("smart")),
        ("smartOnBattery", json!(true)),
        ("dailySmooth", json!(true)),
    ] {
        let mut m = mock();
        m.results[1].as_mut().unwrap()[field] = value;
        assert!(device::write(&mut m, &sample(), MODE, || true).is_err());
        assert_eq!(m.log, [Call::Capabilities, Call::Snapshot], "{field}");
    }
}
#[test]
fn cancellation_during_preflight() {
    let valid = Cell::new(true);
    let mut m = mock();
    assert!(device::write(&mut m, &sample(), MODE, || valid.replace(false)).is_err());
    assert_eq!(m.log.len(), 2);
}
#[test]
fn timeout_disconnect_mismatch_and_busy_never_replay() {
    for stage in 0..4 {
        for why in [
            "Timeout",
            "ServiceOffline",
            "ReadbackMismatch",
            "Busy",
            "AccessDenied",
            "CapabilityUnavailable",
        ] {
            let mut m = mock();
            m.results[stage] = Err(why.into());
            assert_eq!(
                device::write(&mut m, &sample(), MODE, || true).unwrap_err(),
                why
            );
            assert_eq!(m.log.len(), stage + 1);
            assert_eq!(
                m.log.iter().filter(|c| matches!(c, Call::Write(_))).count(),
                usize::from(stage >= 2)
            );
        }
    }
}
#[test]
fn positive_ack_cannot_override_actual_hardware() {
    for (field, value) in [
        ("mode", json!("balanced")),
        ("instanceId", json!(NEW)),
        ("deviceGeneration", json!(1)),
        ("revision", json!(1)),
        ("policy", json!("smart")),
        ("dailySmooth", json!(true)),
    ] {
        let mut m = mock();
        m.results[3].as_mut().unwrap()[field] = value;
        assert!(
            device::write(&mut m, &sample(), MODE, || true)
                .unwrap_err()
                .contains("ReadbackMismatch")
        );
        assert_eq!(m.log.len(), 4);
    }
}
#[test]
fn expected_policy_and_daily_fields() {
    for c in [Control::Policy(Policy::Smart, true), Control::Daily(true)] {
        let mut m = mock();
        let mut after = snapshot();
        after["revision"] = json!(2);
        if matches!(c, Control::Policy(..)) {
            after["smartOnBattery"] = json!(true);
            after["policy"] = json!("smart")
        } else {
            after["dailySmooth"] = json!(true)
        }
        m.results[2] = Ok(after.clone());
        m.results[3] = Ok(after);
        assert!(device::write(&mut m, &sample(), c, || true).is_ok());
        assert_eq!(m.log[2], Call::Write(c));
    }
}
