use super::*;
use crate::{
    benchmark::{Conditions, Configuration, PackageMeter, Side, energy},
    cooling::{FanState, State},
    cpu::{Frequency, Limits, Policy, Snapshot},
    graphics::Mode,
    policy::{CpuSettings, Epp, PlatformProfile, PowerSource},
};
use std::cell::RefCell;
use std::rc::Rc;

fn make_frequency(boost: bool, epp: &str) -> Frequency {
    let policy = Policy {
        driver: "amd-pstate-epp".to_owned(),
        governor: "powersave".to_owned(),
        epp: epp.to_owned(),
        available: vec![
            "power".to_owned(),
            "balance_power".to_owned(),
            "balance_performance".to_owned(),
            "performance".to_owned(),
        ],
        boost,
    };
    Frequency {
        boost,
        policies: vec![policy; 16],
    }
}

fn make_cpu(stapm_w: u16) -> CpuSettings {
    CpuSettings {
        sustained_power_w: stapm_w,
        slow_ppt_w: 30,
        fast_ppt_w: 35,
        temperature_limit_c: 85,
        curve_optimizer_steps: 0,
        boost: true,
        epp: Epp::BalancePerformance,
    }
}

fn make_conditions() -> Conditions {
    Conditions {
        machine: "FA507UI-8945H-synthetic".to_owned(),
        bios: "fixture".to_owned(),
        kernel: "test-1".to_owned(),
        gpu_driver: "fixture".to_owned(),
        source: PowerSource::Ac,
        platform: PlatformProfile::Balanced,
        gpu_mode: Mode::Hybrid,
        cooling: "factory".to_owned(),
        gpu_policy: "default".to_owned(),
        display: "internal-60".to_owned(),
        fixture: "pbkdf2-sha256-10k-ring-v1".to_owned(),
        charging: false,
        meter: Some(PackageMeter::CpuPackageCounter),
        threads: 1,
        batches: 4,
    }
}

fn make_plan() -> AbPlan {
    let base_cpu = make_cpu(20);
    let cand_cpu = make_cpu(25);
    let conditions = make_conditions();
    AbPlan {
        baseline: Configuration {
            workload: "compile".to_owned(),
            revision: 1,
            cpu: base_cpu,
            conditions: conditions.clone(),
        },
        candidate: Configuration {
            workload: "compile".to_owned(),
            revision: 2,
            cpu: cand_cpu,
            conditions,
        },
        baseline_snapshot: Snapshot {
            frequency: make_frequency(true, "balance_performance"),
            limits: Limits::from(base_cpu),
        },
        candidate_snapshot: Snapshot {
            frequency: make_frequency(true, "balance_performance"),
            limits: Limits::from(cand_cpu),
        },
        repetitions: 3,
        cooldown_timeout_ms: 5_000,
        max_batch_ms: 500,
        max_run_ms: 5_000,
    }
}

fn make_env_snapshot() -> EnvironmentSnapshot {
    EnvironmentSnapshot {
        source: PowerSource::Ac,
        cooling: State {
            profile: PlatformProfile::Balanced,
            cpu: FanState {
                enabled: false,
                temp_c: [50; 8],
                pwm: [100; 8],
            },
            gpu: FanState {
                enabled: false,
                temp_c: [50; 8],
                pwm: [100; 8],
            },
        },
        scaling_bounds_khz: [[400_000, 5_000_000]; 16],
        battery_identity: (1, 99),
        battery_status: "Full".to_owned(),
        display_routing: Some(Mode::Hybrid),
        wake_generation: 1,
    }
}

struct SharedState {
    now_ms: u64,
    lock_busy: u8,
    lock_held: u8,
    lock_acquisitions: usize,
    lock_releases: usize,
    cancelled: bool,
    guard_error: Option<String>,
    env: EnvironmentSnapshot,
    tctl_mc: i32,
    fan_rpm: [Option<u32>; 2],
    energy_uj: u64,
    meter_available: bool,
    current_settings: Snapshot,
    applied_history: Vec<Snapshot>,
    fail_apply_on_call: Option<usize>,
    apply_calls: usize,
    stale_readback_on_restore: bool,
    cooldown_temp_override: Option<i32>,
    cooldown_polls: usize,
    cooldown_cool_after: usize,
}

