use std::io::{Error, Result};
use tuf_core::{
    cooling::{self, FanState},
    coordinated::{
        CONTRACT_VERSION, ExecutionMode, Mutations, Outcome, Proposal, Receipt, Stage, StageRecord,
        StageStatus, Verification,
    },
    cpu::{self, Frequency, Limits, Policy},
    policy::{PlatformProfile, PolicyStore, PowerSource},
};

const LIVE_BLOCKED_REASON: &str = "coordinated platform, cooling and CPU execution is disabled on live hardware until combined durable recovery and physical gates are reviewed";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Boundary {
    Live,
    Simulated,
}

pub(super) trait Backend {
    fn check_environment(&self) -> Result<()>;
    fn power_source(&self) -> Result<PowerSource>;
    fn policy_store(&self) -> Result<PolicyStore>;
    fn read_cooling(&self) -> Result<cooling::State>;
    fn fan_rpm(&self) -> Result<[Option<u32>; 2]>;
    fn set_profile(&self, profile: PlatformProfile) -> Result<()>;
    fn stage_fan(&self, gpu: bool, fan: FanState) -> Result<()>;
    fn activate_fan(&self, gpu: bool, enabled: bool) -> Result<()>;
    fn ryzen_preflight(&self) -> Result<()>;
    fn read_frequency(&self) -> Result<Frequency>;
    fn set_boost(&self, on: bool) -> Result<()>;
    fn set_epp(&self, id: usize, from: &Policy, to: &str) -> Result<()>;
    fn set_co(&self, steps: i8) -> Result<()>;
    fn read_limits(&self) -> Result<Limits>;
    fn set_limits(&self, limits: Limits) -> Result<()>;
    fn wait_ms(&self, ms: u64);
}

struct Runner<'a, B: Backend> {
    backend: &'a B,
    proposal: &'a Proposal,
    mutations: Mutations,
    cooling_verified_before_cpu: bool,
    co_acknowledged: Option<i8>,
    stages: Vec<StageRecord>,
}

impl<'a, B: Backend> Runner<'a, B> {
    fn new(backend: &'a B, proposal: &'a Proposal) -> Self {
        Self {
            backend,
            proposal,
            mutations: Mutations::default(),
            cooling_verified_before_cpu: false,
            co_acknowledged: None,
            stages: Vec::with_capacity(Stage::ORDER.len()),
        }
    }

    fn guard_ac_and_env(&self) -> Result<()> {
        self.backend.check_environment()?;
        if self.backend.power_source()? != PowerSource::Ac {
            return Err(Error::other(
                "power source is no longer unambiguous conventional AC",
            ));
        }
        Ok(())
    }

    fn check_rpm(&self) -> Result<()> {
        if self
            .backend
            .fan_rpm()?
            .iter()
            .any(|rpm| rpm.is_none_or(|n| n == 0))
        {
            return Err(Error::other(
                "both fan tachometers must report rotation before CPU execution",
            ));
        }
        Ok(())
    }

    fn verify_cooling(&self, expected: cooling::State) -> Result<()> {
        if self.backend.read_cooling()? != expected {
            return Err(Error::other(
                "platform, curve points or enable flags mismatch",
            ));
        }
        Ok(())
    }

    fn verify_frequency(&self, expected: &Frequency) -> Result<()> {
        self.guard_ac_and_env()?;
        if self.backend.read_frequency()? != *expected {
            return Err(Error::other("boost, governor, topology or EPP changed"));
        }
        Ok(())
    }

    fn check_limits(&self, expected: &Frequency, target: Limits) -> Result<bool> {
        self.verify_frequency(expected)?;
        let observed = self.backend.read_limits()?;
        self.verify_frequency(expected)?;
        Ok(observed == target)
    }

    fn record(
        &mut self,
        stage: Stage,
        status: StageStatus,
        writes_issued: bool,
        recheck_passed: bool,
        detail: Option<String>,
    ) {
        self.stages.push(StageRecord {
            stage,
            status,
            writes_issued,
            recheck_passed,
            detail,
        });
    }

