use super::{
    AbAbort, AbEnvironmentBackend, AbEvidence, AbFailureReason, AbPhase, AbSettingsBackend,
    AbWorkerBackend, BatchPermit, COOLDOWN_POLL_MS, DriftKind, EnvFailure, EnvironmentSnapshot,
    MAX_COOLDOWN_MS, RestorationStatus, SensorSample, WorkerFailure,
};
use crate::{
    benchmark::{
        CUTOFF_MC, CandidateChanges, Configuration, Entry, Outcome, PackageMeter, Run,
        START_SPAN_MC, Session, Side, energy,
        window::{INTERVAL_MS, Reading, Window},
    },
    cpu::{Limits, Snapshot},
    policy::{CpuSettings, Epp},
    valid_id,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbPlan {
    pub baseline: Configuration,
    pub candidate: Configuration,
    pub baseline_snapshot: Snapshot,
    pub candidate_snapshot: Snapshot,
    pub repetitions: u8,
    pub cooldown_timeout_ms: u64,
    pub max_batch_ms: u64,
    pub max_run_ms: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AbRunResult {
    pub evidence: AbEvidence,
    pub window: Window,
    pub trace: Vec<AbPhase>,
}

fn snapshot_matches_cpu(snapshot: &Snapshot, cpu: CpuSettings) -> bool {
    if snapshot.limits != Limits::from(cpu) || snapshot.frequency.boost != cpu.boost {
        return false;
    }
    let expected_epp = match cpu.epp {
        Epp::Power => "power",
        Epp::BalancePower => "balance_power",
        Epp::BalancePerformance => "balance_performance",
        Epp::Performance => "performance",
        Epp::Platform => return false,
    };
    snapshot.frequency.compatible()
        && snapshot
            .frequency
            .policies
            .iter()
            .all(|policy| policy.epp == expected_epp)
}

impl AbPlan {
    #[doc = include_str!("../../../docs/benchmark-ab.md")]
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(3..=31).contains(&self.repetitions) {
            return Err("repetitions must be between 3 and 31");
        }
        if !self.baseline.conditions.valid()
            || self.baseline.conditions != self.candidate.conditions
        {
            return Err("baseline and candidate conditions must match and be valid");
        }
        if !valid_id(&self.baseline.workload)
            || !valid_id(&self.candidate.workload)
            || self.baseline.revision == 0
            || self.candidate.revision == 0
        {
            return Err("invalid workload identifier or revision");
        }
        if !self.baseline.cpu.valid()
            || !self.candidate.cpu.valid()
            || self.baseline.cpu.epp == Epp::Platform
            || self.candidate.cpu.epp == Epp::Platform
        {
            return Err("invalid or unresolved CPU settings");
        }
        if self.baseline.cpu.curve_optimizer_steps != 0
            || self.candidate.cpu.curve_optimizer_steps != 0
        {
            return Err("CPU A/B runner excludes curve optimizer tuning");
        }
        if CandidateChanges::between(&self.baseline_snapshot, &self.candidate_snapshot).is_none()
            || !snapshot_matches_cpu(&self.baseline_snapshot, self.baseline.cpu)
            || !snapshot_matches_cpu(&self.candidate_snapshot, self.candidate.cpu)
        {
            return Err("CPU snapshots do not match declared baseline and candidate settings");
        }
        if self.cooldown_timeout_ms > MAX_COOLDOWN_MS
            || self.max_batch_ms == 0
            || self.max_run_ms < self.max_batch_ms
        {
            return Err("invalid timeout bounds for CPU A/B session");
        }
        Ok(())
    }
}

struct Runner<'a, E, S, W> {
    plan: &'a AbPlan,
    env: &'a mut E,
    settings: &'a mut S,
    worker: &'a mut W,
    phase: AbPhase,
    trace: Vec<AbPhase>,
    lock_held: bool,
    settings_dirty: bool,
    current_side: Option<Side>,
    temp_low: u32,
    temp_high: u32,
    last_run_end_ms: Option<u64>,
    entries: Vec<Entry>,
}

