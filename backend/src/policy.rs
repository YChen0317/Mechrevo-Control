//! Smart control is armed only by an authenticated policy change. A failed
//! demand cannot trigger a second setter until the demand has actually ended.
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Balanced,
    Performance,
}
impl Mode {
    pub fn parse(value: Option<&str>) -> Option<Self> {
        match value? {
            "balanced" => Some(Self::Balanced),
            "performance" => Some(Self::Performance),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }
    pub fn selector(self) -> u32 {
        match self {
            Self::Balanced => 1,
            Self::Performance => 3,
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Load {
    pub ac: Option<bool>,
    pub cpu: Option<f64>,
    pub watts: Option<f64>,
}

#[derive(Default, Debug)]
pub struct SmartPolicyEngine {
    last: Option<Instant>,
    ramp: u8,
    cool: u8,
    battery: u8,
    failures: u8,
    blocked: Option<Mode>,
}
impl SmartPolicyEngine {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn sample(
        &mut self,
        now: Instant,
        mode: Option<Mode>,
        on_battery: bool,
        load: Load,
    ) -> Option<Mode> {
        if self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(1800))
        {
            return None;
        }
        self.last = Some(now);
        let balanced = mode == Some(Mode::Balanced);
        let performance = mode == Some(Mode::Performance);
        let high = balanced
            && (load.ac == Some(true) || on_battery)
            && (load.cpu.is_some_and(|v| v >= 55.) || load.watts.is_some_and(|v| v >= 15.));
        let battery = performance && load.ac == Some(false) && !on_battery;
        // Same v1 semantics: with one available meter, require that meter
        // to be low. Two missing readings can never be an idle sample.
        let cool = performance
            && (load.cpu.is_some() || load.watts.is_some())
            && load.cpu.is_none_or(|v| v <= 25.)
            && load.watts.is_none_or(|v| v <= 9.);
        let consecutive = |n: u8, condition: bool| if condition { n.saturating_add(1) } else { 0 };
        self.ramp = consecutive(self.ramp, high);
        self.cool = consecutive(self.cool, cool);
        self.battery = consecutive(self.battery, battery);
        if let Some(blocked) = self.blocked {
            if mode.is_none()
                || match blocked {
                    Mode::Performance => {
                        high || (balanced && load.cpu.is_none() && load.watts.is_none())
                    }
                    Mode::Balanced => {
                        battery
                            || cool
                            || (performance && load.cpu.is_none() && load.watts.is_none())
                    }
                }
            {
                self.ramp = 0;
                self.cool = 0;
                self.battery = 0;
                return None;
            }
            self.blocked = None;
        }
        if self.ramp >= 5 {
            Some(Mode::Performance)
        } else if self.cool >= 12 || self.battery >= 3 {
            Some(Mode::Balanced)
        } else {
            None
        }
    }
    /// True stops the policy. A mismatch is counted once per independent
    /// demand, never once per readback poll, sample or transport retry.
    pub fn mismatch(&mut self, target: Mode) -> bool {
        self.ramp = 0;
        self.cool = 0;
        self.battery = 0;
        self.blocked = Some(target);
        self.failures = self.failures.saturating_add(1);
        self.failures >= 3
    }
}

pub fn sample_interval(active_subscribers: usize, smart: bool) -> Duration {
    Duration::from_millis(if active_subscribers != 0 || smart {
        2000
    } else {
        20000
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Mode::*;
    fn samples(mode: Mode, on: bool, loads: &[Load]) -> Vec<Option<Mode>> {
        let mut s = SmartPolicyEngine::default();
        let base = Instant::now();
        loads
            .iter()
            .enumerate()
            .map(|(i, l)| s.sample(base + Duration::from_secs(i as u64 * 2), Some(mode), on, *l))
            .collect()
    }
    #[test]
    fn adaptive_sampling() {
        for n in [0, 1, 2, 24] {
            for smart in [false, true] {
                assert_eq!(
                    sample_interval(n, smart).as_millis(),
                    if n > 0 || smart { 2000 } else { 20000 }
                );
            }
        }
    }
    #[test]
    fn dwell_and_invalid_clock() {
        let mut engine = SmartPolicyEngine::default();
        let t = Instant::now();
        for millis in [0, 1799, 1800, 3599, 3600, 3400, 5400, 7100, 7199, 7200] {
            let load = Load {
                ac: Some(true),
                cpu: Some(55.),
                watts: None,
            };
            assert_eq!(
                engine.sample(
                    t + Duration::from_millis(millis),
                    Some(Balanced),
                    false,
                    load
                ),
                (millis == 7200).then_some(Performance)
            );
        }
    }
    #[test]
    fn every_threshold_with_missing_and_zero_inputs() {
        for ac in [Some(true), Some(false), None] {
            for on in [true, false] {
                for cpu in [None, Some(0.), Some(25.), Some(25.1), Some(54.9), Some(55.)] {
                    for watts in [None, Some(0.), Some(9.), Some(9.1), Some(14.9), Some(15.)] {
                        let load = Load { ac, cpu, watts };
                        let ramp =
                            (ac == Some(true) || on) && (cpu >= Some(55.) || watts >= Some(15.));
                        let battery = ac == Some(false) && !on;
                        let idle = !(cpu.is_none() && watts.is_none())
                            && cpu <= Some(25.)
                            && watts <= Some(9.);
                        let up = samples(Balanced, on, &[load; 13]);
                        let down = samples(Performance, on, &[load; 13]);
                        assert_eq!(
                            up.iter().position(Option::is_some),
                            ramp.then_some(4),
                            "{load:?}"
                        );
                        assert_eq!(
                            down.iter().position(Option::is_some),
                            if battery { Some(2) } else { idle.then_some(11) },
                            "{load:?}"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn interrupted_sequences_restart_at_one() {
        for (mode, count, load) in [
            (
                Balanced,
                5,
                Load {
                    ac: Some(true),
                    cpu: None,
                    watts: Some(30.),
                },
            ),
            (
                Performance,
                12,
                Load {
                    ac: Some(true),
                    cpu: Some(0.),
                    watts: Some(0.),
                },
            ),
            (
                Performance,
                3,
                Load {
                    ac: Some(false),
                    cpu: Some(100.),
                    watts: None,
                },
            ),
        ] {
            for at in 0..count {
                let mut run = vec![load; at + count + 1];
                run[at] = Load::default();
                assert_eq!(
                    samples(mode, false, &run).iter().position(Option::is_some),
                    Some(at + count)
                );
            }
        }
    }
    #[test]
    fn mismatch_latch_prevents_automatic_replay() {
        let mut engine = SmartPolicyEngine::default();
        let mut t = Instant::now();
        let strong = Load {
            cpu: Some(80.),
            ac: Some(true),
            watts: None,
        };
        let mut step = |s: &mut SmartPolicyEngine, load| {
            t += Duration::from_secs(2);
            s.sample(t, Some(Balanced), false, load)
        };
        for failure in 1..=3 {
            for _ in 0..4 {
                assert_eq!(step(&mut engine, strong), None);
            }
            assert_eq!(step(&mut engine, strong), Some(Performance));
            assert_eq!(engine.mismatch(Performance), failure == 3);
            assert_eq!(step(&mut engine, Load::default()), None);
            for _ in 0..500 {
                assert_eq!(step(&mut engine, strong), None);
            }
            assert_eq!(
                step(
                    &mut engine,
                    Load {
                        cpu: Some(10.),
                        ..strong
                    }
                ),
                None
            );
        }
        engine.reset();
        assert!(!engine.mismatch(Balanced));
    }
    #[test]
    fn unknown_mode_breaks_consecutive_demand() {
        let mut e = SmartPolicyEngine::default();
        let l = Load {
            ac: Some(true),
            cpu: Some(100.),
            watts: None,
        };
        let t = Instant::now();
        for n in 0..=9 {
            assert_eq!(
                e.sample(
                    t + Duration::from_secs(2 * n),
                    (n != 4).then_some(Balanced),
                    false,
                    l
                ),
                (n == 9).then_some(Performance)
            );
        }
    }
}
