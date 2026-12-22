use super::{
    Action, ActivationIntent, ActivationOrigin, AdmissionGates, Applications, ConflictState,
    EvidenceTrust, FailureSeverity, LifecycleConfig, LifecycleEngine, LifecycleInput,
    LifecycleIntent, RestoreIntent, Session, StepOutput,
};
use crate::{
    cooling::{self, Target},
    policy::{PolicyStore, PowerSource},
};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "effect", rename_all = "snake_case")]
pub enum ShadowEffect {
    None,
    Activated {
        workload: String,
        observed: cooling::State,
    },
    Restored {
        before: cooling::State,
    },
    Failed {
        key: String,
        severity: FailureSeverity,
        error: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShadowStep {
    pub index: usize,
    pub output: StepOutput,
    pub effect: ShadowEffect,
    pub observed_after: cooling::State,
    pub real_writes_attempted: u64,
}

#[derive(Clone)]
pub struct ShadowHarness {
    session: Session,
    engine: LifecycleEngine,
    observed: cooling::State,
    source: PowerSource,
    conflicts: ConflictState,
    gates: AdmissionGates,
    command: Option<String>,
    injected_failure: Option<(FailureSeverity, String)>,
    real_writes_attempted: u64,
    trace: Vec<ShadowStep>,
}

impl ShadowHarness {
    #[must_use]
    pub fn new(
        config: LifecycleConfig,
        boot_id: u64,
        initial_source: PowerSource,
        initial_cooling: cooling::State,
    ) -> Self {
        let mut session = Session::default();
        session.observe(Some(initial_source), 0);
        Self {
            session,
            engine: LifecycleEngine::new(config, boot_id),
            observed: initial_cooling,
            source: initial_source,
            conflicts: ConflictState::clear_managed(Some(initial_cooling)),
            gates: AdmissionGates::shadow_default(),
            command: None,
            injected_failure: None,
            real_writes_attempted: 0,
            trace: Vec::new(),
        }
    }

    #[must_use]
    pub const fn monitors_started(&self) -> bool {
        self.engine.monitors_started()
    }

    #[must_use]
    pub const fn real_writes_attempted(&self) -> u64 {
        self.real_writes_attempted
    }

    #[must_use]
    pub const fn observed(&self) -> cooling::State {
        self.observed
    }

    #[must_use]
    pub const fn engine(&self) -> &LifecycleEngine {
        &self.engine
    }

    #[must_use]
    pub const fn session(&self) -> &Session {
        &self.session
    }

    #[must_use]
    pub fn trace(&self) -> &[ShadowStep] {
        &self.trace
    }

    pub const fn set_gates(&mut self, gates: AdmissionGates) {
        self.gates = gates;
    }

    pub const fn set_conflicts(&mut self, mut conflicts: ConflictState) {
        if conflicts.cooling_observed.is_none() {
            conflicts.cooling_observed = Some(self.observed);
        }
        self.conflicts = conflicts;
    }

    pub const fn inject_drift(&mut self, drifted: cooling::State) {
        self.observed = drifted;
        self.conflicts.cooling_observed = Some(drifted);
    }

    pub fn inject_failure(&mut self, severity: FailureSeverity, error: &str) {
        self.injected_failure = Some((severity, error.to_owned()));
    }

    pub fn clear_quarantine(&mut self, key: &str) {
        self.engine.clear_quarantine(key);
    }

    pub const fn clear_safety_halt(&mut self) {
        self.engine.clear_safety_halt();
    }

    pub fn drop_snapshot(&mut self) {
        self.engine.drop_snapshot();
    }

    pub fn observe_power(&mut self, source: Option<PowerSource>, now_ms: u64) {
        self.session.observe(source, now_ms);
        if let Some(current) = source {
            self.source = current;
        }
    }

    pub fn wake(&mut self, now_ms: u64) {
        self.engine.wake(&mut self.session, now_ms);
    }

    pub fn reboot(&mut self, new_boot_id: u64, initial_cooling: cooling::State, now_ms: u64) {
        self.engine.set_boot_id(new_boot_id);
        self.session.wake(now_ms);
        self.observed = initial_cooling;
        self.conflicts.cooling_observed = Some(initial_cooling);
        self.command = None;
    }

    #[doc = include_str!("../../docs/shadow.md")]
    pub fn apply_action(
        &mut self,
        store: &PolicyStore,
        action: &Action,
        now_ms: u64,
    ) -> Result<(), String> {
        self.session.update(action, store, self.source, now_ms)
    }

    #[doc = include_str!("../../docs/shadow.md")]
    pub fn start_command(&mut self, workload: &str) -> Result<(), String> {
        if self.command.is_some() {
            return Err("command already active".into());
        }
        self.command = Some(workload.to_owned());
        Ok(())
    }

    #[doc = include_str!("../../docs/shadow.md")]
    pub fn exit_command(&mut self) -> Result<(), String> {
        if self.command.take().is_none() {
            return Err("no active command".into());
        }
        Ok(())
    }

    #[doc = include_str!("../../docs/shadow.md")]
    pub fn step(
        &mut self,
        store: &PolicyStore,
        now_ms: u64,
        battery_percent: Option<u8>,
        applications: Option<&Applications>,
        evidence_trust: EvidenceTrust,
    ) -> Result<ShadowStep, String> {
        let output = self.engine.evaluate(&LifecycleInput {
            store,
            session: &self.session,
            source: self.source,
            now_ms,
            battery_percent,
            applications,
            command: self.command.as_deref(),
            evidence_trust,
            conflicts: self.conflicts,
            gates: self.gates,
        })?;
        let effect = match &output.intent {
            LifecycleIntent::Activate(act) => self.apply_shadow_activation(act, now_ms),
            LifecycleIntent::Restore(rest) => self.apply_shadow_restore(rest, now_ms),
            LifecycleIntent::NoOp(_)
            | LifecycleIntent::Blocked(_)
            | LifecycleIntent::RestoreSkipped { .. } => ShadowEffect::None,
        };
        let step = ShadowStep {
            index: self.trace.len(),
            output,
            effect,
            observed_after: self.observed,
            real_writes_attempted: self.real_writes_attempted,
        };
        self.trace.push(step.clone());
        Ok(step)
    }

    fn apply_shadow_activation(&mut self, act: &ActivationIntent, now_ms: u64) -> ShadowEffect {
        let key = intent_key(act);
        if let Some((severity, error)) = self.injected_failure.take() {
            self.engine.record_failure(&key, now_ms, severity, &error);
            return ShadowEffect::Failed {
                key,
                severity,
                error,
            };
        }
        let after = Target::from_workload(&act.snapshot, self.observed.profile)
            .and_then(|target| target.resolve(self.observed))
            .unwrap_or(self.observed);
        if act.origin.is_override() {
            self.engine.capture_override_snapshot(
                act.workload.clone(),
                act.revision,
                act.source,
                self.observed,
                after,
            );
        }
        self.observed = after;
        self.conflicts.cooling_observed = Some(after);
        self.engine.mark_active(act);
        self.engine.record_success(&key);
        ShadowEffect::Activated {
            workload: act.workload.clone(),
            observed: after,
        }
    }

    fn apply_shadow_restore(&mut self, rest: &RestoreIntent, now_ms: u64) -> ShadowEffect {
        if let Some((severity, error)) = self.injected_failure.take() {
            self.engine
                .record_failure("restore", now_ms, severity, &error);
            return ShadowEffect::Failed {
                key: "restore".into(),
                severity,
                error,
            };
        }
        self.observed = rest.before;
        self.conflicts.cooling_observed = Some(rest.before);
        self.engine.mark_restored();
        ShadowEffect::Restored {
            before: rest.before,
        }
    }
}

fn intent_key(act: &ActivationIntent) -> String {
    match &act.origin {
        ActivationOrigin::Rule { id } => format!("rule:{id}"),
        _ => format!("workload:{}:{}", act.workload, act.source.as_str()),
    }
}
