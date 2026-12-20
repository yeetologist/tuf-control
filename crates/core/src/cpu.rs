use crate::{
    cooling::{State, Target},
    policy::{CpuSettings, Epp, PowerSource, Resolved, ResolvedWorkload},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub stapm_w: u16,
    pub slow_ppt_w: u16,
    pub fast_ppt_w: u16,
    pub tctl_c: u8,
}

impl From<CpuSettings> for Limits {
    fn from(value: CpuSettings) -> Self {
        Self {
            stapm_w: value.sustained_power_w,
            slow_ppt_w: value.slow_ppt_w,
            fast_ppt_w: value.fast_ppt_w,
            tctl_c: value.temperature_limit_c,
        }
    }
}

impl Limits {
    #[must_use]
    pub fn restorable(self) -> bool {
        (10..=80).contains(&self.stapm_w)
            && self.stapm_w <= self.slow_ppt_w
            && self.slow_ppt_w <= self.fast_ppt_w
            && self.fast_ppt_w <= 80
            && (70..=95).contains(&self.tctl_c)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub driver: String,
    pub governor: String,
    pub epp: String,
    pub available: Vec<String>,
    pub boost: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frequency {
    pub boost: bool,
    pub policies: Vec<Policy>,
}

impl Frequency {
    #[must_use]
    pub fn compatible(&self) -> bool {
        !self.policies.is_empty()
            && self.policies.iter().all(|p| {
                p.driver == "amd-pstate-epp"
                    && p.governor == "powersave"
                    && p.boost == self.boost
                    && matches!(
                        Epp::parse(&p.epp),
                        Some(
                            Epp::Power
                                | Epp::BalancePower
                                | Epp::BalancePerformance
                                | Epp::Performance
                        )
                    )
                    && p.available.contains(&p.epp)
            })
    }
    #[must_use]
    pub fn with_boost(&self, boost: bool) -> Self {
        let mut next = self.clone();
        next.boost = boost;
        for p in &mut next.policies {
            p.boost = boost;
        }
        next
    }
    #[must_use]
    pub fn target(&self, cpu: CpuSettings) -> Option<Self> {
        if !self.compatible() || !cpu.valid() {
            return None;
        }
        let epp = match cpu.epp {
            Epp::Power => "power",
            Epp::BalancePower => "balance_power",
            Epp::BalancePerformance => "balance_performance",
            Epp::Performance => "performance",
            Epp::Platform => return None,
        };
        let mut next = self.with_boost(cpu.boost);
        for p in &mut next.policies {
            if !p.available.iter().any(|v| v == epp) {
                return None;
            }
            epp.clone_into(&mut p.epp);
        }
        Some(next)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub frequency: Frequency,
    pub limits: Limits,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    pub id: String,
    pub revision: u64,
    pub source: PowerSource,
    pub cooling: State,
    pub frequency: Frequency,
    pub settings: CpuSettings,
}

impl Preview {
    #[must_use]
    pub fn resolve(work: &ResolvedWorkload, cooling: State, frequency: &Frequency) -> Option<Self> {
        let Resolved::Set(cpu) = work.cpu else {
            return None;
        };
        let target = Target::from_workload(work, cooling.profile)?;
        if work.source != PowerSource::Ac
            || target.resolve(cooling)? != cooling
            || !work.warnings.is_empty()
        {
            return None;
        }
        frequency.target(cpu)?;
        Some(Self {
            id: work.workload_id.clone(),
            revision: work.store_revision,
            source: work.source,
            cooling,
            frequency: frequency.clone(),
            settings: cpu,
        })
    }
}

#[test]
fn firmware_snapshot_does_not_widen_user_bounds() {
    let cpu = CpuSettings {
        sustained_power_w: 65,
        slow_ppt_w: 70,
        fast_ppt_w: 80,
        temperature_limit_c: 93,
        ..CpuSettings::default()
    };
    assert!(!cpu.valid());
    assert!(Limits::from(cpu).restorable());
    assert!(
        !Limits {
            tctl_c: 96,
            ..cpu.into()
        }
        .restorable()
    );
}
