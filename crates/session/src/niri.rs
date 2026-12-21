use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env,
    io::{Error, Result},
    path::PathBuf,
    thread,
    time::Duration,
};
use tuf_core::automation::Applications;
use tuf_core::display::{Desktop, Policy};
use tuf_protocol::{
    Request, call,
    session::{connect, receive, send},
};

pub(super) trait Backend {
    fn explain_apps(&mut self) -> Result<Value>;
    fn desktop(&mut self) -> Result<Desktop>;
    fn policy(&self) -> Result<Policy>;
    fn change(&mut self, before: &Desktop, to: &Desktop) -> Result<()>;
    fn wait(&self, ms: u64);
}

pub(super) struct Niri {
    path: PathBuf,
    pid: i32,
}
impl Niri {
    pub fn open() -> Result<Self> {
        let path = env::var_os("NIRI_SOCKET")
            .map(PathBuf::from)
            .ok_or_else(|| Error::other("NIRI_SOCKET is missing"))?;
        let (_, pid) =
            connect(&path).map_err(|e| Error::other(format!("Niri session unavailable: {e}")))?;
        Ok(Self { path, pid })
    }
    fn ask(&mut self, request: &Value) -> Result<Value> {
        let (mut socket, pid) = connect(&self.path)
            .map_err(|e| Error::other(format!("Niri session unavailable: {e}")))?;
        if pid != self.pid {
            return Err(Error::other("Niri compositor changed during request"));
        }
        send(&mut socket, request)
            .map_err(|e| Error::other(format!("Niri request write failed: {e}")))?;
        let reply: std::result::Result<Value, String> =
            receive(&mut socket, Duration::from_secs(2))
                .map_err(|e| Error::other(format!("Niri response read failed: {e}")))?;
        reply.map_err(Error::other)
    }
}
fn action(before: &Desktop, to: &Desktop) -> Result<Value> {
    let panel = before
        .panel()
        .ok_or_else(|| Error::other("no active internal panel"))?;
    let target = to.panel().ok_or_else(|| Error::other("invalid target"))?;
    let action = if panel.current_mode == target.current_mode {
        json!({"Vrr":{"vrr":{"vrr":target.vrr_enabled,"on_demand":false}}})
    } else {
        let mode = target
            .current()
            .ok_or_else(|| Error::other("unknown refresh target"))?;
        json!({"Mode":{"mode":{"Specific":{"width":mode.width,"height":mode.height,"refresh":f64::from(mode.refresh_rate)/1000.0}}}})
    };
    Ok(json!({"Output":{"output":panel.name,"action":action}}))
}
fn applications(windows: &Value, ids: &BTreeSet<String>, revision: u64) -> Option<Applications> {
    let mut running = BTreeSet::new();
    let mut focused = None;
    let mut seen_focus = false;
    for window in windows.as_array()? {
        let focus = window.get("is_focused")?.as_bool()?;
        if seen_focus && focus {
            return None;
        }
        seen_focus |= focus;
        let id = window.get("app_id")?;
        if id.is_null() {
            continue;
        }
        if let Some(app) = ids.get(id.as_str()?) {
            running.insert(app.clone());
            if focus {
                focused = Some(app.clone());
            }
        }
    }
    Some(Applications {
        revision,
        running: running.into_iter().collect(),
        focused,
    })
}

impl Backend for Niri {
    fn explain_apps(&mut self) -> Result<Value> {
        let mut rules = call(Request::ApplicationRules {})?;
        let ids = serde_json::from_value(rules["ids"].take())?;
        let revision = rules["revision"]
            .as_u64()
            .ok_or_else(|| Error::other("invalid rule revision"))?;
        let apps = self
            .ask(&json!("Windows"))
            .ok()
            .and_then(|v| applications(&v["Windows"], &ids, revision))
            .ok_or_else(|| Error::other("Niri windows unavailable or ambiguous"))?;
        call(Request::ExplainApps { apps })
    }
    fn desktop(&mut self) -> Result<Desktop> {
        let mut v = self.ask(&json!("Outputs"))?;
        let outputs = serde_json::from_value(v["Outputs"].take())?;
        Ok(Desktop {
            outputs,
            compositor_pid: self.pid,
        })
    }
    fn policy(&self) -> Result<Policy> {
        Ok(serde_json::from_value(call(Request::DisplayPolicy)?)?)
    }
    fn change(&mut self, before: &Desktop, to: &Desktop) -> Result<()> {
        let response = self.ask(&action(before, to)?)?;
        match response["OutputConfigChanged"].as_str() {
            Some("Applied") => Ok(()),
            Some("OutputWasMissing") => Err(Error::other(
                "output disconnected; Niri may defer the request until reconnection",
            )),
            _ => Err(Error::other("unexpected output response")),
        }
    }
    fn wait(&self, ms: u64) {
        thread::sleep(Duration::from_millis(ms));
    }
}

pub(super) fn transition(hw: &mut impl Backend, from: &Desktop, to: &Desktop) -> Result<()> {
    if hw.desktop()? != *from {
        return Err(Error::other("display changed before request"));
    }
    hw.change(from, to)?;
    let mut seen = false;
    for ms in [25, 50, 100, 150, 200, 250, 300] {
        hw.wait(ms);
        let observed = hw.desktop()?;
        if observed == *to {
            if seen {
                return Ok(());
            }
            seen = true;
        } else if observed != *from || seen {
            return Err(Error::other(
                "output, layout or policy changed during verification",
            ));
        }
    }
    Err(Error::other(
        "Niri acknowledged but did not verify the requested state",
    ))
}

#[test]
fn windows_are_filtered_before_leaving_the_session() {
    let ids = BTreeSet::from(["Game".into(), "Editor".into()]);
    let sample = |windows| applications(&windows, &ids, 10);
    let mut windows = json!([
        {"app_id":"Game", "is_focused":false, "title":"private title"},
        {"app_id":"Game", "is_focused":false},
        {"app_id":"Editor", "is_focused":true, "pid":123},
        {"app_id":"editor", "is_focused":false},
        {"app_id":null, "is_focused":false}
    ]);
    assert_eq!(
        json!(sample(windows.clone())),
        json!({"revision":10,"running":["Editor","Game"],"focused":"Editor"})
    );
    windows[4]["is_focused"] = json!(true);
    assert!(sample(windows.clone()).is_none());
    windows[2]["is_focused"] = json!(false);
    assert!(sample(windows).unwrap().focused.is_none());
    for malformed in [
        json!({}),
        json!([{}]),
        json!([{"is_focused":true,"app_id":12}]),
        json!([{"app_id":"Game"}]),
    ] {
        assert!(sample(malformed).is_none());
    }
    assert_eq!(sample(json!([])).unwrap().running, Vec::<String>::new());
}