fn map_env_failure(error: EnvFailure) -> AbFailureReason {
    match error {
        EnvFailure::Cancelled => AbFailureReason::Cancelled,
        EnvFailure::GuardBlocked(detail) => AbFailureReason::GuardBlocked { detail },
        EnvFailure::Io(detail) => AbFailureReason::WindowFailed { detail },
    }
}

fn diff_conditions(
    expected: &EnvironmentSnapshot,
    current: &EnvironmentSnapshot,
) -> Option<(DriftKind, &'static str)> {
    if current.source != expected.source {
        return Some((DriftKind::PowerSource, "power source changed"));
    }
    if current.battery_identity != expected.battery_identity {
        return Some((DriftKind::BatteryIdentity, "battery identity changed"));
    }
    if current.battery_status != expected.battery_status {
        return Some((DriftKind::BatteryCharging, "battery charging state changed"));
    }
    if current.cooling != expected.cooling {
        return Some((DriftKind::Cooling, "platform profile or cooling changed"));
    }
    if current.scaling_bounds_khz != expected.scaling_bounds_khz {
        return Some((DriftKind::ScalingBounds, "CPU scaling bounds changed"));
    }
    if current.display_routing != expected.display_routing {
        return Some((DriftKind::DisplayRouting, "display routing changed"));
    }
    if current.wake_generation != expected.wake_generation {
        return Some((DriftKind::SystemWake, "system wake occurred"));
    }
    None
}

fn validate_sensor(sample: &SensorSample) -> Result<u32, AbFailureReason> {
    if sample.tctl_mc <= 0 || sample.tctl_mc >= CUTOFF_MC.cast_signed() {
        return Err(AbFailureReason::Drift {
            drift: DriftKind::ThermalCutoff,
            detail: "CPU temperature reached 92 °C cutoff or became invalid".to_owned(),
        });
    }
    match sample.fan_rpm {
        [Some(cpu), Some(gpu)] if cpu > 0 && gpu > 0 => Ok(sample.tctl_mc.unsigned_abs()),
        _ => Err(AbFailureReason::Drift {
            drift: DriftKind::FanStopped,
            detail: "fan rotation lost during benchmark".to_owned(),
        }),
    }
}

