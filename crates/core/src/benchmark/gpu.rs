use crate::render::Sample;

pub const FIXTURE: &str = "filaments-v1";
pub const ADDRESS: &str = "0000:01:00.0";
pub const DURATION_MS: u64 = 5000;
pub const GAP_MS: u64 = 1200;
pub const DEADLINE_MS: u64 = 8500;

#[doc=include_str!("../../docs/gpu-benchmark.md")]
pub fn validate(s: Sample, initial: bool) -> Result<(), &'static str> {
    if !s.gpu.restored() || !s.gpu.safe() {
        return Err("GPU temperature, power or factory 55 W limit outside baseline");
    }
    if !s.rpm.iter().all(|speed| (1001..8000).contains(speed))
        || !(10_000..86_000).contains(&s.tctl_mc)
    {
        return Err("unsafe CPU temperature or fan feedback");
    }
    if initial && (!s.gpu.idle() || s.tctl_mc >= 72_000) {
        return Err("wait for idle GPU and CPU thermal headroom");
    }
    Ok(())
}

#[must_use]
pub fn fresh(start: u64, previous: u64, now: u64) -> bool {
    start <= previous
        && now.checked_sub(previous).is_some_and(|gap| gap < GAP_MS)
        && now.saturating_sub(start) < DEADLINE_MS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::powerd::{DEFAULT_MW, Reading};
    #[test]
    fn no_boost_no_thermal_or_fan_drift() {
        let mut s = Sample {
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
        assert!(validate(s, true).is_ok());
        s.gpu.busy_percent = 100;
        assert!(validate(s, true).is_err());
        assert!(validate(s, false).is_ok());
        s.gpu.enforced_limit_mw += 1;
        assert!(validate(s, false).is_err());
        s.gpu.enforced_limit_mw = DEFAULT_MW;
        s.gpu.temperature_c = 76;
        assert!(validate(s, false).is_err());
        s.gpu.temperature_c = 75;
        s.rpm[1] = 0;
        assert!(validate(s, false).is_err());
        assert!(fresh(10, 220, 1419));
        assert!(!fresh(10, 220, 1420));
        assert!(!fresh(10, 220, 219));
        assert!(!fresh(10, 8200, 8510));
    }
}
