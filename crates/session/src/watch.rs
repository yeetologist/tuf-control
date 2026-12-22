use crate::{Niri, events::Monitor, niri};
use serde_json::json;
use std::{
    io::{Error, Result},
    net::Shutdown,
    os::unix::net::UnixStream,
    thread::{Builder, JoinHandle},
    time::Duration,
};
use tuf_protocol::{
    BootInstant, Request, call,
    session::{self, receive, send},
};

pub(super) struct Watch {
    socket: UnixStream,
    worker: JoinHandle<()>,
}

impl Watch {
    pub(super) fn start(mut client: UnixStream) -> Result<Self> {
        let socket = client.try_clone()?;
        let worker = Builder::new().spawn(move || {
            if let Err(error) = watch(&mut client) {
                let _ = send(&mut client, &json!({"error":error.to_string()}));
            }
            let _ = client.shutdown(Shutdown::Both);
        })?;
        Ok(Self { socket, worker })
    }

    pub(super) fn running(&self) -> bool {
        !self.worker.is_finished()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

fn watch(client: &mut UnixStream) -> Result<()> {
    let (ids, revision) = niri::rules()?;
    let mut monitor = Monitor::start(Niri::open()?.socket()?, &ids)?;
    let mut previous = None;
    let mut last = BootInstant::now();
    loop {
        let apps = monitor.observe(client, &ids, revision, previous.as_ref())?;
        if last.elapsed() > Duration::from_secs(5) {
            return Err(Error::other(
                "window watch interrupted; start a new preview",
            ));
        }
        let mut report = call(Request::ExplainApps { apps: apps.clone() })?;
        if last.elapsed() > Duration::from_secs(5) {
            return Err(Error::other("stale window watch response"));
        }
        if report["revision"] != revision || report["application_sample"] != true {
            return Err(Error::other("application rules changed"));
        }
        report["application_watch"] = json!(true);
        let label = report["lines"]
            .as_array_mut()
            .and_then(|lines| lines.first_mut())
            .ok_or_else(|| Error::other("invalid application preview"))?;
        *label = json!("Niri window watch · Preview only · No workload applied");
        send(client, &json!({"result":report}))?;
        previous = Some(apps);
        last = BootInstant::now();
        if !matches!(
            receive(client, Duration::from_secs(3))?,
            session::Request::WatchApps {}
        ) {
            return Err(Error::other("expected a window watch request"));
        }
    }
}
