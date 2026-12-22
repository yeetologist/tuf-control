use super::{Action, Config, Panel, Request, failure_notice};
use gpui::{Context, Timer};
use serde_json::Value;
use std::time::Duration;
use tuf_core::charging::{DEFAULT_MINUTES, FullCharge, valid_minutes};
use tuf_hardware as system;
use tuf_protocol::{BootInstant, call};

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
    requested: BootInstant,
}

fn limit(value: &Value) -> Option<u8> {
    u8::try_from(value.as_u64()?)
        .ok()
        .filter(|n| (40..=100).contains(n))
}

impl Snapshot {
    fn permits_cpu(&self, request: &Request) -> bool {
        let info = &self.data["cpu"];
        self.fresh()
            && self.data["mode"] == "managed"
            && self.data["supported"] == true
            && match request {
                Request::CpuProbe => info["can_probe"] == true,
                Request::CpuRestore { expected } | Request::CpuRestoreReduced { expected } => {
                    tuf_protocol::cpu_restore(info).is_ok_and(|r| {
                        std::mem::discriminant(&r) == std::mem::discriminant(request)
                    }) && serde_json::to_value(expected).is_ok_and(|v| v == info["restore"])
                }
                Request::CpuReduceKeep { expected } => {
                    info["can_retain_snapshot"] == true
                        && serde_json::to_value(expected).is_ok_and(|v| v == info["restore"])
                }
                Request::CpuReduce => info["can_reduce"] == true,
                Request::CpuApply {
                    preview,
                    confirm_co,
                } => tuf_protocol::cpu_preview(info, &preview.id).is_ok_and(|p| {
                    p == *preview && (p.settings.curve_optimizer_steps < 0) == *confirm_co
                }),
                _ => false,
            }
    }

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
                .saturating_add(self.requested.elapsed()),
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
    fn permits_trial(&self, request: &Request) -> bool {
        let Self::Central(s) = self else { return false };
        let info = &s.data["powerd"];
        if s.data["mode"] != "managed" || info["enabled"] != true {
            return false;
        }
        if let Request::PowerdRevert { id } = request {
            return info["journal"]["stage"] == "running"
                && info["journal"]["id"].as_str() == Some(id);
        }
        s.fresh()
            && s.data["supported"] == true
            && info["error"].is_null()
            && info["start_blocker"].is_null()
            && (info["journal"].is_null() || info["journal"]["stage"] == "restored")
    }
    fn permits_policy(&self, request: &Request) -> Option<bool> {
        let managed = matches!(
            self,
            Self::Central(s) if s.fresh() && s.data["mode"] == "managed"
        );
        match request {
            Request::PolicyStatus
            | Request::PolicyHistory
            | Request::PolicyExport { .. }
            | Request::PolicyPresetUsers { .. }
            | Request::PolicyPlan { .. } => Some(matches!(self, Self::Central(_))),
            Request::PolicyMigrate {
                legacy,
                apply: false,
            } => Some(matches!(self, Self::Central(_)) && legacy.valid()),
            Request::PolicySave { store, .. } | Request::PolicyImport { store } => {
                Some(managed && store.valid())
            }
            Request::PolicyRestoreRevision { .. } => Some(managed),
            Request::PolicyMigrate {
                legacy,
                apply: true,
            } => Some(managed && legacy.valid()),
            _ => None,
        }
    }

