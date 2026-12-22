mod ab;
mod history;
use super::{Controller, Paths, Record};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde_json::{Value, json};
use std::io::{Error, Read, Result, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tuf_core::benchmark::{BASELINE_BATCHES, BASELINE_FIXTURE, MAX_BATCH_MS, MAX_RUN_MS};
use tuf_core::{
    benchmark::window::{INTERVAL_MS, Reading, Window},
    cooling::State,
    cpu::Frequency,
};
use tuf_hardware::{battery, cooling, cpu, discovery, graphics};
use tuf_protocol::now_ms;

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

struct Active<'a>(&'a AtomicBool);
impl Drop for Active<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(PartialEq, Eq)]
struct Conditions {
    cooling: State,
    frequency: Frequency,
    scaling_bounds_khz: [[u32; 2]; 16],
    battery: (u64, u64),
    status: String,
}

impl Paths {
    fn check_display(&self, before: Option<&tuf_core::benchmark::DisplayContext>) -> Result<()> {
        if graphics::display_context(&self.sys)?.as_ref() != before {
            return Err(Error::other(
                "graphics or display routing changed during CPU observation",
            ));
        }
        Ok(())
    }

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
            scaling_bounds_khz: cpu::scaling_bounds_khz(&self.sys)?,
            battery: battery
                .identity()
                .ok_or_else(|| Error::other("unknown battery identity"))?,
            status: status.to_owned(),
        })
    }
}

const INVALID_ACK: &str = "invalid CPU baseline acknowledgement";

fn require_quiet_peer(socket: &UnixStream) -> Result<()> {
    use rustix::net::{RecvFlags, recv};
    match recv(socket, &mut [0], RecvFlags::DONTWAIT | RecvFlags::PEEK) {
        Err(rustix::io::Errno::AGAIN) => Ok(()),
        Err(error) => Err(error.into()),
        Ok((0, _)) => Err(Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "CPU baseline client disconnected",
        )),
        Ok(_) => Err(Error::new(std::io::ErrorKind::InvalidData, INVALID_ACK)),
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

#[derive(Clone, Copy)]
enum Observation<'a> {
    Window,
    Baseline,
    Candidate { workload: &'a str, revision: u64 },
}

impl Controller {
    fn check_wake(&self, generation: u64) -> Result<()> {
        if self.wake_generation.load(Ordering::Acquire) != generation {
            return Err(Error::other("system wake during CPU observation"));
        }
        Ok(())
    }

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
        self.observe(socket, Observation::Window)
    }

    pub(crate) fn benchmark_baseline(&self, socket: &UnixStream) -> Result<Value> {
        if rustix::net::sockopt::socket_peercred(socket)?.uid.is_root() {
            return Err(Error::other("CPU baseline requires an unprivileged client"));
        }
        self.observe(socket, Observation::Baseline)
    }

    pub(crate) fn benchmark_candidate(
        &self,
        socket: &UnixStream,
        workload: &str,
        revision: u64,
    ) -> Result<Value> {
        if !tuf_core::valid_id(workload) || revision == 0 {
            return Err(Error::other("expected saved workload and revision"));
        }
        self.observe(socket, Observation::Candidate { workload, revision })
    }

    fn observe(&self, socket: &UnixStream, request: Observation<'_>) -> Result<Value> {
        if self.mode != "managed" || self.paths.ryzen.is_none() || !self.paths.cooling {
            return Err(Error::other("requires Managed with CPU control enabled"));
        }
        let _writer = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("controller busy"))?;
        let _lock = self.paths.lock()?;
        let generation = self.wake_generation.load(Ordering::Acquire);
        self.benchmark_active.store(true, Ordering::Release);
        let _active = Active(&self.benchmark_active);
        wait(socket, 0)?;
        self.window_guard()?;
        let baseline = self.paths.benchmark_conditions()?;
        let display = graphics::display_context(&self.paths.sys)?;
        let mut delay = 0;
        let check = || {
            self.check_wake(generation)?;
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
        self.paths.check_display(display.as_ref())?;
        check()?;
        wait(socket, 0)?;
        self.check_wake(generation)?;
        if let Observation::Candidate { workload, revision } = request {
            let display = display
                .as_ref()
                .filter(|d| d.routing().is_some())
                .ok_or_else(|| Error::other("unconfirmed GPU routing"))?;
            return self.probe_candidate(
                socket,
                (workload, revision),
                &baseline,
                &observation,
                display,
                generation,
            );
        }
        if matches!(request, Observation::Baseline) {
            let history =
                history::History::begin(&self.paths, &baseline, &observation, display.as_ref())?;
            let result = self.collect_baseline(
                socket,
                &baseline,
                &observation,
                display.as_ref(),
                generation,
            );
            return history.finish(result);
        }
        let mut report = json!(observation);
        report["kind"] = json!("cpu_benchmark_window");
        report["source"] = json!("ac");
        report["battery_status"] = json!(baseline.status);
        report["platform"] = json!(baseline.cooling.profile);
        report["graphics"] = json!(display);
        report["boost"] = json!(baseline.frequency.boost);
        report["scaling_bounds_khz"] = json!(baseline.scaling_bounds_khz);
        report["started"] = json!(false);
        report["run_available"] = json!(false);
        report["applied"] = json!(false);
        Ok(report)
    }
}

