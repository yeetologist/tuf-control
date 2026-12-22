use super::{
    CoolingAction, CpuAction, PlatformAction, RecordPhase, RecoveryContext, RecoveryPlan,
    RecoveryStep, RecoveryVerdict, StepOutcome, TransactionRecord, plan_recovery,
};
use crate::{cooling, cpu, policy::PlatformProfile};

pub trait TransactionStore {
    type Error: std::fmt::Display;

    #[doc = include_str!("../../docs/recovery.md")]
    fn save_record(&self, record: &TransactionRecord) -> Result<(), Self::Error>;
}

pub trait RecoveryBackend {
    type Error: std::fmt::Display;

    #[doc = include_str!("../../docs/recovery.md")]
    fn cpu_reduce_demand(&self) -> Result<(), Self::Error>;
    #[doc = include_str!("../../docs/recovery.md")]
    fn cpu_restore_without_power_increase(&self, target: &cpu::Snapshot)
    -> Result<(), Self::Error>;
    #[doc = include_str!("../../docs/recovery.md")]
    fn cooling_release_factory(&self) -> Result<(), Self::Error>;
    #[doc = include_str!("../../docs/recovery.md")]
    fn cooling_restore_snapshot(&self, target: cooling::State) -> Result<(), Self::Error>;
    #[doc = include_str!("../../docs/recovery.md")]
    fn platform_restore_profile(&self, profile: PlatformProfile) -> Result<(), Self::Error>;
    #[doc = include_str!("../../docs/recovery.md")]
    fn before_receipt(&self, _record: &TransactionRecord) -> Result<(), Self::Error> {
        Ok(())
    }
}

fn run_step<E: std::fmt::Display>(
    step: RecoveryStep,
    plan: &RecoveryPlan,
    record: &mut TransactionRecord,
    backend: &impl RecoveryBackend<Error = E>,
) -> Result<(), E> {
    match step {
        RecoveryStep::Cpu => match plan.cpu {
            CpuAction::ReduceDemand => {
                backend.cpu_reduce_demand()?;
                record.domain_outcomes.cpu = StepOutcome::Reduced;
            }
            CpuAction::RestoreWithoutPowerIncrease => {
                backend.cpu_restore_without_power_increase(&record.baseline.cpu)?;
                record.domain_outcomes.cpu = StepOutcome::VerifiedRestore;
            }
            CpuAction::None | CpuAction::Blocked => {}
        },
        RecoveryStep::Cooling => match plan.cooling {
            CoolingAction::ReleaseFactory => {
                backend.cooling_release_factory()?;
                record.domain_outcomes.cooling = StepOutcome::FactoryFallback;
            }
            CoolingAction::RestoreSnapshot => {
                backend.cooling_restore_snapshot(record.baseline.cooling)?;
                record.domain_outcomes.cooling = StepOutcome::VerifiedRestore;
            }
            CoolingAction::None | CoolingAction::Blocked => {}
        },
        RecoveryStep::Platform => match plan.platform {
            PlatformAction::RestoreProfile => {
                backend.platform_restore_profile(record.baseline.cooling.profile)?;
                record.domain_outcomes.platform = StepOutcome::VerifiedRestore;
            }
            PlatformAction::None | PlatformAction::Blocked => {}
        },
    }
    Ok(())
}

fn mark_incomplete<E: std::fmt::Display>(
    store: &impl TransactionStore<Error = E>,
    record: &mut TransactionRecord,
    step: RecoveryStep,
    err: &E,
) -> Result<(), E> {
    match step {
        RecoveryStep::Cpu => record.domain_outcomes.cpu = StepOutcome::Incomplete,
        RecoveryStep::Cooling => record.domain_outcomes.cooling = StepOutcome::Incomplete,
        RecoveryStep::Platform => record.domain_outcomes.platform = StepOutcome::Incomplete,
    }
    record.phase = RecordPhase::Incomplete;
    record.recovery_stage = Some(step);
    record.recovery_error = Some(err.to_string());
    record.co_locked = true;
    record.receipt_persisted = false;
    store.save_record(record)
}

#[doc = include_str!("../../docs/recovery.md")]
pub fn execute_recovery<E: std::fmt::Display>(
    store: &impl TransactionStore<Error = E>,
    record: &mut TransactionRecord,
    ctx: &RecoveryContext,
    backend: &impl RecoveryBackend<Error = E>,
) -> Result<RecoveryPlan, E> {
    let plan = plan_recovery(record, ctx);
    match plan.verdict {
        RecoveryVerdict::NoOpVerified | RecoveryVerdict::NoOpAlreadyResolved => return Ok(plan),
        RecoveryVerdict::Blocked => {
            record.co_locked |= plan.lock_co;
            if record.phase != RecordPhase::Incomplete {
                record.phase = RecordPhase::Blocked;
                record.recovery_stage = None;
                record.receipt_persisted = true;
            }
            store.save_record(record)?;
            return Ok(plan);
        }
        RecoveryVerdict::RollbackPlanned
        | RecoveryVerdict::ReducedPlanned
        | RecoveryVerdict::PartialPlanned => {}
    }
    for &step in &plan.steps {
        record.phase = RecordPhase::Recovering;
        record.recovery_stage = Some(step);
        record.receipt_persisted = false;
        record.co_locked |= plan.lock_co;
        store.save_record(record)?;
        if let Err(err) = run_step(step, &plan, record, backend) {
            mark_incomplete(store, record, step, &err)?;
            return Err(err);
        }
    }
    backend.before_receipt(record)?;
    record.phase = match plan.verdict {
        RecoveryVerdict::RollbackPlanned => RecordPhase::RolledBack,
        RecoveryVerdict::ReducedPlanned => RecordPhase::Reduced,
        RecoveryVerdict::PartialPlanned => RecordPhase::Partial,
        _ => RecordPhase::Blocked,
    };
    record.recovery_stage = None;
    record.receipt_persisted = true;
    record.co_locked |= plan.lock_co;
    store.save_record(record)?;
    Ok(plan)
}
