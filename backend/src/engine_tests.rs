use super::*;
use crate::daily::tests::{Fake, Memory, fixture};
use Mode::*;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};
#[derive(Default)]
struct Device {
    reads: RefCell<VecDeque<Option<Mode>>>,
    writes: RefCell<Vec<u32>>,
    calls: Cell<u32>,
    waits: Cell<u32>,
    unsupported: bool,
}
impl Device {
    fn new(values: &[Option<Mode>]) -> Self {
        Self {
            reads: RefCell::new(values.to_vec().into()),
            ..Default::default()
        }
    }
}
impl Firmware for Device {
    fn verified(&self) -> bool {
        !self.unsupported
    }
    fn mode(&self) -> Option<Mode> {
        self.calls.set(self.calls.get() + 1);
        self.reads.borrow_mut().pop_front().flatten()
    }
    fn set_once(&self, t: Mode, valid: &dyn Fn() -> bool) {
        if !valid() {
            return;
        }
        self.writes.borrow_mut().push(t.selector());
    }
    fn pause(&self, d: Duration) {
        assert_eq!(d, Duration::from_millis(250));
        self.waits.set(self.waits.get() + 1);
    }
}
fn authorized() -> Access {
    Access {
        verified: true,
        interactive: true,
        daily: true,
        hotkeys: true,
    }
}
fn row() -> Json {
    Json::object([
        ("mode", "balanced".into()),
        ("ac", true.into()),
        ("cpuPercent", 80.0.into()),
    ])
}
fn engine() -> Engine<Fake, Memory> {
    Engine::new(fixture())
}
#[test]
fn write_exact_selector_and_confirm_each_poll() {
    for (before, target, selector) in [(Balanced, Performance, 3), (Performance, Balanced, 1)] {
        for n in 0..3 {
            let mut readings = vec![Some(before); 1 + n];
            readings.push(Some(target));
            let d = Device::new(&readings);
            let out = change(&d, target, &|| true);
            assert_eq!(out.error, None);
            assert_eq!(out.mode, Some(target));
            assert_eq!(*d.writes.borrow(), [selector]);
            assert_eq!(d.waits.get(), n as u32);
        }
    }
}
#[test]
fn identical_or_unreadable_mode_never_writes() {
    for initial in [None, Some(Balanced)] {
        let d = Device::new(&[initial]);
        let out = change(&d, Balanced, &|| true);
        assert_eq!(out.mode, initial);
        assert!(d.writes.borrow().is_empty());
    }
}
#[test]
fn invalidated_before_or_after_setter_never_replayed() {
    for trigger in 1..=9 {
        let d = Device::new(&[Some(Balanced); 4]);
        let n = Cell::new(0);
        let out = change(&d, Performance, &|| {
            n.set(n.get() + 1);
            n.get() < trigger
        });
        assert_eq!(d.writes.borrow().len(), usize::from(trigger > 3));
        assert_eq!(
            out.error,
            Some(if trigger <= 2 {
                Fault::Busy
            } else {
                Fault::Timeout
            })
        );
        assert!(out.mode.is_none());
    }
}
#[test]
fn mismatch_or_unknown_propagates_real_state() {
    for last in [None, Some(Balanced)] {
        let d = Device::new(&[Some(Balanced), None, last, None]);
        let mut e = engine();
        let mut row = row();
        let err = e.execute(
            Command::Mode(Performance),
            authorized(),
            &mut row,
            &d,
            &|| true,
        );
        assert_eq!(
            err,
            Err(if last.is_some() {
                Fault::Mismatch
            } else {
                Fault::Timeout
            })
        );
        assert_eq!(row.get("mode").text(), last.map(Mode::name));
        assert!(row.get("modeError").text().is_some());
        assert_eq!(*d.writes.borrow(), [3]);
        assert_eq!(d.calls.get(), 4);
    }
}
#[test]
fn interactive_and_bios_guard_cannot_be_bypassed() {
    for cmd in [
        Command::Daily(false),
        Command::Daily(true),
        Command::Mode(Performance),
        Command::Policy {
            smart: true,
            battery: true,
        },
    ] {
        for case in 0..4 {
            let mut a = authorized();
            let mut d = Device::default();
            match case {
                0 => a.interactive = false,
                1 => a.verified = false,
                2 => d.unsupported = true,
                _ => {}
            }
            let mut e = engine();
            assert!(e.execute(cmd, a, &mut row(), &d, &|| case != 3).is_err());
            assert_eq!(d.calls.get(), 0);
            assert!(d.writes.borrow().is_empty());
            assert!(!e.smart);
            assert_eq!(e.daily.store.load(), Ok(None));
        }
    }
}
#[test]
fn mode_and_policy_require_daily_restore_first() {
    for cmd in [
        Command::Mode(Performance),
        Command::Policy {
            smart: true,
            battery: false,
        },
    ] {
        let mut e = engine();
        let mut r = row();
        let d = Device::new(&[Some(Balanced), Some(Performance)]);
        e.execute(Command::Daily(true), authorized(), &mut r, &d, &|| true)
            .unwrap();
        e.daily.power.fail_at = vec![3];
        assert!(e.execute(cmd, authorized(), &mut r, &d, &|| true).is_err());
        assert!(e.daily.store.load().unwrap().is_some());
        assert!(!e.smart);
        assert!(d.writes.borrow().is_empty());
    }
}
#[test]
fn select_policy_then_daily_then_manual_mode() {
    let mut e = engine();
    let mut r = row();
    let d = Device::new(&[Some(Balanced), Some(Balanced), Some(Performance)]);
    let mut exec = |e: &mut Engine<Fake, Memory>, cmd| {
        let ack = e.execute(cmd, authorized(), &mut r, &d, &|| true).unwrap();
        assert!(e.update(&mut r, 0, true));
        if let Json::Object(values) = ack {
            for (k, v) in values {
                assert_eq!(r.get(&k), &v);
            }
        }
        (
            r.get("policy").text() == Some("smart"),
            r.get("dailySmooth").bool(),
        )
    };
    assert_eq!(
        exec(
            &mut e,
            Command::Policy {
                smart: true,
                battery: true
            }
        ),
        (true, Some(false))
    );
    assert_eq!(exec(&mut e, Command::Daily(true)), (false, Some(true)));
    assert_eq!(
        exec(&mut e, Command::Mode(Performance)),
        (false, Some(false))
    );
    assert_eq!(*d.writes.borrow(), [3]);
}
#[test]
fn smart_unknown_outcome_disarms_while_mismatch_waits_for_new_demand() {
    for unknown in [false, true] {
        let mut e = engine();
        let mut r = row();
        let mut readings = vec![Some(Balanced)];
        for _ in 0..3 {
            readings.push(Some(Balanced));
            readings.extend([(!unknown).then_some(Balanced); 3]);
        }
        let d = Device::new(&readings);
        e.execute(
            Command::Policy {
                smart: true,
                battery: false,
            },
            authorized(),
            &mut r,
            &d,
            &|| true,
        )
        .unwrap();
        let mut now = Instant::now();
        for n in 1..=3 {
            for sample in 0..80 {
                r.set("cpuPercent", if sample == 0 { 0. } else { 70. });
                now += Duration::from_secs(2);
                e.sample(&mut r, &d, now, &|| true);
            }
            assert_eq!(d.writes.borrow().len(), if unknown { 1 } else { n });
            assert_eq!(e.smart, !unknown && n < 3);
        }
        e.update(&mut r, 0, true);
        assert_eq!(r.get("policy").text(), Some("manual"));
        assert!(r.get("modeError").text().unwrap().contains("Smart stopped"));
    }
}
#[test]
fn smart_dwell_resets_after_generation_change() {
    let mut e = engine();
    e.smart = true;
    let d = Device::new(&[Some(Balanced), Some(Performance)]);
    let mut r = row();
    let t = Instant::now();
    for step in 0..9 {
        if step == 4 {
            e.new_generation()
        }
        e.sample(&mut r, &d, t + Duration::from_secs(2 * step), &|| true);
        assert_eq!(d.writes.borrow().len(), usize::from(step == 8));
    }
    assert_eq!(r.get("mode").text(), Some("performance"));
}

