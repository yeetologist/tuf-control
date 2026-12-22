use super::{
    CoolingJournalStage, CoolingJournalSummary, CpuJournalStage, CpuJournalSummary, DeviceIdentity,
    RecordPhase, RecoveryStep, StepOutcome, TransactionRecord, TransactionStage,
};
use crate::{cooling, cpu, policy::PowerSource};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryVerdict {
    NoOpVerified,
    NoOpAlreadyResolved,
    RollbackPlanned,
    ReducedPlanned,
    PartialPlanned,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuAction {
    None,
    ReduceDemand,
    RestoreWithoutPowerIncrease,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoolingAction {
    None,
    ReleaseFactory,
    RestoreSnapshot,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformAction {
    None,
    RestoreProfile,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocker {
    InvalidRecord,
    RebootMismatch,
    SourceMismatch,
    DeviceMismatch,
    SessionMismatch,
    WakeMismatch,
    CompetingWriters,
    LegacyOrBenchmarkMarker,
    StaleSnapshot,
    InvalidCoolingSnapshot,
    InvalidCpuSnapshot,
    UnresolvedCpuControl,
    UnresolvedCoolingControl,
    InterruptedRecovery,
    StoppedBetweenWriteAndReceipt,
    UnknownCoCannotRestore,
    PowerIncreaseRefused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryContext {
    pub boot_id: String,
    pub source: Option<PowerSource>,
    pub device: Option<DeviceIdentity>,
    pub wake_generation: u64,
    pub store_revision: u64,
    pub writers_clear: bool,
    pub legacy_or_benchmark_marker: bool,
    pub observed_cooling: Option<cooling::State>,
    pub observed_cpu: Option<cpu::Snapshot>,
    pub cooling_journal: Option<CoolingJournalSummary>,
    pub cpu_journal: Option<CpuJournalSummary>,
    pub allow_snapshot_restore: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryPlan {
    pub verdict: RecoveryVerdict,
    pub steps: Vec<RecoveryStep>,
    pub cpu: CpuAction,
    pub cooling: CoolingAction,
    pub platform: PlatformAction,
    pub lock_co: bool,
    pub blocks_automation: bool,
    pub requires_manual_review: bool,
    pub blockers: Vec<Blocker>,
    pub reconciled_stage: TransactionStage,
}

#[must_use]
pub const fn would_raise_power(observed: cpu::Limits, target: cpu::Limits) -> bool {
    target.stapm_w > observed.stapm_w
        || target.slow_ppt_w > observed.slow_ppt_w
        || target.fast_ppt_w > observed.fast_ppt_w
        || target.tctl_c > observed.tctl_c
}

fn push_unique(blockers: &mut Vec<Blocker>, blocker: Blocker) {
    if !blockers.contains(&blocker) {
        blockers.push(blocker);
    }
}

fn inferred_stage(record: &TransactionRecord, ctx: &RecoveryContext) -> TransactionStage {
    let mut stage = record.current_stage;
    if let Some(cooling) = &ctx.cooling_journal
        && cooling.boot_id == record.boot_id
    {
        let inferred = match cooling.stage {
            CoolingJournalStage::Profile => TransactionStage::Platform,
            CoolingJournalStage::Staging
            | CoolingJournalStage::Activating
            | CoolingJournalStage::Verified
            | CoolingJournalStage::Revalidated
            | CoolingJournalStage::RollingBack
            | CoolingJournalStage::Incomplete
            | CoolingJournalStage::Drifted => TransactionStage::Cooling,
            CoolingJournalStage::Pending
            | CoolingJournalStage::RolledBack
            | CoolingJournalStage::FactoryFallback => TransactionStage::Baseline,
        };
        if inferred > stage {
            stage = inferred;
        }
    }
    if let Some(cpu) = &ctx.cpu_journal
        && cpu.boot_id == record.boot_id
        && !matches!(
            cpu.stage,
            CpuJournalStage::Pending | CpuJournalStage::Restored
        )
        && TransactionStage::Cpu > stage
    {
        stage = TransactionStage::Cpu;
    }
    stage
}

fn domain_anomaly(record: &TransactionRecord, ctx: &RecoveryContext) -> bool {
    let cooling_bad = ctx.cooling_journal.as_ref().is_some_and(|j| {
        j.boot_id == record.boot_id
            && matches!(
                j.stage,
                CoolingJournalStage::Drifted
                    | CoolingJournalStage::Incomplete
                    | CoolingJournalStage::RollingBack
                    | CoolingJournalStage::Profile
                    | CoolingJournalStage::Staging
                    | CoolingJournalStage::Activating
            )
    });
    let cpu_bad = ctx.cpu_journal.as_ref().is_some_and(|j| {
        j.boot_id == record.boot_id
            && matches!(
                j.stage,
                CpuJournalStage::Drifted
                    | CpuJournalStage::Incomplete
                    | CpuJournalStage::Recovering
                    | CpuJournalStage::DisablingBoost
                    | CpuJournalStage::ClearingCo
                    | CpuJournalStage::Preferences
                    | CpuJournalStage::Limits
                    | CpuJournalStage::Boost
                    | CpuJournalStage::Undervolt
            )
    });
    cooling_bad || cpu_bad
}

fn blocked_plan(
    reconciled_stage: TransactionStage,
    lock_co: bool,
    blockers: Vec<Blocker>,
) -> RecoveryPlan {
    RecoveryPlan {
        verdict: RecoveryVerdict::Blocked,
        steps: Vec::new(),
        cpu: CpuAction::Blocked,
        cooling: CoolingAction::Blocked,
        platform: PlatformAction::Blocked,
        lock_co,
        blocks_automation: true,
        requires_manual_review: true,
        blockers,
        reconciled_stage,
    }
}

fn noop_plan(
    verdict: RecoveryVerdict,
    reconciled_stage: TransactionStage,
    lock_co: bool,
    blocks_automation: bool,
    requires_manual_review: bool,
) -> RecoveryPlan {
    RecoveryPlan {
        verdict,
        steps: Vec::new(),
        cpu: CpuAction::None,
        cooling: CoolingAction::None,
        platform: PlatformAction::None,
        lock_co,
        blocks_automation,
        requires_manual_review,
        blockers: Vec::new(),
        reconciled_stage,
    }
}

fn check_terminal(
    record: &TransactionRecord,
    ctx: &RecoveryContext,
    stage: TransactionStage,
) -> Option<RecoveryPlan> {
    match record.phase {
        RecordPhase::FullyVerified => (!domain_anomaly(record, ctx)).then(|| {
            noop_plan(
                RecoveryVerdict::NoOpVerified,
                stage,
                record.co_locked,
                false,
                false,
            )
        }),
        RecordPhase::RolledBack if record.receipt_persisted => Some(noop_plan(
            RecoveryVerdict::NoOpAlreadyResolved,
            stage,
            record.co_locked,
            false,
            false,
        )),
        RecordPhase::Reduced | RecordPhase::Partial if record.receipt_persisted => Some(noop_plan(
            RecoveryVerdict::NoOpAlreadyResolved,
            stage,
            true,
            true,
            true,
        )),
        RecordPhase::Blocked if record.receipt_persisted => {
            Some(blocked_plan(stage, true, Vec::new()))
        }
        RecordPhase::Incomplete => {
            let mut blockers = Vec::new();
            if record.domain_outcomes.cpu == StepOutcome::Incomplete {
                push_unique(&mut blockers, Blocker::UnresolvedCpuControl);
            }
            if record.domain_outcomes.cooling == StepOutcome::Incomplete {
                push_unique(&mut blockers, Blocker::UnresolvedCoolingControl);
            }
            Some(blocked_plan(stage, true, blockers))
        }
        RecordPhase::Planned if !stage.touches_hardware() => Some(noop_plan(
            RecoveryVerdict::NoOpAlreadyResolved,
            stage,
            record.co_locked,
            false,
            false,
        )),
        _ => None,
    }
}

fn collect_blockers(
    record: &TransactionRecord,
    ctx: &RecoveryContext,
    stage: TransactionStage,
) -> Vec<Blocker> {
    let mut blockers = Vec::new();
    if record.phase == RecordPhase::Recovering {
        push_unique(&mut blockers, Blocker::InterruptedRecovery);
    }
    if (record.phase == RecordPhase::InProgress && !record.receipt_persisted)
        || (record.phase == RecordPhase::Planned && stage.touches_hardware())
        || stage > record.current_stage
        || (record.phase == RecordPhase::FullyVerified && domain_anomaly(record, ctx))
    {
        push_unique(&mut blockers, Blocker::StoppedBetweenWriteAndReceipt);
    }
    if ctx.source != Some(record.source) {
        push_unique(&mut blockers, Blocker::SourceMismatch);
    }
    if ctx.device.is_none_or(|d| !record.device.matches(d)) {
        push_unique(&mut blockers, Blocker::DeviceMismatch);
    }
    if ctx.wake_generation != record.wake_generation {
        push_unique(&mut blockers, Blocker::WakeMismatch);
    }
    if ctx.store_revision != record.store_revision {
        push_unique(&mut blockers, Blocker::SessionMismatch);
    }
    if record.baseline.cooling.restore_target().is_none() {
        push_unique(&mut blockers, Blocker::InvalidCoolingSnapshot);
    }
    if !record.baseline.cpu.limits.restorable() || !record.baseline.cpu.frequency.compatible() {
        push_unique(&mut blockers, Blocker::InvalidCpuSnapshot);
    }
    collect_drift_blockers(record, ctx, &mut blockers);
    blockers
}

fn collect_drift_blockers(
    record: &TransactionRecord,
    ctx: &RecoveryContext,
    blockers: &mut Vec<Blocker>,
) {
    if let Some(cooling) = &ctx.cooling_journal
        && cooling.boot_id == record.boot_id
    {
        if cooling.stage == CoolingJournalStage::Incomplete {
            push_unique(blockers, Blocker::UnresolvedCoolingControl);
        } else if cooling.stage == CoolingJournalStage::Drifted {
            push_unique(blockers, Blocker::StaleSnapshot);
        }
    }
    if let Some(observed) = ctx.observed_cooling
        && observed != record.baseline.cooling
        && observed != record.target.cooling
        && observed != record.baseline.cooling.factory()
        && observed != record.target.cooling.factory()
    {
        push_unique(blockers, Blocker::StaleSnapshot);
    }
    if let Some(cpu) = &ctx.cpu_journal
        && cpu.boot_id == record.boot_id
    {
        if cpu.stage == CpuJournalStage::Incomplete {
            push_unique(blockers, Blocker::UnresolvedCpuControl);
        } else if cpu.stage == CpuJournalStage::Drifted {
            push_unique(blockers, Blocker::StaleSnapshot);
        }
    }
    if let Some(observed) = &ctx.observed_cpu
        && observed.limits != record.baseline.cpu.limits
        && observed.limits != record.target.cpu.limits
    {
        push_unique(blockers, Blocker::StaleSnapshot);
    }
}

fn plan_cpu(
    record: &TransactionRecord,
    ctx: &RecoveryContext,
    stage: TransactionStage,
    blockers: &mut Vec<Blocker>,
) -> CpuAction {
    if stage < TransactionStage::Cpu || record.domain_outcomes.cpu != StepOutcome::Untouched {
        return CpuAction::None;
    }
    if blockers.contains(&Blocker::UnresolvedCpuControl) {
        return CpuAction::Blocked;
    }
    let co_used = record.target.co_steps < 0
        || ctx
            .cpu_journal
            .as_ref()
            .is_some_and(|j| j.boot_id == record.boot_id && j.co_steps < 0);
    if co_used {
        push_unique(blockers, Blocker::UnknownCoCannotRestore);
    }
    let raises = ctx
        .observed_cpu
        .as_ref()
        .is_none_or(|obs| would_raise_power(obs.limits, record.baseline.cpu.limits));
    if raises {
        push_unique(blockers, Blocker::PowerIncreaseRefused);
    }
    let clean_restore = ctx.allow_snapshot_restore
        && !record.co_locked
        && !co_used
        && !raises
        && blockers.is_empty();
    if clean_restore {
        CpuAction::RestoreWithoutPowerIncrease
    } else {
        CpuAction::ReduceDemand
    }
}

fn plan_cooling(
    record: &TransactionRecord,
    ctx: &RecoveryContext,
    stage: TransactionStage,
    cpu_action: CpuAction,
    blockers: &[Blocker],
) -> CoolingAction {
    if cpu_action == CpuAction::Blocked || !record.domain_outcomes.cpu.is_resolved() {
        return CoolingAction::Blocked;
    }
    let needs_cooling = stage >= TransactionStage::Cooling
        || (stage >= TransactionStage::Platform
            && (record.baseline.cooling != record.baseline.cooling.factory()
                || ctx.observed_cooling.is_none_or(|c| c != c.factory())));
    if !needs_cooling || record.domain_outcomes.cooling != StepOutcome::Untouched {
        return CoolingAction::None;
    }
    if blockers.contains(&Blocker::UnresolvedCoolingControl)
        || blockers.contains(&Blocker::DeviceMismatch)
    {
        return CoolingAction::Blocked;
    }
    let cpu_reduced =
        cpu_action == CpuAction::ReduceDemand || record.domain_outcomes.cpu == StepOutcome::Reduced;
    if ctx.allow_snapshot_restore && !cpu_reduced && blockers.is_empty() {
        CoolingAction::RestoreSnapshot
    } else {
        CoolingAction::ReleaseFactory
    }
}

fn plan_platform(
    record: &TransactionRecord,
    ctx: &RecoveryContext,
    stage: TransactionStage,
    cpu_action: CpuAction,
    cooling_action: CoolingAction,
    blockers: &[Blocker],
) -> PlatformAction {
    if cpu_action == CpuAction::Blocked
        || cooling_action == CoolingAction::Blocked
        || !record.domain_outcomes.cpu.is_resolved()
        || !record.domain_outcomes.cooling.is_resolved()
    {
        return PlatformAction::Blocked;
    }
    if stage < TransactionStage::Platform
        || record.domain_outcomes.platform != StepOutcome::Untouched
        || record.baseline.cooling.profile == record.target.cooling.profile
    {
        return PlatformAction::None;
    }
    if blockers.contains(&Blocker::DeviceMismatch) {
        return PlatformAction::Blocked;
    }
    let cpu_reduced =
        cpu_action == CpuAction::ReduceDemand || record.domain_outcomes.cpu == StepOutcome::Reduced;
    let cooling_fallback = cooling_action == CoolingAction::ReleaseFactory
        || record.domain_outcomes.cooling == StepOutcome::FactoryFallback;
    if ctx.allow_snapshot_restore && !cpu_reduced && !cooling_fallback && blockers.is_empty() {
        PlatformAction::RestoreProfile
    } else {
        PlatformAction::None
    }
}

#[must_use]
pub fn plan_recovery(record: &TransactionRecord, ctx: &RecoveryContext) -> RecoveryPlan {
    if record.validate().is_err() {
        return blocked_plan(record.current_stage, true, vec![Blocker::InvalidRecord]);
    }
    let stage = inferred_stage(record, ctx);
    if let Some(plan) = check_terminal(record, ctx, stage) {
        return plan;
    }
    let mut hard = Vec::new();
    if ctx.boot_id != record.boot_id {
        push_unique(&mut hard, Blocker::RebootMismatch);
    }
    if ctx.legacy_or_benchmark_marker {
        push_unique(&mut hard, Blocker::LegacyOrBenchmarkMarker);
    }
    if !ctx.writers_clear {
        push_unique(&mut hard, Blocker::CompetingWriters);
    }
    if !hard.is_empty() {
        let lock_co = record.co_locked
            || stage >= TransactionStage::Cpu
            || record.target.co_steps < 0
            || hard.contains(&Blocker::RebootMismatch);
        return blocked_plan(stage, lock_co, hard);
    }
    let mut blockers = collect_blockers(record, ctx, stage);
    let cpu = plan_cpu(record, ctx, stage, &mut blockers);
    let cooling = plan_cooling(record, ctx, stage, cpu, &blockers);
    let platform = plan_platform(record, ctx, stage, cpu, cooling, &blockers);
    finalize_plan(record, stage, cpu, cooling, platform, blockers)
}

fn finalize_plan(
    record: &TransactionRecord,
    reconciled_stage: TransactionStage,
    cpu: CpuAction,
    cooling: CoolingAction,
    platform: PlatformAction,
    blockers: Vec<Blocker>,
) -> RecoveryPlan {
    let mut steps = Vec::new();
    if matches!(
        cpu,
        CpuAction::ReduceDemand | CpuAction::RestoreWithoutPowerIncrease
    ) {
        steps.push(RecoveryStep::Cpu);
    }
    if matches!(
        cooling,
        CoolingAction::ReleaseFactory | CoolingAction::RestoreSnapshot
    ) {
        steps.push(RecoveryStep::Cooling);
    }
    if matches!(platform, PlatformAction::RestoreProfile) {
        steps.push(RecoveryStep::Platform);
    }
    let any_blocked = cpu == CpuAction::Blocked
        || cooling == CoolingAction::Blocked
        || platform == PlatformAction::Blocked;
    let any_reduced = cpu == CpuAction::ReduceDemand
        || cooling == CoolingAction::ReleaseFactory
        || record.domain_outcomes.cpu == StepOutcome::Reduced
        || record.domain_outcomes.cooling == StepOutcome::FactoryFallback;
    let lock_co =
        record.co_locked || cpu == CpuAction::ReduceDemand || any_blocked || !blockers.is_empty();
    let verdict = if any_blocked {
        if steps.is_empty() {
            RecoveryVerdict::Blocked
        } else {
            RecoveryVerdict::PartialPlanned
        }
    } else if steps.is_empty() {
        RecoveryVerdict::NoOpAlreadyResolved
    } else if any_reduced || !blockers.is_empty() {
        RecoveryVerdict::ReducedPlanned
    } else {
        RecoveryVerdict::RollbackPlanned
    };
    let blocks_automation = verdict != RecoveryVerdict::RollbackPlanned || lock_co;
    let requires_manual_review =
        verdict != RecoveryVerdict::RollbackPlanned || !blockers.is_empty();
    RecoveryPlan {
        verdict,
        steps,
        cpu,
        cooling,
        platform,
        lock_co,
        blocks_automation,
        requires_manual_review,
        blockers,
        reconciled_stage,
    }
}
