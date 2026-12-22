mod restore;
use super::Controller;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde_json::{Value, json};
use std::{
    io::{Error, Result},
    os::unix::net::UnixStream,
};
use tuf_core::{
    automation::{
        Action, Activation, Applications, Decision, Evidence, Restrictions, Session, Simulation,
    },
    policy::{Access, Capabilities, PolicyStore, PowerSource, Resolved, ResolvedWorkload},
};

#[derive(Default)]
pub(super) struct State {
    session: Session,
    command: Option<Scope>,
    restore: Option<tuf_core::automation::WorkloadRestore>,
}

struct Scope {
    socket: UnixStream,
    revision: u64,
    workload: String,
}

impl State {
    pub(super) fn initial(data: &Value) -> Self {
        let mut state = Self::default();
        state.session.observe(source(data), tuf_protocol::now_ms());
        state.check_restore(data);
        state
    }
    pub(super) fn ac_confirmed(&self) -> bool {
        self.session.confirmed(PowerSource::Ac)
    }
    pub(super) fn command_active(&mut self) -> Result<bool> {
        self.reap()?;
        Ok(self.command.is_some())
    }
    fn eligibility(
        &self,
        confirmed: bool,
        persisted: bool,
        apps: Option<&Applications>,
    ) -> std::result::Result<(), &'static str> {
        if !confirmed {
            return Err("Wait for a confirming power sample");
        }
        if !persisted {
            return Err("Save a policy before activating a workload");
        }
        if self.command.is_some() {
            return Err("A command preview is active");
        }
        if apps.is_some() {
            return Err("Window samples are preview only");
        }
        Ok(())
    }
    fn commit(
        &mut self,
        action: Option<Change<'_>>,
        session: &Session,
        decision: &Decision,
        revision: u64,
    ) -> Result<()> {
        match action {
            Some(Change::Command(id, socket)) => {
                if !matches!(decision, Decision::Command { .. }) {
                    return Err(Error::other(
                        "command preview blocked by recovery, exclusive session or override",
                    ));
                }
                self.command = Some(Scope {
                    socket: socket.try_clone()?,
                    revision,
                    workload: id.to_owned(),
                });
            }
            Some(Change::Manual(_)) => self.session = session.clone(),
            None => (),
        }
        Ok(())
    }
    fn reap(&mut self) -> Result<()> {
        if let Some(scope) = &self.command {
            let mut watch = [PollFd::new(&scope.socket, PollFlags::empty())];
            if poll(&mut watch, Some(&Timespec::default()))? != 0 {
                self.command = None;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) enum Change<'a> {
    Manual(&'a Action),
    Command(&'a str, &'a UnixStream),
}

fn battery_percent(data: &Value) -> Option<u8> {
    let percent = data["battery"]["telemetry"]["capacity_percent"].as_u64()?;
    u8::try_from(percent).ok().filter(|n| *n <= 100)
}

fn source(data: &Value) -> Option<PowerSource> {
    PowerSource::parse(data["power"]["source"].as_str()?)
}

fn coverage(data: &Value, work: &ResolvedWorkload, store: &PolicyStore) -> Result<Value> {
    let id = &work.workload_id;
    let cooling = &data["cooling"];
    let cpu = &data["cpu"];
    let matches = |cached: &Value| {
        cached["revision"] == store.revision && cached["source"] == work.source.as_str()
    };
    let thermal = if data["mode"] != "managed" || cooling["owner"] == "unmanaged" {
        Access::Unmanaged
    } else if cooling["owner"] == "tuf-control"
        && cooling["writable"] == true
        && matches(cooling)
        && cooling["workloads"][id].is_object()
    {
        Access::Owned
    } else {
        Access::Unavailable
    };
    let cpu_access = if data["mode"] != "managed" || cpu["backend_enabled"] != true {
        Access::Unmanaged
    } else if matches(cpu)
        && matches!(work.cpu, Resolved::Set(settings) if cpu["previews"][id] == json!(settings))
    {
        Access::Owned
    } else {
        Access::Unavailable
    };
    let caps = Capabilities {
        supported_hardware: data["supported"] == true,
        platform: thermal,
        cooling: thermal,
        cpu: cpu_access,
        ..Capabilities::default()
    };
    let plan = store
        .plan_workload(id, None, work.source, true, caps)
        .map_err(Error::other)?;
    Ok(
        json!({"activation_available":false,"blockers":plan.blockers,
        "optional_unavailable":plan.optional_unavailable,"unchanged":plan.unchanged}),
    )
}

fn restrictions(data: &Value, benchmark_active: bool) -> (Restrictions, Option<&'static str>) {
    let trial = &data["powerd"];
    let battery = &data["battery"];
    let cpu = &data["cpu"];
    let cpu_session = cpu["can_reduce"] == true;
    let cpu_active =
        cpu_session && cpu["journal"]["stage"] == "applied" && cpu["restore"].is_object();
    let recovery = if !trial["error"].is_null() {
        Some("Dynamic Boost status unavailable")
    } else if trial["journal"]["stage"] == "unverified" {
        Some("Dynamic Boost restoration unverified")
    } else if cpu_session && !cpu_active {
        Some("CPU session requires recovery")
    } else if cpu["backend_enabled"] == true && !cpu["error"].is_null() {
        Some("CPU status needs review")
    } else if data["cooling"]["owner"] == "unknown" && !data["cooling"]["error"].is_null() {
        Some("Cooling ownership unknown")
    } else if battery["interrupted"] == true
        || data["mode"] == "managed" && !battery["error"].is_null()
        || battery["expired_session"] == true
        || battery["journal"]["stage"] == "drifted"
    {
        Some("Charging state needs review")
    } else {
        None
    };
    let exclusive = if trial["journal"].is_object() && trial["journal"]["stage"] != "restored" {
        Some("Dynamic Boost trial active or unresolved")
    } else if cpu_active {
        Some("Manual CPU session active")
    } else {
        None
    };
    let limits = Restrictions {
        recovery: recovery.is_some(),
        exclusive: benchmark_active || exclusive.is_some(),
    };
    (limits, recovery.or(exclusive))
}

impl Controller {
    pub(crate) fn wake(&self) -> Result<()> {
        self.wake_generation
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        let mut state = self
            .automation
            .lock()
            .map_err(|_| Error::other("preview unavailable"))?;
        state.restore = None;
        state.session.wake(tuf_protocol::now_ms());
        Ok(())
    }

    pub(super) fn observe_source(&self, data: &Value) -> Result<()> {
        let mut state = self
            .automation
            .lock()
            .map_err(|_| Error::other("preview unavailable"))?;
        state.session.observe(source(data), tuf_protocol::now_ms());
        state.check_restore(data);
        state.reap()
    }

    pub(super) fn application_rules(&self) -> Result<Value> {
        if !self.paths.display {
            return Err(Error::other("Niri session disabled"));
        }
        let (store, _) = self.paths.load_policy()?;
        let ids = Applications::configured(&store);
        if ids.is_empty() {
            return Err(Error::other("no application rules configured"));
        }
        Ok(json!({"revision":store.revision,"ids":ids}))
    }

    pub(super) fn explain(
        &self,
        data: &Value,
        action: Option<Change<'_>>,
        apps: Option<&Applications>,
    ) -> Result<Value> {
        if apps.is_some() && !self.paths.display {
            return Err(Error::other("Niri session disabled"));
        }
        if !matches!(data["age_ms"].as_u64(), Some(0..15_000)) {
            return Err(Error::other("waiting for a fresh power sample"));
        }
        let source =
            source(data).ok_or_else(|| Error::other("unknown or multiple power sources"))?;
        let (store, persisted) = self.paths.load_policy()?;
        let now = tuf_protocol::now_ms();
        let battery = battery_percent(data);
        let mut current = self
            .automation
            .lock()
            .map_err(|_| Error::other("preview unavailable"))?;
        current.reap()?;
        let mut session = current.session.clone();
        let mut command = current
            .command
            .as_ref()
            .filter(|c| c.revision == store.revision)
            .map(|c| c.workload.clone());
        match &action {
            Some(Change::Manual(a)) => session
                .update(a, &store, source, now)
                .map_err(Error::other)?,
            Some(Change::Command(id, _)) => {
                if command.is_some() {
                    return Err(Error::other("another command preview is active"));
                }
                command = Some((*id).to_owned());
            }
            None => (),
        }
        let active = self
            .benchmark_active
            .load(std::sync::atomic::Ordering::Acquire);
        let (mut limits, session_blocker) = restrictions(data, active);
        let blocker = self.paths.benchmark_clear().err();
        limits.recovery |= blocker.is_some();
        let unrestricted = !limits.recovery && !limits.exclusive;
        let evidence = Evidence {
            applications: apps,
            command: command.as_deref(),
        };
        let decision = session
            .explain(&store, source, now, battery, limits, evidence)
            .map_err(Error::other)?;
        let coverage = decision
            .snapshot
            .as_ref()
            .map(|work| coverage(data, work, &store))
            .transpose()?;
        current.commit(action, &session, &decision.decision, store.revision)?;
        let confirmed = session.confirmed(source);
        let eligibility = current.eligibility(confirmed, persisted, apps);
        let restore = current
            .restore
            .clone()
            .filter(|_| eligibility.is_ok() && unrestricted);
        drop(current);
        let mut report = json!(decision);
        if let Some(offer) =
            restore.filter(|r| r.revision == store.revision && restore::matches(data, r))
        {
            report["workload_restore"] = json!(offer);
        }
        report["source_confirmed"] = json!(confirmed);
        proposals(&mut report, coverage, eligibility, data, &decision);
        report["session_blocker"] = json!(session_blocker);
        report["benchmark_active"] = json!(active);
        if let Some(error) = blocker {
            report["benchmark_blocker"] = json!(error.to_string());
        }
        report["command_preview"] = json!(command);
        report["application_sample"] = json!(apps.is_some());
        report["application_rules"] =
            json!(self.paths.display && !Applications::configured(&store).is_empty());
        report["preview_only"] = json!(true);
        report["applied"] = json!(false);
        report["revision"] = json!(store.revision);
        report["persisted"] = json!(persisted);
        report["automatic"] = json!(store.permissions.automatic_switching);
        report["paused"] = json!(session.paused());
        report["mode"] = data["mode"].clone();
        report["age_ms"] = data["age_ms"].clone();
        report["battery_percent"] = json!(battery);
        report["workloads"] = json!(store.workloads.keys().collect::<Vec<_>>());
        report["lines"] = json!(tuf_protocol::automation::central_lines(&decision, &report));
        Ok(report)
    }

    pub(crate) fn command_preview(&self, id: &str, socket: &UnixStream) -> Result<Value> {
        if rustix::net::sockopt::socket_peercred(socket)?.uid.is_root() || !tuf_core::valid_id(id) {
            return Err(Error::other(
                "expected an unprivileged command preview and valid workload ID",
            ));
        }
        self.preview_action(Change::Command(id, socket))
    }

    pub(super) fn preview_action(&self, action: Change<'_>) -> Result<Value> {
        if self.mode != "managed" {
            return Err(Error::other("this deployment is read-only"));
        }
        let _lease = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("controller busy"))?;
        let _transaction = match action {
            Change::Command(..) => Some(self.paths.lock()?),
            Change::Manual(_) => None,
        };
        let data = self.status()?;
        if self.paths.detected_source()?
            != source(&data).ok_or_else(|| Error::other("unknown power source"))?
        {
            return Err(Error::other(
                "power source changed; wait for a fresh sample",
            ));
        }
        self.explain(&data, Some(action), None)
    }
}

#[test]
fn restorable_cpu_sessions_block_even_without_an_error() {
    let mut data = json!({"mode":"managed","cpu":{"backend_enabled":true,"can_reduce":true,"journal":{"stage":"applied"},"restore":{}}});
    let (active, reason) = restrictions(&data, false);
    assert_eq!(reason, Some("Manual CPU session active"));
    assert!(active.exclusive && !active.recovery);
    data["cpu"]["journal"]["stage"] = json!("reduced_with_snapshot");
    assert!(restrictions(&data, false).0.recovery);
    data["cpu"]["journal"]["stage"] = json!("applied");
    data["cpu"]["can_reduce"] = json!(false);
    data["cpu"]["restore"] = Value::Null;
    let (expired, reason) = restrictions(&data, false);
    assert!(reason.is_none());
    assert!(!expired.recovery && !expired.exclusive);
}

#[test]
fn recovery_takes_priority_over_a_running_trial_and_benchmark() {
    let mut data = json!({"powerd":{"journal":{"stage":"running"}},
        "cooling":{"owner":"unknown","error":"unavailable"}});
    let (limits, reason) = restrictions(&data, true);
    assert!(limits.recovery && limits.exclusive);
    assert_eq!(reason, Some("Cooling ownership unknown"));
    data["cooling"] = Value::Null;
    data["battery"] = json!({"interrupted":true});
    let (limits, reason) = restrictions(&data, true);
    assert!(limits.recovery && limits.exclusive);
    assert_eq!(reason, Some("Charging state needs review"));
}

fn proposals(
    report: &mut Value,
    coverage: Option<Value>,
    eligibility: std::result::Result<(), &'static str>,
    data: &Value,
    decision: &Simulation,
) {
    report["coverage"] = coverage.unwrap_or(Value::Null);
    if report["coverage"].is_object() {
        match eligibility.and_then(|()| activation(data, decision)) {
            Ok(expected) => {
                report["manual_activation"] = json!(expected);
                report["coverage"]["activation_available"] = json!(true);
            }
            Err(reason) => report["coverage"]["activation_blocker"] = json!(reason),
        }
    }
}

fn activation(
    data: &Value,
    decision: &Simulation,
) -> std::result::Result<Activation, &'static str> {
    if data["mode"] != "managed" || data["supported"] != true {
        return Err("Activation requires Managed mode on supported hardware");
    }
    let battery = &data["battery"];
    if !battery["full_once"].is_null() {
        return Err("One-time full charge is active");
    }
    if battery["writable"] != true {
        return Err("Charge control is not writable");
    }
    let cooling = &data["cooling"];
    if cooling["owner"] != "tuf-control" || cooling["writable"] != true {
        return Err("TUF Control must own writable platform and cooling controls");
    }
    let before = serde_json::from_value(cooling["observed"].clone())
        .map_err(|_| "Cooling observations are unavailable")?;
    let expected = decision.activation(before)?;
    if cooling["source"] != expected.source.as_str()
        || cooling["revision"] != expected.revision
        || cooling["workloads"][&expected.workload] != json!(expected.target)
    {
        return Err("Cooling preview no longer matches the workload, revision or power source");
    }
    Ok(expected)
}

