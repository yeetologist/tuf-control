use super::{Action, Config, Panel, Request, failure_notice};
use gpui::{Context, Timer};
use serde_json::Value;
use std::time::{Duration, Instant};
use tuf_core::charging::{DEFAULT_MINUTES, FullCharge, valid_minutes};
use tuf_hardware as system;
use tuf_protocol::call;

pub(super) struct Readings {
    pub ac: bool,
    pub stats: [String; 6],
    pub rpms: [String; 2],
}

impl Readings {
    fn legacy() -> Self {
        Self {
            ac: system::ac(),
            stats: system::stats(),
            rpms: system::fans(),
        }
    }
}

pub(super) enum Controller {
    Connecting,
    Offline(String),
    Legacy(Readings),
    Central(Snapshot),
}

pub(super) struct Snapshot {
    pub data: Value,
    received: Instant,
}

fn limit(value: &Value) -> Option<u8> {
    u8::try_from(value.as_u64()?)
        .ok()
        .filter(|n| (40..=100).contains(n))
}

impl Snapshot {
    fn next_target(&self, previous: &Controller, draft: i32) -> i32 {
        let battery = &self.data["battery"];
        if let Controller::Central(old) = previous {
            let prior = &old.data["battery"];
            if prior["name"] == battery["name"]
                && limit(&prior["threshold_percent"]).is_some_and(|n| i32::from(n) != draft)
            {
                return draft;
            }
        }
        i32::from(limit(&battery["threshold_percent"]).unwrap_or(80))
    }

    pub fn age(&self) -> Option<Duration> {
        Some(
            Duration::from_millis(self.data["age_ms"].as_u64()?)
                .saturating_add(self.received.elapsed()),
        )
    }

    pub fn fresh(&self) -> bool {
        self.age().is_some_and(|age| age < Duration::from_secs(15))
    }

    fn managed(&self) -> bool {
        self.data["mode"] == "managed"
            && self.data["supported"] == true
            && self.fresh()
            && self.data["battery"]["error"].is_null()
            && self.data["battery"]["ownership_conflict"].is_null()
    }

    pub fn writable(&self) -> bool {
        let battery = &self.data["battery"];
        self.managed()
            && battery["writable"] == true
            && battery["interrupted"] == false
            && limit(&battery["threshold_percent"]).is_some()
    }

    pub fn adjustable(&self) -> bool {
        self.writable() && self.data["battery"]["full_once"].is_null()
    }

    pub fn can_start(&self) -> bool {
        let b = &self.data["battery"];
        self.adjustable()
            && FullCharge::start(
                limit(&b["normal_percent"]),
                limit(&b["threshold_percent"]).unwrap_or(0),
                self.data["power"]["external"].as_bool(),
                0,
                DEFAULT_MINUTES,
            )
            .is_some()
    }

    pub fn restore_target(&self) -> Option<u8> {
        let battery = &self.data["battery"];
        if self.writable() || (self.managed() && battery["interrupted"] == true) {
            limit(&battery["previous_percent"])
        } else {
            None
        }
    }
}

impl Controller {
    fn permits(&self, request: &Request) -> bool {
        match (self, request) {
            (Self::Central(s), Request::SaveCharge { percent }) => {
                s.adjustable()
                    && s.data["battery"].get("normal_percent").is_some()
                    && (40..=100).contains(percent)
            }
            (Self::Central(s), Request::FullOnce { minutes }) => {
                s.can_start() && valid_minutes(*minutes)
            }
            (Self::Central(s), Request::CancelFull) => {
                s.data["battery"]["full_once"].is_object() && s.restore_target().is_some()
            }
            (_, Request::SaveCharge { .. } | Request::FullOnce { .. } | Request::CancelFull) => {
                false
            }
            (_, Request::Status) | (Self::Legacy(_), _) => true,
            (Self::Central(s), Request::Charge { percent }) => {
                s.adjustable() && (40..=100).contains(percent)
            }
            (Self::Central(s), Request::RestoreCharge) => s.restore_target().is_some(),
            _ => false,
        }
    }
}

fn legacy_config(data: &Value) -> Result<Option<Config>, String> {
    match data.get("mode") {
        Some(mode) if matches!(mode.as_str(), Some("observe" | "baseline" | "managed")) => Ok(None),
        None if data["config"].is_object() => serde_json::from_value(data["config"].clone())
            .map(Some)
            .map_err(|e| format!("Invalid legacy configuration: {e}")),
        _ => Err("Unrecognized controller status".into()),
    }
}

struct Update {
    controller: Controller,
    legacy: Option<(Config, Value)>,
}

fn status() -> Result<Update, String> {
    let data = call(Request::Status).map_err(|e| e.to_string())?;
    if let Some(config) = legacy_config(&data)? {
        Ok(Update {
            controller: Controller::Legacy(Readings::legacy()),
            legacy: Some((config, data)),
        })
    } else {
        Ok(Update {
            controller: Controller::Central(Snapshot {
                data,
                received: Instant::now(),
            }),
            legacy: None,
        })
    }
}

