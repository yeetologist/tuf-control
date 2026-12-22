mod transaction;
use super::{Paths, boot_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
    path::PathBuf,
};
use tuf_core::{
    cooling::{State, Target},
    policy::{Access, PlatformProfile, PowerSource, Resolved},
};
use tuf_hardware::cooling::{self, Device};
use tuf_protocol::Request;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Pending,
    Profile,
    Staging,
    Activating,
    Verified,
    Revalidated,
    RollingBack,
    RolledBack,
    FactoryFallback,
    Incomplete,
    Drifted,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    boot: String,
    identity: (u64, u64),
    #[serde(default)]
    parent_inode: Option<u64>,
    source: PowerSource,
    before: State,
    inactive: State,
    target: State,
    stage: Stage,
    failure: Option<String>,
}

impl Journal {
    fn matches(&self, device: &Device<'_>) -> Result<bool> {
        let identity = device.identity()?;
        match self.parent_inode {
            Some(parent) => Ok(self.identity.1 == identity.1 && parent == device.parent_inode()?),
            None => Ok(self.identity == identity),
        }
    }
    fn expected(&self) -> Option<State> {
        match self.stage {
            Stage::Verified | Stage::Revalidated => Some(self.target),
            Stage::RolledBack => Some(self.before),
            _ => None,
        }
    }
    fn save(&mut self, paths: &Paths, stage: Stage) -> Result<()> {
        self.stage = stage;
        let path = paths.thermal_file();
        crate::write(
            path.to_str()
                .ok_or_else(|| Error::other("invalid cooling journal path"))?,
            &serde_json::to_vec(self)?,
        )
    }
}

const DRIFT_REASON: &str = "unexpected platform or fan change; check for competing writers";

pub(super) const WRITERS: [&str; 9] = [
    "asusd",
    "asus-shutdown",
    "tlp",
    "lactd",
    "power-profiles-daemon",
    "auto-cpufreq",
    "tuned",
    "tuf-restore",
    "tuf-initialize",
];

struct Session<'a> {
    device: Device<'a>,
    before: State,
    source: PowerSource,
    boot: String,
    identity: (u64, u64),
}

