use super::Paths;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
    path::PathBuf,
};
use tuf_core::{
    Config,
    policy::{
        Capabilities, MAX_HISTORY, PolicyStore, PowerSource, Workload, migrate_legacy,
        sanitize_import,
    },
};
use tuf_hardware::discovery;
use tuf_protocol::Request;

const MAX_STORE_BYTES: usize = 200_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryEntry {
    revision: u64,
    note: String,
    store: PolicyStore,
}

fn path_str(path: &std::path::Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| Error::other("invalid policy file path"))
}

fn valid_note(note: Option<&str>, fallback: &str) -> Result<String> {
    let text = note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback);
    if text.len() > 160 || text.chars().any(char::is_control) {
        return Err(Error::other("invalid revision note"));
    }
    Ok(text.to_owned())
}

impl Paths {
    fn policy_file(&self) -> PathBuf {
        self.journal.with_file_name("policy.json")
    }

    fn policy_history_file(&self) -> PathBuf {
        self.journal.with_file_name("policy-history.json")
    }

    fn policy_legacy_backup(&self) -> PathBuf {
        self.journal.with_file_name("policy-v1-backup.json")
    }

    pub(super) fn load_policy(&self) -> Result<(PolicyStore, bool)> {
        match crate::read::<PolicyStore>(path_str(&self.policy_file())?)? {
            Some(store) if store.valid() => Ok((store, true)),
            Some(_) => Err(Error::other("stored policy failed validation")),
            None => Ok((PolicyStore::default(), false)),
        }
    }

    fn load_history(&self) -> Result<Vec<HistoryEntry>> {
        Ok(
            crate::read::<Vec<HistoryEntry>>(path_str(&self.policy_history_file())?)?
                .unwrap_or_default(),
        )
    }

    fn persist_policy(
        &self,
        previous: PolicyStore,
        mut next: PolicyStore,
        note: String,
    ) -> Result<usize> {
        if !next.valid() {
            return Err(Error::other("invalid policy store"));
        }
        next.revision = previous
            .revision
            .checked_add(1)
            .ok_or_else(|| Error::other("policy revision exhausted"))?;
        let data = serde_json::to_vec_pretty(&next)?;
        if data.len() > MAX_STORE_BYTES {
            return Err(Error::other("policy database exceeds size limit"));
        }
        let mut history = self.load_history()?;
        history.push(HistoryEntry {
            revision: previous.revision,
            note,
            store: previous,
        });
        if history.len() > MAX_HISTORY {
            let drain = history.len() - MAX_HISTORY;
            history.drain(0..drain);
        }
        crate::write(
            path_str(&self.policy_history_file())?,
            &serde_json::to_vec(&history)?,
        )?;
        crate::write(path_str(&self.policy_file())?, &data)?;
        Ok(history.len())
    }

    pub(super) fn detected_source(&self) -> Result<PowerSource> {
        let power = discovery::power(&self.sys);
        power["source"]
            .as_str()
            .and_then(PowerSource::parse)
            .ok_or_else(|| {
                Error::other(
                    "unable to determine current power source; specify ac, usb_c or battery explicitly",
                )
            })
    }

    pub(super) fn display_policy(&self, managed: bool) -> Result<Value> {
        if !self.display
            || !managed
            || !discovery::supported(&self.sys, &self.cpuinfo)
            || fs::read_to_string(self.sys.join("class/dmi/id/board_name"))?.trim() != "FA507UI"
        {
            return Err(Error::other(
                "requires Managed FA507UI with Niri session enabled",
            ));
        }
        let _transaction = self.lock()?;
        self.benchmark_clear()?;
        if self.powerd.is_some() && self.trial_pending()? {
            return Err(Error::other("active or unresolved Dynamic Boost trial"));
        }
        let (store, _) = self.load_policy()?;
        let source = self.detected_source().ok();
        let mut workloads = std::collections::BTreeMap::new();
        if let Some(source) = source {
            for (id, w) in &store.workloads {
                if let Ok(work) = store.resolve_workload(id, w, source, false)
                    && let tuf_core::policy::Resolved::Set(hz) = work.display_hz
                {
                    workloads.insert(id.clone(), hz);
                }
            }
        }
        Ok(json!(tuf_core::display::Policy {
            source,
            revision: store.revision,
            workloads
        }))
    }

