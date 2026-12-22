use std::{
    io::{Error, Result},
    os::unix::net::UnixDatagram,
    time::Duration,
};
use tuf_protocol::now_ms;

const MAX_AGE_MS: u64 = 4000;

fn endpoint(id: &str) -> Result<String> {
    super::system::unit(id)?;
    if !id.starts_with("session-") {
        return Err(Error::other("expected a session ID"));
    }
    Ok(format!("/run/tuf-boost-{id}/heartbeat"))
}

pub(super) fn renew(id: &str, observed_ms: u64) -> Result<()> {
    let socket = UnixDatagram::unbound()?;
    socket.set_nonblocking(true)?;
    socket.send_to(&observed_ms.to_le_bytes(), endpoint(id)?)?;
    Ok(())
}

fn fresh(previous: u64, observed: u64, now: u64) -> bool {
    observed > previous
        && now
            .checked_sub(observed)
            .is_some_and(|age| age < MAX_AGE_MS)
}

pub(crate) fn guard(id: &str) -> Result<()> {
    let notify =
        std::env::var_os("NOTIFY_SOCKET").ok_or_else(|| Error::other("no watchdog socket"))?;
    let path = endpoint(id)?;
    let peer = UnixDatagram::bind(&path)?;
    peer.set_read_timeout(Some(Duration::from_secs(6)))?;
    let ping = UnixDatagram::unbound()?;
    ping.set_nonblocking(true)?;
    let mut previous = 0;
    loop {
        let mut bytes = [0; 9];
        if peer.recv(&mut bytes)? != 8 {
            return Err(Error::other("invalid supervision message"));
        }
        let observed = u64::from_le_bytes(bytes[..8].try_into().map_err(Error::other)?);
        if !fresh(previous, observed, now_ms()) {
            return Err(Error::other("expired supervision message"));
        }
        previous = observed;
        ping.send_to(b"WATCHDOG=1", &notify)?;
    }
}

#[test]
fn watchdog_needs_new_recent_evidence() {
    assert!(fresh(1, 2, 3));
    assert!(!fresh(2, 2, 3));
    assert!(!fresh(1, 4, 3));
    assert!(!fresh(1, 2, 4002));
}