impl Paths {
    fn thermal_file(&self) -> PathBuf {
        self.journal.with_file_name("cooling.json")
    }
    fn read_thermal(&self) -> Result<Option<Journal>> {
        let file = self.thermal_file();
        if !file.try_exists()? {
            return Ok(None);
        }
        let journal: Journal = serde_json::from_slice(&fs::read(file)?)?;
        if journal.boot.is_empty() || journal.inactive != journal.inactive.factory() {
            return Err(Error::other("invalid cooling journal"));
        }
        Ok(Some(journal))
    }
    pub(super) fn isolated(&self) -> Result<()> {
        if !self.cooling {
            return Err(Error::other(
                "native platform and cooling control not enabled",
            ));
        }
        for name in WRITERS {
            let path = self.units.join(format!("{name}.service"));
            if path.canonicalize().ok().as_deref() != Some(std::path::Path::new("/dev/null")) {
                return Err(Error::other(format!(
                    "{name} not masked; cooling ownership unknown"
                )));
            }
        }
        Ok(())
    }
    fn session(&self, journal: Option<&Journal>) -> Result<Session<'_>> {
        self.isolated()?;
        self.benchmark_clear()?;
        let boot = boot_id(&self.boot)?;
        let device = cooling::discover(&self.sys, &self.cpuinfo)?;
        let identity = device.identity()?;
        let before = device.state()?;
        if let Some(last) = journal {
            let expected = last.expected().ok_or_else(|| {
                Error::other("cooling interrupted or drifted; inspect journal and recover manually")
            })?;
            if last.boot == boot && (!last.matches(&device)? || expected != before) {
                return Err(Error::other(
                    "cooling drift; check other writers before recovery",
                ));
            }
            if last.boot != boot && before != before.factory() {
                return Err(Error::other("unverified custom cooling after boot"));
            }
        } else if before != before.factory() {
            return Err(Error::other("unowned custom curves; refusing takeover"));
        }
        let source = self
            .detected_source()
            .map_err(|_| Error::other("ambiguous power source"))?;
        Ok(Session {
            device,
            before,
            source,
            boot,
            identity,
        })
    }
    pub(super) fn verified_cooling(&self) -> Result<(State, PowerSource)> {
        let last = self.read_thermal()?;
        let session = self.session(last.as_ref())?;
        if session.device.state()? != session.before {
            return Err(Error::other("cooling changed during CPU preflight"));
        }
        Ok((session.before, session.source))
    }
    pub(super) fn thermal_access(
        &self,
        managed: bool,
        platform: &Resolved<PlatformProfile>,
    ) -> Access {
        if !managed || !self.cooling {
            return Access::Unmanaged;
        }
        if self.cpu_blocks_cooling().unwrap_or(true) {
            return Access::Unavailable;
        }
        if self.isolated().is_err() {
            return Access::Shared;
        }
        match self.read_thermal().and_then(|j| self.session(j.as_ref())) {
            Ok(session) => match platform {
                Resolved::Stock => Access::Unavailable,
                Resolved::Set(p) if !session.device.choices.contains(p) => Access::Unavailable,
                _ => Access::Owned,
            },
            Err(_) => Access::Unavailable,
        }
    }
    fn factory_review(&self, last: &Journal) -> Result<Session<'_>> {
        if last.stage != Stage::Drifted
            || last.parent_inode.is_some()
            || last.target != last.target.factory()
            || last.inactive.cpu != last.target.cpu
            || last.inactive.gpu != last.target.gpu
            || last.failure.as_deref() != Some(DRIFT_REASON)
        {
            return Err(Error::other(
                "not an eligible legacy factory identity review",
            ));
        }
        let session = self.session(None)?;
        if session.boot != last.boot
            || session.source != last.source
            || session.before != last.target
            || session.identity.0 == last.identity.0
            || session.identity.1 != last.identity.1
            || session.device.state()? != last.target
        {
            return Err(Error::other(
                "factory state, boot, source or controller does not match",
            ));
        }
        Ok(session)
    }
    fn revalidate(&self, mut last: Journal, expected: State) -> Result<Value> {
        let session = self.factory_review(&last)?;
        if session.before != expected {
            return Err(Error::other("stale factory review"));
        }
        last.parent_inode = Some(session.device.parent_inode()?);
        self.isolated()?;
        (self.check_writers)()?;
        if self.detected_source()? != session.source || session.device.state()? != expected {
            return Err(Error::other("state changed during factory review"));
        }
        last.save(self, Stage::Revalidated)?;
        Ok(json!({"revalidated":true,"hardware_changed":false,"observed":expected}))
    }
    pub(super) fn thermal_status(&self, managed: bool) -> Value {
        let mut info = cooling::observations(&self.sys);
        info["writable"] = json!(false);
        info["owner"] = json!("unmanaged");
        if !managed || !self.cooling {
            return info;
        }
        if self.cpu_blocks_cooling().unwrap_or(true) {
            info["error"] = json!(
                "CPU session active or unresolved; restore or reduce CPU demand before changing cooling"
            );
            return info;
        }
        info["owner"] = json!("unknown");
        let result = self.read_thermal().and_then(|j| {
            info["journal"] = json!(j);
            if let Some(last) = &j
                && let Ok(session) = self.factory_review(last)
            {
                info["factory_review"] = json!(session.before);
            }
            self.session(j.as_ref())
        });
        match result {
            Err(e) => info["error"] = json!(e.to_string()),
            Ok(session) => {
                info["owner"] = json!("tuf-control");
                info["writable"] = json!(true);
                info["source"] = json!(session.source);
                info["observed"] = json!(session.before);
                if let Ok((store, _)) = self.load_policy() {
                    info["revision"] = json!(store.revision);
                    let mut workloads = json!({});
                    for (id, w) in &store.workloads {
                        if let Ok(resolved) = store.resolve_workload(id, w, session.source, false)
                            && let Some(target) =
                                Target::from_workload(&resolved, session.before.profile)
                            && session.device.choices.contains(&target.profile)
                            && target.resolve(session.before).is_some()
                        {
                            workloads[id] = json!(target);
                        }
                    }
                    info["workloads"] = workloads;
                }
            }
        }
        info
    }
    pub(super) fn check_drift(&self) -> Result<()> {
        if !self.cooling {
            return Ok(());
        }
        let Some(mut last) = self.read_thermal()? else {
            return Ok(());
        };
        if let Some(expected) = last.expected()
            && last.boot == boot_id(&self.boot)?
        {
            let device = cooling::discover(&self.sys, &self.cpuinfo)?;
            if !last.matches(&device)? || device.state()? != expected {
                let _lock = self.lock()?;
                last.failure = Some(DRIFT_REASON.into());
                last.save(self, Stage::Drifted)?;
            }
        }
        Ok(())
    }
    pub(super) fn thermal_change(&self, request: &Request) -> Result<Value> {
        let lock = self.lock()?;
        self.thermal_locked(request, &lock)
    }
    pub(super) fn thermal_locked(&self, request: &Request, lock: &fs::File) -> Result<Value> {
        self.apply_thermal(request, lock, None)
    }
    pub(super) fn apply_thermal(
        &self,
        request: &Request,
        _lock: &fs::File,
        restore: Option<State>,
    ) -> Result<Value> {
        if self.cpu_blocks_cooling()? {
            return Err(Error::other(
                "CPU session active or unresolved; cooling changes blocked",
            ));
        }
        let previous = self.read_thermal()?;
        if let Request::CoolingRevalidate { expected } = request {
            return self.revalidate(
                previous.ok_or_else(|| Error::other("missing cooling journal"))?,
                *expected,
            );
        }
        let session = self.session(previous.as_ref())?;
        let Request::CoolingApply {
            target,
            expected,
            source,
            workload,
        } = request
        else {
            return Err(Error::other("invalid cooling request"));
        };
        if *expected != session.before || *source != session.source {
            return Err(Error::other(
                "stale cooling preview; refresh before applying",
            ));
        }
        if let Some((id, rev)) = workload {
            let (store, _) = self.load_policy()?;
            let w = store
                .workloads
                .get(id)
                .ok_or_else(|| Error::other("unknown workload"))?;
            let resolved = store
                .resolve_workload(id, w, *source, false)
                .map_err(Error::other)?;
            if *rev != store.revision
                || Target::from_workload(&resolved, expected.profile) != Some(*target)
            {
                return Err(Error::other("stale workload cooling preview"));
            }
        }
        if !session.device.choices.contains(&target.profile) {
            return Err(Error::other("profile not available"));
        }
        let mut desired = target.resolve(*expected).ok_or_else(|| {
            Error::other("unsafe custom curve; check temperatures, duty and zero duty")
        })?;
        let inactive = if *expected == expected.factory() {
            *expected
        } else {
            previous
                .as_ref()
                .ok_or_else(|| Error::other("missing original inactive point tables"))?
                .inactive
        };
        if target.curves.is_none() {
            desired = State {
                profile: target.profile,
                ..inactive
            };
        }
        if let Some(snapshot) = restore {
            let last = previous.ok_or_else(|| Error::other("missing restore journal"))?;
            if last.boot != session.boot
                || last.source != session.source
                || last.stage != Stage::Verified
                || last.failure.is_some()
                || last.before != snapshot
                || last.target != session.before
                || desired != snapshot
            {
                return Err(Error::other("thermal journal no longer matches snapshot"));
            }
        }
        let mut journal = Journal {
            inactive,
            boot: session.boot,
            identity: session.identity,
            parent_inode: Some(session.device.parent_inode()?),
            source: *source,
            before: *expected,
            target: desired,
            stage: Stage::Pending,
            failure: None,
        };
        transaction::run(&session.device, self, &mut journal)
    }
}