    pub(super) fn policy_read(&self, request: &Request, writable: bool) -> Result<Value> {
        let (store, persisted) = self.load_policy()?;
        match request {
            Request::PolicyStatus => {
                let history = self.load_history()?;
                Ok(json!({
                    "store": store,
                    "persisted": persisted,
                    "writable": writable,
                    "history_count": history.len(),
                }))
            }
            Request::PolicyHistory => {
                let entries: Vec<Value> = self
                    .load_history()?
                    .into_iter()
                    .map(|entry| json!({"revision": entry.revision, "note": entry.note}))
                    .collect();
                Ok(json!({"current_revision": store.revision, "entries": entries}))
            }
            Request::PolicyExport { id } => {
                let export = store
                    .export_workload(id)
                    .ok_or_else(|| Error::other(format!("unknown workload '{id}'")))?;
                Ok(json!(export))
            }
            Request::PolicyPresetUsers { domain, id } => Ok(json!({
                "domain": domain,
                "id": id,
                "workloads": store.shared_preset_users(*domain, id),
            })),
            Request::PolicyPlan { id, draft, source } => {
                self.policy_plan(&store, id, draft.as_ref(), *source, writable)
            }
            Request::PolicyMigrate {
                legacy,
                apply: false,
            } => {
                let report = migrate_legacy(legacy).map_err(Error::other)?;
                Ok(json!({
                    "dry_run": true,
                    "saved": false,
                    "applied": false,
                    "report": report,
                }))
            }
            _ => Err(Error::other("not a read-only policy request")),
        }
    }

    fn policy_plan(
        &self,
        store: &PolicyStore,
        id: &str,
        draft: Option<&Workload>,
        source: Option<PowerSource>,
        managed: bool,
    ) -> Result<Value> {
        let source = match source {
            Some(s) => s,
            None => self.detected_source()?,
        };
        let workload = draft
            .or_else(|| store.workloads.get(id))
            .ok_or_else(|| Error::other(format!("unknown workload '{id}'")))?;
        let resolved = store
            .resolve_workload(id, workload, source, false)
            .map_err(Error::other)?;
        let thermal = self.thermal_access(managed, &resolved.platform);
        let caps = Capabilities {
            cpu: self.cpu_access(managed, &resolved),
            platform: thermal,
            cooling: thermal,
            supported_hardware: discovery::supported(&self.sys, &self.cpuinfo),
            ..Capabilities::default()
        };
        let plan = store
            .plan_workload(id, draft, source, false, caps)
            .map_err(Error::other)?;
        Ok(json!(plan))
    }

    pub(super) fn policy_write(&self, request: &Request) -> Result<Value> {
        let _lock = self.lock()?;
        let (current, _) = self.load_policy()?;
        match request {
            Request::PolicySave { store, note } => {
                if store.revision != current.revision {
                    return Err(Error::other(format!(
                        "stale policy revision {}; current is {}",
                        store.revision, current.revision
                    )));
                }
                let next_rev = current.revision + 1;
                let note = valid_note(note.as_deref(), "Saved policy update")?;
                let count = self.persist_policy(current, store.clone(), note)?;
                Ok(json!({
                    "revision": next_rev,
                    "saved": true,
                    "applied": false,
                    "history_count": count,
                }))
            }
            Request::PolicyRestoreRevision { revision } => {
                let history = self.load_history()?;
                let mut restored = history
                    .iter()
                    .rev()
                    .find(|entry| entry.revision == *revision)
                    .map(|entry| entry.store.clone())
                    .ok_or_else(|| Error::other(format!("unknown policy revision {revision}")))?;
                let prev_perms = restored.permissions;
                restored.permissions.allow_undervolt &= current.permissions.allow_undervolt;
                restored.permissions.allow_auto_undervolt &=
                    current.permissions.allow_auto_undervolt;
                restored.permissions.automatic_switching &= current.permissions.automatic_switching;
                let locked = restored.permissions != prev_perms;
                let next_rev = current.revision + 1;
                let count = self.persist_policy(
                    current,
                    restored,
                    format!("Before restoring revision {revision}"),
                )?;
                Ok(json!({
                    "revision": next_rev,
                    "restored_from": revision,
                    "saved": true,
                    "applied": false,
                    "permissions_clamped": locked,
                    "history_count": count,
                }))
            }
            Request::PolicyMigrate {
                legacy,
                apply: true,
            } => self.apply_migration(current, legacy),
            Request::PolicyImport { store } => {
                let report = sanitize_import(store.clone()).map_err(Error::other)?;
                let next_rev = current.revision + 1;
                let count = self.persist_policy(
                    current,
                    report.store,
                    "Before importing policy".to_owned(),
                )?;
                Ok(json!({
                    "revision": next_rev,
                    "saved": true,
                    "applied": false,
                    "warnings": report.warnings,
                    "history_count": count,
                }))
            }
            _ => Err(Error::other("not a writable policy request")),
        }
    }

    fn apply_migration(&self, current: PolicyStore, legacy: &Config) -> Result<Value> {
        let report = migrate_legacy(legacy).map_err(Error::other)?;
        crate::write(
            path_str(&self.policy_legacy_backup())?,
            &serde_json::to_vec_pretty(legacy)?,
        )?;
        let next_rev = current.revision + 1;
        let count = self.persist_policy(
            current,
            report.store,
            "Before migrating legacy v1 configuration".to_owned(),
        )?;
        Ok(json!({
            "dry_run": false,
            "revision": next_rev,
            "saved": true,
            "applied": false,
            "backup_saved": true,
            "warnings": report.warnings,
            "history_count": count,
        }))
    }
}
