use crate::{
    automation::{Decision, Lifetime, Simulation},
    cooling::{self, Target},
    cpu,
    policy::{CpuSettings, Domain, PolicyStore, PowerSource, Resolved, ResolvedCooling},
};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const CONTRACT_VERSION: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    NotManualSelection,
    PinnedPreviewOnly,
    TimedPreviewOnly,
    NonAcSource(PowerSource),
    MissingSnapshot,
    StaleOrUnsavedSelection,
    DynamicBoostForbidden,
    MissingPlatformProfile,
    MissingExplicitCooling,
    InvalidCoolingTarget,
    MissingCpuSettings,
    InvalidCpuSettings,
    NegativeCoForbidden,
    WarningsPresent,
    GpuManagedForbidden,
    DisplayManagedForbidden,
    UnsupportedRequiredDomain(Domain),
    IncompatibleCpuFrequency,
    UnrestorableCpuLimits,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::NotManualSelection => "select a workload manually until the power source changes",
            Self::PinnedPreviewOnly => {
                "pinned selections are preview only; choose Until source change"
            }
            Self::TimedPreviewOnly => {
                "timed selections are preview only; choose Until source change"
            }
            Self::NonAcSource(_) => "coordinated execution requires conventional AC power",
            Self::MissingSnapshot => "no resolved workload snapshot",
            Self::StaleOrUnsavedSelection => "select the current saved AC workload again",
            Self::DynamicBoostForbidden => "Dynamic Boost trials cannot run as part of a workload",
            Self::MissingPlatformProfile => "the workload must set a platform profile",
            Self::MissingExplicitCooling => "the workload must set factory or custom cooling",
            Self::InvalidCoolingTarget => "invalid cooling target or zero-duty custom curve",
            Self::MissingCpuSettings => "the workload must set explicit CPU settings",
            Self::InvalidCpuSettings => "invalid CPU power or temperature bounds",
            Self::NegativeCoForbidden => {
                "negative Curve Optimizer offsets are excluded from coordinated execution"
            }
            Self::WarningsPresent => "workload resolution warnings prevent coordinated execution",
            Self::GpuManagedForbidden => "coordinated execution requires unmanaged GPU settings",
            Self::DisplayManagedForbidden => {
                "coordinated execution requires unmanaged display settings"
            }
            Self::UnsupportedRequiredDomain(_) => {
                "only platform, cooling and CPU may be required domains"
            }
            Self::IncompatibleCpuFrequency => {
                "CPU frequency policies must use powersave, static EPP and consistent boost"
            }
            Self::UnrestorableCpuLimits => "baseline CPU limits are outside restorable bounds",
        };
        f.write_str(message)
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub workload: String,
    pub revision: u64,
    pub source: PowerSource,
    pub cooling_before: cooling::State,
    pub cooling_target: Target,
    pub cooling_desired: cooling::State,
    pub cpu_before: cpu::Snapshot,
    pub cpu_target: cpu::Snapshot,
    pub cpu_settings: CpuSettings,
    pub increases_cpu_demand: bool,
}

impl Proposal {
    #[doc = include_str!("../docs/coordinated.md")]
    pub fn from_simulation(
        sim: &Simulation,
        cooling_before: cooling::State,
        cpu_before: &cpu::Snapshot,
    ) -> Result<Self, Error> {
        let workload = match &sim.decision {
            Decision::Manual { workload } => workload,
            Decision::Pinned { .. } => return Err(Error::PinnedPreviewOnly),
            _ => return Err(Error::NotManualSelection),
        };
        if sim.source != PowerSource::Ac {
            return Err(Error::NonAcSource(sim.source));
        }
        if matches!(sim.manual_lifetime, Some(Lifetime::UntilMs(_))) {
            return Err(Error::TimedPreviewOnly);
        }
        let work = sim.snapshot.as_ref().ok_or(Error::MissingSnapshot)?;
        if !matches!(
            sim.manual_lifetime,
            Some(Lifetime::UntilSourceChange(PowerSource::Ac))
        ) || sim.manual_expired
            || &work.workload_id != workload
            || work.source != PowerSource::Ac
            || work.store_revision == 0
        {
            return Err(Error::StaleOrUnsavedSelection);
        }
        Self::from_resolved(work, cooling_before, cpu_before)
    }

