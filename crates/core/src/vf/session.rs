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
            && self.raw_entry.as_ref().is_none_or(Value::is_object)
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
    UnsupportedDomains,
    MissingRecoveryRoute,
    MissingIndependentObservation,
    OffsetOutOfRange,
    SessionMismatch,
    ReadbackMismatch,
}

#[derive(Clone, Debug)]
pub struct TuningSession {
    record: JournalRecord,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn p0_before(before: &BeforeImage) -> Option<i32> {
    let offset = before
        .independent_observations
        .get(&Domain::GraphicsOffsets)?
        .as_object()?;
    if offset.len() != 1 {
        return None;
    }
    let mhz = i32::try_from(offset.get("0")?.as_i64()?).ok()?;
    if let Some(configured) = before
        .raw_entry
        .as_ref()
        .and_then(|entry| entry.get("gpu_clock_offsets"))
    {
        let configured = configured.as_object()?;
        if !configured.is_empty() && configured != offset {
            return None;
        }
    }
    (mhz != 0 && mhz.checked_mul(1000).is_some()).then_some(mhz)
}

fn validate_capture(
    binding: &Binding,
    before: &BeforeImage,
    domains: &BTreeSet<Domain>,
    offsets: &BTreeMap<u8, i32>,
) -> Result<i32, SessionError> {
    if !before.consistent() || before.config_revision != binding.profile_revision {
        return Err(SessionError::InconsistentBeforeImage);
    }
    if domains.is_empty() {
        return Err(SessionError::EmptyAffectedDomains);
    }
    if !domains.is_subset(&before.recoverable_domains) {
        return Err(SessionError::MissingRecoveryRoute);
    }
    if domains.len() != 1
        || !domains.contains(&Domain::GraphicsOffsets)
        || offsets.len() != 1
        || !offsets.contains_key(&0)
    {
        return Err(SessionError::UnsupportedDomains);
    }
    p0_before(before).ok_or(SessionError::MissingIndependentObservation)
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
        if !valid_id(&session_id) {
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
        let original = validate_capture(binding, &before, &affected_domains, &proposed_offsets)?;
        if !limits.valid()
            || !(limits.min_mhz..=limits.max_mhz).contains(&original)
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

    #[doc = include_str!("../../docs/vf-session.md")]
    pub fn confirm_with_readback(
        &mut self,
        session_id: &str,
        binding: &Binding,
        now_ms: u64,
        post_observations: &BTreeMap<Domain, Readback>,
    ) -> Result<JournalRecord, SessionError> {
        if session_id != self.record.session_id {
            return Err(SessionError::SessionMismatch);
        }
        if self.record.state != SessionState::AppliedPendingConfirm {
            return Err(SessionError::InvalidState);
        }
        self.verify_active(binding, now_ms)?;
        let Some(&proposed) = self.record.proposed_offsets.get(&0) else {
            return Err(SessionError::InvalidState);
        };
        if proposed == 0
            || self.record.affected_domains != BTreeSet::from([Domain::GraphicsOffsets])
        {
            return Err(SessionError::UnsupportedDomains);
        }
        let expected = serde_json::json!({"0": proposed});
        match post_observations.get(&Domain::GraphicsOffsets) {
            Some(Readback::Verified(obs)) if *obs == expected => {
                self.record.state = SessionState::Confirmed;
                Ok(self.record.clone())
            }
            _ => Err(SessionError::ReadbackMismatch),
        }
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
        if !matches!(self.record.state, SessionState::Unresolved { .. }) {
            return Err(SessionError::InvalidState);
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
        let terminal = matches!(
            record.state,
            SessionState::Confirmed | SessionState::RolledBackVerified
        );
        if !current_boot_id.is_empty()
            && valid_id(&record.session_id)
            && record.binding.valid(0)
            && terminal
            && record.before.as_ref().is_some_and(|before| {
                validate_capture(
                    &record.binding,
                    before,
                    &record.affected_domains,
                    &record.proposed_offsets,
                )
                .is_ok()
            })
        {
            RestartOutcome::Clean
        } else {
            RestartOutcome::BlockedRequiresReview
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

    #[test]
    fn rejects_unrelated_domains_empty_offsets_and_unverifiable_capture() {
        let b = binding();
        let mut session = TuningSession::reserve("scoped".into(), b.clone(), 100, false).unwrap();
        let mut check = |snapshot, domain, proposal| {
            assert!(
                session
                    .prepare(
                        &b,
                        200,
                        snapshot,
                        BTreeSet::from([domain]),
                        proposal,
                        Limits {
                            min_mhz: -10,
                            max_mhz: 65
                        }
                    )
                    .is_err()
            );
        };
        let proposed = || BTreeMap::from([(0, 30)]);
        let mut fans = before(false);
        fans.recoverable_domains = BTreeSet::from([Domain::Fans]);
        fans.independent_observations = BTreeMap::from([(Domain::Fans, Value::Null)]);
        check(fans, Domain::Fans, proposed());
        let domain = Domain::GraphicsOffsets;
        let mut stale = before(false);
        stale.config_revision += 1;
        check(stale, domain, proposed());
        check(before(false), domain, BTreeMap::new());
        check(before(false), domain, BTreeMap::from([(1, 30)]));
        for reading in [
            Value::Null,
            json!({}),
            json!({"1":10}),
            json!({"0":null}),
            json!({"0":0}),
            json!({"0":"10"}),
            json!({"0":66}),
        ] {
            let mut snapshot = before(false);
            snapshot.independent_observations.insert(domain, reading);
            check(snapshot, domain, proposed());
        }
        let mut forged = session.record().clone();
        forged.state = SessionState::RolledBackVerified;
        assert_eq!(
            TuningSession::on_restart(&forged, "boot-2"),
            RestartOutcome::BlockedRequiresReview
        );
    }

    #[test]
    fn mismatched_or_stale_vf_refuses_promotion_and_keeps_restart_blocked() {
        let b = binding();
        let limits = Limits {
            min_mhz: -10,
            max_mhz: 65,
        };
        let mut s = TuningSession::reserve("vf-promote".into(), b.clone(), 100, false).unwrap();
        s.prepare(
            &b,
            200,
            before(true),
            BTreeSet::from([Domain::GraphicsOffsets]),
            BTreeMap::from([(0, 30)]),
            limits,
        )
        .unwrap();
        s.mark_applied(&b, 300).unwrap();

        let matched = BTreeMap::from([(
            Domain::GraphicsOffsets,
            Readback::Verified(json!({"0": 30})),
        )]);

        let mut stale_rev = b.clone();
        stale_rev.profile_revision += 1;
        assert_eq!(
            s.confirm_with_readback("vf-promote", &stale_rev, 400, &matched)
                .unwrap_err(),
            SessionError::BindingMismatch
        );

        let mut changed_backend = b.clone();
        changed_backend.backend_invocation = [9; 16];
        assert_eq!(
            s.confirm_with_readback("vf-promote", &changed_backend, 400, &matched)
                .unwrap_err(),
            SessionError::BindingMismatch
        );

        assert_eq!(
            s.confirm_with_readback("vf-promote", &b, 10_000, &matched)
                .unwrap_err(),
            SessionError::Expired
        );

        for bad in [
            Readback::Missing,
            Readback::ZeroAmbiguous,
            Readback::Cached,
            Readback::Verified(json!({"0": 15})),
            Readback::Verified(json!({"0": 0})),
            Readback::Verified(json!({"1": 30})),
        ] {
            let obs = BTreeMap::from([(Domain::GraphicsOffsets, bad)]);
            assert_eq!(
                s.confirm_with_readback("vf-promote", &b, 400, &obs)
                    .unwrap_err(),
                SessionError::ReadbackMismatch
            );
            assert_eq!(s.record().state, SessionState::AppliedPendingConfirm);
            assert_eq!(
                TuningSession::on_restart(s.record(), "boot-2"),
                RestartOutcome::BlockedRequiresReview
            );
        }

        let confirmed = s
            .confirm_with_readback("vf-promote", &b, 400, &matched)
            .unwrap();
        assert_eq!(confirmed.state, SessionState::Confirmed);
        assert_eq!(
            TuningSession::on_restart(&confirmed, "boot-2"),
            RestartOutcome::Clean
        );
    }
}
