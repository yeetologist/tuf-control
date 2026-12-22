use crate::render::Sample;
use serde::{Deserialize, Serialize};

pub const FIXTURE: &str = "filaments-v1";
pub const ADDRESS: &str = "0000:01:00.0";
pub const GAP_MS: u64 = 1200;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Quick,
    BoostQuick,
    Standard,
    Stress5,
    Stress15,
    Stress30,
    Stress60,
}

impl Mode {
    pub const FACTORY: [Self; 6] = [
        Self::Quick,
        Self::Standard,
        Self::Stress5,
        Self::Stress15,
        Self::Stress30,
        Self::Stress60,
    ];

    pub const ALL: [Self; 7] = [
        Self::Quick,
        Self::BoostQuick,
        Self::Standard,
        Self::Stress5,
        Self::Stress15,
        Self::Stress30,
        Self::Stress60,
    ];

    #[must_use]
    pub const fn seconds(self) -> u64 {
        match self {
            Self::Quick | Self::BoostQuick => 5,
            Self::Standard => 60,
            Self::Stress5 => 300,
            Self::Stress15 => 900,
            Self::Stress30 => 1800,
            Self::Stress60 => 3600,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Quick => "Quick · 5 s",
            Self::BoostQuick => "Quick + Dynamic Boost · 5 s",
            Self::Standard => "Standard · 60 s",
            Self::Stress5 => "Stress · 5 min",
            Self::Stress15 => "Stress · 15 min",
            Self::Stress30 => "Stress · 30 min",
            Self::Stress60 => "Stress · 60 min",
        }
    }

    #[must_use]
    pub fn fresh(self, start: u64, previous: u64, now: u64) -> bool {
        start <= previous
            && now.checked_sub(previous).is_some_and(|gap| gap < GAP_MS)
            && now.saturating_sub(start) < self.seconds() * 1000 + 3500
    }

    #[doc=include_str!("../../docs/gpu-benchmark.md")]
    pub fn validate(self, s: Sample, initial: bool) -> Result<(), &'static str> {
        if self == Self::BoostQuick {
            return if s.safe() && (!initial || s.ready()) {
                Ok(())
            } else {
                Err("Dynamic Boost lost or outside supervised render limits")
            };
        }
        if !s.gpu.restored() || !(1..102_000).contains(&s.gpu.draw_mw) || s.gpu.busy_percent > 100 {
            return Err("GPU power, utilization or factory 55 W limit outside baseline");
        }
        let (gpu_max, cpu_max) = if self == Self::Quick {
            (76, 86_000)
        } else {
            (88, 93_000)
        };
        if !(10..gpu_max).contains(&s.gpu.temperature_c) {
            return Err("GPU temperature outside test limits");
        }
        if !(10_000..cpu_max).contains(&s.tctl_mc) {
            return Err("CPU temperature outside test limits");
        }
        if !s.rpm.iter().all(|speed| (1001..8000).contains(speed)) {
            return Err("unsafe fan feedback");
        }
        if initial && (!s.gpu.idle() || s.tctl_mc >= 72_000) {
            return Err("wait for idle GPU and CPU thermal headroom");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::powerd::{DEFAULT_MW, Reading};
    #[test]
    fn no_boost_no_thermal_or_fan_drift() {
        let s = Sample {
            at_ms: 0,
            gpu: Reading {
                default_limit_mw: DEFAULT_MW,
                enforced_limit_mw: DEFAULT_MW,
                driver_limit_mw: None,
                temperature_c: 51,
                draw_mw: 15_000,
                busy_percent: 20,
            },
            tctl_mc: 50_000,
            rpm: [2600, 2400],
        };
        for mode in Mode::FACTORY {
            assert!(mode.validate(s, true).is_ok());
            let mut loaded = s;
            loaded.gpu.busy_percent = 100;
            assert!(mode.validate(loaded, true).is_err());
            assert!(mode.validate(loaded, false).is_ok());
            loaded.gpu.enforced_limit_mw += 1;
            assert!(mode.validate(loaded, false).is_err());
            loaded.gpu.enforced_limit_mw = DEFAULT_MW;
            loaded.gpu.temperature_c = 76;
            assert_eq!(mode.validate(loaded, false).is_ok(), mode != Mode::Quick);
            loaded.gpu.temperature_c = 87;
            loaded.tctl_mc = 92_999;
            assert_eq!(mode.validate(loaded, false).is_ok(), mode != Mode::Quick);
            loaded.gpu.temperature_c = 88;
            assert!(mode.validate(loaded, false).is_err());
            loaded.gpu.temperature_c = 75;
            loaded.tctl_mc = 93_000;
            assert!(mode.validate(loaded, false).is_err());
            loaded.tctl_mc = 50_000;
            loaded.rpm[1] = 0;
            assert!(mode.validate(loaded, false).is_err());
            assert!(mode.fresh(10, 220, 1419));
            assert!(!mode.fresh(10, 220, 1420));
            assert!(!mode.fresh(10, 220, 219));
            let end = 10 + mode.seconds() * 1000 + 3500;
            assert!(mode.fresh(10, end - 300, end - 1));
            assert!(!mode.fresh(10, end - 300, end));
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Observation {
    pub sample: Sample,
    pub graphics_mhz: u32,
    pub power_capped: bool,
}
