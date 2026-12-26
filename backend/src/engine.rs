//! Single-owner device transaction engine. It runs on the sampling thread,
//! including every native power-plan mutation and every firmware setter.
use crate::{
    daily::{DailySmooth, Power, Store},
    fault::{Fault, Result},
    json::Json,
    policy::{Load, Mode, SmartPolicyEngine},
    protocol::{Access, Command},
};
use std::time::{Duration, Instant};

pub trait Firmware {
    fn verified(&self) -> bool;
    fn mode(&self) -> Option<Mode>;
    fn set_once(&self, target: Mode, valid: &dyn Fn() -> bool);
    fn pause(&self, delay: Duration);
}
struct Observation {
    mode: Option<Mode>,
    error: Option<Fault>,
}
fn change(device: &impl Firmware, target: Mode, valid: &dyn Fn() -> bool) -> Observation {
    let failed = |error| Observation {
        mode: None,
        error: Some(error),
    };
    if !valid() || !device.verified() {
        return failed(Fault::Busy);
    }
    let Some(before) = device.mode() else {
        return failed(Fault::Unavailable);
    };
    if !valid() || !device.verified() {
        return failed(Fault::Busy);
    }
    if before == target {
        return Observation {
            mode: Some(before),
            error: None,
        };
    }
    // Exactly one setter. An error from the setter is not evidence that the
    // firmware ignored it. All three following attempts are GETs only.
    device.set_once(target, valid);
    let mut observed = None;
    for attempt in 0..3 {
        if attempt > 0 {
            device.pause(Duration::from_millis(250));
        }
        if !valid() {
            return failed(Fault::Timeout);
        }
        let read = device.mode();
        if !valid() {
            return failed(Fault::Timeout);
        }
        if read.is_some() {
            observed = read;
        }
        if read == Some(target) {
            return Observation {
                mode: read,
                error: None,
            };
        }
    }
    Observation {
        mode: observed,
        error: Some(if observed.is_some() {
            Fault::Mismatch
        } else {
            Fault::Timeout
        }),
    }
}

pub struct Engine<P, S> {
    pub daily: DailySmooth<P, S>,
    pub smart: bool,
    battery: bool,
    steps: SmartPolicyEngine,
    policy_error: Option<&'static str>,
}
impl<P: Power, S: Store> Engine<P, S> {
    pub fn new(daily: DailySmooth<P, S>) -> Self {
        Self {
            daily,
            smart: false,
            battery: false,
            steps: SmartPolicyEngine::default(),
            policy_error: None,
        }
    }
    pub fn new_generation(&mut self) {
        self.steps.reset()
    }
    fn manual(&mut self, reason: Option<&'static str>) {
        self.smart = false;
        self.steps.reset();
        self.policy_error = reason;
    }
    fn policy(&self) -> &'static str {
        if self.smart { "smart" } else { "manual" }
    }
    pub fn update(&mut self, row: &mut Json, generation: u64, verified: bool) -> bool {
        let (daily, available) = self.daily.status(generation, verified);
        row.set("policy", self.policy());
        row.set("smartOnBattery", self.battery);
        row.set("dailySmooth", daily);
        if let Some(reason) = self.policy_error {
            row.set("modeError", reason)
        }
        available
    }
    fn observe(row: &mut Json, answer: &Observation) {
        row.set("mode", answer.mode.map(Mode::name));
        row.set("modeError", answer.error.map(Fault::message));
    }
    pub fn execute(
        &mut self,
        cmd: Command,
        mut access: Access,
        row: &mut Json,
        device: &impl Firmware,
        valid: &dyn Fn() -> bool,
    ) -> Result<Json> {
        access.verified &= device.verified();
        access.authorize(cmd, row)?;
        // Only a restore can pass authorization without verified firmware.
        // Recheck the protected record before trusting a queued snapshot.
        if !access.verified && self.daily.store.load()?.is_none() {
            return Err(Fault::Unavailable);
        }
        if !valid() {
            return Err(Fault::Busy);
        }
        match cmd {
            Command::Mode(target) => {
                self.manual(None);
                self.daily.set(false, valid)?;
                let answer = change(device, target, valid);
                Self::observe(row, &answer);
                if let Some(e) = answer.error {
                    return Err(e);
                }
                Ok(Json::object([("mode", target.name().into())]))
            }
            Command::Policy { smart, battery } => {
                let mode = device.mode().ok_or(Fault::Unavailable)?;
                if !valid() || !device.verified() {
                    return Err(Fault::Busy);
                }
                self.daily.set(false, valid)?;
                if !valid() || !device.verified() {
                    return Err(Fault::Timeout);
                }
                self.steps.reset();
                self.policy_error = None;
                self.smart = smart;
                self.battery = battery;
                row.set("mode", mode.name());
                row.set("modeError", Json::Null);
                Ok(Json::object([
                    ("policy", self.policy().into()),
                    ("smartOnBattery", battery.into()),
                    ("mode", mode.name().into()),
                ]))
            }
            Command::Daily(enabled) => {
                if enabled {
                    self.manual(None)
                }
                self.daily.set(enabled, valid)?;
                if !valid() {
                    return Err(Fault::Timeout);
                }
                if self.daily.store.load()?.is_some() != enabled {
                    return Err(Fault::Mismatch);
                }
                Ok(Json::object([("dailySmooth", enabled.into())]))
            }
        }
    }
    pub fn sample(
        &mut self,
        row: &mut Json,
        device: &impl Firmware,
        now: Instant,
        valid: &dyn Fn() -> bool,
    ) {
        if !self.smart {
            return;
        }
        if !device.verified() || !matches!(self.daily.store.load(), Ok(None)) {
            self.manual(Some("Smart stopped: device or backup state unavailable"));
            return;
        }
        let load = Load {
            ac: row.get("ac").bool(),
            cpu: row.get("cpuPercent").number(),
            watts: row.get("packageW").number(),
        };
        let mode = Mode::parse(row.get("mode").text());
        let Some(target) = self.steps.sample(now, mode, self.battery, load) else {
            return;
        };
        let answer = change(device, target, valid);
        Self::observe(row, &answer);
        match answer.error {
            None => {
                self.steps.reset();
                self.policy_error = None
            }
            Some(Fault::Mismatch) => {
                self.policy_error = Some("Smart demand did not match firmware readback");
                if self.steps.mismatch(target) {
                    self.manual(Some(
                        "Smart stopped after three firmware readback mismatches",
                    ))
                }
            }
            _ => self.manual(Some(
                "Smart stopped because the firmware outcome is unknown",
            )),
        }
    }
}
#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