    fn stage_preflight(&mut self) -> Result<()> {
        self.guard_ac_and_env()?;
        if self.proposal.source != PowerSource::Ac {
            return Err(Error::other("proposal source is not conventional AC"));
        }
        if self.proposal.cpu_settings.curve_optimizer_steps != 0 {
            return Err(Error::other("negative CO is forbidden"));
        }
        let store = self.backend.policy_store()?;
        if self.proposal.stale(&store) {
            return Err(Error::other("stale policy revision or workload definition"));
        }
        if self
            .proposal
            .cooling_target
            .resolve(self.proposal.cooling_before)
            != Some(self.proposal.cooling_desired)
        {
            return Err(Error::other("cooling target no longer resolves"));
        }
        self.backend.ryzen_preflight()?;
        self.check_rpm()?;
        self.verify_cooling(self.proposal.cooling_before)?;
        self.verify_frequency(&self.proposal.cpu_before.frequency)?;
        if !self.check_limits(
            &self.proposal.cpu_before.frequency,
            self.proposal.cpu_before.limits,
        )? {
            return Err(Error::other("observed CPU limits changed before write"));
        }
        self.guard_ac_and_env()?;
        self.record(Stage::Preflight, StageStatus::Passed, false, true, None);
        Ok(())
    }

    fn stage_platform(&mut self) -> Result<()> {
        self.guard_ac_and_env()?;
        let from = self.proposal.cooling_before;
        let to = self.proposal.cooling_desired;
        if from.profile == to.profile {
            if self.backend.read_cooling()?.profile != to.profile {
                return Err(Error::other("platform profile drifted before cooling"));
            }
            self.record(
                Stage::Platform,
                StageStatus::SkippedUnchanged,
                false,
                true,
                None,
            );
            return Ok(());
        }
        self.verify_cooling(from)?;
        self.mutations.writes_issued = true;
        self.mutations.cooling_mutated = true;
        self.backend.set_profile(to.profile)?;
        self.guard_ac_and_env()?;
        if self.backend.read_cooling()?.profile != to.profile {
            return Err(Error::other("platform profile readback mismatch"));
        }
        self.record(Stage::Platform, StageStatus::Passed, true, true, None);
        Ok(())
    }

    fn release_cooling(&self) -> Result<cooling::State> {
        let mut now = self.backend.read_cooling()?;
        if now.cpu.enabled {
            self.backend.activate_fan(false, false)?;
            now = self.backend.read_cooling()?;
        }
        if now.gpu.enabled {
            self.backend.activate_fan(true, false)?;
            now = self.backend.read_cooling()?;
        }
        if now != now.factory() {
            return Err(Error::other("factory cooling release failed"));
        }
        Ok(now)
    }

    fn stage_cooling_pair(&mut self) -> Result<()> {
        self.guard_ac_and_env()?;
        let desired = self.proposal.cooling_desired;
        let current = self.backend.read_cooling()?;
        if current == desired {
            self.record(
                Stage::CoolingPair,
                StageStatus::SkippedUnchanged,
                false,
                true,
                None,
            );
            return Ok(());
        }
        if current.profile != desired.profile {
            return Err(Error::other("platform profile changed before cooling pair"));
        }
        self.mutations.writes_issued = true;
        self.mutations.cooling_mutated = true;
        let released = self.release_cooling()?;
        if released.profile != desired.profile {
            return Err(Error::other("platform profile changed during release"));
        }
        if released.cpu != desired.factory().cpu {
            self.backend.stage_fan(false, desired.cpu)?;
        }
        if released.gpu != desired.factory().gpu {
            self.backend.stage_fan(true, desired.gpu)?;
        }
        self.verify_cooling(desired.factory())?;
        if desired.cpu.enabled || desired.gpu.enabled {
            if desired.cpu.enabled {
                self.backend.activate_fan(false, true)?;
                self.verify_cooling(cooling::State {
                    cpu: desired.cpu,
                    ..desired.factory()
                })?;
            }
            if desired.gpu.enabled {
                self.backend.activate_fan(true, true)?;
            }
        }
        self.verify_cooling(desired)?;
        self.verify_cooling(desired)?;
        self.guard_ac_and_env()?;
        self.record(Stage::CoolingPair, StageStatus::Passed, true, true, None);
        Ok(())
    }

    fn stage_cooling_gate(&mut self) -> Result<()> {
        self.guard_ac_and_env()?;
        self.verify_cooling(self.proposal.cooling_desired)?;
        self.check_rpm()?;
        self.verify_frequency(&self.proposal.cpu_before.frequency)?;
        if !self.check_limits(
            &self.proposal.cpu_before.frequency,
            self.proposal.cpu_before.limits,
        )? {
            return Err(Error::other("CPU limits drifted before CPU stage"));
        }
        self.cooling_verified_before_cpu = true;
        self.record(Stage::CoolingGate, StageStatus::Passed, false, true, None);
        Ok(())
    }

