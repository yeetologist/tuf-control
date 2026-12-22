use super::*;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
};
use tuf_core::{
    cooling::{FanState, State, Target},
    cpu::{Frequency, Limits, Policy, Snapshot},
    policy::{CoolingPreset, PlatformProfile, PowerSource},
    recovery::{
        Blocker, DomainBaseline, DomainTarget, RecordPhase, RecoveryBackend, RecoveryStep,
        RecoveryVerdict, StepOutcome, TransactionMeta, TransactionStage, execute_recovery,
    },
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("tuf-rec-{}-{name}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    fn paths(&self, boot: &str) -> Result<Paths> {
        let boot_file = self.0.join("boot_id");
        fs::write(&boot_file, boot)?;
        let sys = self.0.join("sys");
        fs::create_dir_all(sys.join("class/power_supply/ACAD"))?;
        fs::write(sys.join("class/power_supply/ACAD/online"), "1")?;
        Ok(Paths {
            sys,
            boot: boot_file,
            journal: self.0.join("battery.json"),
            legacy: self.0.join("legacy"),
            ..Paths::default()
        })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct FakeBackend {
    trace: RefCell<Vec<&'static str>>,
    fail_cpu: Cell<bool>,
    fail_cooling: Cell<bool>,
    fail_before_receipt: Cell<bool>,
}

impl FakeBackend {
    fn new() -> Self {
        Self {
            trace: RefCell::new(Vec::new()),
            fail_cpu: Cell::new(false),
            fail_cooling: Cell::new(false),
            fail_before_receipt: Cell::new(false),
        }
    }

    fn trace(&self) -> Vec<&'static str> {
        self.trace.borrow().clone()
    }
}

impl RecoveryBackend for FakeBackend {
    type Error = Error;

    fn cpu_reduce_demand(&self) -> Result<()> {
        self.trace.borrow_mut().push("cpu_reduce_demand");
        if self.fail_cpu.get() {
            return Err(Error::other("injected cpu reduce failure"));
        }
        Ok(())
    }

    fn cpu_restore_without_power_increase(&self, _target: &Snapshot) -> Result<()> {
        self.trace.borrow_mut().push("cpu_restore");
        Ok(())
    }

    fn cooling_release_factory(&self) -> Result<()> {
        self.trace.borrow_mut().push("cooling_release_factory");
        if self.fail_cooling.get() {
            return Err(Error::other("injected cooling release failure"));
        }
        Ok(())
    }

    fn cooling_restore_snapshot(&self, _target: State) -> Result<()> {
        self.trace.borrow_mut().push("cooling_restore");
        Ok(())
    }

    fn platform_restore_profile(&self, _profile: PlatformProfile) -> Result<()> {
        self.trace.borrow_mut().push("platform_restore");
        Ok(())
    }

    fn before_receipt(&self, _record: &TransactionRecord) -> Result<()> {
        if self.fail_before_receipt.get() {
            return Err(Error::other("simulated crash before receipt"));
        }
        Ok(())
    }
}

fn factory_state(profile: PlatformProfile) -> State {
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

fn custom_state(profile: PlatformProfile) -> Result<State> {
    Target {
        profile,
        curves: Some(CoolingPreset::default()),
    }
    .resolve(factory_state(profile))
    .ok_or_else(|| Error::other("invalid test custom cooling"))
}

fn cpu_snap(limits: Limits, epp: &str, boost: bool) -> Snapshot {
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

fn sample_tx(boot: &str, higher_target_limits: bool) -> Result<TransactionRecord> {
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
    Ok(TransactionRecord::planned(
        TransactionMeta {
            id: "tx-restart-1".into(),
            workload_id: "gaming".into(),
            store_revision: 4,
            boot_id: boot.into(),
            device: DeviceIdentity {
                hwmon: (3, 12),
                parent_inode: Some(77),
            },
            wake_generation: 2,
        },
        DomainBaseline {
            cooling: custom_state(PlatformProfile::Balanced)?,
            inactive_cooling: factory_state(PlatformProfile::Balanced),
            cpu: cpu_snap(base_limits, "balance_power", false),
        },
        DomainTarget {
            cooling: custom_state(PlatformProfile::Performance)?,
            cpu: cpu_snap(target_limits, "balance_performance", true),
            co_steps: 0,
        },
    ))
}

fn context_for(record: &TransactionRecord, boot: &str, restore: bool) -> RecoveryContext {
    RecoveryContext {
        boot_id: boot.into(),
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
        allow_snapshot_restore: restore,
    }
}

#[test]
fn offline_restart_between_write_and_receipt_reconciles_and_is_idempotent() -> Result<()> {
    let dir = TempDir::new("write-receipt")?;
    let paths = dir.paths("boot-1")?;
    let tx = sample_tx("boot-1", true)?;
    paths.save_transaction(&tx)?;
    fs::write(
        dir.0.join("cooling.json"),
        serde_json::to_vec(&json!({
            "boot": "boot-1",
            "identity": [3, 12],
            "parent_inode": 77,
            "source": "ac",
            "before": tx.baseline.cooling,
            "inactive": tx.baseline.inactive_cooling,
            "target": tx.target.cooling,
            "stage": "activating",
            "failure": null
        }))?,
    )?;
    fs::write(
        dir.0.join("cpu.json"),
        serde_json::to_vec(&json!({
            "boot": "boot-1",
            "source": "ac",
            "cooling": tx.target.cooling,
            "before": tx.baseline.cpu,
            "target": tx.target.cpu,
            "workload": ["gaming", 4],
            "co_steps": 0,
            "stage": "limits",
            "failure": null,
            "recovery_error": null,
            "co_locked": false
        }))?,
    )?;

    let restarted = dir.paths("boot-1")?;
    assert!(restarted.transaction_blocks_automation()?);
    assert!(restarted.legacy_clear().is_err());
    let mut loaded = restarted
        .read_transaction()?
        .ok_or_else(|| Error::other("missing persisted transaction"))?;
    let ctx = context_for(&loaded, "boot-1", true);
    let plan = restarted
        .reconcile_transaction(&ctx)?
        .ok_or_else(|| Error::other("missing plan"))?;
    assert_eq!(plan.reconciled_stage, TransactionStage::Cpu);
    assert!(
        plan.blockers
            .contains(&Blocker::StoppedBetweenWriteAndReceipt)
    );
    let backend = FakeBackend::new();
    let merged = restarted.with_disk_journals(&ctx)?;
    let executed = execute_recovery(&restarted, &mut loaded, &merged, &backend)?;
    assert_eq!(executed.verdict, RecoveryVerdict::ReducedPlanned);
    assert_eq!(
        backend.trace(),
        vec!["cpu_reduce_demand", "cooling_release_factory"]
    );

    let after_restart = dir.paths("boot-1")?;
    let mut reloaded = after_restart
        .read_transaction()?
        .ok_or_else(|| Error::other("missing reduced receipt"))?;
    assert_eq!(reloaded.phase, RecordPhase::Reduced);
    assert!(reloaded.receipt_persisted);
    assert!(reloaded.co_locked);
    assert!(after_restart.transaction_blocks_automation()?);
    let backend2 = FakeBackend::new();
    let again = execute_recovery(&after_restart, &mut reloaded, &merged, &backend2)?;
    assert_eq!(again.verdict, RecoveryVerdict::NoOpAlreadyResolved);
    assert_eq!(backend2.trace(), Vec::<&str>::new());
    Ok(())
}

#[test]
fn offline_restart_after_interrupted_recovery_resumes_safely() -> Result<()> {
    let dir = TempDir::new("interrupted-rec")?;
    let paths = dir.paths("boot-1")?;
    let mut tx = sample_tx("boot-1", false)?;
    for stage in [TransactionStage::Platform, TransactionStage::Cooling] {
        tx.begin_stage(stage)
            .map_err(|_| Error::other("begin stage"))?;
        tx.verify_stage(stage)
            .map_err(|_| Error::other("verify stage"))?;
    }
    tx.begin_stage(TransactionStage::Cpu)
        .map_err(|_| Error::other("begin cpu"))?;
    paths.save_transaction(&tx)?;

    let crashing = FakeBackend::new();
    crashing.fail_before_receipt.set(true);
    let ctx = context_for(&tx, "boot-1", true);
    assert!(execute_recovery(&paths, &mut tx, &ctx, &crashing).is_err());

    let restarted = dir.paths("boot-1")?;
    let mut loaded = restarted
        .read_transaction()?
        .ok_or_else(|| Error::other("missing recovering record"))?;
    assert_eq!(loaded.phase, RecordPhase::Recovering);
    assert_eq!(loaded.recovery_stage, Some(RecoveryStep::Cooling));
    assert_eq!(loaded.domain_outcomes.cpu, StepOutcome::Reduced);
    assert!(!loaded.receipt_persisted);

    let resumed = FakeBackend::new();
    let plan = execute_recovery(&restarted, &mut loaded, &ctx, &resumed)?;
    assert_eq!(plan.verdict, RecoveryVerdict::ReducedPlanned);
    assert!(plan.blockers.contains(&Blocker::InterruptedRecovery));
    assert_eq!(resumed.trace(), vec!["cooling_release_factory"]);
    assert_eq!(loaded.phase, RecordPhase::Reduced);
    assert!(loaded.receipt_persisted);
    Ok(())
}

#[test]
fn offline_restart_never_rolls_past_unresolved_cpu_or_cooling_control() -> Result<()> {
    let dir = TempDir::new("unresolved")?;
    let paths = dir.paths("boot-1")?;
    let mut tx = sample_tx("boot-1", true)?;
    for stage in [TransactionStage::Platform, TransactionStage::Cooling] {
        tx.begin_stage(stage).map_err(|_| Error::other("begin"))?;
        tx.verify_stage(stage).map_err(|_| Error::other("verify"))?;
    }
    tx.begin_stage(TransactionStage::Cpu)
        .map_err(|_| Error::other("begin cpu"))?;
    paths.save_transaction(&tx)?;

    let bad_cpu = FakeBackend::new();
    bad_cpu.fail_cpu.set(true);
    let ctx = context_for(&tx, "boot-1", false);
    assert!(execute_recovery(&paths, &mut tx, &ctx, &bad_cpu).is_err());
    assert_eq!(bad_cpu.trace(), vec!["cpu_reduce_demand"]);

    let restarted = dir.paths("boot-1")?;
    let mut loaded = restarted
        .read_transaction()?
        .ok_or_else(|| Error::other("missing incomplete record"))?;
    assert_eq!(loaded.phase, RecordPhase::Incomplete);
    assert_eq!(loaded.domain_outcomes.cpu, StepOutcome::Incomplete);
    assert_eq!(loaded.domain_outcomes.cooling, StepOutcome::Untouched);
    assert_eq!(loaded.domain_outcomes.platform, StepOutcome::Untouched);
    assert!(loaded.co_locked);
    let check = FakeBackend::new();
    let blocked = execute_recovery(&restarted, &mut loaded, &ctx, &check)?;
    assert_eq!(blocked.verdict, RecoveryVerdict::Blocked);
    assert!(blocked.blockers.contains(&Blocker::UnresolvedCpuControl));
    assert_eq!(check.trace(), Vec::<&str>::new());
    Ok(())
}

#[test]
fn offline_restart_across_reboot_blocks_blind_replay() -> Result<()> {
    let dir = TempDir::new("reboot")?;
    let paths = dir.paths("boot-1")?;
    let mut tx = sample_tx("boot-1", true)?;
    tx.begin_stage(TransactionStage::Platform)
        .map_err(|_| Error::other("begin platform"))?;
    paths.save_transaction(&tx)?;

    let rebooted = dir.paths("boot-2")?;
    assert!(rebooted.transaction_blocks_automation()?);
    let status = rebooted
        .multi_recovery_status()
        .ok_or_else(|| Error::other("missing passive recovery status"))?;
    assert_eq!(status["blocks_automation"], json!(true));
    assert_eq!(status["plan"]["verdict"], json!("blocked"));

    let mut loaded = rebooted
        .read_transaction()?
        .ok_or_else(|| Error::other("missing record"))?;
    let ctx = context_for(&loaded, "boot-2", true);
    let backend = FakeBackend::new();
    let plan = execute_recovery(&rebooted, &mut loaded, &ctx, &backend)?;
    assert_eq!(plan.verdict, RecoveryVerdict::Blocked);
    assert!(plan.blockers.contains(&Blocker::RebootMismatch));
    assert_eq!(backend.trace(), Vec::<&str>::new());
    assert!(loaded.co_locked);
    Ok(())
}

#[test]
fn single_domain_unaffected_without_transaction_and_clean_rollback_succeeds() -> Result<()> {
    let dir = TempDir::new("clean-rollback")?;
    let paths = dir.paths("boot-1")?;
    assert!(paths.multi_recovery_status().is_none());
    assert!(!paths.transaction_blocks_automation()?);
    paths.legacy_clear()?;

    let mut tx = sample_tx("boot-1", true)?;
    for stage in [
        TransactionStage::Platform,
        TransactionStage::Cooling,
        TransactionStage::Cpu,
        TransactionStage::Verification,
    ] {
        tx.begin_stage(stage).map_err(|_| Error::other("begin"))?;
        tx.verify_stage(stage).map_err(|_| Error::other("verify"))?;
    }
    tx.phase = RecordPhase::InProgress;
    tx.receipt_persisted = true;
    paths.save_transaction(&tx)?;

    let backend = FakeBackend::new();
    let ctx = context_for(&tx, "boot-1", true);
    let plan = execute_recovery(&paths, &mut tx, &ctx, &backend)?;
    assert_eq!(plan.verdict, RecoveryVerdict::RollbackPlanned);
    assert_eq!(
        backend.trace(),
        vec!["cpu_restore", "cooling_restore", "platform_restore"]
    );
    assert_eq!(tx.phase, RecordPhase::RolledBack);
    assert!(tx.receipt_persisted);
    assert!(!paths.transaction_blocks_automation()?);

    fs::write(paths.transaction_file(), b"{corrupt")?;
    assert!(paths.transaction_blocks_automation()?);
    assert!(paths.legacy_clear().is_err());
    Ok(())
}