impl SharedState {
    fn new(plan: &AbPlan) -> Self {
        Self {
            now_ms: 1_000,
            lock_busy: 0,
            lock_held: 0,
            lock_acquisitions: 0,
            lock_releases: 0,
            cancelled: false,
            guard_error: None,
            env: make_env_snapshot(),
            tctl_mc: 45_000,
            fan_rpm: [Some(2700), Some(2900)],
            energy_uj: 100_000,
            meter_available: true,
            current_settings: plan.baseline_snapshot.clone(),
            applied_history: Vec::new(),
            fail_apply_on_call: None,
            apply_calls: 0,
            stale_readback_on_restore: false,
            cooldown_temp_override: None,
            cooldown_polls: 0,
            cooldown_cool_after: 0,
        }
    }
}

struct FakeEnv(Rc<RefCell<SharedState>>);
struct FakeSettings(Rc<RefCell<SharedState>>);
type BatchHandler =
    Box<dyn FnMut(BatchPermit, &mut SharedState) -> Result<BatchAck, WorkerFailure>>;

struct FakeWorker {
    state: Rc<RefCell<SharedState>>,
    permits: Vec<BatchPermit>,
    on_batch: BatchHandler,
}

impl FakeWorker {
    fn standard(state: Rc<RefCell<SharedState>>) -> Self {
        Self {
            state,
            permits: Vec::new(),
            on_batch: Box::new(|permit, st| {
                let dur = match permit.side {
                    Side::Baseline => 25,
                    Side::Candidate => 20,
                };
                st.now_ms += dur;
                st.energy_uj += match permit.side {
                    Side::Baseline => 50_000,
                    Side::Candidate => 60_000,
                };
                st.tctl_mc = 46_000;
                Ok(BatchAck {
                    step: permit.step,
                    batch: permit.batch,
                    correct: true,
                })
            }),
        }
    }
}

impl AbEnvironmentBackend for FakeEnv {
    fn acquire_lock(&mut self) -> Result<(), String> {
        let mut st = self.0.borrow_mut();
        if st.lock_busy != 0 {
            return Err("controller busy".to_owned());
        }
        st.lock_held = 1;
        st.lock_acquisitions += 1;
        Ok(())
    }

    fn release_lock(&mut self) {
        let mut st = self.0.borrow_mut();
        st.lock_held = 0;
        st.lock_releases += 1;
    }

    fn now_ms(&mut self) -> u64 {
        self.0.borrow().now_ms
    }

    fn sleep_ms(&mut self, ms: u64) -> Result<(), EnvFailure> {
        let mut st = self.0.borrow_mut();
        if st.cancelled {
            return Err(EnvFailure::Cancelled);
        }
        st.now_ms += ms;
        if st.cooldown_temp_override.is_some() {
            st.cooldown_polls += 1;
            if st.cooldown_polls >= st.cooldown_cool_after {
                st.cooldown_temp_override = None;
                st.tctl_mc = 45_000;
            }
        }
        Ok(())
    }

    fn is_cancelled(&mut self) -> bool {
        self.0.borrow().cancelled
    }

    fn check_guards(&mut self) -> Result<(), EnvFailure> {
        let st = self.0.borrow();
        if let Some(err) = &st.guard_error {
            return Err(EnvFailure::GuardBlocked(err.clone()));
        }
        Ok(())
    }

    fn observe_conditions(&mut self) -> Result<EnvironmentSnapshot, EnvFailure> {
        Ok(self.0.borrow().env.clone())
    }

    fn read_sensors(&mut self) -> Result<SensorSample, EnvFailure> {
        let st = self.0.borrow();
        let tctl_mc = st.cooldown_temp_override.unwrap_or(st.tctl_mc);
        let package_energy = st.meter_available.then_some(energy::Sample {
            id: (7, 12),
            range_uj: 100_000_000,
            value_uj: st.energy_uj,
        });
        Ok(SensorSample {
            at_ms: st.now_ms,
            tctl_mc,
            fan_rpm: st.fan_rpm,
            package_energy,
            package_meter_available: st.meter_available,
        })
    }
}

impl AbSettingsBackend for FakeSettings {
    fn read_settings(&mut self) -> Result<Snapshot, String> {
        let st = self.0.borrow();
        Ok(st.current_settings.clone())
    }

