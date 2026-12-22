use super::{
    Active, Conditions, Controller, Error, Ordering, PollFd, PollFlags, Read, Result, Timespec,
    UnixStream, Value, Write, cooling, cpu, graphics, json, now_ms, poll, require_quiet_peer,
};
use crate::controller::{graphics as nvml, powerd};
use std::time::Duration;
use tuf_core::{
    benchmark::{DisplayContext, gpu},
    graphics::Mode,
    render::Sample,
};

struct Baseline {
    conditions: Conditions,
    display: DisplayContext,
    identity: (String, u64),
    wake: u64,
}

impl Controller {
    fn gpu_sample(&self, baseline: &Baseline, initial: bool) -> Result<Sample> {
        self.check_wake(baseline.wake)?;
        if !self
            .automation
            .lock()
            .map_err(|_| Error::other("automation unavailable"))?
            .ac_confirmed()
        {
            return Err(Error::other("wait for confirmed conventional AC"));
        }
        self.window_guard()?;
        self.gpu_clear()?;
        powerd::check_gpu_writers()?;
        let paths = &self.paths;
        if graphics::active_identity(&paths.sys)? != baseline.identity {
            return Err(Error::other(
                "unresolved graphics change or GPU identity drift",
            ));
        }
        let socket = paths
            .nvml
            .as_deref()
            .ok_or_else(|| Error::other("NVML disabled"))?;
        let reading = nvml::sample(socket, gpu::ADDRESS)?;
        powerd::check_telemetry(&reading)?;
        let [Some(cpu), Some(gpu)] = cooling::rpm(&paths.sys) else {
            return Err(Error::other("missing fan feedback"));
        };
        let s = Sample {
            at_ms: now_ms(),
            gpu: serde_json::from_value(reading)?,
            tctl_mc: cpu::tctl(&paths.sys)?,
            rpm: [cpu, gpu],
        };
        gpu::validate(s, initial).map_err(Error::other)?;
        if graphics::active_identity(&paths.sys)? != baseline.identity
            || paths.benchmark_conditions()? != baseline.conditions
        {
            return Err(Error::other("GPU baseline conditions changed"));
        }
        paths.check_display(Some(&baseline.display))?;
        self.check_wake(baseline.wake)?;
        Ok(s)
    }

    pub(crate) fn benchmark_gpu(&self, mut socket: &UnixStream) -> Result<Value> {
        let paths = &self.paths;
        if self.mode != "managed"
            || paths.nvml.is_none()
            || !paths.cooling
            || paths.ryzen.is_none()
            || paths.powerd.is_some()
            || rustix::net::sockopt::socket_peercred(socket)?.uid.is_root()
        {
            return Err(Error::other(
                "requires unprivileged Managed CPU, cooling and NVML without Dynamic Boost trials",
            ));
        }
        let _writer = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("controller busy"))?;
        let _lock = paths.lock()?;
        self.benchmark_active.store(true, Ordering::Release);
        let _active = Active(&self.benchmark_active);
        self.window_guard()?;
        let wake = self.wake_generation.load(Ordering::Acquire);
        let display = graphics::display_context(&paths.sys)?
            .filter(|d| d.routing() == Some(Mode::AsusMuxDgpu))
            .ok_or_else(|| Error::other("requires verified Dedicated routing"))?;
        let identity = graphics::active_identity(&paths.sys)?;
        if identity.0 != gpu::ADDRESS {
            return Err(Error::other("unexpected NVIDIA slot"));
        }
        let baseline = Baseline {
            conditions: paths.benchmark_conditions()?,
            display,
            identity,
            wake,
        };
        socket.set_write_timeout(Some(Duration::from_millis(250)))?;
        let mut samples = vec![self.gpu_sample(&baseline, true)?];
        let start = samples[0].at_ms;
        let mut previous = start;
        require_quiet_peer(socket)?;
        loop {
            if !gpu::fresh(start, previous, now_ms()) {
                return Err(Error::other("expired GPU sample"));
            }
            let mut permit = [b'P'; 9];
            permit[1..].copy_from_slice(&previous.to_le_bytes());
            socket.write_all(&permit)?;
            let finish = finished(socket)?;
            let sample = self.gpu_sample(&baseline, false)?;
            if !gpu::fresh(start, previous, sample.at_ms) || !gpu::fresh(start, previous, now_ms())
            {
                return Err(Error::other("GPU sampling timeout"));
            }
            previous = sample.at_ms;
            samples.push(sample);
            if finish {
                break;
            }
        }
        require_quiet_peer(socket)?;
        if previous - start < gpu::DURATION_MS || samples.len() < 5 {
            return Err(Error::other("incomplete GPU run"));
        }
        Ok(
            json!({"kind":"gpu_baseline","fixture":gpu::FIXTURE,"address":gpu::ADDRESS,"applied":false,"environment_rechecked":true,
            "source":"ac","platform":baseline.conditions.cooling.profile,"graphics":baseline.display,"elapsed_ms":previous-start,
            "peak_gpu_c":samples.iter().map(|s|s.gpu.temperature_c).max(),"peak_draw_mw":samples.iter().map(|s|s.gpu.draw_mw).max(),
            "saturation_observed":samples.iter().filter(|s|s.gpu.busy_percent>=90).count()>=3,"samples":samples}),
        )
    }
}

fn finished(mut socket: &UnixStream) -> Result<bool> {
    let timeout = Timespec::try_from(Duration::from_millis(250)).map_err(Error::other)?;
    if poll(&mut [PollFd::new(socket, PollFlags::IN)], Some(&timeout))? == 0 {
        return Ok(false);
    }
    let mut tag = [0];
    socket.read_exact(&mut tag)?;
    if tag[0] != b'F' {
        return Err(Error::other("invalid GPU completion"));
    }
    Ok(true)
}
