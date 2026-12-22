use super::{
    Active, Conditions, Controller, Error, Ordering, PollFd, PollFlags, Read, Result, Timespec,
    UnixStream, Value, cooling, cpu, graphics, json, now_ms, poll, require_quiet_peer,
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
    mode: gpu::Mode,
}

impl Controller {
    fn gpu_sample(
        &self,
        baseline: &Baseline,
        initial: bool,
        boost: Option<&mut powerd::Boost>,
    ) -> Result<gpu::Observation> {
        self.check_wake(baseline.wake)?;
        if !self
            .automation
            .lock()
            .map_err(|_| Error::other("automation unavailable"))?
            .ac_confirmed()
        {
            return Err(Error::other("wait for confirmed conventional AC"));
        }
        let paths = &self.paths;
        if let Some(trial) = boost.as_deref() {
            Self::gpu_recovery_clear()?;
            trial.check(paths)?;
        } else {
            self.window_guard()?;
            self.gpu_clear()?;
            if paths.powerd.is_none() {
                powerd::check_gpu_writers()?;
            }
        }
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
        let power_capped = reading["software_power_cap"]
            .as_bool()
            .ok_or_else(|| Error::other("missing power cap telemetry"))?;
        let graphics_mhz = reading["graphics_mhz"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v > 0)
            .ok_or_else(|| Error::other("missing GPU clock"))?;
        let s = Sample {
            at_ms: now_ms(),
            gpu: serde_json::from_value(reading)?,
            tctl_mc: cpu::tctl(&paths.sys)?,
            rpm: [cpu, gpu],
        };
        baseline.mode.validate(s, initial).map_err(Error::other)?;
        if graphics::active_identity(&paths.sys)? != baseline.identity
            || paths.benchmark_conditions()? != baseline.conditions
        {
            return Err(Error::other("GPU baseline conditions changed"));
        }
        paths.check_display(Some(&baseline.display))?;
        self.check_wake(baseline.wake)?;
        if let Some(trial) = boost {
            trial.record(paths, s)?;
        }
        Ok(gpu::Observation {
            sample: s,
            power_capped,
            graphics_mhz,
        })
    }

    pub(crate) fn benchmark_gpu(&self, socket: &UnixStream, mode: gpu::Mode) -> Result<Value> {
        let paths = &self.paths;
        if self.mode != "managed"
            || paths.nvml.is_none()
            || !paths.cooling
            || paths.ryzen.is_none()
            || rustix::net::sockopt::socket_peercred(socket)?.uid.is_root()
        {
            return Err(Error::other(
                "requires unprivileged Managed CPU, cooling and NVML with no active Dynamic Boost session",
            ));
        }
        let _writer = self.request_writer()?;
        let lock = paths.lock()?;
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
            mode,
        };
        socket.set_write_timeout(Some(Duration::from_millis(250)))?;
        if mode == gpu::Mode::BoostQuick {
            require_quiet_peer(socket)?;
            self.gpu_clear()?;
            if !self
                .automation
                .lock()
                .map_err(|_| Error::other("automation unavailable"))?
                .ac_confirmed()
            {
                return Err(Error::other("wait for confirmed conventional AC"));
            }
            self.check_wake(wake)?;
            return self.boosted_quick(lock, |boost| {
                self.stream_gpu(socket, &baseline, Some(boost))
            });
        }
        self.stream_gpu(socket, &baseline, None)
    }
    fn stream_gpu(
        &self,
        socket: &UnixStream,
        baseline: &Baseline,
        mut boost: Option<&mut powerd::Boost>,
    ) -> Result<Value> {
        let mode = baseline.mode;
        let first = self.gpu_sample(baseline, true, boost.as_deref_mut())?;
        let start = first.sample.at_ms;
        let mut previous = first;
        let mut readings = Summary::default();
        let mut quick_samples = vec![first.sample];
        require_quiet_peer(socket)?;
        loop {
            let stamp = previous.sample.at_ms;
            if !mode.fresh(start, stamp, now_ms()) {
                return Err(Error::other("expired GPU sample"));
            }
            tuf_protocol::benchmark::send_gpu_permit(socket, mode, previous)?;
            let finish = finished(socket)?;
            let reading = self.gpu_sample(baseline, false, boost.as_deref_mut())?;
            let at = reading.sample.at_ms;
            if at <= stamp || !mode.fresh(start, stamp, at) || !mode.fresh(start, stamp, now_ms()) {
                return Err(Error::other("GPU sampling timeout"));
            }
            if mode == gpu::Mode::Quick {
                quick_samples.push(reading.sample);
            }
            readings.record(reading);
            previous = reading;
            if finish {
                break;
            }
        }
        require_quiet_peer(socket)?;
        let elapsed = previous.sample.at_ms - start;
        if elapsed < mode.seconds() * 1000 || readings.count < 4 {
            return Err(Error::other("incomplete GPU run"));
        }
        let mut data = readings.receipt(baseline, elapsed);
        if mode == gpu::Mode::Quick {
            data["samples"] = json!(quick_samples);
        }
        Ok(data)
    }
}

#[derive(Default)]
struct Summary {
    count: u32,
    busy: u32,
    capped: u32,
    peak_gpu: u32,
    peak_cpu: i32,
    peak_draw: u32,
    min_clock: Option<u32>,
    peak_clock: u32,
}

impl Summary {
    fn record(&mut self, reading: gpu::Observation) {
        let s = reading.sample;
        self.count += 1;
        self.busy += u32::from(s.gpu.busy_percent >= 90);
        self.capped += u32::from(reading.power_capped);
        self.peak_gpu = self.peak_gpu.max(s.gpu.temperature_c);
        self.peak_cpu = self.peak_cpu.max(s.tctl_mc);
        self.peak_draw = self.peak_draw.max(s.gpu.draw_mw);
        self.min_clock = Some(self.min_clock.unwrap_or(u32::MAX).min(reading.graphics_mhz));
        self.peak_clock = self.peak_clock.max(reading.graphics_mhz);
    }
    fn receipt(&self, baseline: &Baseline, elapsed: u64) -> Value {
        json!({"kind":"gpu_baseline","mode":baseline.mode,"fixture":gpu::FIXTURE,"address":gpu::ADDRESS,"applied":false,"environment_rechecked":true,
            "source":"ac","platform":baseline.conditions.cooling.profile,"graphics":baseline.display,"elapsed_ms":elapsed,
            "peak_gpu_c":self.peak_gpu,"peak_draw_mw":self.peak_draw,"peak_tctl_mc":self.peak_cpu,
            "min_graphics_mhz":self.min_clock,"peak_graphics_mhz":self.peak_clock,
            "saturation_observed":self.busy>=3,"high_load_samples":self.busy,"power_capped_samples":self.capped,
            "sample_count":self.count,"stability_verified":false})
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
