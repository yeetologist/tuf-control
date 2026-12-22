use super::*;
use crate::{
    cooling::{FanState, State, Target},
    cpu::{Frequency, Limits, Policy, Snapshot},
    policy::{CoolingPreset, CpuSettings, PlatformProfile, PowerSource},
};

fn factory_cooling(profile: PlatformProfile) -> State {
    let fan = FanState {
        enabled: false,
        temp_c: [20, 56, 64, 70, 75, 80, 85, 88],
        pwm: [0; 8],
    };
    State {
        profile,
        cpu: fan,
        gpu: fan,
    }
}

fn custom_cooling(profile: PlatformProfile) -> Result<State, &'static str> {
    Target {
        profile,
        curves: Some(CoolingPreset::default()),
    }
    .resolve(factory_cooling(profile))
    .ok_or("valid default custom cooling")
}

fn cpu_snapshot(limits: Limits, epp: &str, boost: bool) -> Snapshot {
    let policy = Policy {
        driver: "amd-pstate-epp".into(),
        governor: "powersave".into(),
        epp: epp.into(),
        available: vec![
            "power".into(),
            "balance_power".into(),
            "balance_performance".into(),
            "performance".into(),
        ],
        boost,
    };
    Snapshot {
        frequency: Frequency {
            boost,
            policies: vec![policy.clone(), policy],
        },
        limits,
    }
}

fn device() -> DeviceIdentity {
    DeviceIdentity {
        hwmon: (7, 11),
        parent_inode: Some(42),
    }
}

fn sample_record(
    co_steps: i8,
    higher_target_limits: bool,
) -> Result<TransactionRecord, &'static str> {
    let base_limits = Limits {
        stapm_w: 25,
        slow_ppt_w: 30,
        fast_ppt_w: 35,
        tctl_c: 85,
    };
    let target_limits = if higher_target_limits {
        Limits {
            stapm_w: 35,
            slow_ppt_w: 40,
            fast_ppt_w: 45,
            tctl_c: 90,
        }
    } else {
        Limits {
            stapm_w: 15,
            slow_ppt_w: 15,
            fast_ppt_w: 20,
            tctl_c: 80,
        }
    };
    let baseline = DomainBaseline {
        cooling: custom_cooling(PlatformProfile::Balanced)?,
        inactive_cooling: factory_cooling(PlatformProfile::Balanced),
        cpu: cpu_snapshot(base_limits, "balance_power", false),
    };
    let target = DomainTarget {
        cooling: custom_cooling(PlatformProfile::Performance)?,
        cpu: cpu_snapshot(target_limits, "balance_performance", true),
        co_steps,
    };
    Ok(TransactionRecord::planned(
        TransactionMeta {
            id: "tx-001".into(),
            workload_id: "gaming".into(),
            store_revision: 3,
            boot_id: "boot-a".into(),
            device: device(),
            wake_generation: 9,
        },
        baseline,
        target,
    ))
}

fn base_context(record: &TransactionRecord) -> RecoveryContext {
    RecoveryContext {
        boot_id: record.boot_id.clone(),
        source: Some(PowerSource::Ac),
        device: Some(record.device),
        wake_generation: record.wake_generation,
        store_revision: record.store_revision,
        writers_clear: true,
        legacy_or_benchmark_marker: false,
        observed_cooling: Some(record.target.cooling),
        observed_cpu: Some(record.target.cpu.clone()),
        cooling_journal: None,
        cpu_journal: None,
        allow_snapshot_restore: false,
    }
}

