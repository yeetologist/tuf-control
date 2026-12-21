mod accessory;
mod automation;
mod conservation;
mod cpu;
mod graphics;
mod lact;
mod policy;
mod powerd;
mod thermal;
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LactAccess {
    Profiles,
    Curve,
    Private,
}

pub(super) struct Paths {
    pub now: fn() -> u64,
    pub policy: fn(&str) -> Policy,
    pub cooling: bool,
    pub display: bool,
    pub lact: LactAccess,
    pub nvml: Option<PathBuf>,
    pub renderer: Option<PathBuf>,
    pub powerd: Option<PathBuf>,
    pub manual_sequence: Option<u64>,
    pub accessories: bool,
    pub ryzen: Option<PathBuf>,
    pub legacy: PathBuf,
    pub benchmark: PathBuf,
    pub units: PathBuf,
    pub sys: PathBuf,
    pub cpuinfo: PathBuf,
    pub boot: PathBuf,
    pub journal: PathBuf,
    pub lock: PathBuf,
}
impl Default for Paths {
    fn default() -> Self {
        let trial = std::env::var("TUF_POWERD_TRIAL");
        let sequence = std::env::var_os("TUF_POWERD_MANUAL_SEQUENCE");
        Self {
            now: || {
                rustix::time::clock_gettime(rustix::time::ClockId::Boottime)
                    .tv_sec
                    .unsigned_abs()
            },
            policy: upower::policy,
            renderer: std::env::var_os("TUF_RENDER")
                .map(PathBuf::from)
                .filter(|p| p.starts_with("/nix/store")),
            powerd: matches!(trial.as_deref(), Ok("1" | "manual"))
                .then(|| PathBuf::from("/var/lib/tuf-control-central/powerd.json")),
            manual_sequence: (trial.as_deref() == Ok("manual") || sequence.is_some()).then(|| {
                sequence
                    .as_deref()
                    .and_then(std::ffi::OsStr::to_str)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0)
            }),
            lact: if std::env::var("TUF_LACT_PRIVATE").as_deref() == Ok("1") {
                LactAccess::Private
            } else if std::env::var("TUF_LACT_CURVE").as_deref() == Ok("1") {
                LactAccess::Curve
            } else {
                LactAccess::Profiles
            },
            nvml: (std::env::var("TUF_NVML").as_deref() == Ok("1"))
                .then(|| PathBuf::from("/run/tuf-nvml.sock")),
            accessories: std::env::var("TUF_ACCESSORIES").as_deref() == Ok("1"),
            display: std::env::var("TUF_NIRI").as_deref() == Ok("1"),
            cooling: std::env::var("TUF_NATIVE_COOLING").as_deref() == Ok("1"),
            ryzen: std::env::var_os("TUF_RYZENADJ")
                .map(PathBuf::from)
                .filter(|p| p.starts_with("/nix/store")),
            legacy: "/var/lib/tuf-control".into(),
            benchmark: "/var/lib/tuf-bench".into(),
            units: "/etc/systemd/system".into(),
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
    fn benchmark_clear(&self) -> Result<()> {
        use std::io::ErrorKind;
        match self.benchmark.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Ok(dir) if dir.is_dir() => (),
            _ => return Err(Error::other("legacy benchmark state directory unavailable")),
        }
        match self.benchmark.join("active.json").symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Ok(_) => Err(Error::other(
                "legacy benchmark active or interrupted; inspect recovery state",
            )),
            Err(_) => Err(Error::other("legacy benchmark marker unavailable")),
        }
    }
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
        v["accessories"] = self.accessory_status(mode == "managed");
        v["graphics_available"] = json!(true);
        v["display_session"] = json!(self.display);
        v["cpu"] = self.cpu_status(mode == "managed");
        v["cooling"] = self.thermal_status(mode == "managed");
        v["battery"] = self.battery(mode == "managed", v["supported"] == true);
        v
    }
}
pub(super) struct Controller {
    paths: Paths,
    mode: String,
    latest: RwLock<(Instant, Value)>,
    automation: Mutex<automation::State>,
    writer: Mutex<()>,
    graphics_lock: Mutex<tuf_core::graphics::Tracker>,
    powerd_lease: Mutex<Option<std::fs::File>>,
}
impl Controller {
    pub(super) fn new(paths: Paths, mode: &str) -> Self {
        let latest = RwLock::new((Instant::now(), paths.snapshot(mode)));
        Self {
            paths,
            mode: mode.to_owned(),
            latest,
            automation: Mutex::default(),
            writer: Mutex::new(()),
            graphics_lock: Mutex::default(),
            powerd_lease: Mutex::new(None),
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
            self.observe_source(&v)?;
            *latest = (now, v);
        }
        Ok(())
    }
    pub(super) fn sample(&self) -> Result<()> {
        let Ok(_lease) = self.writer.try_lock() else {
            return Ok(());
        };
        if self.powerd_enabled() {
            self.powerd_tick();
        }
        if self.mode == "managed"
            && self.status()?["battery"]["full_once"].is_object()
            && let Err(e) = self.paths.reconcile()
        {
            self.refresh()?;
            return Err(e);
        }
        if self.mode == "managed"
            && let Err(e) = self.paths.check_drift()
        {
            eprintln!("cooling verification failed: {e}");
        }
        if self.mode == "managed"
            && let Err(e) = self.paths.check_cpu_drift()
        {
            eprintln!("CPU verification failed: {e}");
        }
        self.refresh()
    }
    fn status(&self) -> Result<Value> {
        let latest = self
            .latest
            .read()
            .map_err(|_| Error::other("cache unavailable"))?;
        let mut v = latest.1.clone();
        v["powerd"] = self.powerd_status();
        v["age_ms"] = json!(latest.0.elapsed().as_millis());
        Ok(v)
    }
    fn check_trial(&self) -> Result<()> {
        if self.powerd_enabled() && self.paths.trial_pending()? {
            return Err(Error::other("active or unresolved Dynamic Boost trial"));
        }
        Ok(())
    }
    fn change(&self, request: &Request) -> Result<Value> {
        if self.mode != "managed" {
            return Err(Error::other("this deployment is read-only"));
        }
        let _writer = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("busy: observation or transaction in progress"))?;
        self.check_trial()?;
        let result = match request {
            Request::AccessoryApply { .. } => self.paths.accessory_change(request),
            Request::CpuProbe
            | Request::CpuApply { .. }
            | Request::CpuRestore { .. }
            | Request::CpuRestoreReduced { .. }
            | Request::CpuReduceKeep { .. }
            | Request::CpuReduce => self.paths.cpu_change(request),
            Request::CoolingApply { .. } | Request::CoolingRevalidate { .. } => {
                self.paths.thermal_change(request)
            }
            _ => self.paths.execute(request),
        };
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
        self.check_trial()?;
        let result = self.paths.policy_write(request);
        if self.paths.cooling {
            self.refresh()?;
        }
        result
    }
    pub(super) fn handle(&self, request: &Request) -> Result<Value> {
        match request {
            Request::Status => {
                let mut data = self.status()?;
                data["automation"] = self
                    .explain(&data, None, None)
                    .unwrap_or_else(|e| json!({"error":e.to_string()}));
                Ok(data)
            }
            Request::Explain {} => self.explain(&self.status()?, None, None),
            Request::ApplicationRules {} => self.application_rules(),
            Request::ExplainApps { apps } => self.explain(&self.status()?, None, Some(apps)),
            Request::AutomationPreview { change } => {
                self.preview_action(automation::Change::Manual(change))
            }
            Request::Inspect | Request::Capabilities => self.status(),
            Request::PowerdStatus {} => Ok(self.powerd_status()),
            Request::PowerdPreview { .. }
            | Request::RenderStart { .. }
            | Request::RenderPulse { .. }
            | Request::RenderFinish { .. }
            | Request::PowerdStart { .. }
            | Request::PowerdRevert { .. } => self.powerd_action(request),
            Request::GpuStatus {}
            | Request::GpuProbe {}
            | Request::GpuCurve {}
            | Request::GpuAudit {} => self.graphics(request),
            Request::DisplayPolicy => self.paths.display_policy(self.mode == "managed"),
            Request::AccessoriesStatus => {
                let s = self.status()?;
                let mut info = s["accessories"].clone();
                info["age_ms"] = s["age_ms"].clone();
                Ok(info)
            }
            Request::CpuStatus => {
                let s = self.status()?;
                let mut info = s["cpu"].clone();
                info["age_ms"] = s["age_ms"].clone();
                info["mode"] = s["mode"].clone();
                Ok(info)
            }
            Request::CoolingStatus => {
                let s = self.status()?;
                let mut info = s["cooling"].clone();
                info["age_ms"] = s["age_ms"].clone();
                info["mode"] = s["mode"].clone();
                Ok(info)
            }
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
            Request::AccessoryApply { .. }
            | Request::CpuProbe
            | Request::CpuApply { .. }
            | Request::CpuRestore { .. }
            | Request::CpuRestoreReduced { .. }
            | Request::CpuReduceKeep { .. }
            | Request::CpuReduce
            | Request::CoolingApply { .. }
            | Request::CoolingRevalidate { .. }
            | Request::Charge { .. }
            | Request::RestoreCharge
            | Request::SaveCharge { .. }
            | Request::FullOnce { .. }
            | Request::CancelFull => self.change(request),
            _ => Err(Error::other(
                "operation not available in central deployment",
            )),
        }
    }
}