    fn apply_settings(&mut self, target: &Snapshot) -> Result<(), String> {
        let mut st = self.0.borrow_mut();
        st.apply_calls += 1;
        if st.fail_apply_on_call == Some(st.apply_calls) {
            return Err("simulated SMU write failure".to_owned());
        }
        st.applied_history.push(target.clone());
        if !st.stale_readback_on_restore || target.limits.stapm_w != 20 {
            st.current_settings = target.clone();
        }
        Ok(())
    }

    fn is_hardware_verified(&self) -> bool {
        false
    }
}

impl AbWorkerBackend for FakeWorker {
    fn execute_batch(&mut self, permit: BatchPermit) -> Result<BatchAck, WorkerFailure> {
        self.permits.push(permit);
        let mut st = self.state.borrow_mut();
        (self.on_batch)(permit, &mut st)
    }
}

#[test]
fn happy_path_alternates_excludes_warmups_and_verifies_restoration() {
    let plan = make_plan();
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker::standard(Rc::clone(&state));

    let result = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap();
    let st = state.borrow();
    assert_eq!(st.lock_held, 0);
    assert_eq!(st.lock_acquisitions, 1);
    assert_eq!(st.lock_releases, 1);
    assert_eq!(st.current_settings, plan.baseline_snapshot);
    assert_eq!(worker.permits.len(), 8 * 4);

    let ev = &result.evidence;
    assert_eq!(ev.version, EVIDENCE_VERSION);
    assert!(ev.restoration_verified);
    assert!(!ev.hardware_verified);
    assert!(!ev.stability_claim);
    assert_eq!(ev.co_readback, None);
    assert_eq!(ev.energy_domain.as_deref(), Some("cpu_package_counter"));
    assert_eq!(ev.summary.repetitions, 3);
    assert_eq!(ev.summary.changed_cpu_settings, vec!["sustained_power_w"]);
    assert_eq!(ev.summary.comparison_kind, ComparisonKind::SingleSetting);
    assert!((ev.summary.elapsed_ms.delta_percent + 20.0).abs() < 1e-6);
    assert!(!ev.summary.elapsed_ms.ranges_overlap);
    assert!(ev.summary.package_mj.is_some());
    assert!(ev.validate().is_ok());

    assert_eq!(result.trace.first(), Some(&AbPhase::Validating));
    assert_eq!(result.trace.last(), Some(&AbPhase::Completed));
    assert!(result.trace.contains(&AbPhase::Restoring));
}

#[test]
fn missing_energy_meter_suppresses_energy_but_keeps_timing() {
    let plan = make_plan();
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    state.borrow_mut().meter_available = false;
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker::standard(Rc::clone(&state));

    let result = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap();
    assert!(result.evidence.summary.package_mj.is_none());
    assert!(result.evidence.energy_domain.is_none());
    assert!(result.evidence.session.baseline.conditions.meter.is_none());
    assert!(result.evidence.validate().is_ok());
}

#[test]
fn invalid_plan_rejects_co_and_never_touches_lock_or_settings() {
    let mut plan = make_plan();
    plan.candidate.cpu.curve_optimizer_steps = -10;
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker::standard(Rc::clone(&state));

    let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
    assert!(matches!(abort.reason, AbFailureReason::InvalidPlan { .. }));
    assert_eq!(abort.restoration, RestorationStatus::NotNeeded);
    assert_eq!(state.borrow().lock_acquisitions, 0);
    assert_eq!(state.borrow().apply_calls, 0);
    assert_eq!(worker.permits.len(), 0);
}

#[test]
fn lock_contention_fails_fast_without_touching_settings() {
    let plan = make_plan();
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    state.borrow_mut().lock_busy = 1;
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker::standard(Rc::clone(&state));

    let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
    assert!(matches!(
        abort.reason,
        AbFailureReason::LockContention { .. }
    ));
    assert_eq!(abort.failed_phase, AbPhase::AcquiringLock);
    assert_eq!(abort.restoration, RestorationStatus::NotNeeded);
    assert_eq!(state.borrow().apply_calls, 0);
}

