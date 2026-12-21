use super::Controller;
use serde_json::{Value, json};
use std::io::{Error, Result};
use tuf_hardware::{cooling, cpu, discovery};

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