fn request(req: Request) -> Result<(String, Option<Value>), String> {
    let inspect = matches!(req, Request::Inspect);
    let apply = matches!(req, Request::Apply { .. });
    let charge = matches!(
        req,
        Request::Charge { .. }
            | Request::RestoreCharge
            | Request::FullOnce { .. }
            | Request::CancelFull
    );
    let v = call(req).map_err(|e| e.to_string())?;
    let mut message = if charge {
        if v["verified"] == true
            && let Some(n) = limit(&v["threshold_percent"])
        {
            format!("Last request • Controller verified a {n}% charge limit")
        } else {
            "Last request • Charge limit not verified. Check the observed limit.".into()
        }
    } else if v["saved"] == true
        && v["applied"] == false
        && let Some(n) = limit(&v["normal_percent"])
    {
        format!("Normal limit saved • {n}% • Hardware unchanged")
    } else if inspect {
        "Live hardware snapshot".into()
    } else if let Some(name) = v["id"].as_str() {
        format!("Applied {name} • {}", v["warnings"])
    } else {
        v.to_string()
    };
    if apply
        && let Some(hz) = v["profile"]["hz"].as_u64()
        && let Err(e) = system::execute(Action::Screen(hz == 165))
    {
        message.push_str(&e);
    }
    Ok((message, inspect.then_some(v)))
}