#[test]
fn ordered_stage_progression_and_verified_receipt() -> Result<(), &'static str> {
    let mut rec = sample_record(0, true)?;
    assert_eq!(rec.validate(), Ok(()));
    assert!(rec.begin_stage(TransactionStage::Cooling).is_err());
    assert!(rec.persist_verified_receipt().is_err());
    for stage in [
        TransactionStage::Platform,
        TransactionStage::Cooling,
        TransactionStage::Cpu,
        TransactionStage::Verification,
    ] {
        rec.begin_stage(stage).map_err(|_| "begin stage")?;
        rec.verify_stage(stage).map_err(|_| "verify stage")?;
    }
    rec.persist_verified_receipt()
        .map_err(|_| "persist receipt")?;
    assert_eq!(rec.validate(), Ok(()));
    assert!(!rec.blocks_automation("boot-a"));
    let plan = plan_recovery(&rec, &base_context(&rec));
    assert_eq!(plan.verdict, RecoveryVerdict::NoOpVerified);
    assert_eq!(plan.steps, Vec::new());
    assert!(!plan.blocks_automation);
    Ok(())
}

#[test]
fn reboot_mismatch_never_replays_boot_markers() -> Result<(), &'static str> {
    let mut rec = sample_record(0, true)?;
    rec.begin_stage(TransactionStage::Platform)
        .map_err(|_| "begin platform")?;
    let mut ctx = base_context(&rec);
    ctx.boot_id = "boot-b".into();
    ctx.allow_snapshot_restore = true;
    let plan = plan_recovery(&rec, &ctx);
    assert_eq!(plan.verdict, RecoveryVerdict::Blocked);
    assert!(plan.blockers.contains(&Blocker::RebootMismatch));
    assert_eq!(plan.steps, Vec::new());
    assert!(plan.lock_co);
    assert!(plan.blocks_automation);
    Ok(())
}

#[test]
fn source_mismatch_forces_conservative_reduction_not_ac_restore() -> Result<(), &'static str> {
    let mut rec = sample_record(0, true)?;
    for stage in [TransactionStage::Platform, TransactionStage::Cooling] {
        rec.begin_stage(stage).map_err(|_| "begin")?;
        rec.verify_stage(stage).map_err(|_| "verify")?;
    }
    rec.begin_stage(TransactionStage::Cpu)
        .map_err(|_| "begin cpu")?;
    let mut ctx = base_context(&rec);
    ctx.source = Some(PowerSource::Battery);
    ctx.allow_snapshot_restore = true;
    let plan = plan_recovery(&rec, &ctx);
    assert_eq!(plan.verdict, RecoveryVerdict::ReducedPlanned);
    assert_eq!(plan.steps, vec![RecoveryStep::Cpu, RecoveryStep::Cooling]);
    assert_eq!(plan.cpu, CpuAction::ReduceDemand);
    assert_eq!(plan.cooling, CoolingAction::ReleaseFactory);
    assert_eq!(plan.platform, PlatformAction::None);
    assert!(plan.blockers.contains(&Blocker::SourceMismatch));
    assert!(plan.lock_co);
    Ok(())
}

#[test]
fn never_raises_power_automatically_on_rollback() -> Result<(), &'static str> {
    let mut rec = sample_record(0, false)?;
    for stage in [
        TransactionStage::Platform,
        TransactionStage::Cooling,
        TransactionStage::Cpu,
    ] {
        rec.begin_stage(stage).map_err(|_| "begin")?;
        rec.verify_stage(stage).map_err(|_| "verify")?;
    }
    rec.phase = RecordPhase::Recovering;
    rec.recovery_stage = Some(RecoveryStep::Cpu);
    let mut ctx = base_context(&rec);
    ctx.allow_snapshot_restore = true;
    assert!(would_raise_power(
        rec.target.cpu.limits,
        rec.baseline.cpu.limits
    ));
    let plan = plan_recovery(&rec, &ctx);
    assert_eq!(plan.verdict, RecoveryVerdict::ReducedPlanned);
    assert_eq!(plan.cpu, CpuAction::ReduceDemand);
    assert_eq!(plan.cooling, CoolingAction::ReleaseFactory);
    assert_eq!(plan.platform, PlatformAction::None);
    assert!(plan.blockers.contains(&Blocker::PowerIncreaseRefused));
    assert!(plan.lock_co);
    Ok(())
}

