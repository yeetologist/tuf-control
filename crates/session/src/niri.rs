use serde_json::{Value, json};
use std::{
    env,
    io::{Error, Result},
    path::PathBuf,
    thread,
    time::Duration,
};
use tuf_core::display::{Desktop, Policy};
use tuf_protocol::{
    Request, call,
    session::{connect, receive, send},
};

pub(super) trait Backend {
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
impl Backend for Niri {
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