impl<E, S, W> Runner<'_, E, S, W>
where
    E: AbEnvironmentBackend,
    S: AbSettingsBackend,
    W: AbWorkerBackend,
{
    fn transition(&mut self, next: AbPhase) {
        self.phase = next;
        self.trace.push(next);
    }

    fn check_cancel(&mut self) -> Result<(), AbFailureReason> {
        if self.env.is_cancelled() {
            return Err(AbFailureReason::Cancelled);
        }
        Ok(())
    }

    fn verify_conditions(&mut self, expected: &EnvironmentSnapshot) -> Result<(), AbFailureReason> {
        self.check_cancel()?;
        self.env.check_guards().map_err(map_env_failure)?;
        let current = self.env.observe_conditions().map_err(map_env_failure)?;
        if let Some((drift, detail)) = diff_conditions(expected, &current) {
            return Err(AbFailureReason::Drift {
                drift,
                detail: detail.to_owned(),
            });
        }
        Ok(())
    }

    fn collect_starting_window(
        &mut self,
        expected: &EnvironmentSnapshot,
    ) -> Result<Window, AbFailureReason> {
        let mut delay = 0;
        Window::collect(|| {
            if delay != 0 {
                self.env.sleep_ms(delay).map_err(map_env_failure)?;
                self.verify_conditions(expected)?;
            } else {
                self.check_cancel()?;
            }
            delay = INTERVAL_MS;
            let sample = self.env.read_sensors().map_err(map_env_failure)?;
            Ok(Reading {
                at_ms: sample.at_ms,
                tctl_mc: sample.tctl_mc,
                fan_rpm: sample.fan_rpm,
                package_meter_available: sample.package_meter_available,
            })
        })
    }

    fn target_snapshot(&self, side: Side) -> &Snapshot {
        match side {
            Side::Baseline => &self.plan.baseline_snapshot,
            Side::Candidate => &self.plan.candidate_snapshot,
        }
    }

    fn ensure_settings(&mut self, side: Side, step: u16) -> Result<(), AbFailureReason> {
        self.check_cancel()?;
        let target = self.target_snapshot(side).clone();
        if self.current_side == Some(side) {
            let observed = self
                .settings
                .read_settings()
                .map_err(|detail| AbFailureReason::SettingsVerifyFailed { side, detail })?;
            if observed != target {
                return Err(AbFailureReason::Drift {
                    drift: DriftKind::SettingsChanged,
                    detail: "CPU settings changed externally".to_owned(),
                });
            }
            return Ok(());
        }
        self.transition(AbPhase::ApplyingSettings { side, step });
        self.settings_dirty = true;
        self.settings
            .apply_settings(&target)
            .map_err(|detail| AbFailureReason::SettingsApplyFailed { side, detail })?;
        let observed = self
            .settings
            .read_settings()
            .map_err(|detail| AbFailureReason::SettingsVerifyFailed { side, detail })?;
        if observed != target {
            return Err(AbFailureReason::SettingsVerifyFailed {
                side,
                detail: "independent readback did not match target CPU settings".to_owned(),
            });
        }
        self.current_side = Some(side);
        Ok(())
    }

    fn wait_cooldown(
        &mut self,
        next_step: u16,
        expected: &EnvironmentSnapshot,
    ) -> Result<(), AbFailureReason> {
        self.transition(AbPhase::Cooldown { next_step });
        let anchor = self.last_run_end_ms.unwrap_or_else(|| self.env.now_ms());
        loop {
            self.verify_conditions(expected)?;
            let sample = self.env.read_sensors().map_err(map_env_failure)?;
            let temp = validate_sensor(&sample)?;
            let now = self.env.now_ms();
            let elapsed = now
                .checked_sub(anchor)
                .ok_or_else(|| AbFailureReason::Timeout {
                    stage: "cooldown".to_owned(),
                })?;
            if elapsed > self.plan.cooldown_timeout_ms {
                return Err(AbFailureReason::Timeout {
                    stage: "cooldown".to_owned(),
                });
            }
            if self.temp_high.max(temp) - self.temp_low.min(temp) <= START_SPAN_MC {
                return Ok(());
            }
            let remaining = self.plan.cooldown_timeout_ms - elapsed;
            if remaining == 0 {
                return Err(AbFailureReason::Timeout {
                    stage: "cooldown".to_owned(),
                });
            }
            self.env
                .sleep_ms(remaining.min(COOLDOWN_POLL_MS))
                .map_err(map_env_failure)?;
        }
    }

    fn check_batch_clock(
        &self,
        start_ms: u64,
        previous_ms: u64,
        now_ms: u64,
    ) -> Result<(), AbFailureReason> {
        let batch_gap = now_ms.checked_sub(previous_ms);
        let run_gap = now_ms.checked_sub(start_ms);
        if batch_gap.is_none_or(|gap| gap > self.plan.max_batch_ms) {
            return Err(AbFailureReason::Timeout {
                stage: "batch".to_owned(),
            });
        }
        if run_gap.is_none_or(|gap| gap > self.plan.max_run_ms) {
            return Err(AbFailureReason::Timeout {
                stage: "run".to_owned(),
            });
        }
        Ok(())
    }

    fn execute_batches(
        &mut self,
        step_info: (u16, Side, bool),
        expected: &EnvironmentSnapshot,
        start_ms: u64,
        mut peak: u32,
        mut energy: Option<energy::Total>,
    ) -> Result<(u32, Option<u32>), AbFailureReason> {
        let (step, side, warmup) = step_info;
        let target = self.target_snapshot(side).clone();
        let mut previous = start_ms;
        for batch in 1..=self.plan.baseline.conditions.batches {
            self.check_cancel()?;
            let issued_at_ms = self.env.now_ms();
            self.check_batch_clock(start_ms, previous, issued_at_ms)?;
            let permit = BatchPermit {
                step,
                side,
                warmup,
                batch,
                issued_at_ms,
            };
            let ack = self.worker.execute_batch(permit).map_err(|err| match err {
                WorkerFailure::Cancelled => AbFailureReason::Cancelled,
                WorkerFailure::TimedOut => AbFailureReason::Timeout {
                    stage: "batch".to_owned(),
                },
                WorkerFailure::IncorrectResult => AbFailureReason::IncorrectResult { step, batch },
                WorkerFailure::InvalidPermit => AbFailureReason::PermitMismatch { step, batch },
                WorkerFailure::Disconnected => AbFailureReason::WorkerFailed {
                    step,
                    batch,
                    detail: "worker disconnected".to_owned(),
                },
                WorkerFailure::Io(detail) => AbFailureReason::WorkerFailed {
                    step,
                    batch,
                    detail,
                },
            })?;
            if ack.step != step || ack.batch != batch {
                return Err(AbFailureReason::PermitMismatch { step, batch });
            }
            if !ack.correct {
                return Err(AbFailureReason::IncorrectResult { step, batch });
            }
            let after_ms = self.env.now_ms();
            self.check_batch_clock(start_ms, issued_at_ms, after_ms)?;
            self.verify_conditions(expected)?;
            let observed = self
                .settings
                .read_settings()
                .map_err(|detail| AbFailureReason::SettingsVerifyFailed { side, detail })?;
            if observed != target {
                return Err(AbFailureReason::Drift {
                    drift: DriftKind::SettingsChanged,
                    detail: "CPU settings changed during batch".to_owned(),
                });
            }
            let sample = self.env.read_sensors().map_err(map_env_failure)?;
            peak = peak.max(validate_sensor(&sample)?);
            energy = energy.and_then(|total| total.next_sample(sample.package_energy?));
            previous = issued_at_ms;
        }
        Ok((peak, energy.and_then(energy::Total::millijoules)))
    }

    fn execute_run(
        &mut self,
        step: u16,
        side: Side,
        warmup: bool,
        expected: &EnvironmentSnapshot,
        meter: bool,
    ) -> Result<Entry, AbFailureReason> {
        self.ensure_settings(side, step)?;
        self.transition(AbPhase::Running { side, warmup, step });
        self.verify_conditions(expected)?;
        let initial = self.env.read_sensors().map_err(map_env_failure)?;
        let start_mc = validate_sensor(&initial)?;
        if self.temp_high.max(start_mc) - self.temp_low.min(start_mc) > START_SPAN_MC {
            return Err(AbFailureReason::Drift {
                drift: DriftKind::ThermalSpan,
                detail: "starting temperature span exceeds 3 °C".to_owned(),
            });
        }
        self.temp_low = self.temp_low.min(start_mc);
        self.temp_high = self.temp_high.max(start_mc);
        let energy = meter
            .then_some(initial.package_energy)
            .flatten()
            .map(energy::Total::new);
        let started_at_ms = self.env.now_ms();
        if let Some(prev_end) = self.last_run_end_ms
            && !matches!(
                started_at_ms.checked_sub(prev_end),
                Some(0..=MAX_COOLDOWN_MS)
            )
        {
            return Err(AbFailureReason::Timeout {
                stage: "cooldown".to_owned(),
            });
        }
        let (peak_mc, package_mj) = self.execute_batches(
            (step, side, warmup),
            expected,
            started_at_ms,
            start_mc,
            energy,
        )?;
        let end_ms = self.env.now_ms();
        let elapsed_u64 = end_ms
            .checked_sub(started_at_ms)
            .filter(|&ms| (1..=self.plan.max_run_ms).contains(&ms))
            .ok_or_else(|| AbFailureReason::Timeout {
                stage: "run".to_owned(),
            })?;
        let elapsed_ms = u32::try_from(elapsed_u64).map_err(|_| AbFailureReason::Timeout {
            stage: "run".to_owned(),
        })?;
        self.verify_conditions(expected)?;
        self.last_run_end_ms = Some(end_ms);
        Ok(Entry {
            side,
            warmup,
            start_ms: started_at_ms,
            run: Run {
                outcome: Outcome::Correct,
                elapsed_ms,
                start_mc,
                peak_mc,
                package_mj,
            },
        })
    }

    fn verify_restoration(&mut self) -> RestorationStatus {
        self.transition(AbPhase::Restoring);
        if let Err(reason) = self.settings.apply_settings(&self.plan.baseline_snapshot) {
            return RestorationStatus::Failed { reason };
        }
        match self.settings.read_settings() {
            Ok(observed) if observed == self.plan.baseline_snapshot => {
                self.settings_dirty = false;
                self.current_side = Some(Side::Baseline);
                RestorationStatus::Verified
            }
            Ok(_) => RestorationStatus::Failed {
                reason: "restored CPU settings readback did not match baseline".to_owned(),
            },
            Err(reason) => RestorationStatus::Failed {
                reason: format!("independent restoration readback failed: {reason}"),
            },
        }
    }

    fn abort(mut self, reason: AbFailureReason) -> AbAbort {
        let failed_phase = self.phase;
        let restoration = if self.settings_dirty {
            self.verify_restoration()
        } else {
            RestorationStatus::NotNeeded
        };
        if self.lock_held {
            self.env.release_lock();
            self.lock_held = false;
        }
        self.transition(AbPhase::Aborted);
        AbAbort {
            reason,
            failed_phase,
            completed_steps: self.entries.len(),
            restoration,
            trace: self.trace,
        }
    }

    fn run_sequence(&mut self) -> Result<Window, AbFailureReason> {
        self.transition(AbPhase::Validating);
        self.plan
            .validate()
            .map_err(|detail| AbFailureReason::InvalidPlan {
                detail: detail.to_owned(),
            })?;
        self.transition(AbPhase::AcquiringLock);
        self.env
            .acquire_lock()
            .map_err(|detail| AbFailureReason::LockContention { detail })?;
        self.lock_held = true;
        self.transition(AbPhase::StartingWindow);
        self.check_cancel()?;
        self.env.check_guards().map_err(map_env_failure)?;
        let expected = self.env.observe_conditions().map_err(map_env_failure)?;
        if expected.display_routing != Some(self.plan.baseline.conditions.gpu_mode) {
            return Err(AbFailureReason::Drift {
                drift: DriftKind::DisplayRouting,
                detail: "display routing does not match declared GPU mode".to_owned(),
            });
        }
        if expected.source != self.plan.baseline.conditions.source {
            return Err(AbFailureReason::Drift {
                drift: DriftKind::PowerSource,
                detail: "power source does not match declared configuration".to_owned(),
            });
        }
        if expected.cooling.profile != self.plan.baseline.conditions.platform {
            return Err(AbFailureReason::Drift {
                drift: DriftKind::Cooling,
                detail: "platform profile does not match declared configuration".to_owned(),
            });
        }
        let observed = self.settings.read_settings().map_err(|detail| {
            AbFailureReason::SettingsVerifyFailed {
                side: Side::Baseline,
                detail,
            }
        })?;
        if observed != self.plan.baseline_snapshot {
            return Err(AbFailureReason::SettingsVerifyFailed {
                side: Side::Baseline,
                detail: "initial CPU settings do not match baseline snapshot".to_owned(),
            });
        }
        self.current_side = Some(Side::Baseline);
        let window = self.collect_starting_window(&expected)?;
        self.temp_low = window.min_mc;
        self.temp_high = window.peak_mc;
        let meter = window.package_meter_available && self.plan.baseline.conditions.meter.is_some();
        let total_steps = 2 * (u16::from(self.plan.repetitions) + 1);
        for step in 0..total_steps {
            if step > 0 {
                self.wait_cooldown(step, &expected)?;
            }
            let side = if step.is_multiple_of(2) {
                Side::Baseline
            } else {
                Side::Candidate
            };
            let entry = self.execute_run(step, side, step < 2, &expected, meter)?;
            self.entries.push(entry);
        }
        Ok(window)
    }
}

