use super::{Controller, State, source};
use serde_json::{Value, json};
use std::{
    io::{Error, Result},
    sync::atomic::Ordering,
};
use tuf_core::{
    automation::{Activation, WorkloadRestore},
    policy::PowerSource,
};
use tuf_protocol::{Request, automation::workload_restore};

pub(super) fn matches(data: &Value, offer: &WorkloadRestore) -> bool {
    let cooling = &data["cooling"];
    let last = &cooling["journal"];
    source(data) == Some(PowerSource::Ac)
        && data["mode"] == "managed"
        && data["supported"] == true
        && data["battery"]["writable"] == true
        && data["battery"]["full_once"].is_null()
        && cooling["owner"] == "tuf-control"
        && cooling["writable"] == true
        && cooling["source"] == "ac"
        && cooling["revision"] == offer.revision
        && last["stage"] == "verified"
        && last["source"] == "ac"
        && last["failure"].is_null()
        && last["before"] == json!(offer.restore)
        && last["target"] == json!(offer.current)
        && cooling["observed"] == last["target"]
        && cooling["choices"]
            .as_array()
            .is_some_and(|v| v.contains(&json!(offer.restore.profile)))
}

impl State {
    pub(super) fn check_restore(&mut self, data: &Value) {
        if self.restore.as_ref().is_some_and(|r| !matches(data, r)) {
            self.restore = None;
        }
    }
}

impl Controller {
    pub(in crate::controller) fn clear_restore(&self) -> Result<()> {
        self.automation
            .lock()
            .map_err(|_| Error::other("preview unavailable"))?
            .restore = None;
        Ok(())
    }

    pub(super) fn record_restore(
        &self,
        applied: &Activation,
        id: String,
        generation: u64,
        result: &mut Value,
    ) -> Result<()> {
        if result["changed"] != true {
            return Ok(());
        }
        let mut state = self
            .automation
            .lock()
            .map_err(|_| Error::other("preview unavailable"))?;
        state.restore = None;
        if self.wake_generation.load(Ordering::Acquire) == generation
            && state.session.confirmed(PowerSource::Ac)
            && applied.before.restore_target().is_some()
        {
            result["restore_id"] = json!(id);
            state.restore = Some(WorkloadRestore {
                id,
                workload: applied.workload.clone(),
                revision: applied.revision,
                current: serde_json::from_value(result["observed"].clone())?,
                restore: applied.before,
            });
        }
        Ok(())
    }

    pub(in crate::controller) fn restore_workload(
        &self,
        expected: &WorkloadRestore,
    ) -> Result<Value> {
        let generation = self.wake_generation.load(Ordering::Acquire);
        let lock = self.paths.lock()?;
        self.paths.legacy_clear()?;
        self.refresh()?;
        let current = self.explain(&self.status()?, None, None)?;
        if workload_restore(&current).as_ref() != Some(expected) {
            return Err(Error::other("stale or unavailable workload restore"));
        }
        let mut state = self
            .automation
            .lock()
            .map_err(|_| Error::other("preview unavailable"))?;
        if generation != self.wake_generation.load(Ordering::Acquire)
            || state.restore.as_ref() != Some(expected)
        {
            return Err(Error::other("workload restore expired"));
        }
        let offer = state
            .restore
            .take()
            .ok_or_else(|| Error::other("missing restore"))?;
        drop(state);
        let request = Request::CoolingApply {
            target: offer
                .restore
                .restore_target()
                .ok_or_else(|| Error::other("unsafe restore target"))?,
            expected: offer.current,
            source: PowerSource::Ac,
            workload: None,
        };
        let mut result = self
            .paths
            .apply_thermal(&request, &lock, Some(offer.restore))?;
        if result["observed"] != json!(offer.restore) {
            return Err(Error::other("workload restore did not match snapshot"));
        }
        result["workload_restored"] = json!(true);
        result["restore_id"] = json!(offer.id);
        result["workload"] = json!(offer.workload);
        Ok(result)
    }
}
