#[cfg(test)]
mod tests;

use super::{Paths, boot_id};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
    path::PathBuf,
};
use tuf_core::{
    cooling, cpu,
    policy::PowerSource,
    recovery::{
        CoolingJournalStage, CoolingJournalSummary, CpuJournalStage, CpuJournalSummary,
        DeviceIdentity, RecoveryContext, RecoveryPlan, TransactionRecord, TransactionStore,
        plan_recovery,
    },
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CoolingDiskJournal {
    boot: String,
    identity: (u64, u64),
    #[serde(default)]
    parent_inode: Option<u64>,
    source: PowerSource,
    before: cooling::State,
    #[serde(rename = "inactive")]
    _inactive: cooling::State,
    target: cooling::State,
    stage: CoolingJournalStage,
    failure: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CpuDiskJournal {
    boot: String,
    source: PowerSource,
    cooling: cooling::State,
    before: cpu::Snapshot,
    target: cpu::Snapshot,
    #[serde(rename = "workload")]
    _workload: Option<(String, u64)>,
    co_steps: i8,
    stage: CpuJournalStage,
    failure: Option<String>,
    recovery_error: Option<String>,
    co_locked: bool,
}

impl TransactionStore for Paths {
    type Error = Error;

    fn save_record(&self, record: &TransactionRecord) -> Result<()> {
        self.save_transaction(record)
    }
}

impl Paths {
    pub(super) fn transaction_file(&self) -> PathBuf {
        self.journal.with_file_name("transaction.json")
    }

    pub(super) fn read_transaction(&self) -> Result<Option<TransactionRecord>> {
        let file = self.transaction_file();
        if !file.try_exists()? {
            return Ok(None);
        }
        let record: TransactionRecord = serde_json::from_slice(&fs::read(file)?)?;
        record
            .validate()
            .map_err(|err| Error::other(format!("invalid multi-domain transaction: {err:?}")))?;
        Ok(Some(record))
    }

    pub(super) fn save_transaction(&self, record: &TransactionRecord) -> Result<()> {
        record
            .validate()
            .map_err(|err| Error::other(format!("invalid multi-domain transaction: {err:?}")))?;
        let path = self.transaction_file();
        crate::write(
            path.to_str()
                .ok_or_else(|| Error::other("invalid transaction journal path"))?,
            &serde_json::to_vec(record)?,
        )
    }

    pub(super) fn cooling_journal_summary(&self) -> Result<Option<CoolingJournalSummary>> {
        let file = self.journal.with_file_name("cooling.json");
        if !file.try_exists()? {
            return Ok(None);
        }
        let disk: CoolingDiskJournal = serde_json::from_slice(&fs::read(file)?)?;
        Ok(Some(CoolingJournalSummary {
            boot_id: disk.boot,
            source: disk.source,
            device: DeviceIdentity {
                hwmon: disk.identity,
                parent_inode: disk.parent_inode,
            },
            stage: disk.stage,
            before: disk.before,
            target: disk.target,
            failure: disk.failure,
        }))
    }

    pub(super) fn cpu_journal_summary(&self) -> Result<Option<CpuJournalSummary>> {
        let file = self.journal.with_file_name("cpu.json");
        if !file.try_exists()? {
            return Ok(None);
        }
        let disk: CpuDiskJournal = serde_json::from_slice(&fs::read(file)?)?;
        Ok(Some(CpuJournalSummary {
            boot_id: disk.boot,
            source: disk.source,
            cooling: disk.cooling,
            stage: disk.stage,
            before: disk.before,
            target: disk.target,
            co_steps: disk.co_steps,
            co_locked: disk.co_locked,
            failure: disk.failure,
            recovery_error: disk.recovery_error,
        }))
    }

    pub(super) fn transaction_blocks_automation(&self) -> Result<bool> {
        let Ok(record) = self.read_transaction() else {
            return Ok(true);
        };
        let Some(record) = record else {
            return Ok(false);
        };
        let boot = boot_id(&self.boot)?;
        Ok(record.blocks_automation(&boot))
    }

    pub(super) fn reconcile_transaction(
        &self,
        ctx: &RecoveryContext,
    ) -> Result<Option<RecoveryPlan>> {
        let Some(record) = self.read_transaction()? else {
            return Ok(None);
        };
        let merged = self.with_disk_journals(ctx)?;
        Ok(Some(plan_recovery(&record, &merged)))
    }

    pub(super) fn multi_recovery_status(&self) -> Option<Value> {
        if !self.transaction_file().try_exists().unwrap_or(false) {
            return None;
        }
        let record = match self.read_transaction() {
            Ok(Some(rec)) => rec,
            Ok(None) => return None,
            Err(err) => {
                return Some(json!({
                    "error": err.to_string(),
                    "blocks_automation": true,
                }));
            }
        };
        let boot = match boot_id(&self.boot) {
            Ok(id) => id,
            Err(err) => {
                return Some(json!({
                    "record": record,
                    "error": err.to_string(),
                    "blocks_automation": true,
                }));
            }
        };
        let ctx = RecoveryContext {
            boot_id: boot.clone(),
            source: self.detected_source().ok(),
            device: None,
            wake_generation: record.wake_generation,
            store_revision: record.store_revision,
            writers_clear: true,
            legacy_or_benchmark_marker: false,
            observed_cooling: None,
            observed_cpu: None,
            cooling_journal: None,
            cpu_journal: None,
            allow_snapshot_restore: false,
        };
        let plan = self.reconcile_transaction(&ctx).ok().flatten();
        Some(json!({
            "record": record,
            "plan": plan,
            "blocks_automation": record.blocks_automation(&boot),
        }))
    }

    fn with_disk_journals(&self, ctx: &RecoveryContext) -> Result<RecoveryContext> {
        let mut merged = ctx.clone();
        if merged.cooling_journal.is_none() {
            merged.cooling_journal = self.cooling_journal_summary()?;
        }
        if merged.cpu_journal.is_none() {
            merged.cpu_journal = self.cpu_journal_summary()?;
        }
        Ok(merged)
    }
}
