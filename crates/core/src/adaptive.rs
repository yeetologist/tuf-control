pub mod gate;
pub mod replay;
pub mod trial;

use crate::{
    graphics::Mode,
    policy::{CpuSettings, PlatformProfile, PowerSource},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_EVIDENCE_AGE_MS: u64 = 7 * 24 * 60 * 60 * 1_000;
pub const MIN_TRIAL_DURATION_MS: u64 = 1_000;
pub const MAX_TRIAL_DURATION_MS: u64 = 300_000;
pub const MIN_STEP_INTERVAL_MS: u64 = 5_000;
pub const MIN_SENSOR_AGE_MS: u64 = 250;
pub const MAX_SENSOR_AGE_MS: u64 = 2_000;
pub const MAX_TRIAL_STEPS: u8 = 12;
pub const MIN_STEP_W: u16 = 1;
pub const MAX_STEP_W: u16 = 5;
pub const THERMAL_CUTOFF_MC: u32 = 92_000;
pub const MIN_TARGET_TEMP_C: u8 = 60;
pub const MAX_TARGET_TEMP_C: u8 = 85;
pub const HYSTERESIS_MC: u32 = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrialControl {
    SustainedPowerLimit,
    CurveOptimizer,
    CpuBoost,
    DynamicBoost,
    GpuVoltageFrequency,
    FanCurve,
    MuxSwitch,
    PlatformProfile,
}

impl TrialControl {
    #[must_use]
    pub const fn supported_offline(self) -> bool {
        matches!(self, Self::SustainedPowerLimit)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Prerequisite {
    FixedPolicyAbVerified,
    CpuFaultRecoveryVerified,
    CoolingSettlingVerified,
    ExclusiveOwnershipVerified,
    QuarantineClear,
}

impl Prerequisite {
    pub const ALL: [Self; 5] = [
        Self::FixedPolicyAbVerified,
        Self::CpuFaultRecoveryVerified,
        Self::CoolingSettlingVerified,
        Self::ExclusiveOwnershipVerified,
        Self::QuarantineClear,
    ];
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrerequisiteStatus {
    pub proven: BTreeSet<Prerequisite>,
}

impl PrerequisiteStatus {
    #[must_use]
    pub fn current_fa507ui() -> Self {
        Self {
            proven: BTreeSet::from([Prerequisite::QuarantineClear]),
        }
    }

    #[must_use]
    pub fn missing(&self) -> Vec<Prerequisite> {
        Prerequisite::ALL
            .into_iter()
            .filter(|req| !self.proven.contains(req))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedContext {
    pub machine: String,
    pub bios: String,
    pub kernel: String,
    pub gpu_driver: String,
    pub source: PowerSource,
    pub platform: PlatformProfile,
    pub gpu_mode: Mode,
    pub cooling: String,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrialBounds {
    pub min_power_w: u16,
    pub max_power_w: u16,
    pub step_w: u16,
    pub target_temp_c: u8,
    pub max_temp_c: u8,
    pub max_duration_ms: u64,
    pub max_steps: u8,
    pub cooldown_between_steps_ms: u64,
    pub sensor_max_age_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrialSpec {
    pub opt_in: bool,
    pub workload: String,
    pub revision: u64,
    pub controls: Vec<TrialControl>,
    pub bounds: TrialBounds,
    pub max_evidence_age_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateBlocker {
    OptInRequired,
    MissingBaselineEvidence,
    UnverifiableRunOrderOrRestoration,
    InvalidBenchmarkEvidence(String),
    UnverifiablePolicies,
    PolicyCrossCheckFailed(String),
    StaleBaselineEvidence,
    StaleBaselineRevision,
    HardwareMismatch(String),
    UnsupportedPowerSource,
    EnvironmentMismatch(String),
    UnmatchedBaselinePolicy(String),
    UnprovenPrerequisite(Prerequisite),
    InvalidBounds(String),
    DemandEscalationRefused(String),
    UnsupportedControl(TrialControl),
    EmptyControlSet,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifiedBaseline {
    pub workload: String,
    pub revision: u64,
    pub baseline_cpu: CpuSettings,
    pub candidate_cpu: CpuSettings,
    pub context: ObservedContext,
    pub captured_at_ms: u64,
    pub repetitions: usize,
    pub bounds: TrialBounds,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum GateVerdict {
    Eligible { baseline: Box<VerifiedBaseline> },
    Unavailable { blockers: Vec<GateBlocker> },
}

impl GateVerdict {
    #[must_use]
    pub const fn is_eligible(&self) -> bool {
        matches!(self, Self::Eligible { .. })
    }
}

#[cfg(test)]
mod gate_tests;
#[cfg(test)]
mod trial_tests;
