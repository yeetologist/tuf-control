mod stats;
use rustix::{
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    process::{geteuid, getuid},
};
use serde_json::{Value, json};
use std::{
    io::{Error, ErrorKind, Read, Result, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use tuf_core::{powerd::Preview, render::Render};
use tuf_protocol::{Request, call, now_ms};

fn launcher() -> Result<PathBuf> {
    if geteuid().is_root() || geteuid() != getuid() {
        return Err(Error::other("render requires a normal user, never sudo"));
    }
    let path = Path::new("/etc/tuf-control/render").canonicalize()?;
    let m = path.metadata()?;
    if !path.starts_with("/nix/store")
        || m.uid() != 0
        || !m.is_file()
        || m.mode() & 0o022 != 0
        || m.mode() & 0o111 == 0
    {
        return Err(Error::other("expected immutable render launcher"));
    }
    Ok(path)
}
fn command(path: &Path, address: &str) -> Result<Command> {
    let mut cmd = Command::new(path);
    cmd.env_clear()
        .env("DISPLAY", std::env::var("DISPLAY").map_err(Error::other)?)
        .arg(address)
        .stdin(Stdio::null())
        .current_dir("/");
    Ok(cmd)
}
fn preflight(address: &str) -> Result<PathBuf> {
    let path = launcher()?;
    if !command(&path, address)?
        .arg("check")
        .stdout(Stdio::null())
        .status()?
        .success()
    {
        return Err(Error::other(
            "renderer, NVIDIA nodes or XWayland display unavailable",
        ));
    }
    if call(Request::PowerdStatus {})?["renderer"]
        != path
            .to_str()
            .ok_or_else(|| Error::other("invalid launcher"))?
    {
        return Err(Error::other("render deployment changed"));
    }
    Ok(path)
}
#[doc=include_str!("../errors.md")]
pub fn preview() -> Result<Preview> {
    if call(Request::PowerdStatus {})?["render_enabled"] != true {
        return Err(Error::other("requires Managed renderTrial deployment"));
    }
    let reply = call(Request::PowerdPreview { workload: None })?;
    let p: Preview = serde_json::from_value(reply["preview"].clone())?;
    preflight(&p.address)?;
    Ok(p)
}

struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Guard {
    fn launch(cmd: &mut Command) -> Result<Self> {
        let child = Self(cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?);
        let pipe = child
            .0
            .stdout
            .as_ref()
            .ok_or_else(|| Error::other("no renderer output"))?;
        fcntl_setfl(pipe, fcntl_getfl(pipe)? | OFlags::NONBLOCK)?;
        Ok(child)
    }
    fn permit(&mut self) -> Result<()> {
        self.0
            .stdin
            .as_mut()
            .ok_or_else(|| Error::other("missing render watchdog"))?
            .write_all(b"Y")
    }
    fn collect(&mut self, output: &mut Vec<u8>) -> Result<bool> {
        let status = self.0.try_wait()?;
        let pipe = self
            .0
            .stdout
            .as_mut()
            .ok_or_else(|| Error::other("renderer pipe unavailable"))?;
        let mut buf = [0; 4096];
        loop {
            match pipe.read(&mut buf) {
                Ok(0) => break,
                Ok(n) if n + output.len() <= 65536 => output.extend_from_slice(&buf[..n]),
                Ok(_) => return Err(Error::other("oversized renderer output")),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        match status {
            Some(v) if !v.success() => Err(Error::other(format!(
                "renderer failed: {v}{}",
                stats::milestone(output)
            ))),
            Some(_) => Ok(true),
            None => Ok(false),
        }
    }
}
fn check(cancel: &AtomicBool, lease: &Render) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::other("render cancelled"));
    }
    if !lease.live(now_ms()) {
        return Err(Error::other("lost render supervision"));
    }
    Ok(())
}
fn lease(reply: &Value, id: &str) -> Result<Render> {
    let data: Render = serde_json::from_value(reply["render"].clone())?;
    if reply["id"] != id || reply["stage"] != "running" || !data.valid() {
        return Err(Error::other("invalid render lease"));
    }
    Ok(data)
}
fn execute(cmd: &mut Command, started: &Value, id: &str, cancel: &AtomicBool) -> Result<Value> {
    let ticket = started["ticket"]
        .as_str()
        .ok_or_else(|| Error::other("render ticket missing"))?;
    let mut current = lease(started, id)?;
    check(cancel, &current)?;
    let mut child = Guard::launch(cmd)?;
    let mut output = Vec::new();
    loop {
        check(cancel, &current)?;
        if child.collect(&mut output)? {
            return stats::parse(&output);
        }
        child.permit()?;
        let next = now_ms() + 260;
        while now_ms() < next {
            check(cancel, &current)?;
            if child.collect(&mut output)? {
                return stats::parse(&output);
            }
            thread::sleep(Duration::from_millis(25));
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let request = Request::RenderPulse { id: ticket.into() };
        thread::Builder::new().spawn(move || {
            let _ = tx.send(call(request));
        })?;
        let reply = loop {
            check(cancel, &current)?;
            match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(result) => break result?,
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(e) => return Err(Error::other(e)),
            }
        };
        current = lease(&reply, id)?;
    }
}
fn restored(reply: &Value, id: &str) -> bool {
    reply["id"] == id
        && reply["stage"] == "restored"
        && reply["restoration_verified"] == true
        && reply["after"]["enforced_limit_mw"] == 55000
}
fn recovery_status(id: &str, mut read: impl FnMut() -> Result<Value>) -> Option<Value> {
    let deadline = now_ms() + 3500;
    loop {
        let entry = read().ok()?;
        if entry["id"] != id {
            return None;
        }
        if entry["stage"] != "stopping" || now_ms() >= deadline {
            return Some(entry);
        }
        thread::sleep(Duration::from_millis(150));
    }
}
fn failure(id: &str, e: &Error, result: Option<&Value>) -> Error {
    let Some(entry) = result.filter(|v| v["id"] == id) else {
        return Error::other(format!(
            "{e}; restoration uncertain; inspect gpu powerd status"
        ));
    };
    let reason = entry["reason"]
        .as_str()
        .filter(|r| !r.is_empty() && *r != "explicit revert");
    let detail = e.to_string();
    let detail = detail
        .strip_suffix("; baseline restored")
        .unwrap_or(&detail);
    let message = reason.filter(|r| *r != detail).map_or_else(
        || detail.to_owned(),
        |r| format!("{detail}; controller: {r}"),
    );
    if restored(entry, id) {
        Error::other(format!("{message}; baseline restored"))
    } else if entry["stage"] == "unverified" {
        Error::other(format!(
            "{message}; restoration unverified; inspect gpu powerd status"
        ))
    } else {
        Error::other(format!(
            "{message}; restoration uncertain; inspect gpu powerd status"
        ))
    }
}
fn completion_verified(reply: &Value) -> bool {
    reply["raised_ceiling_observed"] == true
        && serde_json::from_value::<Render>(reply["render"].clone())
            .is_ok_and(|render| render.client_completed && render.valid())
}
fn finalize(config: &Value, report: &Value, id: &str, end: &Value) -> Result<Value> {
    if !restored(end, id) {
        return Err(failure(
            id,
            &Error::other("render restoration unverified"),
            Some(end),
        ));
    }
    if !completion_verified(end) {
        return Err(failure(
            id,
            &Error::other("render completion receipt missing or unverified"),
            Some(end),
        ));
    }
    Ok(json!({
        "configuration": config,
        "report": report,
        "trial": end,
        "artifact_check": null,
        "stability_verified": false
    }))
}
fn abort(id: &str, e: &Error) -> Error {
    let result = call(Request::PowerdRevert { id: id.into() })
        .ok()
        .or_else(|| recovery_status(id, tuf_protocol::render_journal));
    failure(id, e, result.as_ref())
}

#[test]
fn delayed_recovery_requires_matching_verified_journal() {
    let mut records = [json!({"id":"a","stage":"stopping"}), json!({"id":"a","stage":"restored","restoration_verified":true,"after":{"enforced_limit_mw":55000},"reason":"clock event"})].into_iter();
    let mut j = recovery_status("a", || {
        records
            .next()
            .ok_or_else(|| Error::other("unexpected read"))
    })
    .unwrap();
    let err = Error::other("lost reply");
    assert_eq!(
        failure("a", &err, Some(&j)).to_string(),
        "lost reply; controller: clock event; baseline restored"
    );
    assert!(recovery_status("b", || Ok(j.clone())).is_none());
    assert!(
        failure("b", &err, Some(&j))
            .to_string()
            .contains("restoration uncertain")
    );
    j["after"]["enforced_limit_mw"] = json!(80000);
    assert!(
        failure("a", &err, Some(&j))
            .to_string()
            .contains("restoration uncertain")
    );
    assert!(recovery_status("a", || Err(Error::other("offline"))).is_none());
}
#[doc=include_str!("../errors.md")]
pub fn run(expected: Preview, cancel: &AtomicBool) -> Result<Value> {
    let path = preflight(&expected.address)?;
    let mut cmd = command(&path, &expected.address)?;
    let config = json!({"renderer":"FurMark 2.10.2","demo":"furmark-vk","resolution":"800x600","seconds":5,"preview":expected,"launcher":path});
    if cancel.load(Ordering::Acquire) {
        return Err(Error::other("cancelled before start"));
    }
    if !command(&path, &expected.address)?
        .arg("check-display")
        .stdout(Stdio::null())
        .status()?
        .success()
    {
        return Err(Error::other(
            "X display or RESOURCE_MANAGER unavailable; trial not started",
        ));
    }
    if cancel.load(Ordering::Acquire) {
        return Err(Error::other("cancelled before start"));
    }
    let start = call(Request::RenderStart {
        expected: Box::new(expected),
    })
    .map_err(|e| Error::other(format!("{e}; inspect gpu powerd status before retrying")))?;
    let id = start["id"]
        .as_str()
        .ok_or_else(|| Error::other("missing trial ID; inspect status"))?;
    let report = execute(&mut cmd, &start, id, cancel).map_err(|e| abort(id, &e))?;
    if cancel.load(Ordering::Acquire) {
        return Err(abort(id, &Error::other("render cancelled")));
    }
    let end = call(Request::RenderFinish {
        id: start["ticket"]
            .as_str()
            .ok_or_else(|| Error::other("missing ticket"))?
            .into(),
    })
    .map_err(|e| {
        failure(
            id,
            &e,
            recovery_status(id, tuf_protocol::render_journal).as_ref(),
        )
    })?;
    finalize(&config, &report, id, &end)
}

#[test]
fn aborted_or_unverified_render_never_produces_a_score_or_masks_cleanup() {
    use tuf_core::{
        powerd::{DEFAULT_MW, Reading},
        render::Sample,
    };
    let mut s = Sample {
        at_ms: 100,
        gpu: Reading {
            default_limit_mw: DEFAULT_MW,
            enforced_limit_mw: 80_000,
            driver_limit_mw: None,
            temperature_c: 50,
            draw_mw: 12_000,
            busy_percent: 10,
        },
        tctl_mc: 55_000,
        rpm: [2300, 2400],
    };
    let mut render = Render::default();
    render.samples.push(s);
    s.gpu.busy_percent = 100;
    s.gpu.draw_mw = 85_000;
    for _ in 0..5 {
        s.at_ms += 1000;
        assert!(render.renew(s));
    }
    render.client_completed = true;
    let valid_end = json!({
        "id": "trial-1",
        "stage": "restored",
        "restoration_verified": true,
        "raised_ceiling_observed": true,
        "after": {"enforced_limit_mw": 55_000},
        "render": render,
        "reason": "render client reported completion"
    });
    let report = json!({"frames": 1102, "duration_ms": 5002, "fps_avg": 220});
    let ok = finalize(&json!({}), &report, "trial-1", &valid_end).unwrap();
    assert_eq!(ok["report"]["fps_avg"], 220);
    assert_eq!(ok["stability_verified"], false);

    let mut aborted = valid_end.clone();
    aborted["render"]["client_completed"] = json!(false);
    aborted["reason"] = json!("hardware throttling or thermal slowdown: HW_SLOWDOWN");
    let err = finalize(&json!({}), &report, "trial-1", &aborted)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("completion receipt missing or unverified"),
        "{err}"
    );
    assert!(err.contains("HW_SLOWDOWN"), "{err}");

    let mut unloaded = valid_end.clone();
    unloaded["render"]["samples"] = json!([]);
    assert!(finalize(&json!({}), &report, "trial-1", &unloaded).is_err());

    let mut no_boost = valid_end.clone();
    no_boost["raised_ceiling_observed"] = json!(false);
    assert!(finalize(&json!({}), &report, "trial-1", &no_boost).is_err());

    let mut cleanup_failed = valid_end;
    cleanup_failed["stage"] = json!("unverified");
    cleanup_failed["restoration_verified"] = json!(false);
    cleanup_failed["after"] = Value::Null;
    cleanup_failed["reason"] = json!(
        "unrecognized NVML clock event mask 0x10000000000; cleanup failed: powerd stopped but baseline not verified"
    );
    let err = finalize(&json!({}), &report, "trial-1", &cleanup_failed)
        .unwrap_err()
        .to_string();
    assert!(err.contains("0x10000000000"), "{err}");
    assert!(err.contains("cleanup failed"), "{err}");
    assert!(err.contains("restoration unverified"), "{err}");
    assert!(!err.contains("baseline restored"), "{err}");
}
