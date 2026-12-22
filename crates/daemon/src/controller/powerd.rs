mod render;
pub(crate) mod session;
mod system;
use super::{Controller, Paths, boot_id, graphics};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
    thread,
    time::Duration,
};
pub(super) use system::{check_gpu_writers, check_native_writers, check_telemetry};
use tuf_core::{
    policy::PowerSource,
    powerd::{self, Preview, Reading, SECONDS},
};
use tuf_protocol::Request;
use zbus::blocking::Connection;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Starting,
    Running,
    Stopping,
    Restored,
    Unverified,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    id: String,
    preview: Preview,
    before: Reading,
    invocation: Vec<u8>,
    observed: Option<Reading>,
    after: Option<Reading>,
    stage: Stage,
    deadline: u64,
    reason: Option<String>,
    render: Option<render::Session>,
}
pub(super) struct Boost {
    connection: Connection,
    record: Record,
}
impl Boost {
    pub(super) fn check(&self, paths: &Paths) -> Result<()> {
        if !self
            .record
            .render
            .as_ref()
            .is_some_and(|s| s.data.live(tuf_protocol::now_ms()))
        {
            return Err(Error::other("boost supervision expired"));
        }
        self.record.recheck(paths, &self.connection)
    }
    pub(super) fn record(&mut self, paths: &Paths, sample: tuf_core::render::Sample) -> Result<()> {
        self.check(paths)?;
        if !self
            .record
            .render
            .as_mut()
            .is_some_and(|s| s.data.renew(sample))
        {
            return Err(Error::other("invalid boosted GPU sample"));
        }
        self.record.observed = Some(sample.gpu);
        self.record.save(paths)
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Trial,
    Render,
    Session,
}
impl Record {
    fn session(&self) -> bool {
        self.id.starts_with("session-")
    }
    fn valid(&self) -> bool {
        self.preview.valid()
            && (!self.session() || (self.render.is_none() && self.preview.workload.is_none()))
            && self
                .render
                .as_ref()
                .is_none_or(|s| s.valid() && self.preview.workload.is_none())
            && self.before.baseline()
            && self.deadline >= SECONDS
            && self.preview.sequence > 0
            && system::unit(&self.id).is_ok()
            && (self.invocation.is_empty()
                || (self.invocation.len() == 16 && self.invocation.iter().any(|&b| b != 0)))
            && (self.stage != Stage::Running || self.after.is_none())
            && (self.stage != Stage::Running
                || (self.invocation.len() == 16 && self.observed.is_some_and(Reading::safe)))
            && (self.stage != Stage::Restored
                || (self.invocation.len() == 16 && self.after.is_some_and(Reading::restored)))
    }
    fn save(&self, paths: &Paths) -> Result<()> {
        crate::write(paths.trial_file()?, &serde_json::to_vec(self)?)
    }
    fn result(&self, now: u64) -> Value {
        json!({"id":self.id,"session":self.session(),"stage":self.stage,"sequence":self.preview.sequence,"workload":self.preview.workload,
            "render":self.render.as_ref().map(|s|&s.data),"before":self.before,"observed":self.observed,"after":self.after,"reason":self.reason,
            "remaining_seconds":if self.stage==Stage::Running{self.deadline.saturating_sub(now)}else{0},
            "raised_ceiling_observed":self.observed.is_some_and(|r|r.enforced_limit_mw>self.before.enforced_limit_mw),
            "restoration_verified":self.stage==Stage::Restored,"workload_applied":false})
    }
    fn unverified(&mut self, paths: &Paths, e: &Error) {
        self.stage = Stage::Unverified;
        self.reason = Some(e.to_string());
        if let Err(err) = self.save(paths) {
            eprintln!("powerd journal unavailable: {err}");
        }
    }
    fn recheck(&self, paths: &Paths, c: &Connection) -> Result<()> {
        if (paths.now)() >= self.deadline {
            return Err(Error::other("trial expired"));
        }
        let p = system::context(
            paths,
            c,
            Some(&self.id),
            self.preview.sequence,
            self.preview.workload.clone(),
        )?;
        if p != self.preview || system::invocation(c, &self.id)? != self.invocation {
            return Err(Error::other("powerd context changed"));
        }
        paths.workload(&p)?;
        Ok(())
    }
    fn monitor(&mut self, paths: &Paths, c: &Connection) -> Result<()> {
        let observed_ms = tuf_protocol::now_ms();
        self.recheck(paths, c)?;
        let r = system::observe(paths, &self.preview)?;
        if !r.safe() {
            return Err(Error::other("unsafe or unavailable NVIDIA allocation"));
        }
        self.recheck(paths, c)?;
        if self.session() {
            Controller::gpu_recovery_clear()?;
            system::check_watchdog(c, &self.id)?;
            session::renew(&self.id, observed_ms)?;
        }
        self.observed = Some(r);
        Ok(())
    }
    fn check_started(&mut self, paths: &Paths, c: &Connection) -> Result<()> {
        let mut consecutive = 0;
        for _ in 0..8 {
            thread::sleep(Duration::from_millis(350));
            self.monitor(paths, c)?;
            if self
                .observed
                .is_some_and(|r| r.enforced_limit_mw > self.before.enforced_limit_mw)
            {
                consecutive += 1;
            } else {
                consecutive = 0;
            }
            if consecutive == 2 {
                self.stage = Stage::Running;
                self.arm_render(paths)?;
                return self.save(paths);
            }
        }
        Err(Error::other("raised NVIDIA ceiling not verified"))
    }
    fn restore(&mut self, paths: &Paths, c: &Connection, reason: String) -> Result<()> {
        if boot_id(&paths.boot)? != self.preview.boot {
            return Err(Error::other("powerd trial from another boot"));
        }
        self.after = None;
        self.stage = Stage::Stopping;
        self.reason = Some(reason);
        let saved = self.save(paths);
        system::stop(c, &self.id, &self.invocation)?;
        saved?;
        if self
            .render
            .as_ref()
            .is_some_and(|s| !s.data.client_completed)
        {
            thread::sleep(Duration::from_millis(tuf_core::render::LEASE_MS));
        }
        let mut matches = 0;
        for _ in 0..6 {
            thread::sleep(Duration::from_millis(250));
            let r = system::observe(paths, &self.preview)?;
            if r.restored() {
                matches += 1;
            } else {
                matches = 0;
            }
            if matches == 2 {
                self.after = Some(r);
                break;
            }
        }
        if self.after.is_none()
            || !system::inactive(c, &self.id)?
            || !paths.cpu_restored(&self.preview)?
        {
            return Err(Error::other("powerd stopped but baseline not verified"));
        }
        self.stage = Stage::Restored;
        self.save(paths)
    }
}
impl Paths {
    fn trial_cpu_clear(&self) -> Result<()> {
        self.legacy_clear()?;
        if self.cpu_blocks_cooling()? {
            return Err(Error::other("active or unresolved CPU session"));
        }
        Ok(())
    }
    pub(super) fn trial_pending(&self) -> Result<bool> {
        Ok(self
            .trial_record()?
            .is_some_and(|r| r.stage != Stage::Restored))
    }
    fn trial_file(&self) -> Result<&str> {
        self.powerd
            .as_deref()
            .and_then(std::path::Path::to_str)
            .ok_or_else(|| Error::other("Dynamic Boost trials disabled"))
    }
    fn trial_record(&self) -> Result<Option<Record>> {
        let last = crate::read::<Record>(self.trial_file()?)?;
        if last.as_ref().is_some_and(|j| !j.valid()) {
            return Err(Error::other("invalid powerd journal"));
        }
        Ok(last)
    }
    fn cpu_restored(&self, p: &Preview) -> Result<bool> {
        Ok(tuf_hardware::cpu::frequency(&self.sys)? == p.frequency
            && tuf_hardware::cpu::bounds(&self.sys)? == p.bounds_khz)
    }
    fn workload(&self, p: &Preview) -> Result<()> {
        if let Some((id, revision)) = &p.workload {
            let (store, _) = self.load_policy()?;
            if store.revision != *revision
                || !store.workloads.get(id).is_some_and(|w| {
                    store
                        .resolve_workload(id, w, PowerSource::Ac, false)
                        .is_ok_and(|r| powerd::eligible(&r))
                })
            {
                return Err(Error::other("stale or ineligible Dynamic Boost workload"));
            }
        }
        Ok(())
    }
    fn next_sequence(&self, last: Option<&Record>, id: Option<&str>) -> Result<u64> {
        let sequence = match last {
            None => 1,
            Some(r) if r.stage == Stage::Restored => r
                .preview
                .sequence
                .checked_add(1)
                .ok_or_else(|| Error::other("powerd sequence exhausted"))?,
            _ => {
                return Err(Error::other(
                    "active or unresolved powerd trial; inspect status",
                ));
            }
        };
        if let Some(allowed) = self.manual_sequence
            && (id.is_some() || allowed != sequence)
        {
            return Err(Error::other("outside the supervised manual sequence"));
        }
        Ok(sequence)
    }
    fn trial_preview(&self, c: &Connection, id: Option<&str>) -> Result<Preview> {
        let sequence = self.next_sequence(self.trial_record()?.as_ref(), id)?;
        let workload = match id {
            Some(id) => Some((id.to_owned(), self.load_policy()?.0.revision)),
            None => None,
        };
        let p = system::context(self, c, None, sequence, workload)?;
        self.workload(&p)?;
        Ok(p)
    }
}

impl Controller {
    pub(crate) fn powerd_enabled(&self) -> bool {
        self.mode == "managed"
            && self.paths.powerd.is_some()
            && self.paths.cooling
            && self.paths.nvml.is_some()
    }
    fn sessions_enabled(&self) -> bool {
        self.powerd_enabled()
            && self.paths.boost_access == super::BoostAccess::Sessions
            && self.paths.manual_sequence.is_none()
            && self.paths.ryzen.is_some()
    }
    fn session_ready(&self) -> Result<()> {
        if !self.sessions_enabled() {
            return Err(Error::other("Dynamic Boost sessions not enabled"));
        }
        if !self
            .automation
            .lock()
            .map_err(|_| Error::other("automation unavailable"))?
            .ac_confirmed()
        {
            return Err(Error::other("wait for confirmed AC before a Boost session"));
        }
        Self::gpu_recovery_clear()
    }
    fn trial_info(&self) -> Result<Value> {
        let mut info = json!({"enabled":true,"session_enabled":self.sessions_enabled(),"session_seconds":powerd::SESSION_SECONDS,"render_enabled":self.paths.renderer.is_some(),"renderer":self.paths.renderer,"seconds":SECONDS,"workloads":[],"journal":null});
        let last = self.paths.trial_record()?;
        if let Some(r) = &last {
            info["journal"] = r.result((self.paths.now)());
        }
        if let Err(error) = self
            .paths
            .benchmark_clear()
            .and_then(|()| self.paths.trial_cpu_clear())
        {
            info["start_blocker"] = json!(error.to_string());
        }
        if self.paths.manual_sequence.is_some() {
            info["render_enabled"] = json!(false);
            info["renderer"] = Value::Null;
            info["manual_only"] = json!(true);
            if let Err(error) = self.paths.next_sequence(last.as_ref(), None) {
                info["start_blocker"] = json!(error.to_string());
            }
            return Ok(info);
        }
        if let Ok((store, _)) = self.paths.load_policy() {
            info["workloads"] = json!(
                store
                    .workloads
                    .iter()
                    .filter_map(|(id, w)| store
                        .resolve_workload(id, w, PowerSource::Ac, false)
                        .ok()
                        .filter(powerd::eligible)
                        .map(|_| id))
                    .collect::<Vec<_>>()
            );
        }
        Ok(info)
    }
    pub(super) fn powerd_status(&self) -> Value {
        if self.powerd_enabled() {
            self.trial_info()
                .unwrap_or_else(|e| json!({"enabled":true,"error":e.to_string()}))
        } else {
            json!({"enabled":false})
        }
    }
    fn restore_trial(&self, r: &mut Record, c: &Connection, reason: String) -> Result<Value> {
        let _recovery = if self
            .powerd_lease
            .lock()
            .map_err(|_| Error::other("powerd lease unavailable"))?
            .is_none()
        {
            Some(self.paths.lock()?)
        } else {
            None
        };
        let result = r.restore(&self.paths, c, reason);
        if let Err(e) = &result {
            r.unverified(&self.paths, e);
        }
        self.powerd_lease
            .lock()
            .map_err(|_| Error::other("powerd lease unavailable"))?
            .take();
        result?;
        Ok(r.result((self.paths.now)()))
    }
    fn begin_trial(&self, c: &Connection, p: &Preview, purpose: Purpose) -> Result<Value> {
        let paths = &self.paths;
        if purpose == Purpose::Render
            && (paths.manual_sequence.is_some() || paths.renderer.is_none() || p.workload.is_some())
        {
            return Err(Error::other("requires dedicated Managed render opt-in"));
        }
        if purpose == Purpose::Session {
            self.session_ready()?;
            if p.workload.is_some() {
                return Err(Error::other("sessions require a manual preview"));
            }
        }
        let r = self.start_trial(c, p, purpose, paths.lock()?)?;
        let mut reply = r.result((paths.now)());
        if let Some(session) = r.render {
            reply["ticket"] = json!(session.ticket);
        }
        Ok(reply)
    }
    fn start_trial(
        &self,
        c: &Connection,
        p: &Preview,
        purpose: Purpose,
        lease: fs::File,
    ) -> Result<Record> {
        let paths = &self.paths;
        let id = p.workload.as_ref().map(|(id, _)| id.as_str());
        if paths.trial_preview(c, id)? != *p {
            return Err(Error::other("stale Dynamic Boost preview"));
        }
        let id_string = fs::read_to_string("/proc/sys/kernel/random/uuid")?
            .trim()
            .to_owned();
        let (id_string, seconds) = if purpose == Purpose::Session {
            (format!("session-{id_string}"), powerd::SESSION_SECONDS)
        } else {
            (id_string, SECONDS)
        };
        system::trusted_unit(c, &id_string)?;
        let mut before = None;
        for _ in 0..2 {
            let reading = system::observe(paths, p)?;
            if !reading.baseline() {
                return Err(Error::other(
                    "requires idle GPU and verified default 55 W ceiling",
                ));
            }
            before = Some(reading);
            thread::sleep(Duration::from_millis(150));
        }
        if paths.trial_preview(c, id)? != *p {
            return Err(Error::other("powerd context changed before start"));
        }
        if purpose == Purpose::Session {
            self.session_ready()?;
        }
        let mut r = Record {
            id: id_string,
            preview: p.clone(),
            before: before.ok_or_else(|| Error::other("no baseline"))?,
            invocation: Vec::new(),
            observed: None,
            after: None,
            stage: Stage::Starting,
            deadline: (paths.now)().saturating_add(seconds),
            reason: None,
            render: (purpose == Purpose::Render)
                .then(render::Session::new)
                .transpose()?,
        };
        r.save(paths)?;
        r.invocation = match system::start(c, &r.id) {
            Ok(v) => v,
            Err(e) => {
                r.unverified(paths, &e);
                return Err(e);
            }
        };
        *self
            .powerd_lease
            .lock()
            .map_err(|_| Error::other("powerd lease unavailable"))? = Some(lease);
        if let Err(e) = r.save(paths).and_then(|()| r.check_started(paths, c)) {
            self.restore_trial(&mut r, c, e.to_string())?;
            return Err(Error::other(format!("{e}; baseline restored")));
        }
        Ok(r)
    }
    pub(super) fn boosted_quick(
        &self,
        lease: fs::File,
        run: impl FnOnce(&mut Boost) -> Result<Value>,
    ) -> Result<Value> {
        if !self.powerd_enabled()
            || self.paths.manual_sequence.is_some()
            || self.paths.ryzen.is_none()
        {
            return Err(Error::other(
                "requires combined Managed CPU and unrestricted Dynamic Boost trials",
            ));
        }
        let _gpu = self
            .graphics_lock
            .try_lock()
            .map_err(|_| Error::other("graphics busy"))?;
        let connection = system::connect()?;
        let preview = self.paths.trial_preview(&connection, None)?;
        let record = self.start_trial(&connection, &preview, Purpose::Render, lease)?;
        let mut boost = Boost { connection, record };
        let result = run(&mut boost).and_then(|v| {
            let session = boost
                .record
                .render
                .as_mut()
                .ok_or_else(|| Error::other("missing render evidence"))?;
            if !session.data.loaded() {
                return Err(Error::other("boosted GPU load not verified"));
            }
            session.data.client_completed = true;
            Ok(v)
        });
        let reason = match &result {
            Ok(_) => "boosted Quick complete".to_owned(),
            Err(e) => format!("boosted Quick stopped: {e}"),
        };
        let restored = self
            .restore_trial(&mut boost.record, &boost.connection, reason)
            .map_err(|e| {
                Error::other(format!(
                    "restoration unverified: {e}; inspect gpu powerd status"
                ))
            })?;
        let mut receipt = result.map_err(|e| Error::other(format!("{e}; baseline restored")))?;
        receipt["trial"] = restored;
        receipt["applied"] = json!(true);
        Ok(receipt)
    }
    pub(super) fn powerd_action(&self, request: &Request) -> Result<Value> {
        if !self.powerd_enabled() {
            return Err(Error::other(
                "requires isolated Managed Dynamic Boost deployment",
            ));
        }
        let _writer = self.request_writer()?;
        let gpu = if matches!(
            request,
            Request::PowerdRevert { .. }
                | Request::RenderPulse { .. }
                | Request::RenderFinish { .. }
        ) {
            None
        } else {
            Some(
                self.graphics_lock
                    .try_lock()
                    .map_err(|_| Error::other("graphics busy"))?,
            )
        };
        if gpu.is_some() {
            self.gpu_clear()?;
            if self
                .automation
                .lock()
                .map_err(|_| Error::other("automation unavailable"))?
                .command_active()?
            {
                return Err(Error::other("a command preview is active"));
            }
        }
        let c = system::connect()?;
        match request {
            Request::PowerdPreview { workload } => {
                let p = self.paths.trial_preview(&c, workload.as_deref())?;
                Ok(
                    json!({"preview":p,"seconds":SECONDS,"applied":false,"scope":"NVIDIA service only; explicit apply probes NVML and temporarily starts powerd"}),
                )
            }
            Request::PowerdSessionPreview {} => {
                self.session_ready()?;
                let p = self.paths.trial_preview(&c, None)?;
                Ok(
                    json!({"preview":p,"seconds":powerd::SESSION_SECONDS,"applied":false,"scope":"NVIDIA Dynamic Boost up to one hour; continues after closing the client; no restart or automatic reapply"}),
                )
            }
            Request::PowerdSessionStart { expected } => {
                self.begin_trial(&c, expected, Purpose::Session)
            }
            Request::PowerdStart { expected } => self.begin_trial(&c, expected, Purpose::Trial),
            Request::RenderStart { expected } => self.begin_trial(&c, expected, Purpose::Render),
            Request::RenderPulse { id } => self.render_pulse(&c, id, false),
            Request::RenderFinish { id } => self.render_pulse(&c, id, true),
            Request::PowerdRevert { id } => {
                let mut r = self
                    .paths
                    .trial_record()?
                    .filter(|r| r.stage == Stage::Running && &r.id == id)
                    .ok_or_else(|| Error::other("stale powerd trial"))?;
                self.restore_trial(&mut r, &c, "explicit revert".into())
            }
            _ => Err(Error::other("not a powerd request")),
        }
    }
    pub(super) fn powerd_tick(&self) {
        if let Err(e) = self.tick() {
            eprintln!("Dynamic Boost supervision failed: {e}");
        }
    }
    fn tick(&self) -> Result<()> {
        let Some(mut r) = self.paths.trial_record()? else {
            return Ok(());
        };
        if !matches!(r.stage, Stage::Starting | Stage::Running | Stage::Stopping) {
            return Ok(());
        }
        if r.stage != Stage::Running || r.preview.boot != boot_id(&self.paths.boot)? {
            r.unverified(
                &self.paths,
                &Error::other("interrupted powerd operation; inspect manually"),
            );
            return Ok(());
        }
        let owned = self
            .powerd_lease
            .lock()
            .map_err(|_| Error::other("powerd lease unavailable"))?
            .is_some();
        let c = system::connect()?;
        let check = if owned && let Some(session) = &r.render {
            if session.data.live(tuf_protocol::now_ms()) && (self.paths.now)() < r.deadline {
                r.recheck(&self.paths, &c)
            } else {
                Err(Error::other("render heartbeat expired"))
            }
        } else if owned && r.session() {
            self.session_ready()
                .and_then(|()| r.monitor(&self.paths, &c))
                .and_then(|()| r.save(&self.paths))
        } else if owned {
            r.monitor(&self.paths, &c)
                .and_then(|()| r.save(&self.paths))
        } else {
            Err(Error::other("controller restarted"))
        };
        if let Err(e) = check {
            self.restore_trial(&mut r, &c, e.to_string())?;
        }
        Ok(())
    }
}

#[test]
fn supervised_sequence_never_authorizes_a_workload_or_skips_a_missing_journal() {
    let mut paths = Paths {
        manual_sequence: Some(1),
        ..Paths::default()
    };
    assert_eq!(paths.next_sequence(None, None).ok(), Some(1));
    assert!(paths.next_sequence(None, Some("balanced")).is_err());
    for sequence in [0, 2, 6, u64::MAX] {
        paths.manual_sequence = Some(sequence);
        assert!(paths.next_sequence(None, None).is_err());
    }
}