#[test]
fn guard_blocker_refuses_and_releases_lock() {
    let plan = make_plan();
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    state.borrow_mut().guard_error = Some("interrupted legacy benchmark".to_owned());
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker::standard(Rc::clone(&state));

    let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
    assert!(matches!(abort.reason, AbFailureReason::GuardBlocked { .. }));
    assert_eq!(abort.restoration, RestorationStatus::NotNeeded);
    assert_eq!(state.borrow().lock_held, 0);
    assert_eq!(state.borrow().lock_releases, 1);
}

#[test]
fn cancellation_mid_candidate_restores_and_verifies_baseline() {
    let plan = make_plan();
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker {
        state: Rc::clone(&state),
        permits: Vec::new(),
        on_batch: Box::new(|permit, st| {
            st.now_ms += 20;
            if permit.step == 1 && permit.batch == 2 {
                st.cancelled = true;
                return Err(WorkerFailure::Cancelled);
            }
            Ok(BatchAck {
                step: permit.step,
                batch: permit.batch,
                correct: true,
            })
        }),
    };

    let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
    assert_eq!(abort.reason, AbFailureReason::Cancelled);
    assert_eq!(abort.restoration, RestorationStatus::Verified);
    assert_eq!(state.borrow().lock_held, 0);
    assert_eq!(state.borrow().current_settings, plan.baseline_snapshot);
}

#[test]
fn thermal_source_display_and_wake_drift_abort_and_restore() {
    for (drift_kind, trigger) in [
        (
            DriftKind::ThermalCutoff,
            Box::new(|st: &mut SharedState| st.tctl_mc = 92_000) as Box<dyn Fn(&mut SharedState)>,
        ),
        (
            DriftKind::FanStopped,
            Box::new(|st: &mut SharedState| st.fan_rpm = [Some(2700), Some(0)]),
        ),
        (
            DriftKind::PowerSource,
            Box::new(|st: &mut SharedState| st.env.source = PowerSource::Battery),
        ),
        (
            DriftKind::BatteryCharging,
            Box::new(|st: &mut SharedState| st.env.battery_status = "Charging".to_owned()),
        ),
        (
            DriftKind::DisplayRouting,
            Box::new(|st: &mut SharedState| st.env.display_routing = Some(Mode::AsusMuxDgpu)),
        ),
        (
            DriftKind::ScalingBounds,
            Box::new(|st: &mut SharedState| st.env.scaling_bounds_khz[15][1] = 3_000_000),
        ),
        (
            DriftKind::SystemWake,
            Box::new(|st: &mut SharedState| st.env.wake_generation += 1),
        ),
        (
            DriftKind::SettingsChanged,
            Box::new(|st: &mut SharedState| st.current_settings.limits.stapm_w = 60),
        ),
    ] {
        let plan = make_plan();
        let state = Rc::new(RefCell::new(SharedState::new(&plan)));
        let mut env = FakeEnv(Rc::clone(&state));
        let mut settings = FakeSettings(Rc::clone(&state));
        let mut worker = FakeWorker {
            state: Rc::clone(&state),
            permits: Vec::new(),
            on_batch: Box::new(move |permit, st| {
                st.now_ms += 20;
                if permit.step == 1 && permit.batch == 2 {
                    trigger(st);
                }
                Ok(BatchAck {
                    step: permit.step,
                    batch: permit.batch,
                    correct: true,
                })
            }),
        };

        let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
        assert!(
            matches!(abort.reason, AbFailureReason::Drift { drift, .. } if drift == drift_kind),
            "expected {drift_kind:?}, got {:?}",
            abort.reason
        );
        assert_eq!(abort.restoration, RestorationStatus::Verified);
        assert_eq!(state.borrow().lock_held, 0);
        assert_eq!(state.borrow().current_settings, plan.baseline_snapshot);
    }
}

#[test]
fn cooldown_waits_and_times_out_when_temperature_stays_high() {
    let plan = make_plan();
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    {
        let mut st = state.borrow_mut();
        st.cooldown_temp_override = Some(55_000);
        st.cooldown_cool_after = 100;
    }
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker {
        state: Rc::clone(&state),
        permits: Vec::new(),
        on_batch: Box::new(|permit, st| {
            st.now_ms += 20;
            if permit.step == 0 && permit.batch == 4 {
                st.cooldown_temp_override = Some(55_000);
            }
            Ok(BatchAck {
                step: permit.step,
                batch: permit.batch,
                correct: true,
            })
        }),
    };
    state.borrow_mut().cooldown_temp_override = None;

    let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
    assert!(matches!(
        abort.reason,
        AbFailureReason::Timeout { ref stage } if stage == "cooldown"
    ));
    assert_eq!(state.borrow().lock_held, 0);
}