    fn from_resolved(
        work: &crate::policy::ResolvedWorkload,
        cooling_before: cooling::State,
        cpu_before: &cpu::Snapshot,
    ) -> Result<Self, Error> {
        if work.dynamic_boost_trial {
            return Err(Error::DynamicBoostForbidden);
        }
        if !matches!(work.platform, Resolved::Set(_)) {
            return Err(Error::MissingPlatformProfile);
        }
        if !matches!(
            work.cooling,
            ResolvedCooling::Factory | ResolvedCooling::Custom { .. }
        ) {
            return Err(Error::MissingExplicitCooling);
        }
        if !matches!(work.gpu, Resolved::Unmanaged) {
            return Err(Error::GpuManagedForbidden);
        }
        if !matches!(work.display_hz, Resolved::Unmanaged) {
            return Err(Error::DisplayManagedForbidden);
        }
        if let Some(&domain) = work
            .required
            .iter()
            .find(|d| !matches!(d, Domain::Platform | Domain::Cooling | Domain::Cpu))
        {
            return Err(Error::UnsupportedRequiredDomain(domain));
        }
        if !work.warnings.is_empty() {
            return Err(Error::WarningsPresent);
        }
        let Resolved::Set(cpu_settings) = work.cpu else {
            return Err(Error::MissingCpuSettings);
        };
        if !cpu_settings.valid() {
            return Err(Error::InvalidCpuSettings);
        }
        if cpu_settings.curve_optimizer_steps != 0 {
            return Err(Error::NegativeCoForbidden);
        }
        let cooling_target = Target::from_workload(work, cooling_before.profile)
            .ok_or(Error::MissingExplicitCooling)?;
        let cooling_desired = cooling_target
            .resolve(cooling_before)
            .ok_or(Error::InvalidCoolingTarget)?;
        if !cpu_before.limits.restorable() {
            return Err(Error::UnrestorableCpuLimits);
        }
        let cpu_target_freq = cpu_before
            .frequency
            .target(cpu_settings)
            .ok_or(Error::IncompatibleCpuFrequency)?;
        let cpu_target_limits = cpu::Limits::from(cpu_settings);
        let increases_cpu_demand = cpu_target_limits.stapm_w > cpu_before.limits.stapm_w
            || cpu_target_limits.slow_ppt_w > cpu_before.limits.slow_ppt_w
            || cpu_target_limits.fast_ppt_w > cpu_before.limits.fast_ppt_w
            || cpu_target_limits.tctl_c > cpu_before.limits.tctl_c
            || (!cpu_before.frequency.boost && cpu_target_freq.boost);
        Ok(Self {
            workload: work.workload_id.clone(),
            revision: work.store_revision,
            source: work.source,
            cooling_before,
            cooling_target,
            cooling_desired,
            cpu_before: cpu_before.clone(),
            cpu_target: cpu::Snapshot {
                frequency: cpu_target_freq,
                limits: cpu_target_limits,
            },
            cpu_settings,
            increases_cpu_demand,
        })
    }

    #[must_use]
    pub fn stale(&self, store: &PolicyStore) -> bool {
        if store.revision == 0 || store.revision != self.revision {
            return true;
        }
        let Some(workload) = store.workloads.get(&self.workload) else {
            return true;
        };
        let Ok(fresh) = store.resolve_workload(&self.workload, workload, self.source, false) else {
            return true;
        };
        Self::from_resolved(&fresh, self.cooling_before, &self.cpu_before).as_ref() != Ok(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Preflight,
    Platform,
    CoolingPair,
    CoolingGate,
    CpuDisableBoost,
    CpuClearCo,
    CpuPreferences,
    CpuLimits,
    CpuBoost,
    FinalRecheck,
}

impl Stage {
    pub const ORDER: [Self; 10] = [
        Self::Preflight,
        Self::Platform,
        Self::CoolingPair,
        Self::CoolingGate,
        Self::CpuDisableBoost,
        Self::CpuClearCo,
        Self::CpuPreferences,
        Self::CpuLimits,
        Self::CpuBoost,
        Self::FinalRecheck,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    Passed,
    SkippedUnchanged,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageRecord {
    pub stage: Stage,
    pub status: StageStatus,
    pub writes_issued: bool,
    pub recheck_passed: bool,
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    Simulated,
    LiveBlocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Applied,
    Refused,
    HaltedAfterWrite,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mutations {
    pub writes_issued: bool,
    pub cooling_mutated: bool,
    pub cpu_mutated: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verification {
    pub cooling_verified_before_cpu: bool,
    pub increases_cpu_demand: bool,
    pub recovery_required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub contract_version: u8,
    pub execution_mode: ExecutionMode,
    pub workload: String,
    pub revision: u64,
    pub source: PowerSource,
    pub outcome: Outcome,
    pub workload_applied: bool,
    pub mutations: Mutations,
    pub verification: Verification,
    pub co_acknowledged: Option<i8>,
    pub co_readback: Option<i8>,
    pub before_cooling: cooling::State,
    pub target_cooling: cooling::State,
    pub observed_cooling: Option<cooling::State>,
    pub before_cpu: cpu::Snapshot,
    pub target_cpu: cpu::Snapshot,
    pub observed_cpu: Option<cpu::Snapshot>,
    pub failed_stage: Option<Stage>,
    pub failure_reason: Option<String>,
    pub stages: Vec<StageRecord>,
}

impl Receipt {
    #[must_use]
    pub fn invariants_hold(&self) -> bool {
        let stages_monotonic = self
            .stages
            .windows(2)
            .all(|pair| pair[0].stage < pair[1].stage);
        let outcome_flags = match self.outcome {
            Outcome::Applied => {
                self.workload_applied
                    && !self.verification.recovery_required
                    && self.verification.cooling_verified_before_cpu
                    && self.failed_stage.is_none()
                    && self.failure_reason.is_none()
                    && self.stages.last().is_some_and(|s| {
                        s.stage == Stage::FinalRecheck && s.status == StageStatus::Passed
                    })
            }
            Outcome::Refused => {
                !self.workload_applied
                    && !self.verification.recovery_required
                    && !self.mutations.writes_issued
                    && !self.mutations.cooling_mutated
                    && !self.mutations.cpu_mutated
                    && self.failed_stage == Some(Stage::Preflight)
                    && self.failure_reason.is_some()
            }
            Outcome::HaltedAfterWrite => {
                !self.workload_applied
                    && self.verification.recovery_required
                    && self.mutations.writes_issued
                    && self.failed_stage.is_some()
                    && self.failure_reason.is_some()
            }
        };
        let write_consistency = self.mutations.writes_issued
            == (self.mutations.cooling_mutated || self.mutations.cpu_mutated)
            && (!self.mutations.cpu_mutated || self.verification.cooling_verified_before_cpu);
        self.contract_version == CONTRACT_VERSION
            && self.co_readback.is_none()
            && self.co_acknowledged.is_none_or(|steps| steps == 0)
            && stages_monotonic
            && outcome_flags
            && write_consistency
    }
}

#[cfg(test)]
mod tests;
