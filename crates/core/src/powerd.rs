use crate::{
    cooling::State,
    cpu::Frequency,
    policy::{PlatformProfile, PowerSource, Resolved, ResolvedWorkload},
};
use serde::{Deserialize, Serialize};

pub const SECONDS: u64 = 15;
pub const SESSION_SECONDS: u64 = 3600;
#[must_use]
pub fn managed_unit(name: &str) -> bool {
    name.starts_with("tuf-powerd@") || name.starts_with("tuf-powerd-session@")
}

pub const DEFAULT_MW: u32 = 55_000;
pub const MAX_MW: u32 = 95_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    pub boot: String,
    pub address: String,
    pub adapter_inode: u64,
    pub supergfx_owner: String,
    pub cooling: State,
    pub frequency: Frequency,
    pub bounds_khz: Vec<(u32, u32)>,
    pub sequence: u64,
    pub workload: Option<(String, u64)>,
}
impl Preview {
    #[must_use]
    pub fn valid(&self) -> bool {
        !self.boot.is_empty()
            && self.adapter_inode > 0
            && !self.address.is_empty()
            && !self.supergfx_owner.is_empty()
            && self.cooling.profile == PlatformProfile::Balanced
            && self.cooling == self.cooling.factory()
            && self.frequency.policies.len() == 16
            && self.frequency.compatible()
            && self.frequency.boost
            && self.bounds_khz.len() == 16
            && self.bounds_khz.iter().all(|&(lo, hi)| lo > 0 && lo <= hi)
    }
}

#[must_use]
pub fn eligible(work: &ResolvedWorkload) -> bool {
    work.source == PowerSource::Ac
        && work.dynamic_boost_trial
        && matches!(work.gpu, Resolved::Preserve | Resolved::Unmanaged)
        && matches!(
            work.platform,
            Resolved::Preserve | Resolved::Unmanaged | Resolved::Set(PlatformProfile::Balanced)
        )
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Reading {
    pub default_limit_mw: u32,
    pub enforced_limit_mw: u32,
    pub driver_limit_mw: Option<u32>,
    pub temperature_c: u32,
    pub draw_mw: u32,
    pub busy_percent: u32,
}
impl Reading {
    #[must_use]
    pub fn baseline(self) -> bool {
        self.restored() && self.idle()
    }
    #[must_use]
    pub fn idle(self) -> bool {
        (10..61).contains(&self.temperature_c)
            && (1..24_000).contains(&self.draw_mw)
            && self.busy_percent < 70
    }
    #[must_use]
    pub fn restored(self) -> bool {
        self.default_limit_mw == DEFAULT_MW
            && self.enforced_limit_mw == DEFAULT_MW
            && self.driver_limit_mw.is_none()
    }
    #[must_use]
    pub fn safe(self) -> bool {
        self.default_limit_mw == DEFAULT_MW
            && self.driver_limit_mw.is_none()
            && (DEFAULT_MW..=MAX_MW).contains(&self.enforced_limit_mw)
            && (10..76).contains(&self.temperature_c)
            && (1..102_000).contains(&self.draw_mw)
            && self.busy_percent <= 100
    }
}

#[test]
fn dynamic_ceiling_is_not_a_requested_target() {
    let mut r = Reading {
        default_limit_mw: DEFAULT_MW,
        enforced_limit_mw: DEFAULT_MW,
        driver_limit_mw: None,
        temperature_c: 50,
        draw_mw: 13_000,
        busy_percent: 20,
    };
    assert!(r.baseline());
    for n in [82_206, 89_083, 90_657, 92_018, 95_000] {
        r.enforced_limit_mw = n;
        assert!(r.safe() && !r.restored());
    }
    for n in [0, 54_999, 95_001, 140_000] {
        r.enforced_limit_mw = n;
        assert!(!r.safe());
    }
    r.enforced_limit_mw = DEFAULT_MW;
    r.driver_limit_mw = Some(DEFAULT_MW);
    assert!(!r.baseline() && !r.safe());
    r.driver_limit_mw = None;
    r.temperature_c = 76;
    assert!(!r.safe());
}
