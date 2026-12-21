use super::Controller;
use serde_json::{Value, json};
use std::io::{Error, Result};
use tuf_core::{
    automation::{Action, Applications, Restrictions},
    policy::PowerSource,
};

fn source(data: &Value) -> Option<PowerSource> {
    PowerSource::parse(data["power"]["source"].as_str()?)
}

fn restrictions(data: &Value) -> Restrictions {
    let trial = &data["powerd"];
    let battery = &data["battery"];
    Restrictions {
        recovery: battery["interrupted"] == true
            || data["mode"] == "managed" && !battery["error"].is_null()
            || battery["expired_session"] == true
            || battery["journal"]["stage"] == "drifted"
            || data["cpu"]["backend_enabled"] == true && !data["cpu"]["error"].is_null()
            || data["cooling"]["owner"] == "unknown" && !data["cooling"]["error"].is_null()
            || !trial["error"].is_null()
            || trial["journal"]["stage"] == "unverified",
        exclusive: trial["journal"].is_object() && trial["journal"]["stage"] != "restored",
    }
}

impl Controller {
    pub(super) fn observe_source(&self, data: &Value) -> Result<()> {
        self.automation
            .lock()
            .map_err(|_| Error::other("preview unavailable"))?
            .observe(source(data), (self.paths.now)().saturating_mul(1000));
        Ok(())
    }

    pub(super) fn application_rules(&self) -> Result<Value> {
        if !self.paths.display {
            return Err(Error::other("Niri session disabled"));
        }
        let (store, _) = self.paths.load_policy()?;
        let ids = Applications::configured(&store);
        if ids.is_empty() {
            return Err(Error::other("no application rules configured"));
        }
        Ok(json!({"revision":store.revision,"ids":ids}))
    }

    pub(super) fn explain(
        &self,
        data: &Value,
        action: Option<&Action>,
        apps: Option<&Applications>,
    ) -> Result<Value> {
        if apps.is_some() && !self.paths.display {
            return Err(Error::other("Niri session disabled"));
        }
        if !matches!(data["age_ms"].as_u64(), Some(0..15_000)) {
            return Err(Error::other("waiting for a fresh power sample"));
        }
        let source =
            source(data).ok_or_else(|| Error::other("unknown or multiple power sources"))?;
        let (store, persisted) = self.paths.load_policy()?;
        let now = (self.paths.now)().saturating_mul(1000);
        let battery = data["battery"]["telemetry"]["capacity_percent"]
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .filter(|n| *n <= 100);
        let mut current = self
            .automation
            .lock()
            .map_err(|_| Error::other("preview unavailable"))?;
        let mut session = current.clone();
        if let Some(action) = action {
            session
                .update(action, &store, source, now)
                .map_err(Error::other)?;
        }
        let decision = session
            .explain(&store, source, now, battery, restrictions(data), apps)
            .map_err(Error::other)?;
        if action.is_some() {
            *current = session.clone();
        }
        drop(current);
        let mut report = json!(decision);
        report["application_sample"] = json!(apps.is_some());
        report["application_rules"] =
            json!(self.paths.display && !Applications::configured(&store).is_empty());
        report["preview_only"] = json!(true);
        report["applied"] = json!(false);
        report["revision"] = json!(store.revision);
        report["persisted"] = json!(persisted);
        report["automatic"] = json!(store.permissions.automatic_switching);
        report["paused"] = json!(session.paused());
        report["mode"] = data["mode"].clone();
        report["age_ms"] = data["age_ms"].clone();
        report["battery_percent"] = json!(battery);
        report["workloads"] = json!(store.workloads.keys().collect::<Vec<_>>());
        report["lines"] = json!(tuf_protocol::automation::central_lines(&decision, &report));
        Ok(report)
    }

    pub(super) fn preview_action(&self, action: &Action) -> Result<Value> {
        if self.mode != "managed" {
            return Err(Error::other("this deployment is read-only"));
        }
        let _lease = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("controller busy"))?;
        let data = self.status()?;
        if self.paths.detected_source()?
            != source(&data).ok_or_else(|| Error::other("unknown power source"))?
        {
            return Err(Error::other(
                "power source changed; wait for a fresh sample",
            ));
        }
        self.explain(&data, Some(action), None)
    }
}
