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

#[test]
fn stale_refresh_never_unlocks_a_newer_stream_revision() {
    let mut d = Device::default();
    d.confirm(sample(), capabilities(caps()).unwrap());
    d.disconnected("断线".into());
    let mut newer = sample();
    newer.revision = 4;
    newer.mode = Some(Mode::Performance);
    assert_eq!(d.observe(newer.clone()), Update::Refresh);
    assert!(!d.confirm(sample(), capabilities(caps()).unwrap()));
    assert!(!d.online());
    assert!(d.caps.is_empty());
    assert_eq!(d.snapshot.as_ref(), Some(&newer));
    d.confirm(newer.clone(), capabilities(caps()).unwrap());
    assert!(d.can_write(Control::Daily(true)));
    let mut inconsistent = newer.clone();
    inconsistent.daily_smooth = Some(true);
    assert_eq!(d.observe(inconsistent), Update::Refresh);
    assert!(!d.online());
    assert_eq!(d.snapshot, Some(newer));
}

#[test]
fn a_late_write_reply_cannot_confirm_a_new_device_or_overwrite_newer_controls() {
    for cause in 0..5 {
        let mut d = Device::default();
        d.confirm(sample(), capabilities(caps()).unwrap());
        d.pending = true;
        let mut after = sample();
        after.mode = Some(Mode::Performance);
        after.revision = 2;
        let mut live = sample();
        match cause {
            0 => d.disconnected("离线".into()),
            1 => live.device_generation = Some(1),
            2 => live.instance_id = NEW.into(),
            3 => live.revision = 3,
            _ => (),
        };
        if cause != 0 {
            d.confirm(live.clone(), capabilities(caps()).unwrap());
        }
        d.complete_write(Ok(Box::new(after)), cause != 4);
        assert!(d.failed && !d.pending && d.caps.is_empty());
        assert_eq!(d.snapshot, Some(live));
        assert!(d.feedback.contains("未确认"));
    }
}

#[test]
fn a_confirmed_stream_update_can_arrive_before_the_write_reply() {
    let mut d = Device::default();
    d.confirm(sample(), capabilities(caps()).unwrap());
    let mut after = sample();
    after.mode = Some(Mode::Performance);
    after.revision = 2;
    assert_eq!(d.observe(after.clone()), Update::Refresh);
    d.complete_write(Ok(Box::new(after.clone())), true);
    assert!(!d.failed && !d.pending);
    assert_eq!(d.snapshot, Some(after));
}

#[test]
fn modern_readback_must_not_silently_downgrade_to_legacy() {
    for field in ["policy", "dailySmooth"] {
        for omit in [false, true] {
            let mut m = mock();
            let data = m.results[3].as_mut().unwrap();
            if omit {
                data.as_object_mut().unwrap().remove(field);
            } else {
                data[field] = Value::Null;
            }
            assert!(device::write(&mut m, &sample(), MODE, || true).is_err());
            assert_eq!(m.log.len(), 4);
        }
    }
    let mut m = mock();
    m.results[0] = Ok(json!({"mode":caps()["mode"]}));
    for i in [1, 3] {
        let row = m.results[i].as_mut().unwrap().as_object_mut().unwrap();
        for key in ["policy", "smartOnBattery", "dailySmooth"] {
            row.remove(key);
        }
    }
    let before = Snapshot::parse(m.results[1].clone().unwrap()).unwrap();
    assert!(device::write(&mut m, &before, MODE, || true).is_ok());
}

#[test]
fn every_mutating_rpc_stops_at_the_first_error_without_replay() {
    for (control, ack) in [
        (MODE, json!({"mode":"performance"})),
        (
            Control::Policy(Policy::Smart, true),
            json!({"policy":"smart","smartOnBattery":true,"mode":"balanced"}),
        ),
        (Control::Daily(true), json!({"dailySmooth":true})),
    ] {
        for stage in 0..4 {
            for error in [
                "Busy",
                "Timeout",
                "ServiceOffline",
                "ReadbackMismatch",
                "AccessDenied",
                "InvalidRequest",
            ] {
                let mut m = mock();
                m.results[2] = Ok(ack.clone());
                m.results[stage] = Err(error.into());
                assert_eq!(
                    device::write(&mut m, &sample(), control, || true).unwrap_err(),
                    error
                );
                assert_eq!(m.log.len(), stage + 1);
                assert_eq!(
                    m.log.iter().filter(|c| **c == Call::Write(control)).count(),
                    usize::from(stage >= 2)
                );
            }
        }
    }
}