#[test]
fn never_restores_unknown_curve_optimizer() -> Result<(), &'static str> {
    let mut rec = sample_record(-15, true)?;
    for stage in [TransactionStage::Platform, TransactionStage::Cooling] {
        rec.begin_stage(stage).map_err(|_| "begin")?;
        rec.verify_stage(stage).map_err(|_| "verify")?;
    }
    rec.begin_stage(TransactionStage::Cpu)
        .map_err(|_| "begin cpu")?;
    let mut ctx = base_context(&rec);
    ctx.allow_snapshot_restore = true;
    let plan = plan_recovery(&rec, &ctx);
    assert_eq!(plan.verdict, RecoveryVerdict::ReducedPlanned);
    assert_eq!(plan.cpu, CpuAction::ReduceDemand);
    assert!(plan.blockers.contains(&Blocker::UnknownCoCannotRestore));
    assert!(plan.lock_co);
    Ok(())
}

#[test]
fn never_rolls_past_unresolved_cpu_or_cooling_controls() -> Result<(), &'static str> {
    let mut rec = sample_record(0, true)?;
    for stage in [TransactionStage::Platform, TransactionStage::Cooling] {
        rec.begin_stage(stage).map_err(|_| "begin")?;
        rec.verify_stage(stage).map_err(|_| "verify")?;
    }
    rec.begin_stage(TransactionStage::Cpu)
        .map_err(|_| "begin cpu")?;
    let mut ctx = base_context(&rec);
    ctx.cpu_journal = Some(CpuJournalSummary {
        boot_id: rec.boot_id.clone(),
        source: PowerSource::Ac,
        cooling: rec.target.cooling,
        stage: CpuJournalStage::Incomplete,
        before: rec.baseline.cpu.clone(),
        target: rec.target.cpu.clone(),
        co_steps: 0,
        co_locked: true,
        failure: Some("ryzenadj failed".into()),
        recovery_error: Some("boost stuck".into()),
    });
    let plan = plan_recovery(&rec, &ctx);
    assert_eq!(plan.verdict, RecoveryVerdict::Blocked);
    assert_eq!(plan.cpu, CpuAction::Blocked);
    assert_eq!(plan.cooling, CoolingAction::Blocked);
    assert_eq!(plan.platform, PlatformAction::Blocked);
    assert_eq!(plan.steps, Vec::new());
    assert!(plan.blockers.contains(&Blocker::UnresolvedCpuControl));

    let mut rec2 = sample_record(0, true)?;
    rec2.begin_stage(TransactionStage::Platform)
        .map_err(|_| "begin platform")?;
    rec2.verify_stage(TransactionStage::Platform)
        .map_err(|_| "verify platform")?;
    rec2.begin_stage(TransactionStage::Cooling)
        .map_err(|_| "begin cooling")?;
    let mut ctx2 = base_context(&rec2);
    ctx2.cooling_journal = Some(CoolingJournalSummary {
        boot_id: rec2.boot_id.clone(),
        source: PowerSource::Ac,
        device: rec2.device,
        stage: CoolingJournalStage::Incomplete,
        before: rec2.baseline.cooling,
        target: rec2.target.cooling,
        failure: Some("fan write failed".into()),
    });
    let plan2 = plan_recovery(&rec2, &ctx2);
    assert_eq!(plan2.verdict, RecoveryVerdict::Blocked);
    assert_eq!(plan2.cooling, CoolingAction::Blocked);
    assert_eq!(plan2.platform, PlatformAction::Blocked);
    assert!(plan2.blockers.contains(&Blocker::UnresolvedCoolingControl));
    Ok(())
}

