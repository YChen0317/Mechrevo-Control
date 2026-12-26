use mechrevo_control::{
    demo::*,
    device::Device,
    entry::*,
    graph::History,
    prefs::{self, Change, Preferences},
    protocol::*,
    session::*,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Barrier,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

fn opts(args: &[&str]) -> Options {
    Options::parse(args.iter().map(|x| x.to_string())).unwrap()
}
#[test]
fn command_line_and_canonical_kernel_keys() {
    let o = opts(&[
        "--pipe=A.b-C_d",
        "--window-only",
        "--minimized",
        "--open-token=123-456",
    ]);
    assert_eq!(o.suffix(), "LivePipe_a.b-c_d");
    assert_eq!(o.legacy_suffix().unwrap(), "Live_A_b-C_d");
    assert_eq!(
        o.frontend("TrayChanged"),
        r"Local\MechrevoControl.Frontend.TrayChanged.a.b-c_d"
    );
    assert_eq!(
        o.write_mutex(),
        r"Local\MechrevoControl.ControlWrite.a.b-c_d"
    );
    assert_eq!(
        o.tray("HostReady"),
        r"Local\MechrevoControl.Tray.HostReady.a.b-c_d"
    );
    assert_eq!(
        o.opened().unwrap(),
        r"Local\MechrevoControl.Frontend.Opened.123-456"
    );
    assert!(o.hosted(false) && o.minimized);
    assert!(
        opts(&["--pipe=Mechrevo_Control_v1"])
            .legacy_suffix()
            .is_none()
    );
    assert_eq!(
        opts(&[]).frontend("Exit"),
        r"Local\MechrevoControl.Frontend.Exit.Live_Mechrevo_Control_v1"
    );
    assert_eq!(
        opts(&["--PIPE=mechrevo.control.V1"]).suffix(),
        opts(&[]).suffix()
    );
}
#[test]
fn diagnostic_demo_never_take_over_live() {
    for arg in ["--demo", "--allow-elevated"] {
        let o = opts(&[arg, "--open-token=1-1", "--window-only"]);
        assert_ne!(o.suffix(), opts(&[]).suffix());
        assert!(!o.hosted(true));
        assert!(o.isolated());
        assert!(o.opened().is_none() && o.legacy_suffix().is_none());
    }
}
#[test]
fn invalid_arguments() {
    for s in [
        "--pipe=",
        "--pipe=.",
        "--pipe=.a",
        "--pipe=a.",
        "--pipe=x/y",
        "--pipe=server\\pipe",
        "--pipe=你好",
        "--open-token=A-1",
        "--open-token=1--1",
        "--open-token=1-",
        "--open-token=1-3\n",
        "--open-token=12345678901-2",
        "--open-token=1-123456789012345678901",
        "--unknown",
    ] {
        assert!(Options::parse([s.to_owned()]).is_err(), "{s}")
    }
    assert!(Options::parse(["--pipe=x".to_string(), "--pipe=y".to_string()]).is_err());
    assert!(pipe_name(&"z".repeat(200)));
    assert!(!pipe_name(&"a".repeat(201)));
}
#[test]
fn token_matrix_fails_closed() {
    for diag in [false, true] {
        for kind in 0..=5 {
            for elevated in [None, Some(false), Some(true)] {
                let ok = match kind {
                    1 => elevated == Some(false) || diag && elevated == Some(true),
                    2 => diag,
                    3 => true,
                    _ => false,
                };
                assert_eq!(authorized(kind, elevated, diag), ok);
            }
        }
    }
}
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "mc-v2-{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&p).unwrap();
        Self(p.join("settings.json"))
    }
    fn path(&self) -> &Path {
        &self.0
    }
    fn json(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.0).unwrap()).unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.parent().unwrap());
    }
}
#[test]
fn merge_preserves_unknown_fields_and_theme() {
    let tmp = Temp::new();
    fs::write(
        tmp.path(),
        "\u{feff}{\"unknown\":[1, {\"x\":true}],\"osdEnabled\":false,\"osdDurationMs\":2500}",
    )
    .unwrap();
    let p = prefs::save(tmp.path(), Change::Light(true)).unwrap();
    assert!(!p.osd && p.light);
    assert_eq!(p.duration, 2500);
    let mut tray = tmp.json();
    tray["osdEnabled"] = json!(true);
    fs::write(tmp.path(), tray.to_string()).unwrap();
    let p = prefs::save(tmp.path(), Change::Frequency(false)).unwrap();
    assert!(p.osd && p.light && !p.frequency);
    assert_eq!(tmp.json()["unknown"], json!([1,{"x":true}]));
    assert_eq!(tmp.json()["theme"], "light");
    assert_eq!(prefs::load(tmp.path()).unwrap(), p);
    assert!(!fs::read(tmp.path()).unwrap().starts_with(b"\xef\xbb\xbf"));
}
#[test]
fn recovery_refuses_corruption() {
    for bytes in [
        vec![],
        b"{".to_vec(),
        b"[]".to_vec(),
        b"null".to_vec(),
        vec![255],
        vec![b' '; 65537],
        br#"{"x":1,"x":2}"#.to_vec(),
    ] {
        let tmp = Temp::new();
        fs::write(tmp.path(), &bytes).unwrap();
        assert!(prefs::load(tmp.path()).is_err());
        assert!(prefs::save(tmp.path(), Change::Osd(false)).is_err());
        assert_eq!(fs::read(tmp.path()).unwrap(), bytes);
    }
}
#[test]
fn recovery_only_promotes_complete_backup() {
    let tmp = Temp::new();
    let backup = tmp.path().with_extension("json.bak");
    fs::write(&backup, b"{").unwrap();
    assert!(prefs::save(tmp.path(), Change::Osd(false)).is_err());
    assert!(!tmp.path().exists());
    assert_eq!(fs::read(&backup).unwrap(), b"{");
    fs::write(&backup, br#"{"theme":"light","extra":"preserve"}"#).unwrap();
    let p = prefs::save(tmp.path(), Change::Osd(false)).unwrap();
    assert!(p.light && !p.osd);
    assert_eq!(tmp.json()["extra"], "preserve");
    assert!(!backup.exists());
}
#[test]
fn exclusive_lock_detects_parallel_writer() {
    let tmp = Temp::new();
    let lock = tmp.path().with_extension("json.lock");
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let held = options.open(lock).unwrap();
    #[cfg(unix)]
    held.lock().unwrap();
    assert!(prefs::load(tmp.path()).is_err());
    assert!(prefs::save(tmp.path(), Change::Osd(false)).is_err());
    drop(held);
    assert!(prefs::save(tmp.path(), Change::Osd(false)).is_ok());
}
#[test]
fn two_contending_field_updates_preserve_each_other() {
    let tmp = Temp::new();
    let start = Arc::new(Barrier::new(2));
    let workers = [Change::Light(true), Change::Osd(false)].map(|change| {
        let p = tmp.0.clone();
        let start = start.clone();
        thread::spawn(move || {
            start.wait();
            // A losing writer models a later explicit UI operation. The
            // production save itself never queues a second write.
            for _ in 0..100 {
                if prefs::save(&p, change).is_ok() {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
            panic!("field update never acquired lock")
        })
    });
    for work in workers {
        work.join().unwrap()
    }
    assert!(prefs::load(tmp.path()).unwrap().light);
    assert_eq!(tmp.json()["osdEnabled"], false);
}
#[test]
fn rejects_nonregular_settings_artifacts() {
    for ext in ["json", "json.lock", "json.bak"] {
        let tmp = Temp::new();
        fs::create_dir(tmp.path().with_extension(ext)).unwrap();
        assert!(prefs::save(tmp.path(), Change::Frequency(false)).is_err());
    }
}
#[test]
fn hardlinked_data_backup_and_lock_are_never_replaced() {
    for ext in ["json", "json.lock", "json.bak"] {
        let tmp = Temp::new();
        let target = tmp.path().with_extension("other");
        let alias = tmp.path().with_extension(ext);
        let original = br#"{"theme":"dark","osdEnabled":true}"#;
        fs::write(&target, original).unwrap();
        fs::hard_link(&target, &alias).unwrap();
        assert!(prefs::save(tmp.path(), Change::Light(true)).is_err());
        assert_eq!(fs::read(&target).unwrap(), original);
        assert_eq!(fs::read(&alias).unwrap(), original);
    }
}
#[test]
fn corrupt_current_file_does_not_consume_the_last_good_backup() {
    let tmp = Temp::new();
    let backup = tmp.path().with_extension("json.bak");
    let original = br#"{"theme":"light","showCpuFrequency":false}"#;
    fs::write(&backup, original).unwrap();
    fs::write(tmp.path(), b"{").unwrap();
    assert!(prefs::save(tmp.path(), Change::Osd(false)).is_err());
    assert_eq!(fs::read(&backup).unwrap(), original);
    assert_eq!(fs::read(tmp.path()).unwrap(), b"{");
}
#[cfg(unix)]
#[test]
fn symlink_does_not_escape_settings_directory() {
    use std::os::unix::fs::symlink;
    let tmp = Temp::new();
    let real = tmp.path().with_extension("real");
    fs::write(&real, b"{}").unwrap();
    symlink(&real, tmp.path()).unwrap();
    assert!(prefs::save(tmp.path(), Change::Osd(true)).is_err());
    assert_eq!(fs::read(real).unwrap(), b"{}");
}
#[test]
fn durations_and_defaults() {
    let tmp = Temp::new();
    assert_eq!(prefs::load(tmp.path()).unwrap(), Preferences::default());
    for ms in [0, 599, 600, 1200, 1800, 2500, 5000, 5001] {
        let result = prefs::save(tmp.path(), Change::Duration(ms));
        assert_eq!(result.is_ok(), (600..=5000).contains(&ms));
    }
}
#[test]
fn session_validation_and_ssid_safety() {
    assert!(!is_camera("ViRtUaL Camera"));
    assert!(is_camera("Integrated Camera"));
    assert_eq!(clean_ssid(b"wifi\0\t\n"), "wifi\\u0000\\u0009\\u000A");
    assert_eq!(clean_ssid(&[b'a'; 42]).len(), 32);
    assert_eq!(clean_ssid("网络".as_bytes()), "网络");
    let mut s = Session {
        rates: vec![48, 144, 120, 60],
        ..Default::default()
    };
    assert_eq!(s.auto_rate(), None);
    s.ac = Some(false);
    assert_eq!(s.auto_rate(), Some(60));
    s.ac = Some(true);
    assert_eq!(s.auto_rate(), Some(144));
    s.rates = vec![48, 120];
    assert_eq!(s.auto_rate(), None);
}
#[test]
fn slider_reordering_and_cancellation() {
    let writes = OrderedDeviceWrites::default();
    let first = writes.reserve();
    let next = writes.reserve();
    let batch = Batch { epoch: 1, first };
    assert_eq!(
        writes.run(
            first,
            batch,
            Command::Volume(10),
            Session::default(),
            |_| panic!("old slider replayed")
        ),
        None
    );
    assert_eq!(
        writes.run(
            next,
            batch,
            Command::Volume(20),
            Session::default(),
            |_| Ok(Command::Volume(20))
        ),
        Some(Ok(Command::Volume(20)))
    );
    writes.reserve();
    assert!(!writes.current(next));
}
#[test]
fn late_readback_feeds_only_the_same_in_flight_gesture() {
    for (initial, first, last) in [
        (
            Command::Brightness(0),
            Command::Brightness(35),
            Command::Brightness(100),
        ),
        (Command::Volume(80), Command::Volume(0), Command::Volume(19)),
        (
            Command::Display(60, None),
            Command::Display(120, None),
            Command::Display(60, None),
        ),
    ] {
        let order = Arc::new(OrderedDeviceWrites::default());
        let mut session = Session {
            rates: vec![60, 120],
            ..Default::default()
        };
        session.apply_confirmed(initial);
        let batch = Batch {
            epoch: 1,
            first: order.reserve(),
        };
        let waiting = Arc::new(Barrier::new(2));
        let arrived = waiting.clone();
        let w = order.clone();
        let s = session.clone();
        let confirmed = if matches!(first, Command::Brightness(_)) {
            Command::Brightness(36)
        } else {
            first
        };
        let worker = thread::spawn(move || {
            w.run(batch.first, batch, first, s, |expected| {
                assert!(initial.matches(expected));
                arrived.wait();
                arrived.wait();
                Ok(confirmed)
            })
        });
        waiting.wait();
        let seq = order.reserve();
        waiting.wait();
        let result = order.run(seq, batch, last, session.clone(), |expected| {
            assert!(confirmed.matches(expected));
            Ok(last)
        });
        assert_eq!(worker.join().unwrap(), Some(Ok(confirmed)));
        assert_eq!(result, Some(Ok(last)));
        assert!(!order.current(batch.first));
        let next = order.reserve();
        session.apply_confirmed(confirmed);
        assert_eq!(
            order.run(
                next,
                Batch {
                    epoch: 1,
                    first: next
                },
                last,
                session,
                |expected| {
                    assert!(confirmed.matches(expected));
                    Ok(last)
                }
            ),
            Some(Ok(last))
        );
    }
}
#[test]
fn uncertain_session_write_stops_the_gesture_without_retrying() {
    for failure in ["Timeout", "Disconnected", "ReadbackMismatch"] {
        let order = OrderedDeviceWrites::default();
        let first = order.reserve();
        let batch = Batch { epoch: 1, first };
        let cmd = Command::Volume(19);
        let s = Session {
            volume: Some(37),
            ..Default::default()
        };
        let result = order.run(first, batch, cmd, s.clone(), |_| Err(failure.into()));
        assert_eq!(result, Some(Err(failure.into())));
        assert!(
            order
                .run(order.reserve(), batch, cmd, s.clone(), |_| panic!(
                    "unconfirmed setter repeated"
                ))
                .unwrap()
                .is_err()
        );
        let reconnected = Batch { epoch: 2, first };
        assert_eq!(
            order.run(order.reserve(), reconnected, cmd, s, |expected| {
                assert_eq!(expected.volume, Some(37));
                Ok(cmd)
            }),
            Some(Ok(cmd))
        );
    }
}
#[test]
fn foreign_or_malformed_startup_registration_never_grants_permission() {
    let wanted = r#""C:\Program Files\MechrevoControl\MechrevoTray.exe""#;
    assert_eq!(startup_state(None, wanted), Some(false));
    assert_eq!(
        startup_state(Some(&wanted.to_lowercase()), wanted),
        Some(true)
    );
    for s in [
        "",
        "  ",
        "Other.exe",
        "MechrevoTray.exe",
        &format!("{wanted} --other"),
        &format!("{wanted}\0extra"),
    ] {
        assert_eq!(startup_state(Some(s), wanted), None);
    }
}
#[test]
fn radio_cancellation_holds_per_kind_guard() {
    let wifi = Permit::default();
    let bt = Permit::default();
    let pending = wifi.try_enter().unwrap();
    let blocked = wifi.clone();
    let worker = thread::spawn(move || {
        assert!(blocked.try_enter().is_none());
        assert!(bt.try_enter().is_some());
    });
    worker.join().unwrap();
    assert!(wifi.try_enter().is_none());
    drop(pending);
    assert!(wifi.try_enter().is_some());
}
#[test]
fn demo_twelve_scenarios() {
    let (mut demo, mut device, mut local, mut chart) = (
        Demo::default(),
        Device::default(),
        Session::default(),
        History::default(),
    );
    assert_eq!(SCENARIOS.len(), 12);
    for i in 0..12 {
        demo.select(i, &mut device, &mut local, &mut chart);
        let s = device.snapshot.clone().unwrap();
        match i {
            0 => assert_eq!(s.package_w, Some(6.4)),
            1 => {
                assert_eq!(s.package_w, Some(17.));
                demo.apply(&mut device, Control::Mode(Mode::Performance))
                    .unwrap();
                demo.advance(&mut device, &mut chart);
                assert!(device.snapshot.as_ref().unwrap().package_w.unwrap() > 29.);
            }
            2 => {
                let c = Control::Mode(Mode::Performance);
                assert!(
                    demo.apply(&mut device, c)
                        .unwrap_err()
                        .contains("ReadbackMismatch")
                );
                assert!(demo.apply(&mut device, c).is_ok());
            }
            3 => assert!(device.caps.values().all(|c| !c.writable)),
            4 => {
                assert!(!device.online());
                assert!(demo.apply(&mut device, Control::Daily(true)).is_err());
            }
            5 => assert!(device.online()),
            6 => {
                assert!(s.package_w.is_none() && s.mode.is_none() && s.charging.is_none());
                assert_eq!(chart.range(), None);
            }
            7 => {
                assert_eq!(s.package_w, Some(0.));
                assert_eq!(s.battery_percent, Some(0));
                assert_eq!(s.charging, Some(false));
            }
            8 => assert_eq!(s.policy, Some(Policy::Smart)),
            9 => assert_eq!(s.daily_smooth, Some(true)),
            10 => assert!(
                !device.caps.contains_key("chargeLimit") && device.caps.contains_key("policy")
            ),
            11 => assert!(!device.caps.contains_key("policy") && s.battery_rate_w.is_none()),
            _ => unreachable!(),
        }
    }
}
#[test]
fn seven_demo_osd_events() {
    let mut demo = Demo::default();
    let mut d = Device::default();
    demo.select(0, &mut d, &mut Session::default(), &mut History::default());
    let keys = (0..7)
        .map(|i| demo.hotkey(&mut d, i).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        keys.iter().map(|k| k.code).collect::<Vec<_>>(),
        [0x30, 0x31, 0x20, 0x21, 0x22, 0xa1, 0xa2]
    );
    assert!(keys[5].state.is_none() && keys[6].state.is_none());
    assert_eq!(
        d.snapshot.unwrap().keyboard_backlight.as_deref(),
        Some("high")
    );
}
#[test]
fn graph_alpha_and_bounded_history() {
    let mut h = History::default();
    h.push(None);
    h.push(Some(f64::NAN));
    assert!(h.range().is_none());
    for i in 0..65 {
        h.push(Some(i as f64))
    }
    assert_eq!(h.range(), Some((60, 5., 64.)));
    assert!(h.y(30.) < h.y(17.));
    for light in [false, true] {
        let cyan = h.pixels(300, 98, false, light);
        let amber = h.pixels(300, 98, true, light);
        assert_ne!(cyan.as_bytes(), amber.as_bytes());
        for px in cyan.as_bytes().as_chunks::<4>().0 {
            assert!(px[..3].iter().all(|v| *v <= px[3]));
        }
    }
}
#[test]
fn gap_is_visually_distinct_from_zero() {
    let mut empty = History::default();
    empty.push(None);
    let mut zero = History::default();
    zero.push(Some(0.));
    assert_ne!(
        empty.pixels(120, 60, false, false).as_bytes(),
        zero.pixels(120, 60, false, false).as_bytes()
    );
}

#[test]
fn a_cancelled_radio_operation_retains_its_gate_until_native_completion() {
    for abandon in ["timeout", "disconnected", "dropped"] {
        let wifi = Permit::default();
        let bluetooth = Permit::default();
        let guard = Arc::new(wifi.try_enter().unwrap());
        let cancels = Arc::new(AtomicU64::new(0));
        let seen = cancels.clone();
        let (wait, terminal) = RadioWait::<()>::new(Some(guard.clone()), move || {
            seen.fetch_add(1, Ordering::AcqRel);
        });
        drop(guard);
        match abandon {
            "timeout" => assert!(wait.wait(Duration::ZERO, &|| true).is_err()),
            "disconnected" => assert!(wait.wait(Duration::from_secs(1), &|| false).is_err()),
            _ => drop(wait),
        }
        assert_eq!(cancels.load(Ordering::Acquire), 1);
        assert!(wifi.try_enter().is_none());
        assert!(bluetooth.try_enter().is_some());
        thread::spawn(move || terminal(Ok(()))).join().unwrap();
        assert!(wifi.try_enter().is_some());
        assert_eq!(cancels.load(Ordering::Acquire), 1);
    }
}
#[test]
fn synchronous_or_worker_radio_completion_releases_only_after_readback() {
    for immediate in [true, false] {
        let gate = Permit::default();
        let lease = Arc::new(gate.try_enter().unwrap());
        let (wait, complete) = RadioWait::new(Some(lease.clone()), || {
            panic!("completed operation cancelled")
        });
        let worker = if immediate {
            complete(Ok(true));
            None
        } else {
            Some(thread::spawn(move || complete(Ok(true))))
        };
        assert!(wait.wait(Duration::from_secs(2), &|| true).unwrap());
        if let Some(worker) = worker {
            worker.join().unwrap();
        }
        assert!(gate.try_enter().is_none());
        drop(lease);
        assert!(gate.try_enter().is_some());
    }
}
#[test]
fn failed_and_abandoned_radio_callbacks_do_not_return_success() {
    let (wait, complete) = RadioWait::<()>::new(None, || panic!("terminal failure cancelled"));
    complete(Err("Denied".to_owned()));
    assert_eq!(
        wait.wait(Duration::from_secs(1), &|| true).unwrap_err(),
        "Denied"
    );
    let (wait, complete) = RadioWait::<()>::new(None, || ());
    drop(complete);
    assert!(wait.wait(Duration::from_secs(1), &|| true).is_err());
    let valid = std::cell::Cell::new(true);
    let (wait, complete) = RadioWait::<()>::new(None, || ());
    complete(Ok(()));
    assert!(
        wait.wait(Duration::from_secs(1), &|| valid.replace(false))
            .is_err()
    );
}
