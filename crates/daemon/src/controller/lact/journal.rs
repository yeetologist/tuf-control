use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Error, ErrorKind, Read, Result},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use tuf_core::vf::{
    review::{Evidence, Exposure},
    session::{JournalRecord, RestartOutcome, TuningSession},
};

const FILE: &str = "vf-tuning-session.json";
const MAX_BYTES: u64 = 65_536;

pub(super) struct JournalStore {
    dir: PathBuf,
}

impl JournalStore {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(FILE)
    }

    pub(super) fn load(&self) -> Result<Option<JournalRecord>> {
        let path = self.path();
        let meta = match path.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.len() > MAX_BYTES
            || meta.uid() != rustix::process::geteuid().as_raw()
            || meta.mode() & 0o7777 != 0o600
        {
            return Err(Error::other("invalid V/F tuning session journal"));
        }
        let mut raw = String::new();
        let file = File::open(&path)?;
        let opened = file.metadata()?;
        if opened.ino() != meta.ino() || opened.dev() != meta.dev() {
            return Err(Error::other("V/F journal changed"));
        }
        file.take(MAX_BYTES + 1).read_to_string(&mut raw)?;
        if raw.len() as u64 > MAX_BYTES {
            return Err(Error::other("V/F tuning session journal too large"));
        }
        let tuf_protocol::curve::UniqueValue(value) = serde_json::from_str(&raw)
            .map_err(|_| Error::other("ambiguous V/F tuning session journal"))?;
        let record: JournalRecord = serde_json::from_value(value)
            .map_err(|_| Error::other("corrupt V/F tuning session journal"))?;
        Ok(Some(record))
    }

    pub(super) fn has_unresolved(&self, current_boot_id: &str) -> bool {
        match self.load() {
            Ok(None) => false,
            Ok(Some(record)) => {
                TuningSession::on_restart(&record, current_boot_id)
                    == RestartOutcome::BlockedRequiresReview
            }
            Err(_) => true,
        }
    }

    #[cfg(test)]
    pub(super) fn save(&self, record: &JournalRecord) -> Result<()> {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let payload = serde_json::to_vec_pretty(record)?;
        if payload.len() as u64 > MAX_BYTES {
            return Err(Error::other("V/F tuning session journal exceeds limit"));
        }
        let tmp = self.dir.join(format!("{FILE}.tmp"));
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&payload)?;
        file.sync_all()?;
        fs::rename(tmp, self.path())?;
        File::open(&self.dir)?.sync_all()
    }

    #[cfg(test)]
    pub(super) fn archive_reviewed(&self, expected_session_id: &str) -> Result<()> {
        use tuf_core::vf::session::SessionState;
        let record = self
            .load()?
            .ok_or_else(|| Error::other("no V/F tuning session journal to archive"))?;
        if record.session_id != expected_session_id || self.has_unresolved(&record.binding.boot_id)
        {
            return Err(Error::other("V/F session ID mismatch during review"));
        }
        if !matches!(
            record.state,
            SessionState::Confirmed | SessionState::RolledBackVerified
        ) {
            return Err(Error::other("cannot archive unresolved V/F tuning session"));
        }
        let dest = self
            .dir
            .join(format!("vf-tuning-session.{expected_session_id}.reviewed"));
        fs::hard_link(self.path(), dest)?;
        fs::remove_file(self.path())?;
        File::open(&self.dir)?.sync_all()
    }
}

