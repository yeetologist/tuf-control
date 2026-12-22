mod decision;
mod executor;
#[cfg(test)]
mod tests;

pub use decision::{
    Blocker, CoolingAction, CpuAction, PlatformAction, RecoveryContext, RecoveryPlan,
    RecoveryVerdict, plan_recovery, would_raise_power,
};
pub use executor::{RecoveryBackend, TransactionStore, execute_recovery};

use crate::{cooling, cpu, policy::PowerSource};
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u8 = 1;

pub const ORDERED_STAGES: [TransactionStage; 5] = [
    TransactionStage::Baseline,
    TransactionStage::Platform,
    TransactionStage::Cooling,
    TransactionStage::Cpu,
    TransactionStage::Verification,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionStage {
    Baseline,
    Platform,
    Cooling,
    Cpu,
    Verification,
}

impl TransactionStage {
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Baseline => 0,
            Self::Platform => 1,
            Self::Cooling => 2,
            Self::Cpu => 3,
            Self::Verification => 4,
        }
    }

    #[must_use]
    pub const fn touches_hardware(self) -> bool {
        !matches!(self, Self::Baseline)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordPhase {
    Planned,
    InProgress,
    FullyVerified,
    Recovering,
    RolledBack,
    Reduced,
    Partial,
    Blocked,
    Incomplete,
}

impl RecordPhase {
    #[must_use]
    pub const fn blocks_automation(self) -> bool {
        !matches!(self, Self::FullyVerified | Self::RolledBack)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryStep {
    Cpu,
    Cooling,
    Platform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepOutcome {
    Untouched,
    VerifiedRestore,
    Reduced,
    FactoryFallback,
    Skipped,
    Blocked,
    Incomplete,
}

impl StepOutcome {
    #[must_use]
    pub const fn is_resolved(self) -> bool {
        matches!(
            self,
            Self::Untouched
                | Self::VerifiedRestore
                | Self::Reduced
                | Self::FactoryFallback
                | Self::Skipped
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainOutcomes {
    pub cpu: StepOutcome,
    pub cooling: StepOutcome,
    pub platform: StepOutcome,
}

impl Default for DomainOutcomes {
    fn default() -> Self {
        Self {
            cpu: StepOutcome::Untouched,
            cooling: StepOutcome::Untouched,
            platform: StepOutcome::Untouched,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceIdentity {
    pub hwmon: (u64, u64),
    #[serde(default)]
    pub parent_inode: Option<u64>,
}

impl DeviceIdentity {
    #[must_use]
    pub const fn matches(self, observed: Self) -> bool {
        match (self.parent_inode, observed.parent_inode) {
            (Some(a), Some(b)) => self.hwmon.1 == observed.hwmon.1 && a == b,
            _ => self.hwmon.0 == observed.hwmon.0 && self.hwmon.1 == observed.hwmon.1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainBaseline {
    pub cooling: cooling::State,
    pub inactive_cooling: cooling::State,
    pub cpu: cpu::Snapshot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainTarget {
    pub cooling: cooling::State,
    pub cpu: cpu::Snapshot,
    pub co_steps: i8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoolingJournalStage {
    Pending,
    Profile,
    Staging,
    Activating,
    Verified,
    Revalidated,
    RollingBack,
    RolledBack,
    FactoryFallback,
    Incomplete,
    Drifted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuJournalStage {
    Pending,
    DisablingBoost,
    ClearingCo,
    Preferences,
    Limits,
    Boost,
    Undervolt,
    Applied,
    Restored,
    Recovering,
    Reduced,
    Incomplete,
    DemandReduced,
    ReducedWithSnapshot,
    Drifted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoolingJournalSummary {
    pub boot_id: String,
    pub source: PowerSource,
    pub device: DeviceIdentity,
    pub stage: CoolingJournalStage,
    pub before: cooling::State,
    pub target: cooling::State,
    pub failure: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CpuJournalSummary {
    pub boot_id: String,
    pub source: PowerSource,
    pub cooling: cooling::State,
    pub stage: CpuJournalStage,
    pub before: cpu::Snapshot,
    pub target: cpu::Snapshot,
    pub co_steps: i8,
    pub co_locked: bool,
    pub failure: Option<String>,
    pub recovery_error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationError {
    UnsupportedSchema,
    MissingIdentity,
    UnsupportedSource,
    InvalidInactiveCooling,
    InvalidCurveOptimizer,
    InvalidStageSequence,
    InconsistentPhase,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransactionMeta {
    pub id: String,
    pub workload_id: String,
    pub store_revision: u64,
    pub boot_id: String,
    pub device: DeviceIdentity,
    pub wake_generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransactionRecord {
    pub schema_version: u8,
    pub id: String,
    pub workload_id: String,
    pub store_revision: u64,
    pub boot_id: String,
    pub source: PowerSource,
    pub device: DeviceIdentity,
    pub wake_generation: u64,
    pub baseline: DomainBaseline,
    pub target: DomainTarget,
    pub phase: RecordPhase,
    pub current_stage: TransactionStage,
    pub verified_stages: Vec<TransactionStage>,
    pub receipt_persisted: bool,
    pub recovery_stage: Option<RecoveryStep>,
    pub domain_outcomes: DomainOutcomes,
    pub co_locked: bool,
    pub failure: Option<String>,
    pub recovery_error: Option<String>,
}

impl TransactionRecord {
    #[must_use]
    pub fn planned(meta: TransactionMeta, baseline: DomainBaseline, target: DomainTarget) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: meta.id,
            workload_id: meta.workload_id,
            store_revision: meta.store_revision,
            boot_id: meta.boot_id,
            source: PowerSource::Ac,
            device: meta.device,
            wake_generation: meta.wake_generation,
            baseline,
            target,
            phase: RecordPhase::Planned,
            current_stage: TransactionStage::Baseline,
            verified_stages: vec![TransactionStage::Baseline],
            receipt_persisted: false,
            recovery_stage: None,
            domain_outcomes: DomainOutcomes::default(),
            co_locked: false,
            failure: None,
            recovery_error: None,
        }
    }

    #[doc = include_str!("../docs/recovery.md")]
    pub fn begin_stage(&mut self, stage: TransactionStage) -> Result<(), ValidationError> {
        if stage == TransactionStage::Baseline {
            return Err(ValidationError::InvalidStageSequence);
        }
        let expected_index = self.verified_stages.len();
        if stage.index() != expected_index {
            return Err(ValidationError::InvalidStageSequence);
        }
        self.phase = RecordPhase::InProgress;
        self.current_stage = stage;
        self.receipt_persisted = false;
        Ok(())
    }

    #[doc = include_str!("../docs/recovery.md")]
    pub fn verify_stage(&mut self, stage: TransactionStage) -> Result<(), ValidationError> {
        if self.current_stage != stage || self.verified_stages.len() != stage.index() {
            return Err(ValidationError::InvalidStageSequence);
        }
        self.verified_stages.push(stage);
        Ok(())
    }

    #[doc = include_str!("../docs/recovery.md")]
    pub fn persist_verified_receipt(&mut self) -> Result<(), ValidationError> {
        if self.verified_stages.as_slice() != ORDERED_STAGES.as_slice()
            || self.failure.is_some()
            || self.recovery_error.is_some()
        {
            return Err(ValidationError::InconsistentPhase);
        }
        self.phase = RecordPhase::FullyVerified;
        self.receipt_persisted = true;
        Ok(())
    }

    #[doc = include_str!("../docs/recovery.md")]
    pub fn validate(&self) -> Result<(), ValidationError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(ValidationError::UnsupportedSchema);
        }
        if self.id.is_empty() || self.workload_id.is_empty() || self.boot_id.is_empty() {
            return Err(ValidationError::MissingIdentity);
        }
        if self.source != PowerSource::Ac {
            return Err(ValidationError::UnsupportedSource);
        }
        if self.baseline.inactive_cooling != self.baseline.inactive_cooling.factory() {
            return Err(ValidationError::InvalidInactiveCooling);
        }
        if !(-30..=0).contains(&self.target.co_steps) || self.target.co_steps % 5 != 0 {
            return Err(ValidationError::InvalidCurveOptimizer);
        }
        if self.verified_stages.len() > ORDERED_STAGES.len()
            || self
                .verified_stages
                .iter()
                .zip(ORDERED_STAGES)
                .any(|(actual, expected)| *actual != expected)
        {
            return Err(ValidationError::InvalidStageSequence);
        }
        self.validate_phase()
    }

    fn validate_phase(&self) -> Result<(), ValidationError> {
        match self.phase {
            RecordPhase::FullyVerified => {
                if !self.receipt_persisted
                    || self.verified_stages.as_slice() != ORDERED_STAGES.as_slice()
                    || self.failure.is_some()
                    || self.recovery_error.is_some()
                    || self.recovery_stage.is_some()
                {
                    return Err(ValidationError::InconsistentPhase);
                }
            }
            RecordPhase::Recovering => {
                if self.recovery_stage.is_none() || self.receipt_persisted {
                    return Err(ValidationError::InconsistentPhase);
                }
            }
            RecordPhase::Reduced | RecordPhase::Incomplete => {
                if self.current_stage >= TransactionStage::Cpu && !self.co_locked {
                    return Err(ValidationError::InconsistentPhase);
                }
            }
            RecordPhase::Planned
            | RecordPhase::InProgress
            | RecordPhase::RolledBack
            | RecordPhase::Partial
            | RecordPhase::Blocked => {}
        }
        Ok(())
    }

    #[must_use]
    pub fn blocks_automation(&self, current_boot: &str) -> bool {
        if self.validate().is_err() {
            return true;
        }
        if self.phase.blocks_automation() {
            return true;
        }
        if self.boot_id != current_boot && (self.co_locked || self.target.co_steps < 0) {
            return true;
        }
        false
    }
}
