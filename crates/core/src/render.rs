use crate::powerd::{DEFAULT_MW, Reading};
use serde::{Deserialize, Serialize};

pub const LEASE_MS: u64 = 1500;
pub const MAX_MS: u64 = 8500;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub at_ms: u64,
    pub gpu: Reading,
    pub tctl_mc: i32,
    pub rpm: [u32; 2],
}
impl Sample {
    #[must_use]
    pub fn safe(self) -> bool {
        self.gpu.safe()
            && self.gpu.enforced_limit_mw > DEFAULT_MW
            && (10_000..86_000).contains(&self.tctl_mc)
            && self.rpm.iter().all(|r| (1001..8000).contains(r))
    }
    #[must_use]
    pub fn ready(self) -> bool {
        self.safe() && self.tctl_mc < 72_000 && self.gpu.idle()
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Render {
    pub samples: Vec<Sample>,
    pub client_completed: bool,
}
impl Render {
    fn valid_samples(&self) -> bool {
        self.samples.len() <= 48
            && self.samples.first().is_none_or(|s| s.ready())
            && self.samples.iter().all(|s| s.safe())
            && self.samples.windows(2).all(|p| {
                p[1].at_ms
                    .checked_sub(p[0].at_ms)
                    .is_some_and(|d| (1..LEASE_MS).contains(&d))
            })
    }
    #[must_use]
    pub fn valid(&self) -> bool {
        if self.client_completed {
            self.loaded()
        } else {
            self.valid_samples()
        }
    }
    pub fn renew(&mut self, sample: Sample) -> bool {
        if !self.live(sample.at_ms)
            || self.samples.len() >= 48
            || !sample.safe()
            || self
                .samples
                .last()
                .is_some_and(|last| last.at_ms == sample.at_ms)
        {
            return false;
        }
        self.samples.push(sample);
        true
    }
    #[must_use]
    pub fn live(&self, now: u64) -> bool {
        !self.client_completed
            && self
                .samples
                .first()
                .is_some_and(|s| now.saturating_sub(s.at_ms) < MAX_MS)
            && self
                .samples
                .last()
                .is_some_and(|s| now.checked_sub(s.at_ms).is_some_and(|d| d < LEASE_MS))
    }
    #[must_use]
    pub fn loaded(&self) -> bool {
        self.valid_samples()
            && self
                .samples
                .first()
                .zip(self.samples.last())
                .is_some_and(|(a, b)| (5000..MAX_MS).contains(&b.at_ms.saturating_sub(a.at_ms)))
            && self
                .samples
                .iter()
                .filter(|s| s.gpu.busy_percent >= 90 && s.gpu.draw_mw > DEFAULT_MW)
                .count()
                >= 3
    }
}

#[test]
fn load_requires_continuous_fresh_samples_and_measured_draw() {
    let mut s = Sample {
        at_ms: 100,
        gpu: Reading {
            default_limit_mw: DEFAULT_MW,
            enforced_limit_mw: 80000,
            driver_limit_mw: None,
            temperature_c: 50,
            draw_mw: 12000,
            busy_percent: 20,
        },
        tctl_mc: 55000,
        rpm: [2300, 2400],
    };
    let mut r = Render::default();
    r.samples.push(s);
    assert!(r.valid() && r.live(100) && r.live(1599));
    assert!(!r.renew(s));
    assert_eq!(r.samples, [s]);
    assert!(!r.live(99) && !r.live(1600));
    s.gpu.busy_percent = 100;
    for _ in 0..5 {
        s.at_ms += 1000;
        assert!(r.renew(s));
    }
    assert!(!r.loaded());
    for v in &mut r.samples[2..5] {
        v.gpu.draw_mw = 85000;
    }
    assert!(r.valid() && r.loaded());
    let mut duplicate = Render {
        samples: r.samples.clone(),
        client_completed: true,
    };
    for point in &mut duplicate.samples[2..5] {
        point.gpu.draw_mw = 12000;
    }
    duplicate.samples[3].gpu.draw_mw = 85000;
    duplicate.samples.insert(3, duplicate.samples[3]);
    duplicate.samples.insert(3, duplicate.samples[3]);
    assert!(!duplicate.loaded());
    assert!(!duplicate.valid());
    duplicate.client_completed = false;
    assert!(!duplicate.valid());
    r.client_completed = true;
    assert!(!r.live(5101));
    r.samples[2].at_ms += 500;
    assert!(!r.valid() && !r.loaded());
    s.gpu.enforced_limit_mw = DEFAULT_MW;
    assert!(!s.safe());
}