#[test]
fn batch_timeout_permit_mismatch_and_incorrect_result_abort_and_restore() {
    let plan = make_plan();
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker {
        state: Rc::clone(&state),
        permits: Vec::new(),
        on_batch: Box::new(|permit, st| {
            st.now_ms += if permit.step == 1 { 600 } else { 20 };
            Ok(BatchAck {
                step: permit.step,
                batch: permit.batch,
                correct: true,
            })
        }),
    };
    let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
    assert!(matches!(
        abort.reason,
        AbFailureReason::Timeout { ref stage } if stage == "batch"
    ));
    assert_eq!(abort.restoration, RestorationStatus::Verified);

    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker {
        state: Rc::clone(&state),
        permits: Vec::new(),
        on_batch: Box::new(|permit, st| {
            st.now_ms += 20;
            Ok(BatchAck {
                step: permit.step,
                batch: if permit.step == 1 { 99 } else { permit.batch },
                correct: true,
            })
        }),
    };
    let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
    assert!(matches!(
        abort.reason,
        AbFailureReason::PermitMismatch { step: 1, batch: 1 }
    ));
    assert_eq!(abort.restoration, RestorationStatus::Verified);

    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker {
        state: Rc::clone(&state),
        permits: Vec::new(),
        on_batch: Box::new(|permit, st| {
            st.now_ms += 20;
            Ok(BatchAck {
                step: permit.step,
                batch: permit.batch,
                correct: permit.step != 1,
            })
        }),
    };
    let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
    assert!(matches!(
        abort.reason,
        AbFailureReason::IncorrectResult { step: 1, batch: 1 }
    ));
    assert_eq!(abort.restoration, RestorationStatus::Verified);
}

#[test]
fn unverified_restoration_prevents_success() {
    let plan = make_plan();
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    state.borrow_mut().stale_readback_on_restore = true;
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker::standard(Rc::clone(&state));

    let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
    assert!(matches!(
        abort.reason,
        AbFailureReason::SettingsVerifyFailed { .. }
            | AbFailureReason::RestorationUnverified { .. }
    ));
    assert!(matches!(
        abort.restoration,
        RestorationStatus::Failed { .. }
    ));
    assert_eq!(state.borrow().lock_held, 0);
}

#[test]
fn final_restoration_readback_mismatch_rejects_completed_runs() {
    let plan = make_plan();
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    state.borrow_mut().fail_apply_on_call = Some(8);
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker::standard(Rc::clone(&state));

    let abort = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap_err();
    assert!(matches!(
        abort.reason,
        AbFailureReason::RestorationUnverified { .. }
    ));
    assert!(matches!(
        abort.restoration,
        RestorationStatus::Failed { .. }
    ));
    assert_eq!(state.borrow().lock_held, 0);
}

#[test]
fn evidence_contract_rejects_tampering() {
    let plan = make_plan();
    let state = Rc::new(RefCell::new(SharedState::new(&plan)));
    let mut env = FakeEnv(Rc::clone(&state));
    let mut settings = FakeSettings(Rc::clone(&state));
    let mut worker = FakeWorker::standard(Rc::clone(&state));

    let result = run_ab(&plan, &mut env, &mut settings, &mut worker).unwrap();
    let valid = result.evidence;
    assert!(valid.validate().is_ok());

    let mut tampered = valid.clone();
    tampered.restoration_verified = false;
    assert!(tampered.validate().is_err());

    let mut tampered = valid.clone();
    tampered.co_readback = Some(-10);
    assert!(tampered.validate().is_err());

    let mut tampered = valid.clone();
    tampered.stability_claim = true;
    assert!(tampered.validate().is_err());

    let mut tampered = valid.clone();
    tampered.summary.elapsed_ms.delta_percent = -99.0;
    assert!(tampered.validate().is_err());

    let mut tampered = valid;
    tampered.session.outcome = "cancelled".to_owned();
    assert!(tampered.validate().is_err());
}