#[test]
fn stopped_controller_between_write_and_receipt_reconciles_domain_journals()
-> Result<(), &'static str> {
    let rec = sample_record(0, true)?;
    let mut ctx = base_context(&rec);
    ctx.cooling_journal = Some(CoolingJournalSummary {
        boot_id: rec.boot_id.clone(),
        source: PowerSource::Ac,
        device: rec.device,
        stage: CoolingJournalStage::Activating,
        before: rec.baseline.cooling,
        target: rec.target.cooling,
        failure: None,
    });
    ctx.cpu_journal = Some(CpuJournalSummary {
        boot_id: rec.boot_id.clone(),
        source: PowerSource::Ac,
        cooling: rec.target.cooling,
        stage: CpuJournalStage::Limits,
        before: rec.baseline.cpu.clone(),
        target: rec.target.cpu.clone(),
        co_steps: 0,
        co_locked: false,
        failure: None,
        recovery_error: None,
    });
    let plan = plan_recovery(&rec, &ctx);
    assert_eq!(plan.reconciled_stage, TransactionStage::Cpu);
    assert_eq!(plan.verdict, RecoveryVerdict::ReducedPlanned);
    assert!(
        plan.blockers
            .contains(&Blocker::StoppedBetweenWriteAndReceipt)
    );
    assert_eq!(plan.steps, vec![RecoveryStep::Cpu, RecoveryStep::Cooling]);
    Ok(())
}

#[test]
fn device_session_wake_and_invalid_snapshots_are_handled_safely() -> Result<(), &'static str> {
    let mut rec = sample_record(0, true)?;
    for stage in [TransactionStage::Platform, TransactionStage::Cooling] {
        rec.begin_stage(stage).map_err(|_| "begin")?;
        rec.verify_stage(stage).map_err(|_| "verify")?;
    }
    rec.begin_stage(TransactionStage::Cpu)
        .map_err(|_| "begin cpu")?;
    let mut ctx = base_context(&rec);
    ctx.device = Some(DeviceIdentity {
        hwmon: (7, 99),
        parent_inode: Some(42),
    });
    let plan = plan_recovery(&rec, &ctx);
    assert_eq!(plan.verdict, RecoveryVerdict::PartialPlanned);
    assert_eq!(plan.cpu, CpuAction::ReduceDemand);
    assert_eq!(plan.cooling, CoolingAction::Blocked);
    assert_eq!(plan.platform, PlatformAction::Blocked);
    assert!(plan.blockers.contains(&Blocker::DeviceMismatch));

    let mut ctx_wake = base_context(&rec);
    ctx_wake.wake_generation += 1;
    ctx_wake.store_revision += 1;
    ctx_wake.allow_snapshot_restore = true;
    let plan_wake = plan_recovery(&rec, &ctx_wake);
    assert_eq!(plan_wake.verdict, RecoveryVerdict::ReducedPlanned);
    assert!(plan_wake.blockers.contains(&Blocker::WakeMismatch));
    assert!(plan_wake.blockers.contains(&Blocker::SessionMismatch));

    let mut invalid_snap = rec.clone();
    invalid_snap.baseline.cooling.cpu.enabled = false;
    invalid_snap.baseline.cpu.limits.tctl_c = 99;
    let plan_invalid = plan_recovery(&invalid_snap, &base_context(&invalid_snap));
    assert!(
        plan_invalid
            .blockers
            .contains(&Blocker::InvalidCoolingSnapshot)
    );
    assert!(plan_invalid.blockers.contains(&Blocker::InvalidCpuSnapshot));
    assert_eq!(plan_invalid.cpu, CpuAction::ReduceDemand);
    assert_eq!(plan_invalid.cooling, CoolingAction::ReleaseFactory);
    Ok(())
}

