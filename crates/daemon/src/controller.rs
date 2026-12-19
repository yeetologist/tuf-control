use crate::{
    charge::{self, Record},
    upower::{self, Policy},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Error, Result},
    path::{Path, PathBuf},
    sync::{Mutex, RwLock},
    time::Instant,
};
use tuf_hardware::{battery, discovery};
use tuf_protocol::Request;

pub(super) struct Paths {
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
        match Record::load(&self.journal) {
            Ok(Some(record)) => {
                state["interrupted"] = json!(record.pending());
                state["previous_percent"] = json!(record.previous(&id, device.name(), percent));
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
    fn change(&self, target: Option<u8>) -> Result<Value> {
        if self.mode != "managed" {
            return Err(Error::other("this deployment is read-only"));
        }
        let _writer = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("busy: observation or transaction in progress"))?;
        let p = &self.paths;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&p.lock)?;
        lock.try_lock()
            .map_err(|_| Error::other("busy: transaction or benchmark in progress"))?;
        if !discovery::supported(&p.sys, &p.cpuinfo) {
            return Err(Error::other("unsupported laptop"));
        }
        let device = battery::discover(&p.sys)?;
        if let Some(reason) = (p.policy)(device.name()).blocker() {
            self.refresh()?;
            return Err(Error::other(reason));
        }
        let result = charge::change(&device, &p.journal, &boot_id(&p.boot)?, target);
        self.refresh()?;
        result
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
            Request::Charge { percent } => self.change(Some(*percent)),
            Request::RestoreCharge => self.change(None),
            _ => Err(Error::other(
                "operation not available in central deployment; only battery management is supported",
            )),
        }
    }
}