#[test]
fn cancel_after_send_and_after_readback_is_never_success() {
    for allowed in [2, 3] {
        let checks = Cell::new(0);
        let mut m = mock();
        assert!(
            device::write(&mut m, &sample(), MODE, || {
                checks.set(checks.get() + 1);
                checks.get() <= allowed
            })
            .is_err()
        );
        assert_eq!(m.log.len(), allowed + 1);
        assert_eq!(m.log.iter().filter(|c| **c == Call::Write(MODE)).count(), 1);
    }
}

#[test]
fn policy_ack_and_readback_mode_must_agree() {
    let mut m = mock();
    let c = Control::Policy(Policy::Smart, true);
    let mut after = snapshot();
    after["revision"] = json!(2);
    after["policy"] = json!("smart");
    after["smartOnBattery"] = json!(true);
    m.results[2] = Ok(after.clone());
    after["mode"] = json!("performance");
    m.results[3] = Ok(after);
    assert!(device::write(&mut m, &sample(), c, || true).is_err());
    assert_eq!(m.log.len(), 4);
}

#[test]
fn subscription_events_cannot_also_be_rpc_replies() {
    for field in ["result", "error", "requestId"] {
        let mut f = event(0x30, "touchpad", Some("off"));
        f[field] = Value::Null;
        assert!(Frame::parse(f).is_err());
    }
}

#[test]
fn telemetry_only_refreshes_capabilities_when_availability_or_controls_change() {
    let mut d = Device::default();
    let caps = capabilities(caps()).unwrap();
    let mut current = sample();
    current.package_w = Some(6.7);
    current.fan1_raw = Some(8);
    current.touchpad_enabled = Some(true);
    d.confirm(current.clone(), caps.clone());
    for rev in 2..=61 {
        current.revision = rev;
        current.package_w = Some((rev % 3) as f64);
        current.fan1_raw = Some((rev % 2) as u16);
        current.touchpad_enabled = Some(rev % 2 == 0);
        assert_eq!(d.observe(current.clone()), Update::Apply);
        assert!(d.can_write(MODE));
    }
    for event in 0..7 {
        current.revision += 1;
        match event {
            0 => current.fan1_raw = None,
            1 => current.fan1_raw = Some(0),
            2 => current.mode_error = Some("Firmware mode unavailable".into()),
            3 => current.policy = Some(Policy::Smart),
            4 => current.smart_on_battery = Some(true),
            5 => current.daily_smooth = Some(true),
            _ => current.mode = None,
        }
        assert_eq!(d.observe(current.clone()), Update::Refresh);
        assert!(d.caps.is_empty());
        d.confirm(current.clone(), caps.clone());
    }
    assert_eq!(d.heartbeat(ID, true), Update::Refresh);
    assert_eq!(d.heartbeat(ID, true), Update::Apply);
    assert_eq!(d.heartbeat(ID, false), Update::Refresh);
    assert_eq!(d.heartbeat(ID, false), Update::Apply);
}

#[test]
fn restore_only_caps_never_enable_daily_smooth() {
    let mut caps = capabilities(caps()).unwrap();
    caps.get_mut("dailySmooth").unwrap().reason = Some("Restore saved power settings only".into());
    let mut s = sample();
    assert!(!Control::Daily(true).permits(&s, &caps));
    s.daily_smooth = Some(true);
    assert!(Control::Daily(false).permits(&s, &caps));
}

#[test]
fn status_overtaking_gap_refresh_requires_a_current_pair() {
    let mut d = Device::default();
    let caps = capabilities(caps()).unwrap();
    d.confirm(sample(), caps.clone());
    let mut gap = sample();
    gap.revision = 5;
    assert_eq!(d.observe(gap.clone()), Update::Refresh);
    let mut next = gap.clone();
    next.revision += 1;
    assert_eq!(d.observe(next.clone()), Update::Refresh);
    assert!(!d.confirm(gap, caps.clone()));
    assert!(!d.can_write(MODE));
    d.confirm(next.clone(), caps);
    assert!(d.can_write(MODE));
    next.revision += 1;
    assert_eq!(d.observe(next.clone()), Update::Apply);
    d.confirm(next.clone(), Caps::new());
    next.revision += 1;
    assert_eq!(d.observe(next), Update::Apply);
    assert!(!d.can_write(MODE));
}