impl Controller {
    pub(super) fn activate(&self, expected: &Activation) -> Result<Value> {
        let lock = self.paths.lock()?;
        let generation = self
            .wake_generation
            .load(std::sync::atomic::Ordering::Acquire);
        self.paths.legacy_clear()?;
        self.refresh()?;
        let current = self.explain(&self.status()?, None, None)?;
        let proposal = tuf_protocol::automation::selected_activation(
            &current,
            &expected.workload,
            expected.revision,
        )
        .map_err(Error::other)?;
        if &proposal != expected {
            return Err(Error::other(
                "platform or cooling observations or target changed; review the current proposal",
            ));
        }
        let request = tuf_protocol::Request::CoolingApply {
            expected: expected.before,
            target: expected.target,
            source: expected.source,
            workload: Some((expected.workload.clone(), expected.revision)),
        };
        let id = std::fs::read_to_string("/proc/sys/kernel/random/uuid")?
            .trim()
            .to_owned();
        let mut result = self.paths.thermal_locked(&request, &lock)?;
        self.record_restore(expected, id, generation, &mut result)?;
        result["workload_applied"] = json!(true);
        result["workload"] = json!(expected.workload);
        result["revision"] = json!(expected.revision);
        result["source"] = json!(expected.source);
        result["scope"] = json!("platform_and_cooling");
        result["automatic_restore"] = json!(false);
        Ok(result)
    }
}
