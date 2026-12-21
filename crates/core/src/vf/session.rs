use super::review::Limits;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub boot_id: String,
    pub client_uid: u32,
    pub client_pid: u32,
    pub backend_pid: u32,
    pub backend_invocation: [u8; 16],
    pub socket_dev: u64,
    pub socket_ino: u64,
    pub adapter_id: String,
    pub profile_name: Option<String>,
    pub profile_revision: u64,
    pub expires_at_ms: u64,
}

impl Binding {
    #[must_use]
    pub fn valid(&self, now_ms: u64) -> bool {
        !self.boot_id.is_empty()
            && !self.boot_id.contains(char::is_whitespace)
            && self.client_pid >= 2
            && self.backend_pid >= 2
            && self.backend_invocation != [0; 16]
            && !self.adapter_id.is_empty()
            && now_ms < self.expires_at_ms
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Domain {
    VfCurve,
    GraphicsOffsets,
    MemoryOffsets,
    ClockLocks,
    PowerCap,
    PowerMizer,
    VoltageBoost,
    Fans,
    ThermalTarget,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BeforeImage {
    pub gpu_entry_present: bool,
    pub config_revision: u64,
    pub raw_entry: Option<Value>,
    pub independent_observations: BTreeMap<Domain, Value>,
    pub recoverable_domains: BTreeSet<Domain>,
}

impl BeforeImage {
    #[must_use]
    pub fn consistent(&self) -> bool {
        self.gpu_entry_present == self.raw_entry.is_some()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Readback {
    Verified(Value),
    ZeroAmbiguous,
    Cached,
    Missing,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DomainVerdict {
    Verified,
    AmbiguousZero,
    MissingSample,
    ConfigPresenceMismatch,
    ValueMismatch,
    FallbackDefault,
    UnverifiedDomain,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Reserved,
    Prepared,
    AppliedPendingConfirm,
    Confirmed,
    RolledBackVerified,
    Unresolved { reason: String },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JournalRecord {
    pub session_id: String,
    pub binding: Binding,
    pub state: SessionState,
    pub before: Option<BeforeImage>,
    pub affected_domains: BTreeSet<Domain>,
    pub proposed_offsets: BTreeMap<u8, i32>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RestorationReceipt {
    pub verified: bool,
    pub config_presence_matches: bool,
    pub config_contents_match: bool,
    pub verdicts: BTreeMap<Domain, DomainVerdict>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartOutcome {
    Clean,
    BlockedRequiresReview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionError {
    UnresolvedAttemptExists,
    InvalidSessionId,
    InvalidBinding,
    BindingMismatch,
    Expired,
    InvalidState,
    InconsistentBeforeImage,
    EmptyAffectedDomains,
    MissingRecoveryRoute,
    MissingIndependentObservation,
    OffsetOutOfRange,
    SessionMismatch,
}

#[derive(Clone, Debug)]
pub struct TuningSession {
    record: JournalRecord,
}

impl TuningSession {
    #[doc = include_str!("../../docs/vf-session.md")]
    pub fn reserve(
        session_id: String,
        binding: Binding,
        now_ms: u64,
        unresolved_exists: bool,
    ) -> Result<Self, SessionError> {
        if unresolved_exists {
            return Err(SessionError::UnresolvedAttemptExists);
        }
        if session_id.is_empty() || session_id.contains(char::is_whitespace) {
            return Err(SessionError::InvalidSessionId);
        }
        if !binding.valid(now_ms) {
            return Err(SessionError::InvalidBinding);
        }
        Ok(Self {
            record: JournalRecord {
                session_id,
                binding,
                state: SessionState::Reserved,
                before: None,
                affected_domains: BTreeSet::new(),
                proposed_offsets: BTreeMap::new(),
            },
        })
    }

    #[must_use]
    pub fn record(&self) -> &JournalRecord {
        &self.record
    }

    fn verify_active(&self, binding: &Binding, now_ms: u64) -> Result<(), SessionError> {
        if binding != &self.record.binding {
            return Err(SessionError::BindingMismatch);
        }
        if now_ms >= self.record.binding.expires_at_ms {
            return Err(SessionError::Expired);
        }
        Ok(())
    }

    #[doc = include_str!("../../docs/vf-session.md")]
    pub fn prepare(
        &mut self,
        binding: &Binding,
        now_ms: u64,
        before: BeforeImage,
        affected_domains: BTreeSet<Domain>,
        proposed_offsets: BTreeMap<u8, i32>,
        limits: Limits,
    ) -> Result<JournalRecord, SessionError> {
        if self.record.state != SessionState::Reserved {
            return Err(SessionError::InvalidState);
        }
        self.verify_active(binding, now_ms)?;
        if !before.consistent() {
            return Err(SessionError::InconsistentBeforeImage);
        }
        if affected_domains.is_empty() {
            return Err(SessionError::EmptyAffectedDomains);
        }
        for domain in &affected_domains {
            if !before.recoverable_domains.contains(domain) {
                return Err(SessionError::MissingRecoveryRoute);
            }
            if !before.independent_observations.contains_key(domain) {
                return Err(SessionError::MissingIndependentObservation);
            }
        }
        if !limits.valid()
            || proposed_offsets
                .values()
                .any(|&mhz| !(limits.min_mhz..=limits.max_mhz).contains(&mhz))
        {
            return Err(SessionError::OffsetOutOfRange);
        }
        self.record.before = Some(before);
        self.record.affected_domains = affected_domains;
        self.record.proposed_offsets = proposed_offsets;
        self.record.state = SessionState::Prepared;
        Ok(self.record.clone())
    }

    #[doc = include_str!("../../docs/vf-session.md")]
    pub fn mark_applied(
        &mut self,
        binding: &Binding,
        now_ms: u64,
    ) -> Result<JournalRecord, SessionError> {
        if self.record.state != SessionState::Prepared {
            return Err(SessionError::InvalidState);
        }
        self.verify_active(binding, now_ms)?;
        self.record.state = SessionState::AppliedPendingConfirm;
        Ok(self.record.clone())
    }

    #[doc = include_str!("../../docs/vf-session.md")]
    pub fn confirm(
        &mut self,
        session_id: &str,
        binding: &Binding,
        now_ms: u64,
    ) -> Result<JournalRecord, SessionError> {
        if session_id != self.record.session_id {
            return Err(SessionError::SessionMismatch);
        }
        if self.record.state != SessionState::AppliedPendingConfirm {
            return Err(SessionError::InvalidState);
        }
        self.verify_active(binding, now_ms)?;
        self.record.state = SessionState::Confirmed;
        Ok(self.record.clone())
    }

    pub fn revoke(&mut self, reason: impl Into<String>) -> JournalRecord {
        self.record.state = SessionState::Unresolved {
            reason: reason.into(),
        };
        self.record.clone()
    }

    #[doc = include_str!("../../docs/vf-session.md")]
    pub fn verify_restoration(
        &mut self,
        boot_id: &str,
        adapter_id: &str,
        restored_present: bool,
        restored_entry: Option<&Value>,
        post_observations: &BTreeMap<Domain, Readback>,
    ) -> Result<RestorationReceipt, SessionError> {
        if boot_id != self.record.binding.boot_id || adapter_id != self.record.binding.adapter_id {
            return Err(SessionError::BindingMismatch);
        }
        let Some(before) = &self.record.before else {
            return Err(SessionError::InvalidState);
        };
        let config_presence_matches = restored_present == before.gpu_entry_present;
        let config_contents_match =
            config_presence_matches && restored_entry == before.raw_entry.as_ref();
        let mut verdicts = BTreeMap::new();
        for &domain in &self.record.affected_domains {
            let expected = before.independent_observations.get(&domain);
            let verdict = match (expected, post_observations.get(&domain)) {
                (_, None | Some(Readback::Missing)) => DomainVerdict::MissingSample,
                (_, Some(Readback::ZeroAmbiguous)) => DomainVerdict::AmbiguousZero,
                (_, Some(Readback::Cached)) => DomainVerdict::FallbackDefault,
                (None, Some(Readback::Verified(_))) => DomainVerdict::UnverifiedDomain,
                (Some(exp), Some(Readback::Verified(obs))) if obs == exp => DomainVerdict::Verified,
                (Some(_), Some(Readback::Verified(_))) => DomainVerdict::ValueMismatch,
            };
            verdicts.insert(domain, verdict);
        }
        let verified = config_presence_matches
            && config_contents_match
            && !verdicts.is_empty()
            && verdicts.values().all(|&v| v == DomainVerdict::Verified);
        if verified {
            self.record.state = SessionState::RolledBackVerified;
        } else {
            self.record.state = SessionState::Unresolved {
                reason: "restoration verification incomplete".to_owned(),
            };
        }
        Ok(RestorationReceipt {
            verified,
            config_presence_matches,
            config_contents_match,
            verdicts,
        })
    }

    #[must_use]
    pub fn on_restart(record: &JournalRecord, current_boot_id: &str) -> RestartOutcome {
        match record.state {
            SessionState::Confirmed | SessionState::RolledBackVerified
                if record.binding.boot_id == current_boot_id =>
            {
                RestartOutcome::Clean
            }
            SessionState::Confirmed | SessionState::RolledBackVerified => RestartOutcome::Clean,
            SessionState::Reserved
            | SessionState::Prepared
            | SessionState::AppliedPendingConfirm
            | SessionState::Unresolved { .. } => RestartOutcome::BlockedRequiresReview,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn binding() -> Binding {
        Binding {
            boot_id: "boot-1".into(),
            client_uid: 1000,
            client_pid: 4200,
            backend_pid: 900,
            backend_invocation: [7; 16],
            socket_dev: 1,
            socket_ino: 2,
            adapter_id: "10DE:2860-1043:1234-0000:01:00.0".into(),
            profile_name: None,
            profile_revision: 3,
            expires_at_ms: 10_000,
        }
    }

    fn before(present: bool) -> BeforeImage {
        BeforeImage {
            gpu_entry_present: present,
            config_revision: 3,
            raw_entry: present.then(|| json!({"gpu_clock_offsets":{"0":15}})),
            independent_observations: BTreeMap::from([(Domain::GraphicsOffsets, json!({"0":15}))]),
            recoverable_domains: BTreeSet::from([Domain::GraphicsOffsets]),
        }
    }

    #[test]
    fn rejects_unrecoverable_domain_absent_observation_and_out_of_range() {
        let b = binding();
        let limits = Limits {
            min_mhz: -10,
            max_mhz: 65,
        };
        assert_eq!(
            TuningSession::reserve("s1".into(), b.clone(), 100, true).unwrap_err(),
            SessionError::UnresolvedAttemptExists
        );
        let mut s = TuningSession::reserve("s1".into(), b.clone(), 100, false).unwrap();
        assert_eq!(
            s.prepare(
                &b,
                200,
                before(true),
                BTreeSet::from([Domain::GraphicsOffsets, Domain::Fans]),
                BTreeMap::from([(0, 20)]),
                limits,
            )
            .unwrap_err(),
            SessionError::MissingRecoveryRoute
        );
        assert_eq!(
            s.prepare(
                &b,
                200,
                before(true),
                BTreeSet::from([Domain::GraphicsOffsets]),
                BTreeMap::from([(0, 777)]),
                limits,
            )
            .unwrap_err(),
            SessionError::OffsetOutOfRange
        );
    }

    #[test]
    fn enforces_single_use_scoped_confirm_and_strict_restoration_receipt() {
        let b = binding();
        let limits = Limits {
            min_mhz: -10,
            max_mhz: 65,
        };
        let mut s = TuningSession::reserve("s1".into(), b.clone(), 100, false).unwrap();
        let prepared = s
            .prepare(
                &b,
                200,
                before(false),
                BTreeSet::from([Domain::GraphicsOffsets]),
                BTreeMap::from([(0, 30)]),
                limits,
            )
            .unwrap();
        assert_eq!(
            TuningSession::on_restart(&prepared, "boot-2"),
            RestartOutcome::BlockedRequiresReview
        );
        s.mark_applied(&b, 300).unwrap();

        let mut wrong_client = b.clone();
        wrong_client.client_pid = 9999;
        assert_eq!(
            s.confirm("s1", &wrong_client, 400).unwrap_err(),
            SessionError::BindingMismatch
        );
        assert_eq!(
            s.confirm("s2", &b, 400).unwrap_err(),
            SessionError::SessionMismatch
        );
        assert_eq!(
            s.confirm("s1", &b, 10_000).unwrap_err(),
            SessionError::Expired
        );

        let revoked = s.revoke("confirmation timeout");
        assert_eq!(
            TuningSession::on_restart(&revoked, "boot-1"),
            RestartOutcome::BlockedRequiresReview
        );
        assert_eq!(
            s.confirm("s1", &b, 400).unwrap_err(),
            SessionError::InvalidState
        );

        let ambiguous = s
            .verify_restoration(
                "boot-1",
                &b.adapter_id,
                false,
                None,
                &BTreeMap::from([(Domain::GraphicsOffsets, Readback::ZeroAmbiguous)]),
            )
            .unwrap();
        assert!(!ambiguous.verified);
        assert_eq!(
            ambiguous.verdicts[&Domain::GraphicsOffsets],
            DomainVerdict::AmbiguousZero
        );

        let leaked_entry = s
            .verify_restoration(
                "boot-1",
                &b.adapter_id,
                true,
                Some(&json!({})),
                &BTreeMap::from([(Domain::GraphicsOffsets, Readback::Verified(json!({"0":15})))]),
            )
            .unwrap();
        assert!(!leaked_entry.verified && !leaked_entry.config_presence_matches);

        let ok = s
            .verify_restoration(
                "boot-1",
                &b.adapter_id,
                false,
                None,
                &BTreeMap::from([(Domain::GraphicsOffsets, Readback::Verified(json!({"0":15})))]),
            )
            .unwrap();
        assert!(ok.verified);
        assert_eq!(
            TuningSession::on_restart(s.record(), "boot-2"),
            RestartOutcome::Clean
        );
    }
}