#[test]
fn bios_change_only_allows_restoring_an_existing_windows_backup() {
    let mut e = engine();
    let mut r = row();
    let upgraded = Device {
        unsupported: true,
        ..Device::default()
    };
    e.daily.set(true, &|| true).unwrap();
    let backup = e.daily.store.load().unwrap().unwrap();
    let access = Access {
        verified: false,
        daily: e.update(&mut r, 1, false),
        ..authorized()
    };
    let caps = crate::protocol::capabilities(&r, access);
    for (name, open) in [("mode", false), ("policy", false), ("dailySmooth", true)] {
        assert_eq!(caps.get(name).get("writable").bool(), Some(open));
    }
    for cmd in [
        Command::Daily(true),
        Command::Mode(Performance),
        Command::Policy {
            smart: true,
            battery: false,
        },
    ] {
        // Also deny if a previously verified device changed since queuing.
        for a in [authorized(), access] {
            assert_eq!(
                e.execute(cmd, a, &mut r, &upgraded, &|| true),
                Err(Fault::Unavailable)
            );
        }
    }
    let restore = Command::Daily(false);
    for a in [
        Access {
            interactive: false,
            ..access
        },
        Access {
            daily: false,
            ..access
        },
    ] {
        assert!(e.execute(restore, a, &mut r, &upgraded, &|| true).is_err());
    }
    assert!(
        e.execute(restore, access, &mut r, &upgraded, &|| false)
            .is_err()
    );
    e.daily.store.corrupt = true;
    assert_eq!(
        e.execute(restore, access, &mut r, &upgraded, &|| true),
        Err(Fault::Backup)
    );
    e.daily.store.corrupt = false;
    assert_eq!(e.daily.store.load().unwrap().as_ref(), Some(&backup));
    let ack = e
        .execute(restore, access, &mut r, &upgraded, &|| true)
        .unwrap();
    assert_eq!(ack.get("dailySmooth").bool(), Some(false));
    assert_eq!(
        e.daily.power.read(&backup.scheme, backup.setting),
        Ok(backup.original)
    );
    assert_eq!(e.daily.store.load(), Ok(None));
    assert!(
        e.execute(restore, access, &mut r, &upgraded, &|| true)
            .is_err()
    );
    assert!(!e.update(&mut r, 1, false));
    assert!(
        !crate::protocol::capabilities(&r, access)
            .get("dailySmooth")
            .get("writable")
            .bool()
            .unwrap()
    );
    assert_eq!(upgraded.calls.get(), 0);
    assert!(upgraded.writes.borrow().is_empty());
}
