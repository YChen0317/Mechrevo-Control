use super::*;
use Setting::*;
use Side::*;
use std::cell::{Cell, RefCell};
const ID: &str = "aabbccdd-1234-5678-9101-aabbccddeeff";
const OTHER: &str = "babbccdd-1234-5678-9101-aabbccddeeff";
const ORIGINAL: Values = Values { ac: 24, dc: 72 };
const LEGACY: &str = r#"{"scheme":"aabbccdd-1234-5678-9101-aabbccddeeff","setting":"LATENCYHINTEPP","ac":24,"dc":72}"#;
fn saved() -> Backup {
    Backup::parse(LEGACY.as_bytes()).unwrap()
}
#[derive(Default)]
pub(crate) struct Memory {
    backup: Option<Backup>,
    fail_save: bool,
    fail_remove: bool,
    pub(crate) corrupt: bool,
}
impl Store for Memory {
    fn load(&self) -> Result<Option<Backup>> {
        if self.corrupt {
            Err(Fault::Backup)
        } else {
            Ok(self.backup.clone())
        }
    }
    fn save(&mut self, b: &Backup) -> Result<()> {
        if self.fail_save || self.backup.is_some() {
            return Err(Fault::Backup);
        }
        self.backup = Some(Backup::parse(&b.bytes())?);
        Ok(())
    }
    fn remove(&mut self, b: &Backup) -> Result<()> {
        if self.fail_remove || self.backup.as_ref() != Some(b) {
            return Err(Fault::Backup);
        }
        self.backup = None;
        Ok(())
    }
}
pub(crate) struct Fake {
    active: Cell<Option<&'static str>>,
    active_calls: Cell<u32>,
    change_at: u32,
    reads: RefCell<Vec<Setting>>,
    readable: Option<Setting>,
    values: Values,
    writes: Vec<(Side, u32)>,
    pub(crate) fail_at: Vec<usize>,
    stuck_at: usize,
    activate_attempts: usize,
    fail_activation: bool,
}
impl Default for Fake {
    fn default() -> Self {
        Self {
            active: Cell::new(Some(ID)),
            active_calls: Cell::new(0),
            change_at: 0,
            reads: RefCell::new(vec![]),
            readable: Some(LatencyEpp),
            values: ORIGINAL,
            writes: vec![],
            fail_at: vec![],
            stuck_at: 0,
            activate_attempts: 0,
            fail_activation: false,
        }
    }
}
impl Power for Fake {
    fn active(&self) -> Result<String> {
        let count = self.active_calls.get() + 1;
        self.active_calls.set(count);
        if count == self.change_at {
            self.active.set(Some(OTHER));
        }
        self.active
            .get()
            .map(str::to_owned)
            .ok_or(Fault::Unavailable)
    }
    fn read(&self, _: &str, setting: Setting) -> Result<Values> {
        self.reads.borrow_mut().push(setting);
        (Some(setting) == self.readable)
            .then_some(self.values)
            .ok_or(Fault::Unavailable)
    }
    fn write(&mut self, b: &Backup, side: Side, v: u32) -> Result<()> {
        assert_eq!(b.scheme, ID);
        self.writes.push((side, v));
        let n = self.writes.len();
        if self.fail_at.contains(&n) {
            return Err(Fault::Unavailable);
        }
        if self.stuck_at != n {
            match side {
                Ac => self.values.ac = v,
                Dc => self.values.dc = v,
            }
        }
        Ok(())
    }
    fn activate(&mut self, id: &str) -> Result<()> {
        assert_eq!(self.active.get(), Some(id));
        self.activate_attempts += 1;
        if self.fail_activation {
            Err(Fault::Unavailable)
        } else {
            Ok(())
        }
    }
}
pub(crate) fn fixture() -> DailySmooth<Fake, Memory> {
    DailySmooth::new(Fake::default(), Memory::default())
}
#[test]
fn legacy_json_matches_byte_for_byte() {
    assert_eq!(saved().bytes(), LEGACY.as_bytes());
    assert_eq!(saved().original, ORIGINAL);
    for setting in Setting::ORDER {
        let old = LEGACY
            .replace("LATENCYHINTEPP", setting.key())
            .replace(ID, &ID.to_ascii_uppercase());
        let copy = Backup::parse(old.as_bytes()).unwrap();
        assert_eq!(copy.setting, setting);
        assert_eq!(copy.scheme, ID);
        assert!(valid_guid(setting.guid()));
    }
    assert!(valid_guid(SUB_PROCESSOR));
}
#[test]
fn strict_records_only() {
    for bad in [
        "".into(),
        "{}".into(),
        "null".into(),
        "[]".into(),
        format!("\u{feff}{LEGACY}"),
        LEGACY.replace("scheme", "Scheme"),
        LEGACY.replace("LATENCYHINTEPP", "LATENCYHINTPERF"),
        LEGACY.replace("LATENCYHINTEPP", "WMAF"),
        LEGACY.replace("ac", "a"),
        LEGACY.replace('}', r#","ac":0}"#),
        LEGACY.replace('}', r#","foo":0}"#),
        LEGACY.replace(ID, "bad"),
        LEGACY.replace(ID, "000000000000000000000000000000000000"),
        LEGACY.replace(ID, &format!("{ID} ")),
        LEGACY.replace(ID, "aabbccdd-1234-5678-9101-aabbccddeezz"),
    ] {
        assert_eq!(Backup::parse(bad.as_bytes()), Err(Fault::Backup), "{bad}");
    }
    for value in [
        "-1",
        "1e0",
        "1.0",
        "2147483648",
        "null",
        "true",
        "\"1\"",
        "[]",
        "{}",
    ] {
        for n in ["24", "72"] {
            assert!(Backup::parse(LEGACY.replace(n, value).as_bytes()).is_err());
        }
    }
    assert!(Backup::parse(LEGACY.replace("24", "0").as_bytes()).is_ok());
}
#[test]
fn ordered_probe_and_original_restoration() {
    for (i, s) in Setting::ORDER.into_iter().enumerate() {
        let mut daily = fixture();
        daily.power.readable = Some(s);
        daily.set(true, &|| true).unwrap();
        assert_eq!(daily.power.reads.borrow()[..=i], Setting::ORDER[..=i]);
        assert_eq!(daily.power.values, s.target());
        assert_eq!(daily.store.backup.as_ref().unwrap().original, ORIGINAL);
        daily.set(true, &|| true).unwrap();
        assert_eq!(daily.power.writes.len(), 2);
        daily.set(false, &|| true).unwrap();
        daily.set(false, &|| true).unwrap();
        assert_eq!(daily.power.writes.len(), 4);
        assert_eq!(daily.power.values, ORIGINAL);
        assert_eq!(daily.store.backup, None);
    }
}
#[test]
fn restore_legacy_without_stealing_another_plan() {
    let mut d = fixture();
    d.power.active.set(Some(OTHER));
    d.store.backup = Some(saved());
    d.power.values = LatencyEpp.target();
    d.set(false, &|| true).unwrap();
    assert_eq!(d.power.activate_attempts, 0);
    assert_eq!(d.power.values, ORIGINAL);
    assert_eq!(d.store.backup, None);
}
#[test]
fn corrupt_backup_blocks_mode_and_power_changes() {
    let mut d = fixture();
    d.store.corrupt = true;
    assert_eq!(d.status(1, true), (None, false));
    for v in [true, false] {
        assert_eq!(d.set(v, &|| true), Err(Fault::Backup));
    }
    assert!(d.power.writes.is_empty());
}
#[test]
fn no_setter_without_durable_backup() {
    let mut d = fixture();
    d.store.fail_save = true;
    assert_eq!(d.set(true, &|| true), Err(Fault::Backup));
    assert!(d.power.writes.is_empty());
}
#[test]
fn partial_apply_compensates_once() {
    let mut d = fixture();
    d.power.fail_at = vec![2];
    assert_eq!(d.set(true, &|| true), Err(Fault::Unavailable));
    assert_eq!(d.power.writes, [(Ac, 0), (Dc, 0), (Ac, 24), (Dc, 72)]);
    assert_eq!(d.power.values, ORIGINAL);
    assert!(d.store.backup.is_none());
}
#[test]
fn every_failed_compensation_keeps_original() {
    for failed in [3, 4] {
        let mut d = fixture();
        d.power.fail_at = vec![2, failed];
        assert_eq!(d.set(true, &|| true), Err(Fault::Rollback));
        assert_eq!(d.store.backup, Some(saved()));
        assert_eq!(d.power.writes.len(), failed);
    }
    let mut d = fixture();
    d.power.fail_activation = true;
    assert_eq!(d.set(true, &|| true), Err(Fault::Rollback));
    assert_eq!(d.store.backup, Some(saved()));
}
#[test]
fn stuck_ac_or_dc_requires_readback() {
    for stuck in [1, 2] {
        let mut d = fixture();
        d.power.stuck_at = stuck;
        assert_eq!(d.set(true, &|| true), Err(Fault::Mismatch));
        assert_eq!(d.power.values, ORIGINAL);
        assert!(d.store.backup.is_none());
    }
}
#[test]
fn failure_to_delete_is_visible_and_recoverable() {
    let mut d = fixture();
    d.set(true, &|| true).unwrap();
    d.store.fail_remove = true;
    assert_eq!(d.set(false, &|| true), Err(Fault::Backup));
    assert_eq!(d.store.backup, Some(saved()));
    assert_eq!(d.power.values, ORIGINAL);
    d.store.fail_remove = false;
    d.set(false, &|| true).unwrap();
    assert!(d.store.backup.is_none());
}
#[test]
fn new_scheme_between_probe_and_backup_is_busy() {
    for n in [2, 3] {
        let mut d = fixture();
        d.power.change_at = n;
        assert_eq!(d.set(true, &|| true), Err(Fault::Busy));
        assert!(d.power.writes.is_empty());
        assert!(d.store.backup.is_none());
    }
}
#[test]
fn interrupted_generation_stops_all_writes() {
    let mut d = fixture();
    let calls = Cell::new(0);
    let result = d.set(true, &|| {
        calls.set(calls.get() + 1);
        calls.get() <= 4
    });
    assert_eq!(result, Err(Fault::Rollback));
    assert_eq!(d.power.writes, [(Ac, 0)]);
    assert_eq!(d.store.backup, Some(saved()));
}
#[test]
fn failed_ttl_and_cache_key() {
    let mut c = AvailabilityCache::default();
    let mut p = Fake {
        readable: None,
        ..Default::default()
    };
    let t = Instant::now();
    assert!(!c.get(&p, 1, false, t));
    assert_eq!(p.reads.borrow().len(), 3);
    p.readable = Some(Epp);
    assert!(!c.get(&p, 1, false, t + Duration::from_millis(14999)));
    assert_eq!(p.reads.borrow().len(), 3);
    assert!(c.get(&p, 1, false, t + Duration::from_secs(15)));
    assert!(c.get(&p, 1, false, t + Duration::from_secs(90)));
    assert_eq!(p.reads.borrow().len(), 6);
    p.readable = None;
    assert!(!c.get(&p, 2, false, t));
    assert_eq!(p.reads.borrow().len(), 9);
    p.active.set(Some(OTHER));
    assert!(!c.get(&p, 2, false, t));
    assert_eq!(p.reads.borrow().len(), 12);
    assert!(c.get(&p, 2, true, t));
}
#[test]
fn failed_active_scheme_also_has_ttl() {
    let mut c = AvailabilityCache::default();
    let p = Fake::default();
    p.active.set(None);
    let t = Instant::now();
    assert!(!c.get(&p, 1, false, t));
    assert!(!c.get(&p, 1, false, t + Duration::from_secs(14)));
    assert_eq!(p.active_calls.get(), 1);
    p.active.set(Some(ID));
    assert!(c.get(&p, 1, false, t + Duration::from_secs(15)));
}