impl From<&'static str> for AbFailureReason {
    fn from(value: &'static str) -> Self {
        Self::WindowFailed {
            detail: value.to_owned(),
        }
    }
}

#[doc = include_str!("../../../docs/benchmark-ab.md")]
pub fn run_ab<E, S, W>(
    plan: &AbPlan,
    env: &mut E,
    settings: &mut S,
    worker: &mut W,
) -> Result<AbRunResult, AbAbort>
where
    E: AbEnvironmentBackend,
    S: AbSettingsBackend,
    W: AbWorkerBackend,
{
    let mut runner = Runner {
        plan,
        env,
        settings,
        worker,
        phase: AbPhase::Validating,
        trace: Vec::new(),
        lock_held: false,
        settings_dirty: false,
        current_side: None,
        temp_low: u32::MAX,
        temp_high: 0,
        last_run_end_ms: None,
        entries: Vec::new(),
    };
    let window = match runner.run_sequence() {
        Ok(window) => window,
        Err(reason) => return Err(runner.abort(reason)),
    };
    match runner.verify_restoration() {
        RestorationStatus::Verified => {}
        RestorationStatus::Failed { reason } => {
            runner.settings_dirty = false;
            let mut abort = runner.abort(AbFailureReason::RestorationUnverified {
                detail: reason.clone(),
            });
            abort.restoration = RestorationStatus::Failed { reason };
            return Err(abort);
        }
        RestorationStatus::NotNeeded => {
            return Err(runner.abort(AbFailureReason::RestorationUnverified {
                detail: "restoration was not verified".to_owned(),
            }));
        }
    }
    runner.transition(AbPhase::Summarizing);
    let has_energy = runner
        .entries
        .iter()
        .skip(2)
        .all(|entry| entry.run.package_mj.is_some());
    let mut baseline = plan.baseline.clone();
    let mut candidate = plan.candidate.clone();
    if !has_energy {
        baseline.conditions.meter = None;
        candidate.conditions.meter = None;
        for entry in &mut runner.entries {
            entry.run.package_mj = None;
        }
    } else if baseline.conditions.meter.is_none() {
        baseline.conditions.meter = Some(PackageMeter::CpuPackageCounter);
        candidate.conditions.meter = Some(PackageMeter::CpuPackageCounter);
    }
    let session = Session {
        version: 2,
        baseline,
        candidate,
        repetitions: plan.repetitions,
        sequence: runner.entries.clone(),
        outcome: "completed".to_owned(),
        restoration: "verified".to_owned(),
    };
    let evidence =
        match AbEvidence::from_verified_session(session, runner.settings.is_hardware_verified()) {
            Ok(evidence) => evidence,
            Err(detail) => {
                return Err(runner.abort(AbFailureReason::Incomparable {
                    detail: detail.to_owned(),
                }));
            }
        };
    if let Err(detail) = evidence.validate() {
        return Err(runner.abort(AbFailureReason::Incomparable {
            detail: detail.to_owned(),
        }));
    }
    if runner.lock_held {
        runner.env.release_lock();
        runner.lock_held = false;
    }
    runner.transition(AbPhase::Completed);
    Ok(AbRunResult {
        evidence,
        window,
        trace: runner.trace,
    })
}
