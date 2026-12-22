use super::{Applications, Decision, Evidence, Restrictions, Session, Simulation};
use crate::{
    cooling::{self, Target},
    policy::{PolicyStore, PowerSource, ResolvedWorkload},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    #[default]
    ShadowOnly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorPolicy {
    #[default]
    DisabledByDefault,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateStatus {
    #[default]
    Unverified,
    Verified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerMode {
    #[default]
    ReadOnly,
    Managed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdmissionGates {
    pub controller_mode: ControllerMode,
    pub ownership: GateStatus,
    pub journal_clean: GateStatus,
    pub coordinated_apply: GateStatus,
    pub recovery_verified: GateStatus,
    pub live_gate_reviewed: GateStatus,
    pub monitor_policy: MonitorPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteDenial {
    ShadowModeOnly,
    IntentNotAdmitted,
    NotManagedMode,
    OwnershipUnverified,
    PendingJournal,
    CoordinatedApplyUnverified,
    RecoveryUnverified,
    LiveGateUnreviewed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "authorization", rename_all = "snake_case")]
pub enum WriteAuthorization {
    Denied { reason: WriteDenial },
}

impl AdmissionGates {
    #[must_use]
    pub const fn shadow_default() -> Self {
        Self {
            controller_mode: ControllerMode::ReadOnly,
            ownership: GateStatus::Unverified,
            journal_clean: GateStatus::Unverified,
            coordinated_apply: GateStatus::Unverified,
            recovery_verified: GateStatus::Unverified,
            live_gate_reviewed: GateStatus::Unverified,
            monitor_policy: MonitorPolicy::DisabledByDefault,
        }
    }

    #[doc = include_str!("../../docs/lifecycle.md")]
    pub const fn check_integration_ready(&self, intent_admitted: bool) -> Result<(), WriteDenial> {
        if !intent_admitted {
            return Err(WriteDenial::IntentNotAdmitted);
        }
        if !matches!(self.controller_mode, ControllerMode::Managed) {
            return Err(WriteDenial::NotManagedMode);
        }
        if !matches!(self.ownership, GateStatus::Verified) {
            return Err(WriteDenial::OwnershipUnverified);
        }
        if !matches!(self.journal_clean, GateStatus::Verified) {
            return Err(WriteDenial::PendingJournal);
        }
        if !matches!(self.coordinated_apply, GateStatus::Verified) {
            return Err(WriteDenial::CoordinatedApplyUnverified);
        }
        if !matches!(self.recovery_verified, GateStatus::Verified) {
            return Err(WriteDenial::RecoveryUnverified);
        }
        if !matches!(self.live_gate_reviewed, GateStatus::Verified) {
            return Err(WriteDenial::LiveGateUnreviewed);
        }
        Ok(())
    }

    #[must_use]
    pub const fn authorize_write(
        &self,
        mode: ExecutionMode,
        intent_admitted: bool,
    ) -> WriteAuthorization {
        let reason = match self.check_integration_ready(intent_admitted) {
            Err(denial) => denial,
            Ok(()) => match mode {
                ExecutionMode::ShadowOnly => WriteDenial::ShadowModeOnly,
            },
        };
        WriteAuthorization::Denied { reason }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceTrust {
    #[default]
    UntrustedClient,
    DaemonObserved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleConfig {
    pub rule_activate_delay_ms: u64,
    pub rule_release_delay_ms: u64,
    pub quarantine_threshold: u8,
    pub retry_backoff_ms: u64,
    pub monitor_policy: MonitorPolicy,
}

impl Default for LifecycleConfig {
    fn default() -> Self {
        Self {
            rule_activate_delay_ms: 2_000,
            rule_release_delay_ms: 2_000,
            quarantine_threshold: 3,
            retry_backoff_ms: 5_000,
            monitor_policy: MonitorPolicy::DisabledByDefault,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryState {
    #[default]
    Clear,
    Required,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionExclusivity {
    #[default]
    Free,
    Active,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JournalState {
    #[default]
    Clean,
    Pending,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnershipState {
    #[default]
    Unverified,
    Verified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevisionMatch {
    #[default]
    Current,
    Stale,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConflictState {
    pub recovery: RecoveryState,
    pub exclusivity: SessionExclusivity,
    pub journal: JournalState,
    pub ownership: OwnershipState,
    pub revision: RevisionMatch,
    pub cooling_observed: Option<cooling::State>,
}

impl ConflictState {
    #[must_use]
    pub const fn clear_managed(observed: Option<cooling::State>) -> Self {
        Self {
            recovery: RecoveryState::Clear,
            exclusivity: SessionExclusivity::Free,
            journal: JournalState::Clean,
            ownership: OwnershipState::Verified,
            revision: RevisionMatch::Current,
            cooling_observed: observed,
        }
    }

    #[must_use]
    pub const fn restrictions(&self) -> Restrictions {
        Restrictions {
            recovery: matches!(self.recovery, RecoveryState::Required),
            exclusive: matches!(self.exclusivity, SessionExclusivity::Active),
        }
    }

    #[must_use]
    pub const fn blocker(&self) -> Option<BlockReason> {
        if matches!(self.recovery, RecoveryState::Required) {
            return Some(BlockReason::RecoveryRequired);
        }
        if matches!(self.exclusivity, SessionExclusivity::Active) {
            return Some(BlockReason::ExclusiveSession);
        }
        if matches!(self.journal, JournalState::Pending) {
            return Some(BlockReason::PendingJournal);
        }
        if matches!(self.ownership, OwnershipState::Unverified) {
            return Some(BlockReason::OwnershipUnverified);
        }
        if matches!(self.revision, RevisionMatch::Stale) {
            return Some(BlockReason::StalePolicyRevision);
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotInvalidation {
    Wake,
    BootChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotStatus {
    Available,
    Consumed,
    Invalidated(SnapshotInvalidation),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverrideSnapshot {
    pub workload: String,
    pub revision: u64,
    pub source: PowerSource,
    pub wake_generation: u64,
    pub boot_id: u64,
    pub before: cooling::State,
    pub after: cooling::State,
    pub status: SnapshotStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum BlockReason {
    RecoveryRequired,
    ExclusiveSession,
    PendingJournal,
    OwnershipUnverified,
    StalePolicyRevision,
    UntrustedClientEvidence,
    SourceUnconfirmed,
    Quarantined { key: String, attempts: u8 },
    RetryBackoff { key: String, until_ms: u64 },
    SafetyCriticalHalted,
    NoEligibleVariant,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum RestoreBlocked {
    SnapshotLost,
    AlreadyConsumed,
    InvalidatedByWake,
    BootChanged,
    StaleRevision,
    SourceChanged,
    ObservedDrift,
    UnsafeTarget,
    Conflict { blocker: BlockReason },
    UntrustedEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum NoOpReason {
    Disabled,
    Paused,
    ConfirmingSource,
    NoDefault,
    AlreadyActive,
    Stabilizing { until_ms: u64 },
    ReleaseStabilizing { until_ms: u64 },
    ReconcileMatched,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "origin", rename_all = "snake_case")]
pub enum ActivationOrigin {
    Manual,
    Pinned,
    Command,
    Rule { id: String },
    SourceDefault,
}

impl ActivationOrigin {
    #[must_use]
    pub const fn is_override(&self) -> bool {
        matches!(self, Self::Manual | Self::Pinned | Self::Command)
    }

    #[must_use]
    pub const fn is_rule(&self) -> bool {
        matches!(self, Self::Rule { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivationIntent {
    pub workload: String,
    pub revision: u64,
    pub source: PowerSource,
    pub origin: ActivationOrigin,
    pub snapshot: ResolvedWorkload,
    pub protective: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreIntent {
    pub workload: String,
    pub revision: u64,
    pub source: PowerSource,
    pub before: cooling::State,
    pub current: cooling::State,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LifecycleIntent {
    Activate(ActivationIntent),
    Restore(RestoreIntent),
    NoOp(NoOpReason),
    Blocked(BlockReason),
    RestoreSkipped { reason: RestoreBlocked },
}

impl LifecycleIntent {
    #[must_use]
    pub const fn is_actionable(&self) -> bool {
        matches!(self, Self::Activate(_) | Self::Restore(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StepOutput {
    pub now_ms: u64,
    pub wake_generation: u64,
    pub decision: Decision,
    pub intent: LifecycleIntent,
    pub write_auth: WriteAuthorization,
    pub integration_ready: Result<(), WriteDenial>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureSeverity {
    Transient,
    SafetyCritical,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuarantineEntry {
    pub attempts: u8,
    pub last_failure_ms: u64,
    pub quarantined: bool,
    pub last_error: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveState {
    pub workload: String,
    pub revision: u64,
    pub source: PowerSource,
    pub origin: ActivationOrigin,
    pub snapshot: ResolvedWorkload,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingTransition {
    key: String,
    workload: String,
    since_ms: u64,
    releasing: bool,
}

pub struct LifecycleInput<'a> {
    pub store: &'a PolicyStore,
    pub session: &'a Session,
    pub source: PowerSource,
    pub now_ms: u64,
    pub battery_percent: Option<u8>,
    pub applications: Option<&'a Applications>,
    pub command: Option<&'a str>,
    pub evidence_trust: EvidenceTrust,
    pub conflicts: ConflictState,
    pub gates: AdmissionGates,
}

#[derive(Clone, Debug)]
pub struct LifecycleEngine {
    config: LifecycleConfig,
    mode: ExecutionMode,
    boot_id: u64,
    wake_generation: u64,
    active: Option<ActiveState>,
    override_snapshot: Option<OverrideSnapshot>,
    pending: Option<PendingTransition>,
    quarantine: BTreeMap<String, QuarantineEntry>,
    reconcile_required: bool,
    safety_halted: bool,
}

impl LifecycleEngine {
    #[must_use]
    pub const fn new(config: LifecycleConfig, boot_id: u64) -> Self {
        Self {
            config,
            mode: ExecutionMode::ShadowOnly,
            boot_id,
            wake_generation: 0,
            active: None,
            override_snapshot: None,
            pending: None,
            quarantine: BTreeMap::new(),
            reconcile_required: false,
            safety_halted: false,
        }
    }

    #[must_use]
    pub const fn mode(&self) -> ExecutionMode {
        self.mode
    }

    #[must_use]
    pub const fn monitors_started(&self) -> bool {
        match self.config.monitor_policy {
            MonitorPolicy::DisabledByDefault => false,
        }
    }

    #[must_use]
    pub const fn wake_generation(&self) -> u64 {
        self.wake_generation
    }

    #[must_use]
    pub const fn active(&self) -> Option<&ActiveState> {
        self.active.as_ref()
    }

    #[must_use]
    pub const fn override_snapshot(&self) -> Option<&OverrideSnapshot> {
        self.override_snapshot.as_ref()
    }

    #[must_use]
    pub const fn safety_halted(&self) -> bool {
        self.safety_halted
    }

    #[must_use]
    pub fn quarantine_entry(&self, key: &str) -> Option<&QuarantineEntry> {
        self.quarantine.get(key)
    }

    pub fn wake(&mut self, session: &mut Session, now_ms: u64) {
        self.wake_generation = self.wake_generation.saturating_add(1);
        session.wake(now_ms);
        self.pending = None;
        self.reconcile_required = true;
        if let Some(snapshot) = &mut self.override_snapshot
            && matches!(snapshot.status, SnapshotStatus::Available)
        {
            snapshot.status = SnapshotStatus::Invalidated(SnapshotInvalidation::Wake);
        }
    }

    pub fn set_boot_id(&mut self, boot_id: u64) {
        if self.boot_id != boot_id {
            self.boot_id = boot_id;
            self.active = None;
            self.pending = None;
            self.reconcile_required = true;
            if let Some(snapshot) = &mut self.override_snapshot
                && matches!(snapshot.status, SnapshotStatus::Available)
            {
                snapshot.status = SnapshotStatus::Invalidated(SnapshotInvalidation::BootChanged);
            }
        }
    }

    pub fn capture_override_snapshot(
        &mut self,
        workload: String,
        revision: u64,
        source: PowerSource,
        before: cooling::State,
        after: cooling::State,
    ) {
        self.override_snapshot = Some(OverrideSnapshot {
            workload,
            revision,
            source,
            wake_generation: self.wake_generation,
            boot_id: self.boot_id,
            before,
            after,
            status: SnapshotStatus::Available,
        });
    }

    pub fn drop_snapshot(&mut self) {
        self.override_snapshot = None;
    }

    pub fn mark_active(&mut self, intent: &ActivationIntent) {
        self.active = Some(ActiveState {
            workload: intent.workload.clone(),
            revision: intent.revision,
            source: intent.source,
            origin: intent.origin.clone(),
            snapshot: intent.snapshot.clone(),
        });
        self.pending = None;
        self.reconcile_required = false;
    }

    pub fn mark_restored(&mut self) {
        self.active = None;
        self.pending = None;
        self.reconcile_required = false;
        if let Some(snapshot) = &mut self.override_snapshot {
            snapshot.status = SnapshotStatus::Consumed;
        }
    }

    pub fn record_failure(
        &mut self,
        key: &str,
        now_ms: u64,
        severity: FailureSeverity,
        error: &str,
    ) {
        let threshold = self.config.quarantine_threshold.max(1);
        let entry = self
            .quarantine
            .entry(key.to_owned())
            .or_insert_with(|| QuarantineEntry {
                attempts: 0,
                last_failure_ms: now_ms,
                quarantined: false,
                last_error: String::new(),
            });
        entry.attempts = entry.attempts.saturating_add(1);
        entry.last_failure_ms = now_ms;
        error.clone_into(&mut entry.last_error);
        if entry.attempts >= threshold {
            entry.quarantined = true;
        }
        if matches!(severity, FailureSeverity::SafetyCritical) {
            self.safety_halted = true;
        }
    }

    pub fn record_success(&mut self, key: &str) {
        if let Some(entry) = self.quarantine.get_mut(key)
            && !entry.quarantined
        {
            entry.attempts = 0;
            entry.last_error.clear();
        }
    }

    pub fn clear_quarantine(&mut self, key: &str) {
        self.quarantine.remove(key);
    }

    pub const fn clear_safety_halt(&mut self) {
        self.safety_halted = false;
    }

    #[doc = include_str!("../../docs/lifecycle.md")]
    pub fn evaluate(&mut self, input: &LifecycleInput<'_>) -> Result<StepOutput, String> {
        let simulation = input.session.explain(
            input.store,
            input.source,
            input.now_ms,
            input.battery_percent,
            input.conflicts.restrictions(),
            Evidence {
                applications: input.applications,
                command: input.command,
            },
        )?;
        let intent = self.decide_intent(input, &simulation);
        let actionable = intent.is_actionable();
        let integration_ready = input.gates.check_integration_ready(actionable);
        let write_auth = input.gates.authorize_write(self.mode, actionable);
        Ok(StepOutput {
            now_ms: input.now_ms,
            wake_generation: self.wake_generation,
            decision: simulation.decision,
            intent,
            write_auth,
            integration_ready,
        })
    }

    fn decide_intent(
        &mut self,
        input: &LifecycleInput<'_>,
        simulation: &Simulation,
    ) -> LifecycleIntent {
        if self.safety_halted {
            self.pending = None;
            return LifecycleIntent::Blocked(BlockReason::SafetyCriticalHalted);
        }
        if let Some(blocker) = input.conflicts.blocker() {
            self.pending = None;
            return LifecycleIntent::Blocked(blocker);
        }
        if untrusted_app_decision(input, &simulation.decision) {
            self.pending = None;
            return LifecycleIntent::Blocked(BlockReason::UntrustedClientEvidence);
        }
        match &simulation.decision {
            Decision::Recovery => {
                self.pending = None;
                LifecycleIntent::Blocked(BlockReason::RecoveryRequired)
            }
            Decision::Exclusive => {
                self.pending = None;
                LifecycleIntent::Blocked(BlockReason::ExclusiveSession)
            }
            Decision::Paused => {
                self.pending = None;
                LifecycleIntent::NoOp(NoOpReason::Paused)
            }
            Decision::ConfirmingSource => {
                self.pending = None;
                LifecycleIntent::NoOp(NoOpReason::ConfirmingSource)
            }
            Decision::Disabled => self.handle_no_target(input, NoOpReason::Disabled),
            Decision::NoDefault => self.handle_no_target(input, NoOpReason::NoDefault),
            Decision::Manual { workload } => {
                self.plan_activation(input, simulation, workload, ActivationOrigin::Manual, None)
            }
            Decision::Pinned { workload } => {
                self.plan_activation(input, simulation, workload, ActivationOrigin::Pinned, None)
            }
            Decision::Command { workload } => {
                self.plan_activation(input, simulation, workload, ActivationOrigin::Command, None)
            }
            Decision::Rule { workload, rule } => self.plan_activation(
                input,
                simulation,
                workload,
                ActivationOrigin::Rule { id: rule.clone() },
                Some(rule.as_str()),
            ),
            Decision::SourceDefault { workload } => self.plan_activation(
                input,
                simulation,
                workload,
                ActivationOrigin::SourceDefault,
                None,
            ),
        }
    }

    fn handle_no_target(
        &mut self,
        input: &LifecycleInput<'_>,
        idle: NoOpReason,
    ) -> LifecycleIntent {
        self.pending = None;
        let override_ended = self.active.as_ref().is_some_and(|a| a.origin.is_override())
            || self.override_snapshot.is_some();
        if !override_ended {
            return LifecycleIntent::NoOp(idle);
        }
        match self.check_restore_eligibility(input) {
            Ok(intent) => {
                if let Some(snapshot) = &mut self.override_snapshot {
                    snapshot.status = SnapshotStatus::Consumed;
                }
                LifecycleIntent::Restore(intent)
            }
            Err(reason) => {
                self.active = None;
                LifecycleIntent::RestoreSkipped { reason }
            }
        }
    }

    fn check_restore_eligibility(
        &self,
        input: &LifecycleInput<'_>,
    ) -> Result<RestoreIntent, RestoreBlocked> {
        if matches!(input.evidence_trust, EvidenceTrust::UntrustedClient)
            && input.applications.is_some()
        {
            return Err(RestoreBlocked::UntrustedEvidence);
        }
        if let Some(blocker) = input.conflicts.blocker() {
            return Err(RestoreBlocked::Conflict { blocker });
        }
        let Some(snapshot) = &self.override_snapshot else {
            return Err(RestoreBlocked::SnapshotLost);
        };
        match snapshot.status {
            SnapshotStatus::Available => (),
            SnapshotStatus::Consumed => return Err(RestoreBlocked::AlreadyConsumed),
            SnapshotStatus::Invalidated(SnapshotInvalidation::Wake) => {
                return Err(RestoreBlocked::InvalidatedByWake);
            }
            SnapshotStatus::Invalidated(SnapshotInvalidation::BootChanged) => {
                return Err(RestoreBlocked::BootChanged);
            }
        }
        if snapshot.boot_id != self.boot_id {
            return Err(RestoreBlocked::BootChanged);
        }
        if snapshot.wake_generation != self.wake_generation {
            return Err(RestoreBlocked::InvalidatedByWake);
        }
        if snapshot.revision != input.store.revision {
            return Err(RestoreBlocked::StaleRevision);
        }
        if snapshot.source != input.source || !input.session.confirmed(input.source) {
            return Err(RestoreBlocked::SourceChanged);
        }
        if input.conflicts.cooling_observed != Some(snapshot.after) {
            return Err(RestoreBlocked::ObservedDrift);
        }
        if snapshot.before.restore_target().is_none() {
            return Err(RestoreBlocked::UnsafeTarget);
        }
        Ok(RestoreIntent {
            workload: snapshot.workload.clone(),
            revision: snapshot.revision,
            source: snapshot.source,
            before: snapshot.before,
            current: snapshot.after,
        })
    }

    fn plan_activation(
        &mut self,
        input: &LifecycleInput<'_>,
        simulation: &Simulation,
        workload: &str,
        origin: ActivationOrigin,
        rule_id: Option<&str>,
    ) -> LifecycleIntent {
        let Some(snapshot) = simulation.snapshot.clone() else {
            self.pending = None;
            return LifecycleIntent::Blocked(BlockReason::NoEligibleVariant);
        };
        if !input.session.confirmed(input.source) && input.source != PowerSource::Battery {
            self.pending = None;
            return LifecycleIntent::Blocked(BlockReason::SourceUnconfirmed);
        }
        let key = quarantine_key(rule_id, workload, input.source);
        if let Some(blocked) = self.check_quarantine(&key, input.now_ms) {
            self.pending = None;
            return LifecycleIntent::Blocked(blocked);
        }
        if self.reconcile_required && matches_observed(input.conflicts.cooling_observed, &snapshot)
        {
            self.active = Some(ActiveState {
                workload: workload.to_owned(),
                revision: snapshot.store_revision,
                source: input.source,
                origin,
                snapshot,
            });
            self.reconcile_required = false;
            self.pending = None;
            return LifecycleIntent::NoOp(NoOpReason::ReconcileMatched);
        }
        if self.is_already_active(workload, input.source, &snapshot) {
            self.pending = None;
            return LifecycleIntent::NoOp(NoOpReason::AlreadyActive);
        }
        let protective = input.source == PowerSource::Battery
            && self
                .active
                .as_ref()
                .is_none_or(|a| a.source != PowerSource::Battery);
        if let Some(wait) = self.check_stabilization(
            input.store,
            &origin,
            &key,
            workload,
            input.now_ms,
            protective,
        ) {
            return LifecycleIntent::NoOp(wait);
        }
        self.pending = None;
        LifecycleIntent::Activate(ActivationIntent {
            workload: workload.to_owned(),
            revision: snapshot.store_revision,
            source: input.source,
            origin,
            snapshot,
            protective,
        })
    }

    fn check_quarantine(&self, key: &str, now_ms: u64) -> Option<BlockReason> {
        let entry = self.quarantine.get(key)?;
        if entry.quarantined {
            return Some(BlockReason::Quarantined {
                key: key.to_owned(),
                attempts: entry.attempts,
            });
        }
        if entry.attempts > 0 {
            let until_ms = entry
                .last_failure_ms
                .saturating_add(self.config.retry_backoff_ms);
            if now_ms < until_ms {
                return Some(BlockReason::RetryBackoff {
                    key: key.to_owned(),
                    until_ms,
                });
            }
        }
        None
    }

    fn is_already_active(
        &self,
        workload: &str,
        source: PowerSource,
        snapshot: &ResolvedWorkload,
    ) -> bool {
        !self.reconcile_required
            && self.active.as_ref().is_some_and(|a| {
                a.workload == workload
                    && a.source == source
                    && a.revision == snapshot.store_revision
                    && a.snapshot == *snapshot
            })
    }

    fn check_stabilization(
        &mut self,
        store: &PolicyStore,
        origin: &ActivationOrigin,
        key: &str,
        workload: &str,
        now_ms: u64,
        protective: bool,
    ) -> Option<NoOpReason> {
        if protective || origin.is_override() {
            return None;
        }
        let app_rule = match origin {
            ActivationOrigin::Rule { id } => store
                .rules
                .iter()
                .find(|r| r.id == *id)
                .is_some_and(|r| r.when.running.is_some() || r.when.focused.is_some()),
            _ => false,
        };
        let leaving_rule = matches!(origin, ActivationOrigin::SourceDefault)
            && self.active.as_ref().is_some_and(|a| a.origin.is_rule());
        let (delay, releasing) = if app_rule {
            (self.config.rule_activate_delay_ms, false)
        } else if leaving_rule {
            (self.config.rule_release_delay_ms, true)
        } else {
            return None;
        };
        if delay == 0 {
            return None;
        }
        let since_ms = match &self.pending {
            Some(p) if p.key == key && p.workload == workload && p.releasing == releasing => {
                p.since_ms
            }
            _ => {
                self.pending = Some(PendingTransition {
                    key: key.to_owned(),
                    workload: workload.to_owned(),
                    since_ms: now_ms,
                    releasing,
                });
                now_ms
            }
        };
        let until_ms = since_ms.saturating_add(delay);
        if now_ms < until_ms {
            return Some(if releasing {
                NoOpReason::ReleaseStabilizing { until_ms }
            } else {
                NoOpReason::Stabilizing { until_ms }
            });
        }
        None
    }
}

fn untrusted_app_decision(input: &LifecycleInput<'_>, decision: &Decision) -> bool {
    if !matches!(input.evidence_trust, EvidenceTrust::UntrustedClient) {
        return false;
    }
    match decision {
        Decision::Rule { rule, .. } => input
            .store
            .rules
            .iter()
            .find(|r| r.id == *rule)
            .is_some_and(|r| r.when.running.is_some() || r.when.focused.is_some()),
        _ => false,
    }
}

fn quarantine_key(rule_id: Option<&str>, workload: &str, source: PowerSource) -> String {
    match rule_id {
        Some(id) => format!("rule:{id}"),
        None => format!("workload:{workload}:{}", source.as_str()),
    }
}

fn matches_observed(observed: Option<cooling::State>, snapshot: &ResolvedWorkload) -> bool {
    let Some(state) = observed else {
        return false;
    };
    let Some(target) = Target::from_workload(snapshot, state.profile) else {
        return false;
    };
    target
        .resolve(state)
        .is_some_and(|resolved| resolved == state)
}
