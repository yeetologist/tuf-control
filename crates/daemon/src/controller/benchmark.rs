use super::{Controller, Paths, Record};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde_json::{Value, json};
use std::io::{Error, Result};
use std::os::unix::net::UnixStream;
use tuf_core::{
    benchmark::window::{INTERVAL_MS, Reading, Window},
    cooling::State,
    cpu::Frequency,
};
use tuf_hardware::{battery, cooling, cpu, discovery};

impl Controller {
    pub(super) fn benchmark_sensors(&self) -> Result<Value> {
        let paths = &self.paths;
        if self.mode != "managed"
            || paths.ryzen.is_none()
            || !paths.cooling
            || !discovery::supported(&paths.sys, &paths.cpuinfo)
            || std::fs::read_to_string(paths.sys.join("class/dmi/id/board_name"))?.trim()
                != "FA507UI"
        {
            return Err(Error::other(
                "requires Managed FA507UI with CPU control enabled",
            ));
        }
        let _writer = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("controller busy"))?;
        self.check_trial()?;
        let _lock = paths.lock()?;
        let sys = &paths.sys;
        let (state, source) = paths.verified_cooling()?;
        let frequency = cpu::frequency(sys)?;
        if frequency
            .policies
            .iter()
            .any(|p| p.boost != frequency.boost)
        {
            return Err(Error::other("inconsistent CPU boost flags"));
        }
        let sampled_at_ms = tuf_protocol::now_ms();
        let tctl = cpu::tctl(sys).ok();
        let rpm = cooling::rpm(sys);
        let package_meter = cpu::package_meter_available(sys);
        if cpu::frequency(sys)? != frequency || paths.verified_cooling()? != (state, source) {
            return Err(Error::other("CPU environment changed during observation"));
        }
        Ok(
            json!({"kind":"cpu_benchmark_sensors","source":source,"platform":state.profile,"boost":frequency.boost,
            "tctl_mc":tctl,"fan_rpm":rpm,"package_meter_available":package_meter,
            "sampled_at_ms":sampled_at_ms,"applied":false,"started":false,"run_available":false}),
        )
    }
}

#[derive(PartialEq, Eq)]
struct Conditions {
    cooling: State,
    frequency: Frequency,
    battery: (u64, u64),
    status: String,
}

impl Paths {
    fn benchmark_conditions(&self) -> Result<Conditions> {
        let (cooling, _) = self.cpu_environment()?;
        let frequency = cpu::frequency(&self.sys)?;
        if !frequency.compatible() {
            return Err(Error::other("incompatible CPU frequency policy"));
        }
        let battery = battery::discover(&self.sys)?;
        let info = battery.telemetry();
        let Some(status @ ("Charging" | "Not charging" | "Full")) = info["status"].as_str() else {
            return Err(Error::other("unknown or discharging battery on AC"));
        };
        Ok(Conditions {
            cooling,
            frequency,
            battery: battery
                .identity()
                .ok_or_else(|| Error::other("unknown battery identity"))?,
            status: status.to_owned(),
        })
    }
}

fn wait(socket: &UnixStream, ms: u64) -> Result<()> {
    let timeout = Timespec::try_from(std::time::Duration::from_millis(ms)).map_err(Error::other)?;
    let mut watch = [PollFd::new(socket, PollFlags::empty())];
    if poll(&mut watch, Some(&timeout))? != 0 {
        return Err(Error::other("CPU observation cancelled"));
    }
    Ok(())
}

impl Controller {
    fn window_guard(&self) -> Result<()> {
        self.check_trial()?;
        if self.paths.cpu_blocks_cooling()?
            || Record::load(&self.paths.journal)?
                .is_some_and(|r| r.pending() || r.active().is_some() || r.drift().is_some())
            || self
                .automation
                .lock()
                .map_err(|_| Error::other("automation unavailable"))?
                .command_active()?
        {
            return Err(Error::other(
                "active command, CPU or charging session or unresolved recovery",
            ));
        }
        (self.paths.check_writers)()
    }

    pub(crate) fn benchmark_window(&self, socket: &UnixStream) -> Result<Value> {
        if self.mode != "managed" || self.paths.ryzen.is_none() || !self.paths.cooling {
            return Err(Error::other("requires Managed with CPU control enabled"));
        }
        let _writer = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("controller busy"))?;
        let _lock = self.paths.lock()?;
        wait(socket, 0)?;
        self.window_guard()?;
        let baseline = self.paths.benchmark_conditions()?;
        let mut delay = 0;
        let check = || {
            if self.paths.benchmark_conditions()? != baseline {
                return Err(Error::other("CPU environment changed during observation"));
            }
            Ok(())
        };
        let mut sample = || -> Result<Reading> {
            wait(socket, delay)?;
            if delay != 0 {
                check()?;
            }
            delay = INTERVAL_MS;
            let sys = &self.paths.sys;
            Ok(Reading {
                at_ms: tuf_protocol::now_ms(),
                tctl_mc: cpu::tctl(sys)?,
                fan_rpm: cooling::rpm(sys),
                package_meter_available: cpu::package_meter_available(sys),
            })
        };
        let observation =
            Window::collect(|| sample().map_err(|e| e.to_string())).map_err(Error::other)?;
        self.window_guard()?;
        check()?;
        wait(socket, 0)?;
        let mut report = json!(observation);
        report["kind"] = json!("cpu_benchmark_window");
        report["source"] = json!("ac");
        report["battery_status"] = json!(baseline.status);
        report["platform"] = json!(baseline.cooling.profile);
        report["boost"] = json!(baseline.frequency.boost);
        report["started"] = json!(false);
        report["run_available"] = json!(false);
        report["applied"] = json!(false);
        Ok(report)
    }
}
