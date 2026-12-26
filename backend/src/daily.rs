//! The only mutable power settings in the service. Keep the v1 file names
//! stable even where the Windows powercfg alias differs from the legacy name.
use crate::{
    fault::{Fault, Result},
    json::Json,
};
use std::time::{Duration, Instant};

pub const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    LatencyEpp,
    LatencyPerf,
    Epp,
}
impl Setting {
    pub const ORDER: [Self; 3] = [Self::LatencyEpp, Self::LatencyPerf, Self::Epp];
    pub fn key(self) -> &'static str {
        match self {
            Self::LatencyEpp => "LATENCYHINTEPP",
            Self::LatencyPerf => "PERFLATENCYHINT",
            Self::Epp => "PERFEPP",
        }
    }
    pub fn guid(self) -> &'static str {
        match self {
            Self::LatencyEpp => "4b70f900-cdd9-4e66-aa26-ae8417f98173",
            Self::LatencyPerf => "619b7505-003b-4e82-b7a6-4dd29c300971", // Windows alias LATENCYHINTPERF
            Self::Epp => "36687f9e-e3a5-4dbf-b1dc-15eb381c6863",
        }
    }
    fn target(self) -> Values {
        let v = u32::from(self == Self::LatencyPerf);
        Values { ac: v, dc: v }
    }
}
pub fn valid_guid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(index, b)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Values {
    pub ac: u32,
    pub dc: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    pub scheme: String,
    pub setting: Setting,
    pub original: Values,
}
impl Backup {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.is_empty() || bytes.len() > 4096 {
            return Err(Fault::Backup);
        }
        let j = Json::parse(bytes).ok_or(Fault::Backup)?;
        if !matches!(&j,Json::Object(fields) if fields.len()==4) {
            return Err(Fault::Backup);
        }
        let scheme = j
            .get("scheme")
            .text()
            .filter(|v| valid_guid(v))
            .ok_or(Fault::Backup)?;
        let setting = Setting::ORDER
            .into_iter()
            .find(|s| Some(s.key()) == j.get("setting").text())
            .ok_or(Fault::Backup)?;
        let index = |k| {
            j.get(k)
                .number::<u32>()
                .filter(|&v| v <= i32::MAX as u32)
                .ok_or(Fault::Backup)
        };
        Ok(Self {
            scheme: scheme.to_ascii_lowercase(),
            setting,
            original: Values {
                ac: index("ac")?,
                dc: index("dc")?,
            },
        })
    }
    pub fn bytes(&self) -> Vec<u8> {
        Json::object([
            ("scheme", self.scheme.as_str().into()),
            ("setting", self.setting.key().into()),
            ("ac", self.original.ac.into()),
            ("dc", self.original.dc.into()),
        ])
        .to_string()
        .into_bytes()
    }
}
pub trait Store {
    fn load(&self) -> Result<Option<Backup>>;
    /// Install a flushed and parsed record only when the destination is absent.
    fn save(&mut self, record: &Backup) -> Result<()>;
    fn remove(&mut self, expected: &Backup) -> Result<()>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Ac,
    Dc,
}
pub trait Power {
    fn active(&self) -> Result<String>;
    fn read(&self, scheme: &str, setting: Setting) -> Result<Values>;
    fn write(&mut self, record: &Backup, side: Side, value: u32) -> Result<()>;
    fn activate(&mut self, scheme: &str) -> Result<()>;
}
fn probe(power: &impl Power, scheme: &str) -> Result<Backup> {
    if !valid_guid(scheme) {
        return Err(Fault::Unavailable);
    }
    for setting in Setting::ORDER {
        if let Ok(original) = power.read(scheme, setting)
            && original.ac <= i32::MAX as u32
            && original.dc <= i32::MAX as u32
        {
            return Ok(Backup {
                scheme: scheme.to_owned(),
                setting,
                original,
            });
        }
    }
    Err(Fault::Unavailable)
}
#[derive(Default)]
pub struct AvailabilityCache {
    last: Option<(u64, bool, Option<String>, Instant, bool)>,
}
impl AvailabilityCache {
    fn get(&mut self, power: &impl Power, generation: u64, exists: bool, now: Instant) -> bool {
        let mut scheme = None;
        if let Some((g, file, old, t, ok)) = &self.last
            && *g == generation
            && *file == exists
        {
            let cooldown = !*ok && now.saturating_duration_since(*t) < Duration::from_secs(15);
            if cooldown && old.is_none() {
                return false;
            }
            scheme = Some(power.active().ok());
            if scheme.as_ref() == Some(old) && (*ok || cooldown) {
                return *ok;
            }
        }
        let scheme = scheme.unwrap_or_else(|| power.active().ok());
        let ok = scheme
            .as_ref()
            .is_some_and(|s| exists || probe(power, s).is_ok());
        self.last = Some((generation, exists, scheme, now, ok));
        ok
    }
}
pub struct DailySmooth<P, S> {
    pub power: P,
    pub store: S,
    availability: AvailabilityCache,
}
impl<P: Power, S: Store> DailySmooth<P, S> {
    pub fn new(power: P, store: S) -> Self {
        Self {
            power,
            store,
            availability: AvailabilityCache::default(),
        }
    }
    pub fn status(&mut self, generation: u64, verified: bool) -> (Option<bool>, bool) {
        let Ok(record) = self.store.load() else {
            self.availability = AvailabilityCache::default();
            return (None, false);
        };
        let exists = record.is_some();
        // A validated record grants restoration of its original Windows
        // power indices only, even if a BIOS upgrade changed the identity.
        let ok = (verified || exists)
            && self
                .availability
                .get(&self.power, generation, exists, Instant::now());
        (Some(exists), ok)
    }
    fn apply(
        &mut self,
        backup: &Backup,
        values: Values,
        enabling: bool,
        valid: &dyn Fn() -> bool,
    ) -> Result<()> {
        let active = self.power.active()?;
        if enabling && active != backup.scheme {
            return Err(Fault::Busy);
        }
        for (side, v) in [(Side::Ac, values.ac), (Side::Dc, values.dc)] {
            if self.power.active()? != active || !valid() {
                return Err(Fault::Timeout);
            }
            self.power.write(backup, side, v)?;
        }
        if self.power.active()? != active || !valid() {
            return Err(Fault::Timeout);
        }
        if active == backup.scheme {
            self.power.activate(&backup.scheme)?;
        }
        if !valid() || self.power.active()? != active {
            return Err(Fault::Timeout);
        }
        if self.power.read(&backup.scheme, backup.setting)? != values {
            return Err(Fault::Mismatch);
        }
        Ok(())
    }
    fn restore(&mut self, backup: &Backup, valid: &dyn Fn() -> bool) -> Result<()> {
        let before = self.power.read(&backup.scheme, backup.setting)?;
        if self.store.load()?.as_ref() != Some(backup) || !valid() {
            return Err(Fault::Busy);
        }
        if before != backup.original {
            self.apply(backup, backup.original, false, valid)?;
        } else if self.power.active()? == backup.scheme {
            // A prior attempt may have written both indices but failed to activate.
            if !valid() {
                return Err(Fault::Timeout);
            }
            self.power.activate(&backup.scheme)?;
        }
        if !valid() || self.power.read(&backup.scheme, backup.setting)? != backup.original {
            return Err(Fault::Mismatch);
        }
        self.store.remove(backup)
    }
    pub fn set(&mut self, enabled: bool, valid: &dyn Fn() -> bool) -> Result<()> {
        self.availability = AvailabilityCache::default();
        if !valid() {
            return Err(Fault::Busy);
        }
        match (enabled, self.store.load()?) {
            (false, None) => Ok(()),
            (false, Some(backup)) => self.restore(&backup, valid),
            (true, Some(backup)) => {
                if self.power.active()? == backup.scheme
                    && self.power.read(&backup.scheme, backup.setting)? == backup.setting.target()
                {
                    Ok(())
                } else {
                    Err(Fault::Mismatch)
                }
            }
            (true, None) => {
                let backup = probe(&self.power, &self.power.active()?)?;
                if !valid()
                    || self.power.active()? != backup.scheme
                    || self.power.read(&backup.scheme, backup.setting)? != backup.original
                {
                    return Err(Fault::Busy);
                }
                self.store.save(&backup)?;
                if self.store.load()?.as_ref() != Some(&backup) {
                    return Err(Fault::Backup);
                }
                // Recheck after flush. If external state moved, no setter ran.
                if !valid()
                    || self.power.active()? != backup.scheme
                    || self.power.read(&backup.scheme, backup.setting)? != backup.original
                {
                    self.store.remove(&backup)?;
                    return Err(Fault::Busy);
                }
                if let Err(error) = self.apply(&backup, backup.setting.target(), true, valid) {
                    // This is a compensating restore of the original pair only.
                    // Never replay an enable, even when compensation fails.
                    if !valid() || self.restore(&backup, valid).is_err() {
                        return Err(Fault::Rollback);
                    }
                    return Err(error);
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
#[path = "daily_tests.rs"]
pub(crate) mod tests;