impl Controller {
    fn probe_candidate(
        &self,
        socket: &UnixStream,
        (workload, revision): (&str, u64),
        baseline: &Conditions,
        observation: &Window,
        display: &tuf_core::benchmark::DisplayContext,
        generation: u64,
    ) -> Result<Value> {
        let (store, _) = self.paths.load_policy()?;
        let target = tuf_core::benchmark::candidate(
            &store,
            workload,
            revision,
            baseline.cooling,
            &baseline.frequency,
        )
        .map_err(Error::other)?;
        let ryzen = self.paths.ryzen()?;
        let observed = ryzen.limits()?;
        if !observed.restorable() {
            return Err(Error::other("observed CPU limits outside snapshot bounds"));
        }
        self.window_guard()?;
        self.check_wake(generation)?;
        observation
            .check_start(self.checked_temperature(baseline)?)
            .map_err(Error::other)?;
        wait(socket, 0)?;
        if ryzen.limits()? != observed || self.paths.load_policy()?.0 != store {
            return Err(Error::other(
                "CPU limits or policy changed during preflight",
            ));
        }
        self.paths.check_display(Some(display))?;
        self.window_guard()?;
        observation
            .check_start(self.checked_temperature(baseline)?)
            .map_err(Error::other)?;
        wait(socket, 0)?;
        self.check_wake(generation)?;
        let observed = tuf_core::cpu::Snapshot {
            frequency: baseline.frequency.clone(),
            limits: observed,
        };
        let changes = tuf_core::benchmark::CandidateChanges::between(&observed, &target)
            .ok_or_else(|| Error::other("incompatible CPU policies for comparison"))?;
        Ok(
            json!({"kind":"cpu_benchmark_candidate","workload":workload,"revision":revision,
                "observed":observed,"requested":target,
                "changed_cpu_settings":changes.settings,"changed_epp_policies":changes.epp_policies,
                "source":"ac","cooling":baseline.cooling,"graphics":display,"window":observation,
                "scaling_bounds_khz":baseline.scaling_bounds_khz,"co_readback":null,
                "started":false,"applied":false,"run_available":ab::candidate_write_gate().is_ok(),"restoration_verified":false}),
        )
    }

    fn checked_temperature(&self, expected: &Conditions) -> Result<u32> {
        if self.paths.benchmark_conditions()? != *expected {
            return Err(Error::other("CPU environment changed during baseline"));
        }
        let sys = &self.paths.sys;
        let reading = Reading {
            at_ms: now_ms(),
            tctl_mc: cpu::tctl(sys)?,
            fan_rpm: cooling::rpm(sys),
            package_meter_available: false,
        };
        reading.validate().map_err(Error::other)?;
        Ok(reading.tctl_mc.unsigned_abs())
    }

    fn collect_baseline(
        &self,
        mut socket: &UnixStream,
        baseline: &Conditions,
        window: &Window,
        display: Option<&tuf_core::benchmark::DisplayContext>,
        generation: u64,
    ) -> Result<Value> {
        socket.set_read_timeout(Some(Duration::from_millis(MAX_BATCH_MS)))?;
        socket.set_write_timeout(Some(Duration::from_millis(MAX_BATCH_MS)))?;
        wait(socket, 0)?;
        self.window_guard()?;
        let start_mc = self.checked_temperature(baseline)?;
        window.check_start(start_mc).map_err(Error::other)?;
        let mut peak = start_mc;
        let mut energy = window
            .package_meter_available
            .then(|| cpu::package_energy(&self.paths.sys))
            .flatten()
            .map(tuf_core::benchmark::energy::Total::new);
        let start = now_ms();
        let mut previous = start;
        for index in 1..=BASELINE_BATCHES {
            require_quiet_peer(socket)?;
            let at = now_ms();
            check_time(start, previous, at)?;
            let mut permit = [0; 9];
            permit[0] = index;
            permit[1..].copy_from_slice(&at.to_le_bytes());
            self.check_wake(generation)?;
            socket.write_all(&permit)?;
            let mut ack = [0];
            socket.read_exact(&mut ack)?;
            if ack != [index] {
                return Err(Error::new(std::io::ErrorKind::InvalidData, INVALID_ACK));
            }
            check_time(start, at, now_ms())?;
            peak = peak.max(self.checked_temperature(baseline)?);
            energy =
                energy.and_then(|total| total.next_sample(cpu::package_energy(&self.paths.sys)?));
            previous = at;
        }
        let end = now_ms();
        let package_mj = energy.and_then(tuf_core::benchmark::energy::Total::millijoules);
        check_time(start, previous, end)?;
        if end == start {
            return Err(Error::other("missing CPU baseline duration"));
        }
        self.window_guard()?;
        self.paths.check_display(display)?;
        peak = peak.max(self.checked_temperature(baseline)?);
        check_time(start, previous, now_ms())?;
        require_quiet_peer(socket)?;
        self.check_wake(generation)?;
        Ok(
            json!({"kind":"cpu_benchmark_baseline", "fixture":BASELINE_FIXTURE,
            "threads":1,"batches":BASELINE_BATCHES,"source":"ac","platform":baseline.cooling.profile,
            "battery_status":baseline.status,"frequency":baseline.frequency,"cooling":baseline.cooling,
            "scaling_bounds_khz":baseline.scaling_bounds_khz,
            "window":window,"graphics":display,"elapsed_ms":end-start,"start_mc":start_mc,"peak_mc":peak,
            "package_mj":package_mj,"meter":package_mj.map(|_|"cpu_package_counter"),"applied":false,"environment_rechecked":true}),
        )
    }
}

fn check_time(start: u64, previous: u64, now: u64) -> Result<()> {
    if now
        .checked_sub(previous)
        .is_none_or(|gap| gap > MAX_BATCH_MS)
        || now
            .checked_sub(start)
            .is_none_or(|total| total > MAX_RUN_MS)
    {
        return Err(Error::new(
            std::io::ErrorKind::TimedOut,
            "CPU baseline timed out",
        ));
    }
    Ok(())
}
