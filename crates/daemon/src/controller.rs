mod conservation;
mod policy;
use crate::{
    charge::{self, Record},
    upower::{self, Policy},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
    path::{Path, PathBuf},
    sync::{Mutex, RwLock},
    time::Instant,
};
use tuf_hardware::{battery, discovery};
use tuf_protocol::Request;

pub(super) struct Paths {
    pub now: fn() -> u64,
    pub policy: fn(&str) -> Policy,
    pub sys: PathBuf,
    pub cpuinfo: PathBuf,
    pub boot: PathBuf,
    pub journal: PathBuf,
    pub lock: PathBuf,
}
impl Default for Paths {
    fn default() -> Self {
        Self {
            now: || {
                rustix::time::clock_gettime(rustix::time::ClockId::Boottime)
                    .tv_sec
                    .unsigned_abs()
            },
            policy: upower::policy,
            sys: "/sys".into(),
            cpuinfo: "/proc/cpuinfo".into(),
            boot: "/proc/sys/kernel/random/boot_id".into(),
            journal: "/var/lib/tuf-control-central/battery.json".into(),
            lock: "/run/tuf-control.lock".into(),
        }
    }
}
fn boot_id(file: &Path) -> Result<String> {
    let id = fs::read_to_string(file)?.trim().to_owned();
    if id.is_empty() {
        return Err(Error::other("no boot identity"));
    }
    Ok(id)
}
impl Paths {
    fn battery(&self, managed: bool, supported: bool) -> Value {
        let mut state = json!({"owner":"unmanaged","writable":false,"interrupted":false});
        let device = match battery::discover(&self.sys) {
            Ok(b) => b,
            Err(e) => {
                state["error"] = json!(e.to_string());
                return state;
            }
        };
        state["name"] = json!(device.name());
        state["telemetry"] = device.telemetry();
        let percent = match device.threshold() {
            Ok(v) => v,
            Err(e) => {
                state["error"] = json!(e.to_string());
                return state;
            }
        };
        state["threshold_percent"] = json!(percent);
        let policy = (self.policy)(device.name());
        state["upower"] = json!(policy);
        if let Some(reason) = policy.blocker() {
            state["owner"] = json!(if policy == Policy::Unavailable {
                "unknown"
            } else {
                "shared"
            });
            state["ownership_conflict"] = json!(reason);
        }
        if !managed || !supported {
            return state;
        }
        if policy.blocker().is_none() {
            state["owner"] = json!("tuf-control");
        }
        let Ok(id) = boot_id(&self.boot) else {
            state["error"] = json!("unknown boot");
            return state;
        };
        let normal = match self.normal() {
            Ok(n) => n,
            Err(e) => {
                state["error"] = json!(format!("invalid conservation preference: {e}"));
                return state;
            }
        };
        state["normal_percent"] = json!(normal);
        match Record::load(&self.journal) {
            Ok(Some(record)) => {
                state["interrupted"] = json!(record.pending());
                if record.matches(&device, &id) {
                    if let Some(reason) = record.drift() {
                        state["ownership_conflict"] = json!(reason);
                        state["owner"] = json!("unknown");
                    }
                    state["previous_percent"] = json!(record.previous(&id, device.name(), percent));
                    if let Some(full) = record.active() {
                        state["full_once"] = json!({"remaining_seconds":full.remaining((self.now)()),"end":full.end,"minutes":full.minutes});
                        if percent != 100 {
                            state["error"] = json!(
                                "Unexpected limit during full charge; check for another writer"
                            );
                        }
                    }
                } else if record.active().is_some() {
                    state["expired_session"] = json!(true);
                }
                state["journal"] = json!(record);
            }
            Err(e) => {
                state["error"] = json!(format!("battery journal unavailable: {e}"));
                return state;
            }
            Ok(None) => (),
        }
        state["writable"] = json!(
            policy.blocker().is_none()
                && state["ownership_conflict"].is_null()
                && state["error"].is_null()
                && (40..=100).contains(&percent)
                && state["interrupted"] == false
        );
        state
    }
    fn snapshot(&self, mode: &str) -> Value {
        let mut v = discovery::snapshot(&self.sys, &self.cpuinfo);
        v["mode"] = json!(mode);
        v["protocol"] = json!(1);
        v["version"] = json!(env!("CARGO_PKG_VERSION"));
        v["battery"] = self.battery(mode == "managed", v["supported"] == true);
        v
    }
}
pub(super) struct Controller {
    paths: Paths,
    mode: String,
    latest: RwLock<(Instant, Value)>,
    writer: Mutex<()>,
}
impl Controller {
    pub(super) fn new(paths: Paths, mode: &str) -> Self {
        let latest = RwLock::new((Instant::now(), paths.snapshot(mode)));
        Self {
            paths,
            mode: mode.to_owned(),
            latest,
            writer: Mutex::new(()),
        }
    }
    fn refresh(&self) -> Result<()> {
        let now = Instant::now();
        let v = self.paths.snapshot(&self.mode);
        let mut latest = self
            .latest
            .write()
            .map_err(|_| Error::other("cache unavailable"))?;
        if latest.0 <= now {
            *latest = (now, v);
        }
        Ok(())
    }
    pub(super) fn sample(&self) -> Result<()> {
        let Ok(_lease) = self.writer.try_lock() else {
            return Ok(());
        };
        if self.mode == "managed"
            && self.status()?["battery"]["full_once"].is_object()
            && let Err(e) = self.paths.reconcile()
        {
            self.refresh()?;
            return Err(e);
        }
        self.refresh()
    }
    fn status(&self) -> Result<Value> {
        let latest = self
            .latest
            .read()
            .map_err(|_| Error::other("cache unavailable"))?;
        let mut v = latest.1.clone();
        v["age_ms"] = json!(latest.0.elapsed().as_millis());
        Ok(v)
    }
    fn change(&self, request: &Request) -> Result<Value> {
        if self.mode != "managed" {
            return Err(Error::other("this deployment is read-only"));
        }
        let _writer = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("busy: observation or transaction in progress"))?;
        let result = self.paths.execute(request);
        self.refresh()?;
        result
    }
    fn policy_change(&self, request: &Request) -> Result<Value> {
        if self.mode != "managed" {
            return Err(Error::other("this deployment is read-only"));
        }
        let _writer = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("busy: observation or transaction in progress"))?;
        self.paths.policy_write(request)
    }
    pub(super) fn handle(&self, request: &Request) -> Result<Value> {
        match request {
            Request::Status | Request::Inspect | Request::Capabilities => self.status(),
            Request::BatteryStatus => {
                let s = self.status()?;
                let mut b = s["battery"].clone();
                b["age_ms"] = s["age_ms"].clone();
                b["mode"] = s["mode"].clone();
                Ok(b)
            }
            Request::PolicyStatus
            | Request::PolicyHistory
            | Request::PolicyExport { .. }
            | Request::PolicyPresetUsers { .. }
            | Request::PolicyPlan { .. }
            | Request::PolicyMigrate { apply: false, .. } => {
                self.paths.policy_read(request, self.mode == "managed")
            }
            Request::PolicySave { .. }
            | Request::PolicyRestoreRevision { .. }
            | Request::PolicyImport { .. }
            | Request::PolicyMigrate { apply: true, .. } => self.policy_change(request),
            Request::Charge { .. }
            | Request::RestoreCharge
            | Request::SaveCharge { .. }
            | Request::FullOnce { .. }
            | Request::CancelFull => self.change(request),
            _ => Err(Error::other(
                "operation not available in central deployment; only battery management is supported",
            )),
        }
    }
}