impl Panel {
    pub(super) fn poll(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(delay) = this.update(cx, |s, _| match &s.controller {
                    Controller::Legacy(r) if r.ac => 3,
                    Controller::Legacy(_) => 9,
                    _ => 5,
                }) else {
                    break;
                };
                Timer::after(Duration::from_secs(delay)).await;
                let Ok(legacy) = this.update(cx, |s, cx| {
                    if s.busy {
                        cx.notify();
                    } else if matches!(s.controller, Controller::Legacy(_)) {
                        return true;
                    } else {
                        s.send(Request::Status, cx);
                    }
                    false
                }) else {
                    break;
                };
                if legacy {
                    let readings = cx
                        .background_executor()
                        .spawn(async { Readings::legacy() })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        if !s.busy && matches!(s.controller, Controller::Legacy(_)) {
                            s.controller = Controller::Legacy(readings);
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn load_legacy(&mut self, config: Config, data: &Value) {
        self.blocked = data["blocked"] == true;
        self.failure = failure_notice(data);
        self.active = if self.blocked {
            "Recovery required".into()
        } else {
            format!(
                "{} / {}",
                data["active"]["id"].as_str().unwrap_or("Manual"),
                data["platform"].as_str().unwrap_or("—")
            )
        };
        let reload =
            self.config.revision != config.revision || !config.profiles.contains_key(&self.id);
        self.config = config;
        if reload {
            let id = if self.config.profiles.contains_key(&self.id) {
                self.id.clone()
            } else {
                self.config.mapping[2].clone()
            };
            self.select(id);
        }
    }

    fn receive(&mut self, update: Result<Update, String>) {
        let update = match update {
            Ok(update) => update,
            Err(error) => {
                self.controller = Controller::Offline(error);
                self.confirm = None;
                return;
            }
        };
        if let Some((config, data)) = update.legacy {
            self.load_legacy(config, &data);
            if !matches!(self.controller, Controller::Legacy(_))
                && let Controller::Legacy(r) = &update.controller
            {
                self.charge = r.stats[5]
                    .trim_end_matches('%')
                    .parse()
                    .ok()
                    .filter(|n| (40..=100).contains(n))
                    .unwrap_or(80);
                self.msg = "Loaded • CO values are requests, not voltage readbacks".into();
            }
        } else if let Controller::Central(next) = &update.controller {
            if matches!(self.controller, Controller::Legacy(_)) {
                self.confirm = None;
                self.msg.clear();
            }
            self.charge = next.next_target(&self.controller, self.charge);
        }
        self.controller = update.controller;
    }

    pub(super) fn apply_charge(&mut self, cx: &mut Context<Self>) {
        if let Ok(percent @ 40..=100) = u8::try_from(self.charge) {
            self.send(Request::Charge { percent }, cx);
        }
    }

    pub(super) fn send(&mut self, req: Request, cx: &mut Context<Self>) {
        if !self.busy && self.controller.permits(&req) {
            let action = !matches!(req, Request::Status);
            self.work(action.then_some(move || request(req)), cx);
        }
    }

    pub(super) fn device(&mut self, action: Action, cx: &mut Context<Self>) {
        if !self.busy && matches!(self.controller, Controller::Legacy(_)) {
            self.work(Some(move || system::execute(action).map(|s| (s, None))), cx);
        }
    }

    fn work(
        &mut self,
        action: Option<impl FnOnce() -> Result<(String, Option<Value>), String> + Send + 'static>,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        if action.is_some() {
            self.msg = "Working…".into();
        }
        cx.spawn(async move |this, cx| {
            let (result, update) = cx
                .background_executor()
                .spawn(async move { (action.map(|f| f()), status()) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                s.receive(update);
                match result {
                    Some(Ok((message, inspect))) => {
                        s.msg = message;
                        if let Some(i) = inspect {
                            s.inspect = i;
                        }
                    }
                    Some(Err(e)) => s.msg = format!("Failed: {e}"),
                    None => (),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, Controller, Instant, Request, Snapshot, legacy_config};
    use serde_json::{Value, json};

    fn managed() -> Value {
        json!({"mode":"managed", "supported":true, "age_ms":20,
            "battery":{"writable":true, "interrupted":false, "threshold_percent":80, "previous_percent":100}})
    }

    fn central(data: Value) -> Controller {
        Controller::Central(Snapshot {
            data,
            received: Instant::now(),
        })
    }

    #[test]
    fn only_valid_legacy_status_selects_local_readings() {
        assert!(legacy_config(&json!({"config": Config::default()})).is_ok_and(|v| v.is_some()));
        for mode in ["observe", "baseline", "managed"] {
            assert!(legacy_config(&json!({"mode":mode})).is_ok_and(|v| v.is_none()));
        }
        assert!(legacy_config(&json!({"mode":"unknown", "config":Config::default()})).is_err());
        assert!(legacy_config(&json!({"config":{}})).is_err());
        assert!(legacy_config(&Value::Null).is_err());
    }

    #[test]
    fn central_only_allows_available_battery_operations() {
        let c = central(managed());
        for percent in [39, 40, 81, 100, 101] {
            assert_eq!(
                c.permits(&Request::Charge { percent }),
                (40..=100).contains(&percent)
            );
        }
        assert!(c.permits(&Request::RestoreCharge));
        assert!(!c.permits(&Request::Safe));
        assert!(!c.permits(&Request::Inspect));
        for (key, value) in [
            ("mode", json!("observe")),
            ("mode", json!("baseline")),
            ("supported", json!(false)),
            ("age_ms", json!(15000)),
            ("age_ms", Value::Null),
            ("battery", Value::Null),
        ] {
            let mut data = managed();
            data[key] = value;
            let controller = central(data);
            assert!(controller.permits(&Request::Status));
            assert!(!controller.permits(&Request::Charge { percent: 80 }));
            assert!(!controller.permits(&Request::RestoreCharge));
        }
    }

    #[test]
    fn refresh_preserves_a_draft_but_tracks_the_observed_limit_otherwise() {
        let old = central(managed());
        let mut next = Snapshot {
            data: managed(),
            received: Instant::now(),
        };
        next.data["battery"]["threshold_percent"] = json!(90);
        assert_eq!(next.next_target(&old, 80), 90);
        assert_eq!(next.next_target(&old, 65), 65);
    }

    #[test]
    fn temporary_charge_needs_a_fresh_applied_preference() {
        let req = Request::FullOnce { minutes: 240 };
        let mut data = managed();
        data["power"] = json!({"external":true});
        assert!(!central(data.clone()).permits(&req));
        data["battery"]["normal_percent"] = json!(80);
        assert!(central(data.clone()).permits(&req));
        data["power"]["external"] = json!(false);
        assert!(!central(data.clone()).permits(&req));
        data["battery"]["full_once"] = json!({"remaining_seconds":50});
        data["battery"]["threshold_percent"] = json!(100);
        data["battery"]["previous_percent"] = json!(80);
        let c = central(data.clone());
        assert!(c.permits(&Request::CancelFull));
        assert!(!c.permits(&Request::SaveCharge { percent: 90 }));
        assert!(!c.permits(&Request::Charge { percent: 90 }));
        data["age_ms"] = json!(16000);
        assert!(!central(data).permits(&Request::CancelFull));
    }
    #[test]
    fn interrupted_restore_requires_a_matching_previous_limit() {
        let mut data = managed();
        data["battery"]["writable"] = json!(false);
        assert!(!central(data.clone()).permits(&Request::RestoreCharge));
        data["battery"]["interrupted"] = json!(true);
        let controller = central(data.clone());
        assert!(controller.permits(&Request::RestoreCharge));
        assert!(!controller.permits(&Request::Charge { percent: 60 }));
        data["battery"]["ownership_conflict"] = json!("UPower");
        assert!(!central(data.clone()).permits(&Request::RestoreCharge));
        data["battery"]["ownership_conflict"] = Value::Null;
        data["battery"]["previous_percent"] = Value::Null;
        assert!(!central(data).permits(&Request::RestoreCharge));
    }
}