pub(super) fn current_boot_id(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

pub(super) fn write_readiness(evidence: &Evidence, unresolved: bool) -> Value {
    let mut blockers = Vec::new();
    if unresolved {
        blockers.push("unresolved V/F tuning session requires review");
    }
    if evidence.exposures.contains(&Exposure::AutomaticProfiles) {
        blockers.push("LACT automatic profile switching active");
    }
    if evidence.exposures.contains(&Exposure::ProfileHooks) {
        blockers.push("LACT profile hooks configured");
    }
    if evidence.exposures.iter().any(|e| {
        matches!(
            e,
            Exposure::NvidiaPowerd | Exposure::AsusServices | Exposure::TrialService
        )
    }) {
        blockers.push("competing GPU service active");
    }
    if evidence.exposures.iter().any(|e| {
        matches!(
            e,
            Exposure::ClockLocks
                | Exposure::VoltageBoost
                | Exposure::Fans
                | Exposure::OtherSettings
        )
    }) {
        blockers.push("unrecoverable or untracked GPU settings present");
    }
    if evidence.graphics_p0.is_none() {
        blockers.push("verified P0 graphics offset bounds unavailable");
    }
    blockers.push("LACT 0.10.1 lacks exclusive write lease and scoped confirmation");
    json!({
        "eligible": false,
        "unresolved_session": unresolved,
        "blockers": blockers
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use tuf_core::vf::{
        review::Limits,
        session::{BeforeImage, Binding, Domain, Readback},
    };

    fn sample_binding() -> Binding {
        Binding {
            boot_id: "boot-1".into(),
            client_uid: 1000,
            client_pid: 4200,
            backend_pid: 900,
            backend_invocation: [3; 16],
            socket_dev: 1,
            socket_ino: 2,
            adapter_id: "10DE:2860-1043:1234-0000:01:00.0".into(),
            profile_name: None,
            profile_revision: 1,
            expires_at_ms: 5000,
        }
    }

    #[test]
    fn durable_journal_blocks_unresolved_and_corrupt_states_across_restarts() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("tuf-vf-journal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir)?;
        let store = JournalStore::new(dir.clone());
        assert!(!store.has_unresolved("boot-1"));

        let b = sample_binding();
        let mut session = TuningSession::reserve("sess-1".into(), b.clone(), 100, false).unwrap();
        let before = BeforeImage {
            gpu_entry_present: false,
            config_revision: 1,
            raw_entry: None,
            independent_observations: BTreeMap::from([(Domain::GraphicsOffsets, json!({"0":10}))]),
            recoverable_domains: BTreeSet::from([Domain::GraphicsOffsets]),
        };
        let prepared = session
            .prepare(
                &b,
                200,
                before,
                BTreeSet::from([Domain::GraphicsOffsets]),
                BTreeMap::from([(0, 25)]),
                Limits {
                    min_mhz: -10,
                    max_mhz: 65,
                },
            )
            .unwrap();
        store.save(&prepared)?;
        assert!(store.has_unresolved("boot-1"));
        assert!(store.has_unresolved("boot-2"));
        assert!(store.archive_reviewed("sess-1").is_err());

        session.revoke("interrupted");
        let receipt = session
            .verify_restoration(
                "boot-1",
                &b.adapter_id,
                false,
                None,
                &BTreeMap::from([(Domain::GraphicsOffsets, Readback::Verified(json!({"0":10})))]),
            )
            .unwrap();
        assert!(receipt.verified);
        let mut invalid = session.record().clone();
        invalid.affected_domains = BTreeSet::from([Domain::Fans]);
        store.save(&invalid)?;
        assert!(store.has_unresolved("boot-2"));
        assert!(store.archive_reviewed("sess-1").is_err());
        store.save(session.record())?;
        assert!(!store.has_unresolved("boot-2"));
        assert!(store.archive_reviewed("wrong-id").is_err());
        store.archive_reviewed("sess-1")?;
        assert!(!store.has_unresolved("boot-2"));

        fs::write(dir.join(FILE), b"{corrupt")?;
        assert!(store.has_unresolved("boot-2"));

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn write_readiness_reports_unresolved_and_backend_blockers() {
        let evidence = Evidence {
            graphics_p0: None,
            exposures: BTreeSet::from([Exposure::AutomaticProfiles, Exposure::Fans]),
        };
        let status = write_readiness(&evidence, true);
        assert_eq!(status["eligible"], false);
        assert_eq!(status["unresolved_session"], true);
        let blockers = status["blockers"].as_array().unwrap();
        assert!(blockers.contains(&json!("unresolved V/F tuning session requires review")));
        assert!(blockers.contains(&json!("LACT automatic profile switching active")));
        assert!(blockers.contains(&json!("unrecoverable or untracked GPU settings present")));
        assert!(blockers.contains(&json!("verified P0 graphics offset bounds unavailable")));
    }
}
