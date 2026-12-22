mod evidence;
mod runner;
#[cfg(test)]
mod tests;

pub use evidence::{AbEvidence, ComparisonKind, EVIDENCE_VERSION, SummarySnapshot};
pub use runner::{AbPlan, AbRunResult, run_ab};

use super::{Side, energy};
use crate::{cooling::State, cpu::Snapshot, graphics::Mode, policy::PowerSource};
use serde::{Deserialize, Serialize};

pub const MAX_COOLDOWN_MS: u64 = 120_000;
pub const COOLDOWN_POLL_MS: u64 = 250;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "phase")]
pub enum AbPhase {
    Validating,
    AcquiringLock,
    StartingWindow,
    ApplyingSettings { side: Side, step: u16 },
    Running { side: Side, warmup: bool, step: u16 },
    Cooldown { next_step: u16 },
    Restoring,
    Summarizing,
    Completed,
    Aborted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum RestorationStatus {
    NotNeeded,
    Verified,
    Failed { reason: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriftKind {
    ThermalCutoff,
    ThermalSpan,
    FanStopped,
    PowerSource,
    BatteryCharging,
    BatteryIdentity,
    Cooling,
    ScalingBounds,
    DisplayRouting,
    SystemWake,
    SettingsChanged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum AbFailureReason {
    InvalidPlan {
        detail: String,
    },
    LockContention {
        detail: String,
    },
    GuardBlocked {
        detail: String,
    },
    WindowFailed {
        detail: String,
    },
    Cancelled,
    Drift {
        drift: DriftKind,
        detail: String,
    },
    Timeout {
        stage: String,
    },
    WorkerFailed {
        step: u16,
        batch: u16,
        detail: String,
    },
    IncorrectResult {
        step: u16,
        batch: u16,
    },
    PermitMismatch {
        step: u16,
        batch: u16,
    },
    SettingsApplyFailed {
        side: Side,
        detail: String,
    },
    SettingsVerifyFailed {
        side: Side,
        detail: String,
    },
    RestorationUnverified {
        detail: String,
    },
    Incomparable {
        detail: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbAbort {
    pub reason: AbFailureReason,
    pub failed_phase: AbPhase,
    pub completed_steps: usize,
    pub restoration: RestorationStatus,
    pub trace: Vec<AbPhase>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchPermit {
    pub step: u16,
    pub side: Side,
    pub warmup: bool,
    pub batch: u16,
    pub issued_at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchAck {
    pub step: u16,
    pub batch: u16,
    pub correct: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerFailure {
    Cancelled,
    TimedOut,
    Disconnected,
    IncorrectResult,
    InvalidPermit,
    Io(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvFailure {
    Cancelled,
    GuardBlocked(String),
    Io(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvironmentSnapshot {
    pub source: PowerSource,
    pub cooling: State,
    pub scaling_bounds_khz: [[u32; 2]; 16],
    pub battery_identity: (u64, u64),
    pub battery_status: String,
    pub display_routing: Option<Mode>,
    pub wake_generation: u64,
}

#[derive(Clone, Copy)]
pub struct SensorSample {
    pub at_ms: u64,
    pub tctl_mc: i32,
    pub fan_rpm: [Option<u32>; 2],
    pub package_energy: Option<energy::Sample>,
    pub package_meter_available: bool,
}

pub trait AbSettingsBackend {
    #[doc = include_str!("../../docs/benchmark-ab.md")]
    fn read_settings(&mut self) -> Result<Snapshot, String>;
    #[doc = include_str!("../../docs/benchmark-ab.md")]
    fn apply_settings(&mut self, target: &Snapshot) -> Result<(), String>;
    fn is_hardware_verified(&self) -> bool;
}

pub trait AbWorkerBackend {
    #[doc = include_str!("../../docs/benchmark-ab.md")]
    fn execute_batch(&mut self, permit: BatchPermit) -> Result<BatchAck, WorkerFailure>;
}

pub trait AbEnvironmentBackend {
    #[doc = include_str!("../../docs/benchmark-ab.md")]
    fn acquire_lock(&mut self) -> Result<(), String>;
    fn release_lock(&mut self);
    fn now_ms(&mut self) -> u64;
    #[doc = include_str!("../../docs/benchmark-ab.md")]
    fn sleep_ms(&mut self, ms: u64) -> Result<(), EnvFailure>;
    fn is_cancelled(&mut self) -> bool;
    #[doc = include_str!("../../docs/benchmark-ab.md")]
    fn check_guards(&mut self) -> Result<(), EnvFailure>;
    #[doc = include_str!("../../docs/benchmark-ab.md")]
    fn observe_conditions(&mut self) -> Result<EnvironmentSnapshot, EnvFailure>;
    #[doc = include_str!("../../docs/benchmark-ab.md")]
    fn read_sensors(&mut self) -> Result<SensorSample, EnvFailure>;
}
