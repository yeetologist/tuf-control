use rustix::{
    net::{self, AddressFamily, SocketAddrUnix, SocketFlags, SocketType},
    process::{geteuid, getuid},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs,
    io::{Error, ErrorKind, Read, Result, Write},
    os::unix::{
        fs::{FileTypeExt, MetadataExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tuf_core::display::{Change, Preview};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    ExplainApps {},
    ExplainStableApps {},
    WatchApps {},
    Apply { preview: Box<Preview> },
    Keep { id: String },
    Revert { id: String },
}

#[doc = include_str!("../docs/session.md")]
pub fn runtime() -> Result<PathBuf> {
    let uid = geteuid();
    if uid.is_root() || uid != getuid() {
        return Err(Error::other(
            "display requires an unprivileged user session",
        ));
    }
    let dir = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| Error::other("missing XDG_RUNTIME_DIR"))?;
    let meta = dir.symlink_metadata()?;
    if !dir.is_absolute()
        || !meta.is_dir()
        || meta.uid() != uid.as_raw()
        || meta.mode() & 0o077 != 0
    {
        return Err(Error::other("expected private user runtime directory"));
    }
    Ok(dir)
}

#[doc = include_str!("../docs/session.md")]
pub fn connect(path: &Path) -> Result<(UnixStream, i32)> {
    let dir = runtime()?;
    let meta = fs::symlink_metadata(path)?;
    if path.parent() != Some(dir.as_path())
        || !meta.file_type().is_socket()
        || meta.uid() != geteuid().as_raw()
    {
        return Err(Error::other("not a session-owned socket"));
    }
    let fd = net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )?;
    net::connect(&fd, &SocketAddrUnix::new(path)?)?;
    let peer = net::sockopt::socket_peercred(&fd)?;
    if peer.uid != geteuid() {
        return Err(Error::other("session peer user mismatch"));
    }
    let socket = UnixStream::from(fd);
    socket.set_nonblocking(false)?;
    socket.set_write_timeout(Some(Duration::from_millis(400)))?;
    Ok((socket, peer.pid.as_raw_nonzero().get()))
}

#[doc = include_str!("../docs/session.md")]
pub fn send(socket: &mut UnixStream, message: &impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec(message)?;
    bytes.push(b'\n');
    if bytes.len() > 262_144 {
        return Err(Error::other("session message too large"));
    }
    socket.write_all(&bytes)
}

#[doc = include_str!("../docs/session.md")]
pub fn receive<T: serde::de::DeserializeOwned>(
    socket: &mut UnixStream,
    timeout: Duration,
) -> Result<T> {
    let deadline = Instant::now() + timeout;
    let mut bytes = Vec::new();
    let mut buf = [0; 4096];
    loop {
        socket.set_read_timeout(Some(
            deadline
                .checked_duration_since(Instant::now())
                .ok_or_else(|| Error::other("session timeout"))?,
        ))?;
        let n = match socket.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            Err(e) => return Err(e),
        };
        if n == 0 || bytes.len() + n > 262_144 {
            return Err(Error::other("invalid or oversized session reply"));
        }
        bytes.extend_from_slice(&buf[..n]);
        if buf[..n].contains(&b'\n') {
            if bytes.last() != Some(&b'\n') {
                return Err(Error::other("unexpected session data"));
            }
            return Ok(serde_json::from_slice(&bytes)?);
        }
    }
}

#[doc = include_str!("../docs/session.md")]
pub fn call(request: &Request) -> Result<Value> {
    let (mut socket, _) = connect(&runtime()?.join("tuf-session.sock"))?;
    send(&mut socket, request)?;
    let reply: Value = receive(&mut socket, Duration::from_secs(5))?;
    if let Some(e) = reply["error"].as_str() {
        return Err(Error::other(e.to_owned()));
    }
    reply
        .get("result")
        .cloned()
        .ok_or_else(|| Error::other("invalid session response"))
}

#[doc = include_str!("../docs/session.md")]
pub fn preview(status: &Value, change: Change) -> Result<Preview> {
    if status["writable"] != true {
        return Err(Error::other("display not writable; inspect display status"));
    }
    let p = Preview {
        before: serde_json::from_value(status["desktop"].clone())?,
        policy: serde_json::from_value(status["policy"].clone())?,
        change,
    };
    p.target()
        .ok_or_else(|| Error::other("unsupported or ambiguous panel setting"))?;
    Ok(p)
}

#[doc = include_str!("../docs/session.md")]
pub fn explain_apps(stable: bool) -> Result<Value> {
    let report = if stable {
        call(&Request::ExplainStableApps {})?
    } else {
        call(&Request::ExplainApps {})?
    };
    validate(report, stable)
}

fn validate(report: Value, stable: bool) -> Result<Value> {
    if report["application_sample"] != true
        || report["applied"] != false
        || report["preview_only"] != true
        || !report["lines"].is_array()
        || stable && !matches!(report["application_interval_ms"].as_u64(), Some(500..=1500))
    {
        return Err(Error::other("invalid application preview"));
    }
    Ok(report)
}

pub struct AppWatch(UnixStream);

impl AppWatch {
    #[doc = include_str!("../docs/session.md")]
    pub fn open() -> Result<Self> {
        let (socket, _) = connect(&runtime()?.join("tuf-session.sock"))?;
        Ok(Self(socket))
    }

    #[doc = include_str!("../docs/session.md")]
    pub fn sample(&mut self) -> Result<Value> {
        send(&mut self.0, &Request::WatchApps {})?;
        let mut reply: Value = receive(&mut self.0, Duration::from_secs(5))?;
        if let Some(error) = reply["error"].as_str() {
            return Err(Error::other(error.to_owned()));
        }
        if reply["result"]["application_watch"] != true
            || !reply["result"]["manual_activation"].is_null()
        {
            return Err(Error::other("invalid application watch"));
        }
        validate(reply["result"].take(), false)
    }
}
