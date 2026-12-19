use crate::controller::{Controller, Paths};
use serde_json::json;
use std::{
    fs,
    io::{Error, Read, Result, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::Path,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use tuf_protocol::{MAX, Request, decode};

fn receive(socket: &mut UnixStream) -> Result<Request> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| Error::other("request timeout"))?;
        socket.set_read_timeout(Some(remaining))?;
        let count = socket.read(&mut buffer)?;
        if count == 0 {
            return decode(&bytes[..]);
        }
        if bytes.len() + count > usize::try_from(MAX).map_err(Error::other)? {
            return Err(Error::other("request too large"));
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
}
fn serve(mut socket: UnixStream, controller: &Controller) -> Result<()> {
    let reply = match receive(&mut socket).and_then(|req| controller.handle(&req)) {
        Ok(value) => json!({"result":value}),
        Err(error) => json!({"error":error.to_string()}),
    };
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.write_all(&serde_json::to_vec(&reply)?)
}
fn listen(listener: &UnixListener, controller: &Arc<Controller>) -> Result<()> {
    let (tx, rx) = mpsc::sync_channel::<UnixStream>(4);
    let queue = Arc::new(Mutex::new(rx));
    for _ in 0..4 {
        let controller = Arc::clone(controller);
        let queue = Arc::clone(&queue);
        thread::spawn(move || {
            loop {
                let socket = {
                    let Ok(q) = queue.lock() else { return };
                    q.recv()
                };
                let Ok(socket) = socket else { return };
                if let Err(e) = serve(socket, &controller) {
                    eprintln!("client disconnected: {e}");
                }
            }
        });
    }
    drop(queue);
    for incoming in listener.incoming() {
        if let Err(mpsc::TrySendError::Disconnected(_)) = tx.try_send(incoming?) {
            return Err(Error::other("all workers stopped"));
        }
    }
    Ok(())
}
pub(super) fn run(mode: &str) -> Result<()> {
    let path = Path::new("/run/tuf-control/control.sock");
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o660))?;
    let controller = Arc::new(Controller::new(Paths::default(), mode));
    let sampler = Arc::clone(&controller);
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_secs(5));
            if let Err(e) = sampler.sample() {
                eprintln!("sampling failed: {e}");
                return;
            }
        }
    });
    listen(&listener, &controller)
}

#[cfg(test)]
mod tests;