#[test]
fn interrupted_recovery_resumes_without_repeating_completed_steps_and_is_idempotent()
-> Result<(), &'static str> {
    let mut rec = sample_record(0, true)?;
    for stage in [TransactionStage::Platform, TransactionStage::Cooling] {
        rec.begin_stage(stage).map_err(|_| "begin")?;
        rec.verify_stage(stage).map_err(|_| "verify")?;
    }
    rec.begin_stage(TransactionStage::Cpu)
        .map_err(|_| "begin cpu")?;
    rec.phase = RecordPhase::Recovering;
    rec.recovery_stage = Some(RecoveryStep::Cooling);
    rec.domain_outcomes.cpu = StepOutcome::Reduced;
    rec.co_locked = true;
    let ctx = base_context(&rec);
    let plan = plan_recovery(&rec, &ctx);
    assert_eq!(plan.verdict, RecoveryVerdict::ReducedPlanned);
    assert!(plan.blockers.contains(&Blocker::InterruptedRecovery));
    assert_eq!(plan.cpu, CpuAction::None);
    assert_eq!(plan.cooling, CoolingAction::ReleaseFactory);
    assert_eq!(plan.steps, vec![RecoveryStep::Cooling]);

    rec.phase = RecordPhase::Reduced;
    rec.recovery_stage = None;
    rec.domain_outcomes.cooling = StepOutcome::FactoryFallback;
    rec.receipt_persisted = true;
    let idempotent = plan_recovery(&rec, &ctx);
    assert_eq!(idempotent.verdict, RecoveryVerdict::NoOpAlreadyResolved);
    assert_eq!(idempotent.steps, Vec::new());
    assert!(idempotent.lock_co);
    assert!(idempotent.blocks_automation);
    assert!(idempotent.requires_manual_review);
    Ok(())
}

#[test]
fn clean_same_session_rollback_uses_reverse_order_without_power_increase()
-> Result<(), &'static str> {
    let mut rec = sample_record(0, true)?;
    for stage in [
        TransactionStage::Platform,
        TransactionStage::Cooling,
        TransactionStage::Cpu,
        TransactionStage::Verification,
    ] {
        rec.begin_stage(stage).map_err(|_| "begin")?;
        rec.verify_stage(stage).map_err(|_| "verify")?;
    }
    rec.phase = RecordPhase::InProgress;
    rec.receipt_persisted = true;
    let mut ctx = base_context(&rec);
    ctx.allow_snapshot_restore = true;
    let plan = plan_recovery(&rec, &ctx);
    assert_eq!(plan.verdict, RecoveryVerdict::RollbackPlanned);
    assert_eq!(
        plan.steps,
        vec![
            RecoveryStep::Cpu,
            RecoveryStep::Cooling,
            RecoveryStep::Platform
        ]
    );
    assert_eq!(plan.cpu, CpuAction::RestoreWithoutPowerIncrease);
    assert_eq!(plan.cooling, CoolingAction::RestoreSnapshot);
    assert_eq!(plan.platform, PlatformAction::RestoreProfile);
    assert!(!plan.lock_co);
    assert!(!plan.blocks_automation);
    Ok(())
}

#[test]
fn validation_and_hard_environment_blockers_refuse_writes() -> Result<(), &'static str> {
    let mut bad = sample_record(0, true)?;
    bad.schema_version = 99;
    assert_eq!(bad.validate(), Err(ValidationError::UnsupportedSchema));
    let plan = plan_recovery(&bad, &base_context(&bad));
    assert_eq!(plan.verdict, RecoveryVerdict::Blocked);
    assert_eq!(plan.blockers, vec![Blocker::InvalidRecord]);

    let mut rec = sample_record(0, true)?;
    rec.begin_stage(TransactionStage::Platform)
        .map_err(|_| "begin")?;
    let mut ctx = base_context(&rec);
    ctx.writers_clear = false;
    ctx.legacy_or_benchmark_marker = true;
    let blocked = plan_recovery(&rec, &ctx);
    assert_eq!(blocked.verdict, RecoveryVerdict::Blocked);
    assert!(blocked.blockers.contains(&Blocker::CompetingWriters));
    assert!(blocked.blockers.contains(&Blocker::LegacyOrBenchmarkMarker));
    assert_eq!(blocked.steps, Vec::new());
    let _ = CpuSettings::default();
    Ok(())
}
