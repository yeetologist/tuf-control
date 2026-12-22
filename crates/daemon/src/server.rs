use crate::controller::{Controller, Paths};
use serde_json::json;
use std::{
    fs,
    io::{Error, Read, Result, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixDatagram, UnixListener, UnixStream},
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
            let request = decode(&bytes[..])?;
            if matches!(
                request,
                Request::BenchmarkBaseline {} | Request::BenchmarkGpu { .. }
            ) {
                return Err(Error::other("baseline requires an open stream"));
            }
            return Ok(request);
        }
        if bytes.len() + count > usize::try_from(MAX).map_err(Error::other)? {
            return Err(Error::other("request too large"));
        }
        bytes.extend_from_slice(&buffer[..count]);
        if bytes.last() == Some(&0) {
            bytes.pop();
            let request = decode(&bytes[..])?;
            if !matches!(
                request,
                Request::BenchmarkBaseline {} | Request::BenchmarkGpu { .. }
            ) {
                return Err(Error::other("unexpected duplex request"));
            }
            return Ok(request);
        }
    }
}
fn serve(mut socket: UnixStream, controller: &Controller) -> Result<()> {
    let reply = match receive(&mut socket).and_then(|req| match req {
        Request::BenchmarkBaseline {} => controller.benchmark_baseline(&socket),
        Request::BenchmarkGpu { mode } => controller.benchmark_gpu(&socket, mode),
        Request::BenchmarkWindow {} => controller.benchmark_window(&socket),
        Request::BenchmarkCandidate { workload, revision } => {
            controller.benchmark_candidate(&socket, &workload, revision)
        }
        Request::CommandPreview { workload } => controller.command_preview(&workload, &socket),
        Request::GpuReviewMux {
            origin_boot,
            target,
        } => {
            if !rustix::net::sockopt::socket_peercred(&socket)?
                .uid
                .is_root()
            {
                return Err(Error::other("MUX review requires a privileged operator"));
            }
            controller.review_mux(&origin_boot, target)
        }
        _ => controller.handle(&req),
    }) {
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
const POWER_SOCKET: &str = "/run/tuf-control/power.sock";

const RESUME: &[u8] = b"resume";

pub(super) fn notify(resumed: bool) -> Result<()> {
    let socket = UnixDatagram::unbound()?;
    if resumed {
        socket.set_write_timeout(Some(Duration::from_secs(2)))?;
        socket.send_to(RESUME, POWER_SOCKET)?;
        return Ok(());
    }
    socket.set_nonblocking(true)?;
    match socket.send_to(b"power", POWER_SOCKET) {
        Ok(_) => Ok(()),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn wait_for_power(events: &UnixDatagram) -> Result<bool> {
    let mut buf = [0; 8];
    match events.recv(&mut buf) {
        Ok(n) => {
            let mut wake = &buf[..n] == RESUME;
            thread::sleep(Duration::from_millis(100));
            events.set_nonblocking(true)?;
            for _ in 0..32 {
                let Ok(n) = events.recv(&mut buf) else { break };
                wake |= &buf[..n] == RESUME;
            }
            events.set_nonblocking(false)?;
            Ok(wake)
        }
        Err(e) => power_wait_error(e).map(|()| false),
    }
}

fn power_wait_error(error: Error) -> Result<()> {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut => Ok(()),
        _ => Err(error),
    }
}

fn wait_for_sample(controller: &Controller, events: &UnixDatagram) -> Result<()> {
    if wait_for_power(events)? {
        controller.wake()?;
    }
    Ok(())
}

fn sample(controller: &Arc<Controller>, events: &UnixDatagram) {
    let (tx, rx) = mpsc::sync_channel(1);
    let sampler = Arc::clone(controller);
    thread::spawn(move || {
        while rx.recv().is_ok() {
            if let Err(e) = sampler.sample() {
                eprintln!("sampling failed: {e}");
            }
        }
    });
    loop {
        if let Err(mpsc::TrySendError::Disconnected(())) = tx.try_send(()) {
            return;
        }

        if let Err(e) = wait_for_sample(controller, events) {
            eprintln!("power notifications unavailable: {e}");
            thread::sleep(Duration::from_secs(5));
        }
    }
}

pub(super) fn run(mode: &str) -> Result<()> {
    let path = Path::new("/run/tuf-control/control.sock");
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o660))?;
    let events = UnixDatagram::bind(POWER_SOCKET)?;
    fs::set_permissions(POWER_SOCKET, fs::Permissions::from_mode(0o600))?;
    let controller = Arc::new(Controller::new(Paths::default(), mode));
    events.set_read_timeout(Some(Duration::from_secs(if controller.powerd_enabled() {
        1
    } else {
        5
    })))?;
    let sampler = Arc::clone(&controller);
    thread::spawn(move || sample(&sampler, &events));
    listen(&listener, &controller)
}

#[cfg(test)]
mod tests;