    fn stage_cpu_disable_boost(&mut self) -> Result<()> {
        let before = &self.proposal.cpu_before.frequency;
        self.verify_frequency(before)?;
        if before.boost {
            self.mutations.writes_issued = true;
            self.mutations.cpu_mutated = true;
            self.backend.set_boost(false)?;
            self.verify_frequency(&before.with_boost(false))?;
            self.record(
                Stage::CpuDisableBoost,
                StageStatus::Passed,
                true,
                true,
                None,
            );
        } else {
            self.record(
                Stage::CpuDisableBoost,
                StageStatus::SkippedUnchanged,
                false,
                true,
                None,
            );
        }
        Ok(())
    }

    fn stage_cpu_clear_co(&mut self) -> Result<()> {
        let off = self.proposal.cpu_before.frequency.with_boost(false);
        self.verify_frequency(&off)?;
        self.mutations.writes_issued = true;
        self.mutations.cpu_mutated = true;
        self.backend.set_co(0)?;
        self.co_acknowledged = Some(0);
        self.verify_frequency(&off)?;
        self.record(Stage::CpuClearCo, StageStatus::Passed, true, true, None);
        Ok(())
    }

    fn stage_cpu_preferences(&mut self) -> Result<()> {
        let mut expected = self.proposal.cpu_before.frequency.with_boost(false);
        let staged = self.proposal.cpu_target.frequency.with_boost(false);
        let mut changed = false;
        for (id, target_policy) in staged.policies.iter().enumerate() {
            let current_policy = expected
                .policies
                .get(id)
                .ok_or_else(|| Error::other("missing CPU policy"))?
                .clone();
            if target_policy.epp != current_policy.epp {
                self.verify_frequency(&expected)?;
                self.mutations.writes_issued = true;
                self.mutations.cpu_mutated = true;
                changed = true;
                self.backend
                    .set_epp(id, &current_policy, &target_policy.epp)?;
                if let Some(slot) = expected.policies.get_mut(id) {
                    slot.epp.clone_from(&target_policy.epp);
                }
            }
        }
        self.verify_frequency(&staged)?;
        let status = if changed {
            StageStatus::Passed
        } else {
            StageStatus::SkippedUnchanged
        };
        self.record(Stage::CpuPreferences, status, changed, true, None);
        Ok(())
    }

    fn stage_cpu_limits(&mut self) -> Result<()> {
        let staged = self.proposal.cpu_target.frequency.with_boost(false);
        if !self.check_limits(&staged, self.proposal.cpu_before.limits)? {
            return Err(Error::other("CPU limits changed before limit write"));
        }
        self.mutations.writes_issued = true;
        self.mutations.cpu_mutated = true;
        self.backend.set_limits(self.proposal.cpu_target.limits)?;
        let mut converged = false;
        for ms in [400, 200, 400, 600] {
            self.backend.wait_ms(ms);
            if self.check_limits(&staged, self.proposal.cpu_target.limits)? {
                converged = true;
                break;
            }
        }
        if !converged {
            return Err(Error::other("CPU limits did not converge after four reads"));
        }
        self.record(Stage::CpuLimits, StageStatus::Passed, true, true, None);
        Ok(())
    }

    fn stage_cpu_boost(&mut self) -> Result<()> {
        let staged = self.proposal.cpu_target.frequency.with_boost(false);
        self.verify_frequency(&staged)?;
        if self.proposal.cpu_target.frequency.boost {
            self.mutations.writes_issued = true;
            self.mutations.cpu_mutated = true;
            self.backend.set_boost(true)?;
            if !self.check_limits(
                &self.proposal.cpu_target.frequency,
                self.proposal.cpu_target.limits,
            )? {
                return Err(Error::other("CPU limits changed after boost"));
            }
            self.record(Stage::CpuBoost, StageStatus::Passed, true, true, None);
        } else {
            if !self.check_limits(&staged, self.proposal.cpu_target.limits)? {
                return Err(Error::other("CPU limits drifted after limit stage"));
            }
            self.record(
                Stage::CpuBoost,
                StageStatus::SkippedUnchanged,
                false,
                true,
                None,
            );
        }
        Ok(())
    }

    fn stage_final_recheck(&mut self) -> Result<()> {
        self.guard_ac_and_env()?;
        self.verify_cooling(self.proposal.cooling_desired)?;
        self.check_rpm()?;
        if !self.check_limits(
            &self.proposal.cpu_target.frequency,
            self.proposal.cpu_target.limits,
        )? {
            return Err(Error::other("CPU limits failed final recheck"));
        }
        self.guard_ac_and_env()?;
        self.record(Stage::FinalRecheck, StageStatus::Passed, false, true, None);
        Ok(())
    }

