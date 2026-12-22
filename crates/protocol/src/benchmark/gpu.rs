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
    mode: gpu::Mode,
    reading: Option<gpu::Observation>,
}

#[doc=include_str!("../../docs/transport.md")]
pub fn send_gpu_permit(
    mut socket: &UnixStream,
    mode: gpu::Mode,
    reading: gpu::Observation,
) -> Result<()> {
    if mode == gpu::Mode::Quick {
        let mut permit = [b'P'; 9];
        permit[1..].copy_from_slice(&reading.sample.at_ms.to_le_bytes());
        return socket.write_all(&permit);
    }
    let bytes = serde_json::to_vec(&reading)?;
    let size = u16::try_from(bytes.len()).map_err(Error::other)?;
    socket.write_all(b"T")?;
    socket.write_all(&size.to_le_bytes())?;
    socket.write_all(&bytes)
}

#[derive(Clone, Copy)]
struct Permit {
    stamp: u64,
    reading: Option<gpu::Observation>,
}

fn receive(socket: &mut UnixStream, mode: gpu::Mode) -> Result<std::result::Result<Permit, Value>> {
    let mut tag = [0];
    socket.read_exact(&mut tag)?;
    match tag[0] {
        b'T' if mode != gpu::Mode::Quick => {
            let mut len = [0; 2];
            socket.read_exact(&mut len)?;
            let size = usize::from(u16::from_le_bytes(len));
            if size > 1024 {
                return Err(Error::other("oversized GPU permit"));
            }
            let mut bytes = vec![0; size];
            socket.read_exact(&mut bytes)?;
            let reading: gpu::Observation = serde_json::from_slice(&bytes)?;
            mode.validate(reading.sample, false).map_err(Error::other)?;
            Ok(Ok(Permit {
                stamp: reading.sample.at_ms,
                reading: Some(reading),
            }))
        }
        b'P' if mode == gpu::Mode::Quick => {
            let mut stamp = [0; 8];
            socket.read_exact(&mut stamp)?;
            Ok(Ok(Permit {
                stamp: u64::from_le_bytes(stamp),
                reading: None,
            }))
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
    pub fn start(mode: gpu::Mode) -> Result<Self> {
        if geteuid().is_root() || getuid() != geteuid() {
            return Err(Error::other("GPU baseline requires an unprivileged user"));
        }
        let timeout = if mode == gpu::Mode::BoostQuick { 12 } else { 5 };
        let mut socket = submit(Request::BenchmarkGpu { mode }, Duration::from_secs(timeout))?;
        let start =
            receive(&mut socket, mode)?.map_err(|_| Error::other("missing GPU permission"))?;
        socket.set_read_timeout(Some(Duration::from_millis(gpu::GAP_MS)))?;
        let mut lease = Self {
            socket,
            mode,
            start: start.stamp,
            latest: start.stamp,
            reading: start.reading,
        };
        lease.check()?;
        Ok(lease)
    }

    #[must_use]
    pub fn reading(&self) -> Option<gpu::Observation> {
        self.reading
    }

    fn update(&mut self, permit: Permit) -> Result<()> {
        let stamp = permit.stamp;
        self.reading = permit.reading;
        if stamp <= self.latest || !self.mode.fresh(self.start, self.latest, stamp) {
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
                    let stamp = receive(&mut self.socket, self.mode)?
                        .map_err(|_| Error::other("early GPU receipt"))?;
                    self.update(stamp)?;
                }
            }
        }
        if !self.mode.fresh(self.start, self.latest, now_ms()) {
            return Err(Error::other("GPU supervision expired"));
        }
        Ok(())
    }

    #[doc=include_str!("../../docs/transport.md")]
    pub fn finish(mut self) -> Result<Value> {
        self.check()?;
        self.socket.write_all(b"F")?;
        let boosted = self.mode == gpu::Mode::BoostQuick;
        if boosted {
            self.socket
                .set_read_timeout(Some(Duration::from_secs(10)))?;
        }
        loop {
            match receive(&mut self.socket, self.mode)? {
                Ok(stamp) => self.update(stamp)?,
                Err(data) => {
                    if (!boosted && !self.mode.fresh(self.start, self.latest, now_ms()))
                        || data["mode"] != serde_json::json!(self.mode)
                        || data["elapsed_ms"]
                            .as_u64()
                            .is_none_or(|n| n < self.mode.seconds() * 1000)
                        || data["kind"] != "gpu_baseline"
                        || data["fixture"] != gpu::FIXTURE
                        || data["address"] != gpu::ADDRESS
                        || data["applied"] != boosted
                        || (boosted && !boost_restored(&data["trial"]))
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

fn boost_restored(trial: &Value) -> bool {
    trial["stage"] == "restored"
        && trial["restoration_verified"] == true
        && trial["after"]["enforced_limit_mw"] == tuf_core::powerd::DEFAULT_MW
        && trial["render"]["client_completed"] == true
        && serde_json::from_value::<tuf_core::render::Render>(trial["render"].clone())
            .is_ok_and(|render| render.loaded())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extended_permits_carry_fresh_telemetry_only_in_extended_mode() -> Result<()> {
        let obs: gpu::Observation = serde_json::from_value(
            serde_json::json!({"sample":{"at_ms":1234,"tctl_mc":88000,"rpm":[3100,3200],"gpu":{"temperature_c":82,"default_limit_mw":55000,"enforced_limit_mw":55000,"driver_limit_mw":null,"draw_mw":54000,"busy_percent":99}},"graphics_mhz":1950,"power_capped":true}),
        )?;
        for mode in gpu::Mode::ALL {
            let mut obs = obs;
            if mode == gpu::Mode::BoostQuick {
                obs.sample.gpu.enforced_limit_mw = 80_000;
                obs.sample.gpu.temperature_c = 66;
                obs.sample.tctl_mc = 78_000;
            }
            let (mut client, server) = UnixStream::pair()?;
            send_gpu_permit(&server, mode, obs)?;
            let permit = receive(&mut client, mode)?.unwrap();
            assert_eq!(permit.stamp, 1234);
            assert_eq!(permit.reading.is_some(), mode != gpu::Mode::Quick);
            send_gpu_permit(&server, mode, obs)?;
            let other = if mode == gpu::Mode::Quick {
                gpu::Mode::Stress15
            } else {
                gpu::Mode::Quick
            };
            assert!(receive(&mut client, other).is_err());
        }
        Ok(())
    }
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
                mode: gpu::Mode::Quick,
                reading: None,
            };
            assert!(lease.check().is_ok());
            server.write_all(invalid)?;
            drop(server);
            assert!(lease.check().is_err());
        }
        Ok(())
    }
}