    pub(super) fn permits(&self, request: &Request) -> bool {
        if let Some(allowed) = self.permits_policy(request) {
            return allowed;
        }
        if matches!(
            request,
            Request::BenchmarkHistory {}
                | Request::BenchmarkSensors {}
                | Request::BenchmarkWindow {}
                | Request::BenchmarkBaseline {}
        ) {
            return matches!(self, Self::Central(s) if s.fresh() && s.data["mode"] == "managed" && s.data["supported"] == true && s.data["cpu"]["backend_enabled"] == true);
        }
        if let Request::BenchmarkCandidate { workload, revision } = request {
            return matches!(self, Self::Central(s) if s.permits_cpu(&Request::CpuProbe) && *revision > 0 &&
                tuf_protocol::cpu_preview(&s.data["cpu"], workload).is_ok_and(|p| p.revision == *revision && p.settings.curve_optimizer_steps == 0));
        }
        if let Request::WorkloadRestore { expected } = request {
            return matches!(self, Self::Central(s) if s.managed()
                && tuf_protocol::automation::workload_restore(&s.data["automation"]).as_ref() == Some(expected));
        }
        if let Request::WorkloadActivate { expected } = request {
            return matches!(self, Self::Central(s) if s.managed()
                && tuf_protocol::automation::manual_activation(&s.data["automation"]).as_ref() == Some(expected));
        }
        if matches!(request, Request::AutomationPreview { .. }) {
            return matches!(self, Self::Central(s) if s.fresh() && s.data["mode"] == "managed" && s.data["automation"]["preview_only"] == true);
        }
        match (self, request) {
            (
                _,
                Request::PowerdStart { .. }
                | Request::PowerdPreview { .. }
                | Request::PowerdRevert { .. },
            ) => self.permits_trial(request),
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
            (
                Self::Central(s),
                Request::CpuProbe
                | Request::CpuApply { .. }
                | Request::CpuRestore { .. }
                | Request::CpuRestoreReduced { .. }
                | Request::CpuReduceKeep { .. }
                | Request::CpuReduce,
            ) => s.permits_cpu(request),
            (Self::Central(s), Request::AccessoryApply { .. }) => {
                s.fresh()
                    && s.data["mode"] == "managed"
                    && s.data["supported"] == true
                    && tuf_protocol::check_accessory(&s.data["accessories"], request).is_ok()
            }
            (Self::Central(s), Request::CoolingRevalidate { .. }) => {
                s.fresh()
                    && s.data["mode"] == "managed"
                    && s.data["cooling"]["factory_review"].is_object()
            }
            (Self::Central(s), Request::CoolingApply { .. }) => {
                s.fresh()
                    && s.data["mode"] == "managed"
                    && s.data["supported"] == true
                    && s.data["cooling"]["writable"] == true
            }
            (
                _,
                Request::AccessoryApply { .. }
                | Request::SaveCharge { .. }
                | Request::FullOnce { .. }
                | Request::CancelFull
                | Request::CpuProbe
                | Request::CpuApply { .. }
                | Request::CpuRestore { .. }
                | Request::CpuRestoreReduced { .. }
                | Request::CpuReduceKeep { .. }
                | Request::CpuReduce
                | Request::CoolingApply { .. }
                | Request::CoolingRevalidate { .. }
                | Request::RenderStart { .. }
                | Request::RenderPulse { .. }
                | Request::RenderFinish { .. },
            ) => false,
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
    let requested = BootInstant::now();
    let mut data = call(Request::Status).map_err(|e| e.to_string())?;
    if let Some(config) = legacy_config(&data)? {
        Ok(Update {
            controller: Controller::Legacy(Readings::legacy()),
            legacy: Some((config, data)),
        })
    } else {
        if data["display_session"] == true {
            data["display"] = tuf_protocol::session::call(&tuf_protocol::session::Request::Status)
                .unwrap_or_else(
                    |e| serde_json::json!({"error":format!("Session unavailable: {e}")}),
                );
        }
        Ok(Update {
            controller: Controller::Central(Snapshot { data, requested }),
            legacy: None,
        })
    }
}

fn request(req: Request) -> Result<(String, Option<Value>), String> {
    let accessory = matches!(req, Request::AccessoryApply { .. });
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
    let mut message = if matches!(
        v["kind"].as_str(),
        Some(
            "cpu_benchmark_history"
                | "cpu_benchmark_sensors"
                | "cpu_benchmark_window"
                | "cpu_benchmark_candidate"
        )
    ) {
        tuf_protocol::benchmark::sensor_summary(&v)
    } else if accessory {
        super::accessories::receipt(&v)
    } else if v["preview_only"] == true {
        "Automation preview updated • Hardware unchanged".into()
    } else if v["restoration_verified"].is_boolean() {
        "Dynamic Boost trial updated · Check the latest trial state".into()
    } else if v["observed_limits"].is_object() {
        let warning = if v["drift_detected"] == true {
            " • Limit drift: restore blocked"
        } else {
            ""
        };
        format!(
            "Last SMU probe: {} • CO unavailable{warning}",
            v["observed_limits"]
        )
    } else if v["co_acknowledged"].is_number() {
        if v["recovery_incomplete"] == true {
            "Boost disabled • CO zero acknowledged • limits not restored • recovery incomplete"
                .into()
        } else {
            format!(
                "CPU {} • Limits and policies verified • CO {} acknowledged only",
                v["stage"], v["co_acknowledged"]
            )
        }
    } else if v["revalidated"] == true {
        "Factory state revalidated • No hardware writes".into()
    } else if v["workload_restored"] == true && v["cooling_verified"] == true {
        "Previous platform and both fan settings restored · Physical response unverified".into()
    } else if v["workload_applied"] == true && v["cooling_verified"] == true {
        format!(
            "{} · Platform and both fan settings verified · Physical response unverified · No automatic restore",
            v["workload"]
        )
    } else if v["cooling_verified"] == true {
        "Platform and both fan settings verified • Physical response unverified".into()
    } else if charge {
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
                    Controller::Central(s)
                        if s.data["display"]["pending"].is_object()
                            || s.data["powerd"]["journal"]["stage"] == "running" =>
                    {
                        1
                    }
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
        if let Some(req) = &self.accessories.preview
            && (!self.controller.permits(req)
                || !update
                    .as_ref()
                    .is_ok_and(|next| next.controller.permits(req)))
        {
            self.accessories.preview = None;
        }
        let update = match update {
            Ok(update) => update,
            Err(error) => {
                self.display_preview = None;
                self.render.preview = None;
                self.graphics = None;
                self.powerd_preview = None;
                self.application_sample = None;
                self.application_check = None;
                self.policy.clear_transient();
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
                self.policy.reset();
            }
            if let Controller::Central(old) = &self.controller
                && old.data["cpu"] != next.data["cpu"]
            {
                self.cpu_preview = None;
                self.confirm = None;
            }
            if let Controller::Central(old) = &self.controller
                && old.data["display"] != next.data["display"]
            {
                self.display_preview = None;
            }
            self.charge = next.next_target(&self.controller, self.charge);
        }
        if !matches!((&self.controller,&update.controller),(Controller::Central(a),Controller::Central(b)) if a.data["mode"]==b.data["mode"] && b.data["graphics_available"]==true)
        {
            self.render.preview = None;
            self.graphics = None;
            self.powerd_preview = None;
        }
        if !matches!((&self.controller, &update.controller), (Controller::Central(a), Controller::Central(b))
            if ["revision", "source", "source_confirmed", "paused", "decision", "manual_lifetime", "application_rules"].iter().all(|k| a.data["automation"][*k] == b.data["automation"][*k]))
        {
            self.application_sample = None;
            self.application_check = None;
        }
        self.controller = update.controller;
    }

    pub(super) fn apply_charge(&mut self, cx: &mut Context<Self>) {
        if let Ok(percent @ 40..=100) = u8::try_from(self.charge) {
            self.send(Request::Charge { percent }, cx);
        }
    }

    pub(super) fn send(&mut self, req: Request, cx: &mut Context<Self>) {
        if !self.controller.permits(&req) {
            return;
        }
        if matches!(req, Request::PowerdRevert { .. }) && self.refresh.take().is_some() {
            self.busy = false;
        }
        if !self.busy {
            let action = !matches!(req, Request::Status);
            if action {
                self.confirm = None;
            }
            self.work(action.then_some(move || request(req)), cx);
        }
    }

    pub(super) fn device(&mut self, action: Action, cx: &mut Context<Self>) {
        if !self.busy && matches!(self.controller, Controller::Legacy(_)) {
            self.work(Some(move || system::execute(action).map(|s| (s, None))), cx);
        }
    }

    pub(super) fn work(
        &mut self,
        action: Option<impl FnOnce() -> Result<(String, Option<Value>), String> + Send + 'static>,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        let refreshing = action.is_none();
        if !refreshing {
            self.msg = "Working…".into();
        }
        let task = cx.spawn(async move |this, cx| {
            let (result, update) = if let Some(action) = action {
                cx.background_executor()
                    .spawn(async move { (Some(action()), status()) })
                    .await
            } else {
                (None, blocking::unblock(status).await)
            };
            let _ = this.update(cx, |s, cx| {
                s.refresh = None;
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
        });
        if refreshing {
            self.refresh = Some(task);
        } else {
            task.detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BootInstant, Config, Controller, Request, Snapshot, legacy_config};
    use serde_json::{Value, json};

    fn managed() -> Value {
        json!({"mode":"managed", "supported":true, "age_ms":20,
            "battery":{"writable":true, "interrupted":false, "threshold_percent":80, "previous_percent":100}})
    }

    fn central(data: Value) -> Controller {
        Controller::Central(Snapshot {
            data,
            requested: BootInstant::now(),
        })
    }

    #[test]
    fn candidate_needs_a_fresh_saved_cpu_preview_and_explicit_probe_access() {
        let mut data = managed();
        let fan = json!({"enabled":false,"temp_c":vec![0;8],"pwm":vec![0;8]});
        data["cpu"] = json!({"backend_enabled":true,"can_probe":true,"source":"ac","revision":2,
            "frequency":{"boost":false,"policies":[]},"cooling":{"profile":"balanced","cpu":fan,"gpu":fan},
            "previews":{"desk":tuf_core::policy::CpuSettings::default()}});
        let request = Request::BenchmarkCandidate {
            workload: "desk".into(),
            revision: 2,
        };
        assert!(central(data.clone()).permits(&request));
        for (path, value) in [
            ("/mode", json!("observe")),
            ("/age_ms", json!(15_000)),
            ("/cpu/can_probe", json!(false)),
            ("/cpu/revision", json!(3)),
            ("/cpu/previews/desk/curve_optimizer_steps", json!(-5)),
        ] {
            let mut changed = data.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(!central(changed).permits(&request));
        }
    }

    #[test]
    fn restore_requires_the_exact_active_offer_on_fresh_ac() {
        let mut data = managed();
        let fan = json!({"enabled":false,"temp_c":vec![0;8],"pwm":vec![0;8]});
        let offer = json!({"id":"one", "workload":"desk","revision":2,
            "restore":{"cpu":fan,"gpu":fan,"profile":"balanced"},
            "current":{"cpu":fan,"gpu":fan,"profile":"quiet"}});
        let req = Request::WorkloadRestore {
            expected: serde_json::from_value(offer.clone()).unwrap(),
        };
        data["automation"] = json!({"workload_restore":offer,"mode":"managed","persisted":true,"preview_only":true,
            "source":"ac","source_confirmed":true,"revision":2,"age_ms":1,"applied":false,"application_sample":false});
        assert!(central(data.clone()).permits(&req));
        for (path, new) in [
            ("/age_ms", json!(15_000)),
            ("/automation/age_ms", json!(15_000)),
            ("/automation/source", json!("battery")),
            ("/automation/revision", json!(3)),
            ("/automation/workload_restore/id", json!("two")),
            (
                "/automation/workload_restore/restore/profile",
                json!("performance"),
            ),
        ] {
            let mut stale = data.clone();
            *stale.pointer_mut(path).unwrap() = new;
            assert!(!central(stale).permits(&req));
        }
    }

    #[test]
    fn manual_activation_requires_matching_fresh_controller_selection() {
        let mut data = managed();
        let fan = json!({"enabled":false,"temp_c":vec![0;8],"pwm":vec![0;8]});
        let selection = json!({"workload":"desk","revision":2,"source":"ac",
            "before":{"cpu":fan,"gpu":fan,"profile":"balanced"},"target":{"profile":"quiet","curves":null}});
        let req = Request::WorkloadActivate {
            expected: serde_json::from_value(selection.clone()).unwrap(),
        };
        assert!(!central(data.clone()).permits(&req));
        data["automation"] = json!({"manual_activation":selection,"mode":"managed","persisted":true,"preview_only":true,
            "decision":{"reason":"manual","workload":"desk"},"source":"ac","revision":2,"age_ms":1});
        assert!(central(data.clone()).permits(&req));
        let mut blocked = data.clone();
        blocked["automation"]["coverage"] = json!({"activation_blocker":"Timed selection"});
        assert!(!central(blocked).permits(&req));
        for (path, new) in [
            ("/mode", json!("observe")),
            ("/age_ms", json!(15_000)),
            ("/automation/revision", json!(3)),
            ("/automation/decision/workload", json!("other")),
            (
                "/automation/manual_activation/target/profile",
                json!("performance"),
            ),
        ] {
            let mut stale = data.clone();
            *stale.pointer_mut(path).unwrap() = new;
            assert!(!central(stale).permits(&req));
        }
    }

    #[test]
    fn preview_actions_require_fresh_managed_preview_support() {
        let req = Request::AutomationPreview {
            change: tuf_core::automation::Action::Pause {},
        };
        let mut data = managed();
        assert!(!central(data.clone()).permits(&req));
        data["automation"] = json!({"preview_only":true});
        assert!(central(data.clone()).permits(&req));
        data["mode"] = json!("observe");
        assert!(!central(data.clone()).permits(&req));
        data["mode"] = json!("managed");
        data["age_ms"] = json!(15_000);
        assert!(!central(data).permits(&req));
    }

    #[test]
    fn accessory_preview_is_bound_to_the_fresh_managed_observation() -> std::io::Result<()> {
        use tuf_core::accessory::{Change, Device};
        let mut data = managed();
        data["accessories"] = json!({"enabled":true,"brightness":{"writable":true,"sequence":1,"observed":{"inode":10,"value":0}}});
        let req = tuf_protocol::accessory_request(
            &data["accessories"],
            Change::Set {
                device: Device::Brightness,
                value: 1,
            },
        )?;
        assert!(central(data.clone()).permits(&req));
        for (path, new) in [
            ("/age_ms", json!(15_000)),
            ("/mode", json!("observe")),
            ("/supported", json!(false)),
            ("/accessories/enabled", json!(false)),
            ("/accessories/brightness/sequence", json!(2)),
            ("/accessories/brightness/observed/value", json!(2)),
            ("/accessories/brightness/observed/inode", json!(11)),
        ] {
            let mut stale = data.clone();
            *stale.pointer_mut(path).unwrap() = new;
            assert!(!central(stale).permits(&req), "{path}");
        }
        Ok(())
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
            requested: BootInstant::now(),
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

    #[test]
    fn trial_requires_opt_in_and_only_reverts_the_current_id() {
        let mut data = managed();
        let preview = Request::PowerdPreview { workload: None };
        assert!(!central(data.clone()).permits(&preview));
        data["powerd"] = json!({"enabled":true});
        assert!(central(data.clone()).permits(&preview));
        data["powerd"]["start_blocker"] = json!("outside the supervised manual sequence");
        data["powerd"]["journal"] = json!({"stage":"restored"});
        assert!(!central(data.clone()).permits(&preview));
        data["powerd"]["journal"] = json!({"stage":"running","id":"one"});
        let c = central(data);
        assert!(!c.permits(&preview));
        assert!(c.permits(&Request::PowerdRevert { id: "one".into() }));
        assert!(!c.permits(&Request::PowerdRevert { id: "two".into() }));
    }

    #[test]
    fn policy_requests_enforce_central_modes_freshness_validation_and_legacy_separation() {
        use tuf_core::policy::{Domain, PolicyStore, PowerSource};
        let store = PolicyStore::default();
        let mut invalid_store = store.clone();
        invalid_store.permissions.allow_auto_undervolt = true;
        let legacy_cfg = Config::default();
        let mut invalid_legacy = Config::default();
        invalid_legacy.mapping[0] = "missing".into();

        let reads = [
            Request::PolicyStatus,
            Request::PolicyHistory,
            Request::PolicyExport {
                id: "gaming".into(),
            },
            Request::PolicyPresetUsers {
                domain: Domain::Cooling,
                id: "turbo_rust".into(),
            },
            Request::PolicyPlan {
                id: "gaming".into(),
                draft: None,
                source: Some(PowerSource::Ac),
            },
            Request::PolicyMigrate {
                legacy: legacy_cfg.clone(),
                apply: false,
            },
        ];
        let writes = [
            Request::PolicySave {
                store: store.clone(),
                note: None,
            },
            Request::PolicyRestoreRevision { revision: 0 },
            Request::PolicyImport { store },
            Request::PolicyMigrate {
                legacy: legacy_cfg,
                apply: true,
            },
        ];

        let legacy_ctrl = Controller::Legacy(super::Readings {
            ac: true,
            stats: Default::default(),
            rpms: Default::default(),
        });
        for req in reads.iter().chain(writes.iter()) {
            assert!(!legacy_ctrl.permits(req));
        }

        for mode in ["observe", "baseline"] {
            let mut data = managed();
            data["mode"] = json!(mode);
            let ctrl = central(data);
            for req in &reads {
                assert!(ctrl.permits(req), "{mode} should permit read");
            }
            for req in &writes {
                assert!(!ctrl.permits(req), "{mode} must refuse write");
            }
        }

        let ctrl = central(managed());
        for req in reads.iter().chain(writes.iter()) {
            assert!(ctrl.permits(req));
        }
        assert!(!ctrl.permits(&Request::PolicySave {
            store: invalid_store.clone(),
            note: None,
        }));
        assert!(!ctrl.permits(&Request::PolicyImport {
            store: invalid_store,
        }));
        assert!(!ctrl.permits(&Request::PolicyMigrate {
            legacy: invalid_legacy.clone(),
            apply: false,
        }));
        assert!(!ctrl.permits(&Request::PolicyMigrate {
            legacy: invalid_legacy,
            apply: true,
        }));

        let mut stale = managed();
        stale["age_ms"] = json!(15_000);
        let stale_ctrl = central(stale);
        for req in &writes {
            assert!(!stale_ctrl.permits(req));
        }
    }
}