    fn dispatch(&mut self, stage: Stage) -> Result<()> {
        match stage {
            Stage::Preflight => self.stage_preflight(),
            Stage::Platform => self.stage_platform(),
            Stage::CoolingPair => self.stage_cooling_pair(),
            Stage::CoolingGate => self.stage_cooling_gate(),
            Stage::CpuDisableBoost => self.stage_cpu_disable_boost(),
            Stage::CpuClearCo => self.stage_cpu_clear_co(),
            Stage::CpuPreferences => self.stage_cpu_preferences(),
            Stage::CpuLimits => self.stage_cpu_limits(),
            Stage::CpuBoost => self.stage_cpu_boost(),
            Stage::FinalRecheck => self.stage_final_recheck(),
        }
    }

    fn run_stage(&mut self, stage: Stage) -> Result<()> {
        let writes_before = self.mutations.writes_issued;
        if let Err(err) = self.dispatch(stage) {
            let reason = err.to_string();
            let wrote = self.mutations.writes_issued && !writes_before;
            self.record(stage, StageStatus::Failed, wrote, false, Some(reason));
            return Err(err);
        }
        Ok(())
    }

    fn finish(self, failed: Option<(Stage, String)>) -> Receipt {
        let observed_cooling = self.backend.read_cooling().ok();
        let observed_cpu = self
            .backend
            .read_frequency()
            .ok()
            .zip(self.backend.read_limits().ok())
            .map(|(frequency, limits)| cpu::Snapshot { frequency, limits });
        let (outcome, workload_applied, recovery_required, failed_stage, failure_reason) =
            match failed {
                None => (Outcome::Applied, true, false, None, None),
                Some((stage, reason)) if self.mutations.writes_issued => (
                    Outcome::HaltedAfterWrite,
                    false,
                    true,
                    Some(stage),
                    Some(reason),
                ),
                Some((stage, reason)) => {
                    (Outcome::Refused, false, false, Some(stage), Some(reason))
                }
            };
        Receipt {
            contract_version: CONTRACT_VERSION,
            execution_mode: ExecutionMode::Simulated,
            workload: self.proposal.workload.clone(),
            revision: self.proposal.revision,
            source: self.proposal.source,
            outcome,
            workload_applied,
            mutations: self.mutations,
            verification: Verification {
                cooling_verified_before_cpu: self.cooling_verified_before_cpu,
                increases_cpu_demand: self.proposal.increases_cpu_demand,
                recovery_required,
            },
            co_acknowledged: self.co_acknowledged,
            co_readback: None,
            before_cooling: self.proposal.cooling_before,
            target_cooling: self.proposal.cooling_desired,
            observed_cooling,
            before_cpu: self.proposal.cpu_before.clone(),
            target_cpu: self.proposal.cpu_target.clone(),
            observed_cpu,
            failed_stage,
            failure_reason,
            stages: self.stages,
        }
    }
}

pub(super) fn execute(boundary: Boundary, backend: &impl Backend, proposal: &Proposal) -> Receipt {
    if boundary == Boundary::Live {
        let reason = LIVE_BLOCKED_REASON.to_owned();
        return Receipt {
            contract_version: CONTRACT_VERSION,
            execution_mode: ExecutionMode::LiveBlocked,
            workload: proposal.workload.clone(),
            revision: proposal.revision,
            source: proposal.source,
            outcome: Outcome::Refused,
            workload_applied: false,
            mutations: Mutations::default(),
            verification: Verification {
                cooling_verified_before_cpu: false,
                increases_cpu_demand: proposal.increases_cpu_demand,
                recovery_required: false,
            },
            co_acknowledged: None,
            co_readback: None,
            before_cooling: proposal.cooling_before,
            target_cooling: proposal.cooling_desired,
            observed_cooling: None,
            before_cpu: proposal.cpu_before.clone(),
            target_cpu: proposal.cpu_target.clone(),
            observed_cpu: None,
            failed_stage: Some(Stage::Preflight),
            failure_reason: Some(reason.clone()),
            stages: vec![StageRecord {
                stage: Stage::Preflight,
                status: StageStatus::Failed,
                writes_issued: false,
                recheck_passed: false,
                detail: Some(reason),
            }],
        };
    }
    let mut runner = Runner::new(backend, proposal);
    for stage in Stage::ORDER {
        if let Err(err) = runner.run_stage(stage) {
            return runner.finish(Some((stage, err.to_string())));
        }
    }
    runner.finish(None)
}

#[cfg(test)]
mod tests;
