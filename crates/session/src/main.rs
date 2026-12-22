mod events;
mod niri;
mod watch;
use niri::{Backend, Niri, transition};
use rustix::{
    net::sockopt::socket_peercred,
    process::geteuid,
    time::{ClockId, clock_gettime},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Error, Result},
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use tuf_core::display::Preview;
use tuf_protocol::session::{Request, receive, runtime, send};

fn now() -> u64 {
    let t = clock_gettime(ClockId::Boottime);
    t.tv_sec.unsigned_abs() * 1000 + t.tv_nsec.unsigned_abs() / 1_000_000
}

struct Trial {
    id: String,
    until: u64,
    preview: Preview,
}
struct Agent {
    file: PathBuf,
    trial: Option<Trial>,
    error: Option<String>,
    watch: Option<watch::Watch>,
}
impl Agent {
    fn open(dir: &Path) -> Result<Self> {
        let file = dir.join("tuf-display-pending.json");
        let error=file.try_exists()?.then(|| {
            "interrupted display transaction; inspect Niri and pending record before further changes".to_owned()
        });
        Ok(Self {
            file,
            trial: None,
            error,
            watch: None,
        })
    }
    fn start(&mut self, p: Preview, until: u64) -> Result<()> {
        let id = fs::read_to_string("/proc/sys/kernel/random/uuid")?
            .trim()
            .to_owned();
        let file = File::create_new(&self.file)?;
        self.error = Some("display checkpoint incomplete".into());
        serde_json::to_writer(
            &file,
            &json!({"preview":p,"id":id,"deadline_boottime_ms":until}),
        )?;
        file.sync_all()?;
        self.trial = Some(Trial {
            id,
            until,
            preview: p,
        });
        self.error = None;
        Ok(())
    }
    fn fail(&mut self, e: &Error) {
        self.trial = None;
        self.error = Some(format!(
            "display unverified; inspect Niri and pending record: {e}"
        ));
    }
    fn clear(&mut self) -> Result<()> {
        fs::remove_file(&self.file)?;
        self.error = None;
        self.trial = None;
        Ok(())
    }
    fn status(&self, hw: &mut impl Backend, ms: u64) -> Result<Value> {
        let desktop = hw.desktop()?;
        let policy = hw.policy();
        let panel = desktop.panel().map(|p| &p.name);
        let writable =
            panel.is_some() && policy.is_ok() && self.trial.is_none() && self.error.is_none();
        let pending = self.trial.as_ref().map(|t| {
            json!({
                "id":t.id,"remaining_ms":t.until.saturating_sub(ms),"change":t.preview.change,
                "matches":t.preview.target().as_ref()==Some(&desktop)
            })
        });
        Ok(
            json!({"desktop":desktop,"panel":panel,"pending":pending,"writable":writable,
            "error":self.error,"policy_error":policy.as_ref().err().map(ToString::to_string),"policy":policy.ok()}),
        )
    }
    fn apply(&mut self, hw: &mut impl Backend, p: &Preview, ms: u64) -> Result<Value> {
        if self.trial.is_some() || self.error.is_some() {
            return Err(Error::other("pending or interrupted display change"));
        }
        let target = p
            .target()
            .ok_or_else(|| Error::other("ineligible display target"))?;
        if hw.policy()? != p.policy || hw.desktop()? != p.before {
            return Err(Error::other("stale session or policy preview"));
        }
        if p.before == target {
            return Ok(json!({"changed":false,"verified":true}));
        }
        self.watch = None;
        self.start(p.clone(), ms + 15_000)?;
        if let Err(e) = transition(hw, &p.before, &target) {
            self.error = Some(format!("unverified change: {e}; guarded rollback pending"));
            return Err(Error::other(format!(
                "{e}; check display status before retrying"
            )));
        }
        if now() >= ms + 15_000 {
            return Err(Error::other(
                "verification exceeded trial window; rollback due",
            ));
        }
        Ok(
            json!({"changed":true,"verified":true,"kept":false,"pending_id":self.trial.as_ref().map(|t|&t.id),"remaining_ms":(ms+15_000).saturating_sub(now()),"workload_applied":false}),
        )
    }
    fn finish(&mut self, hw: &mut impl Backend, id: &str, keep: bool, ms: u64) -> Result<Value> {
        let t = self
            .trial
            .as_ref()
            .filter(|t| t.id == id)
            .ok_or_else(|| Error::other("stale display trial"))?;
        let target = t
            .preview
            .target()
            .ok_or_else(|| Error::other("invalid display trial"))?;
        if keep {
            if self.error.is_some()
                || ms >= t.until
                || hw.policy()? != t.preview.policy
                || hw.desktop()? != target
                || now() >= t.until
            {
                return Err(Error::other("display trial expired or changed"));
            }
        } else {
            let current = hw.desktop()?;
            if current == t.preview.before {
                if self.error.is_some() {
                    return Err(Error::other(
                        "original state observed but delayed action cannot be excluded",
                    ));
                }
                hw.wait(80);
                if hw.desktop()? != current {
                    return Err(Error::other("original display state did not remain stable"));
                }
            } else if let Err(e) = transition(hw, &target, &t.preview.before) {
                self.fail(&e);
                return Err(e);
            }
        }
        self.clear()?;
        Ok(json!({"verified":true,"kept":keep,"restored":!keep}))
    }
    fn handle(&mut self, hw: &mut impl Backend, request: Request) -> Result<Value> {
        let ms = now();
        match request {
            Request::Status => self.status(hw, ms),
            Request::WatchApps {} => Err(Error::other("resolve pending display trial first")),
            Request::ExplainApps {} | Request::ExplainStableApps {}
                if self.trial.is_some() || self.error.is_some() =>
            {
                Err(Error::other("resolve pending display trial first"))
            }
            Request::ExplainApps {} => hw.explain_apps(false),
            Request::ExplainStableApps {} => hw.explain_apps(true),
            Request::Apply { preview } => self.apply(hw, &preview, ms),
            Request::Keep { id } => self.finish(hw, &id, true, ms),
            Request::Revert { id } => self.finish(hw, &id, false, ms),
        }
    }
    fn expire<B: Backend>(&mut self, ms: u64, open: impl FnOnce() -> Result<B>) {
        if let Some(t) = &self.trial
            && ms >= t.until
        {
            let id = t.id.clone();
            if let Err(e) = open().and_then(|mut hw| self.finish(&mut hw, &id, false, ms)) {
                self.fail(&e);
                eprintln!("display rollback unverified: {e}");
            }
        }
    }
}

