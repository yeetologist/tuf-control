use crate::{MAX, Request, now_ms, result, submit};
use rustix::{
    net::{RecvFlags, recv},
    process::{geteuid, getuid},
};
use serde_json::Value;
use std::{
    io::{Error, Read, Result, Write},
    os::unix::net::UnixStream,
    time::Duration,
};
use tuf_core::benchmark::gpu;

pub struct GpuLease {
    socket: UnixStream,
    start: u64,
    latest: u64,
}

fn receive(socket: &mut UnixStream) -> Result<std::result::Result<u64, Value>> {
    let mut tag = [0];
    socket.read_exact(&mut tag)?;
    match tag[0] {
        b'P' => {
            let mut stamp = [0; 8];
            socket.read_exact(&mut stamp)?;
            Ok(Ok(u64::from_le_bytes(stamp)))
        }
        b'{' => {
            let bytes = tag.as_slice().chain(socket.take(MAX));
            Ok(Err(result(&serde_json::from_reader(bytes)?)?))
        }
        _ => Err(Error::other("invalid GPU permit")),
    }
}

impl GpuLease {
    #[doc=include_str!("../../docs/transport.md")]
    pub fn start() -> Result<Self> {
        if geteuid().is_root() || getuid() != geteuid() {
            return Err(Error::other("GPU baseline requires an unprivileged user"));
        }
        let mut socket = submit(Request::BenchmarkGpu {}, Duration::from_secs(5))?;
        let start = receive(&mut socket)?.map_err(|_| Error::other("missing GPU permission"))?;
        socket.set_read_timeout(Some(Duration::from_millis(gpu::GAP_MS)))?;
        let mut lease = Self {
            socket,
            start,
            latest: start,
        };
        lease.check()?;
        Ok(lease)
    }

    fn update(&mut self, stamp: u64) -> Result<()> {
        if stamp <= self.latest || !gpu::fresh(self.start, self.latest, stamp) {
            return Err(Error::other("gap in GPU supervision"));
        }
        self.latest = stamp;
        Ok(())
    }

    #[doc=include_str!("../../docs/transport.md")]
    pub fn check(&mut self) -> Result<()> {
        loop {
            match recv(
                &self.socket,
                &mut [0],
                RecvFlags::DONTWAIT | RecvFlags::PEEK,
            ) {
                Err(rustix::io::Errno::AGAIN) => break,
                Err(e) => return Err(e.into()),
                Ok((0, _)) => return Err(Error::other("GPU supervisor disconnected")),
                Ok(_) => {
                    let stamp = receive(&mut self.socket)?
                        .map_err(|_| Error::other("early GPU receipt"))?;
                    self.update(stamp)?;
                }
            }
        }
        if !gpu::fresh(self.start, self.latest, now_ms()) {
            return Err(Error::other("GPU supervision expired"));
        }
        Ok(())
    }

    #[doc=include_str!("../../docs/transport.md")]
    pub fn finish(mut self) -> Result<Value> {
        self.check()?;
        self.socket.write_all(b"F")?;
        loop {
            match receive(&mut self.socket)? {
                Ok(stamp) => self.update(stamp)?,
                Err(data) => {
                    if !gpu::fresh(self.start, self.latest, now_ms())
                        || data["kind"] != "gpu_baseline"
                        || data["fixture"] != gpu::FIXTURE
                        || data["address"] != gpu::ADDRESS
                        || data["applied"] != false
                        || data["environment_rechecked"] != true
                    {
                        return Err(Error::other("GPU baseline not confirmed"));
                    }
                    return Ok(data);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn revoked_lost_and_delayed_permits_fail_closed() -> Result<()> {
        for invalid in [
            b"".as_slice(),
            b"X",
            b"P\0\0\0\0\0\0\0\0",
            br#"{"error":"thermal abort"}"#,
        ] {
            let (socket, mut server) = UnixStream::pair()?;
            let now = now_ms();
            let mut lease = GpuLease {
                socket,
                start: now,
                latest: now,
            };
            assert!(lease.check().is_ok());
            server.write_all(invalid)?;
            drop(server);
            assert!(lease.check().is_err());
        }
        Ok(())
    }
}
