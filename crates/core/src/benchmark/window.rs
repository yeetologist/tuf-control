use serde::Serialize;

pub const SAMPLES: usize = 5;
pub const INTERVAL_MS: u64 = 250;

#[derive(Clone, Copy)]
pub struct Reading {
    pub at_ms: u64,
    pub tctl_mc: i32,
    pub fan_rpm: [Option<u32>; 2],
    pub package_meter_available: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Window {
    pub samples: usize,
    pub elapsed_ms: u64,
    pub min_mc: u32,
    pub peak_mc: u32,
    pub min_rpm: [u32; 2],
    pub package_meter_available: bool,
}

impl Reading {
    #[doc = include_str!("../../docs/benchmark-window.md")]
    pub fn validate(self) -> Result<[u32; 2], &'static str> {
        if self.tctl_mc <= 0 {
            return Err("invalid CPU temperature");
        }
        if self.tctl_mc >= super::CUTOFF_MC.cast_signed() {
            return Err("CPU temperature reached 92 °C cutoff");
        }
        match self.fan_rpm {
            [Some(cpu), Some(gpu)] if cpu > 0 && gpu > 0 => Ok([cpu, gpu]),
            _ => Err("both fans must report rotation"),
        }
    }
}

impl Window {
    #[doc = include_str!("../../docs/benchmark-window.md")]
    pub fn check_start(&self, temperature: u32) -> Result<(), &'static str> {
        if self.peak_mc.max(temperature) - self.min_mc.min(temperature) > super::START_SPAN_MC {
            return Err("CPU temperature span exceeds 3 °C");
        }
        Ok(())
    }

    #[doc = include_str!("../../docs/benchmark-window.md")]
    pub fn collect<E: From<&'static str>>(
        mut sample: impl FnMut() -> Result<Reading, E>,
    ) -> Result<Self, E> {
        let mut result = Self {
            samples: SAMPLES,
            elapsed_ms: 0,
            min_mc: u32::MAX,
            peak_mc: 0,
            min_rpm: [u32::MAX; 2],
            package_meter_available: true,
        };
        let mut previous = None;
        for _ in 0..SAMPLES {
            let current = sample()?;
            let speeds = current.validate()?;
            if let Some(last) = previous {
                let gap = current
                    .at_ms
                    .checked_sub(last)
                    .ok_or("CPU observation clock reversed")?;
                if !(INTERVAL_MS..=2 * INTERVAL_MS).contains(&gap) {
                    return Err("CPU observation interval outside 250–500 ms".into());
                }
                result.elapsed_ms += gap;
            }
            previous = Some(current.at_ms);
            let mc = current.tctl_mc.unsigned_abs();
            result.check_start(mc)?;
            result.min_mc = result.min_mc.min(mc);
            result.peak_mc = result.peak_mc.max(mc);
            for (minimum, rpm) in result.min_rpm.iter_mut().zip(speeds) {
                *minimum = (*minimum).min(rpm);
            }
            result.package_meter_available &= current.package_meter_available;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn readings() -> [Reading; SAMPLES] {
        [0, 250, 500, 750, 1250].map(|at_ms| Reading {
            at_ms,
            tctl_mc: 45_000,
            fan_rpm: [Some(2700), Some(2900)],
            package_meter_available: true,
        })
    }

    fn collect(data: [Reading; SAMPLES]) -> Result<Window, &'static str> {
        let mut samples = data.into_iter();
        Window::collect(|| samples.next().ok_or("incomplete"))
    }

    #[test]
    fn extrema_include_interior_samples_and_meter_loss() {
        let mut data = readings();
        data[1].tctl_mc = 44_000;
        data[2].tctl_mc = 47_000;
        data[2].fan_rpm[0] = Some(2100);
        data[3].fan_rpm[1] = Some(2200);
        data[1].package_meter_available = false;
        let result = collect(data).unwrap();
        assert_eq!(result.elapsed_ms, 1250);
        assert_eq!((result.min_mc, result.peak_mc), (44_000, 47_000));
        assert_eq!(result.min_rpm, [2100, 2200]);
        assert!(!result.package_meter_available);
        data[2].tctl_mc += 1;
        assert!(collect(data).is_err());
    }

    #[test]
    fn rejects_stale_late_and_reversed_clock_or_partial_samples() {
        for at_ms in [249, 250, 499, 751, u64::MAX] {
            let mut data = readings();
            data[2].at_ms = at_ms;
            assert!(collect(data).is_err());
        }
        let mut partial = readings().into_iter().take(4);
        assert_eq!(
            Window::collect(|| partial.next().ok_or("cancelled")).unwrap_err(),
            "cancelled"
        );
    }

    #[test]
    fn cutoff_and_lost_rotation_abort_without_another_sample() {
        let mut bad = readings()[0];
        for (temp, fan) in [
            (0, Some(1)),
            (-1, Some(1)),
            (92_000, Some(1)),
            (45_000, None),
            (45_000, Some(0)),
        ] {
            bad.tctl_mc = temp;
            bad.fan_rpm[1] = fan;
            let mut n = 0;
            assert!(
                Window::collect(|| {
                    n += 1;
                    Ok::<_, &'static str>(bad)
                })
                .is_err()
            );
            assert_eq!(n, 1);
        }
    }
}