fn serve(agent: &mut Agent, mut client: UnixStream) -> Result<()> {
    if socket_peercred(&client)?.uid != geteuid() {
        return Err(Error::other("foreign session"));
    }
    let req = receive(&mut client, Duration::from_millis(300))?;
    client.set_write_timeout(Some(Duration::from_millis(300)))?;
    if matches!(req, Request::WatchApps {}) && agent.trial.is_none() && agent.error.is_none() {
        if agent.watch.as_ref().is_some_and(watch::Watch::running) {
            return send(&mut client, &json!({"error":"window watch already active"}));
        }
        agent.watch = Some(watch::Watch::start(client)?);
        return Ok(());
    }
    let reply = match Niri::open().and_then(|mut hw| agent.handle(&mut hw, req)) {
        Ok(result) => json!({"result":result}),
        Err(e) => json!({"error":e.to_string()}),
    };
    send(&mut client, &reply)
}
fn main() -> Result<()> {
    let dir = runtime()?;
    let lease = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("tuf-session.lock"))?;
    lease
        .try_lock()
        .map_err(|_| Error::other("session agent already running"))?;
    let path = dir.join("tuf-session.sock");
    if let Ok(meta) = path.symlink_metadata() {
        if !meta.file_type().is_socket() || meta.uid() != geteuid().as_raw() {
            return Err(Error::other("unexpected session socket"));
        }
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    let mut agent = Agent::open(&dir)?;
    loop {
        agent.expire(now(), Niri::open);
        listener.set_nonblocking(agent.trial.is_some())?;
        match listener.accept() {
            Ok((client, _)) => {
                if let Err(e) = serve(&mut agent, client) {
                    eprintln!("session request failed: {e}");
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(80));
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => (),
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests;
