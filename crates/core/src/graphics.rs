pub mod compare;
pub mod recovery;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, PartialEq, Eq)]
pub enum ClockEvents<'a> {
    Reported(&'a str),
    Slowdown(&'a str),
    UnknownMask(u64),
    Unavailable(&'a str),
}

impl<'a> ClockEvents<'a> {
    #[must_use]
    pub fn from_sample(sample: &'a Value) -> Self {
        let flags = sample["throttle_reasons"]
            .as_str()
            .filter(|s| !s.trim().is_empty());
        let slowdown = sample["hardware_or_thermal_slowdown"].as_bool();
        if slowdown == Some(true) {
            return Self::Slowdown(flags.unwrap_or("flags unavailable"));
        }
        if let Some(bits) = sample["unrecognized_throttle_mask"].as_u64() {
            return Self::UnknownMask(bits);
        }
        if slowdown == Some(false)
            && sample
                .get("unrecognized_throttle_mask")
                .is_some_and(Value::is_null)
            && sample
                .get("throttle_query_error")
                .is_some_and(Value::is_null)
            && let Some(flags) = flags
        {
            return Self::Reported(flags);
        }
        Self::Unavailable(
            sample["throttle_query_error"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("missing response"),
        )
    }
}

impl std::fmt::Display for ClockEvents<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reported(flags) => f.write_str(flags),
            Self::Slowdown(flags) => {
                write!(f, "NVIDIA hardware throttling or thermal slowdown: {flags}")
            }
            Self::UnknownMask(bits) => write!(f, "unrecognized NVML clock event mask {bits:#x}"),
            Self::Unavailable(why) => write!(f, "NVML clock events unavailable: {why}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Hybrid,
    Integrated,
    NvidiaNoModeset,
    Vfio,
    AsusEgpu,
    AsusMuxDgpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Logout,
    Reboot,
    SwitchToIntegrated,
    AsusEgpuDisable,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hotplug {
    Std,
    Asus,
    None,
}

impl Hotplug {
    fn warning(self, source: Mode, target: Mode) -> Option<&'static str> {
        use Mode::{AsusMuxDgpu, Hybrid, Integrated};
        match (self, source, target) {
            (Self::Std, Hybrid, Integrated) => Some("supergfxd may turn off PCI slot power"),
            (Self::Std, Integrated, Hybrid | AsusMuxDgpu) => {
                Some("supergfxd may turn on PCI slot power")
            }
            (Self::Asus, Hybrid, Integrated) => {
                Some("supergfxd may disable the dGPU via ASUS firmware")
            }
            (Self::Asus, Integrated, Hybrid | AsusMuxDgpu) => {
                Some("supergfxd may enable the dGPU via ASUS firmware")
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AsusGraphics {
    pub mux_optimus: Option<bool>,
    pub dgpu_disabled: Option<bool>,
}

impl AsusGraphics {
    #[must_use]
    pub fn blocker(self, reported: Mode) -> Option<&'static str> {
        let (Some(optimus), Some(disabled)) = (self.mux_optimus, self.dgpu_disabled) else {
            return Some("ASUS MUX or dGPU disable reading unavailable");
        };
        match reported {
            Mode::AsusMuxDgpu if optimus => Some("ASUS MUX does not report dedicated graphics"),
            Mode::Hybrid | Mode::Integrated if !optimus => {
                Some("ASUS MUX still reports dedicated graphics")
            }
            Mode::Hybrid | Mode::AsusMuxDgpu if disabled => Some("ASUS reports the dGPU disabled"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackendVendor {
    Nvidia,
    #[serde(rename = "AMD")]
    Amd,
    Intel,
    #[serde(rename = "ASUS dGPU disabled")]
    AsusDisabled,
    Unknown,
}

impl BackendVendor {
    #[must_use]
    pub fn decode(value: String) -> Option<Self> {
        serde_json::from_value(Value::String(value)).ok()
    }

    #[must_use]
    pub fn switch_blocker(vendor: Option<Self>) -> Option<&'static str> {
        match vendor {
            Some(Self::Nvidia) => None,
            Some(Self::Amd | Self::Intel) => Some("supergfxd dGPU vendor does not match NVIDIA"),
            _ => Some("supergfxd dGPU vendor not confirmed"),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switching {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<BackendVendor>,
    pub reported: Mode,
    pub configured: Mode,
    pub supported: Vec<Mode>,
    pub pending: Option<Mode>,
    pub required: Action,
    pub always_reboot: bool,
    pub no_logind: bool,
    pub hotplug_type: Hotplug,
}

#[derive(Debug, Serialize)]
pub struct Preview {
    pub target: Mode,
    pub action: Option<Action>,
    pub blockers: Vec<&'static str>,
    pub warnings: Vec<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    Pending,
    ActionPending,
    BackendUnavailable,
    ObservationInterrupted,
    ConflictingReports,
    TargetReported,
    ClearedWithoutTarget,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Transition {
    pub target: Option<Mode>,
    pub action: Action,
    pub progress: Progress,
}

#[derive(Default)]
pub struct Tracker {
    tracked: Option<(String, Transition)>,
}

impl Tracker {
    pub fn observe(&mut self, backend: Option<(&str, &Switching)>) -> Option<Transition> {
        if let Some((owner, s)) = backend {
            let unresolved_target = self.tracked.as_ref().is_some_and(|(previous, t)| {
                previous == owner
                    && t.target.is_some()
                    && matches!(t.progress, Progress::Pending | Progress::ConflictingReports)
            });
            if s.pending.is_some() || (s.required != Action::Nothing && !unresolved_target) {
                let transition = Transition {
                    target: s.pending,
                    action: s.required,
                    progress: if s.pending.is_some() {
                        Progress::Pending
                    } else {
                        Progress::ActionPending
                    },
                };
                self.tracked = Some((owner.to_owned(), transition));
                return Some(transition);
            }
        }
        let (previous, t) = self.tracked.as_mut()?;
        t.progress = match backend {
            None => Progress::BackendUnavailable,
            Some((owner, _))
                if previous != owner
                    || matches!(
                        t.progress,
                        Progress::BackendUnavailable | Progress::ObservationInterrupted
                    ) =>
            {
                Progress::ObservationInterrupted
            }
            Some((_, s)) if !s.idle() => Progress::ConflictingReports,
            Some((_, s)) if t.target == Some(s.reported) => Progress::TargetReported,
            Some(_) => Progress::ClearedWithoutTarget,
        };
        Some(*t)
    }
}

fn switch_blockers(services: &Value, job_pending: Option<bool>) -> Vec<&'static str> {
    let (Some(units), Some(pending)) = (services.as_object(), job_pending) else {
        return vec!["Graphics service state unavailable"];
    };
    let mut blockers = Vec::new();
    if pending {
        blockers.push("Graphics service job pending");
    }
    let quiet = |state: &Value| matches!(state.as_str(), Some("inactive" | "not_loaded"));
    if services["supergfxd.service"] != "active" {
        blockers.push("supergfxd service not confirmed active");
    }
    if !quiet(&services["asusd.service"]) || !quiet(&services["asus-shutdown.service"]) {
        blockers.push("ASUS services may apply deferred GPU settings at shutdown");
    }
    if !quiet(&services["lactd.service"]) {
        blockers.push("LACT may reset clocks and reapply settings on GPU rediscovery");
    }
    if !quiet(&services["nvidia-powerd.service"])
        || units
            .iter()
            .any(|(name, state)| crate::powerd::managed_unit(name) && !quiet(state))
    {
        blockers.push("NVIDIA power service not confirmed idle");
    }
    blockers
}

fn amd_panel(devices: &Value) -> Option<&Value> {
    let mut found = None;
    for card in devices.as_array().into_iter().flatten() {
        for port in card["edp"].as_array().into_iter().flatten() {
            if port["enabled"] != true {
                continue;
            }
            if found.is_some()
                || port["status"] != "connected"
                || card["vendor"] != "1002"
                || card["driver"] != "amdgpu"
                || card["runtime"] != "active"
            {
                return None;
            }
            found = Some(card);
        }
    }
    found
}

fn amd_panel_enabled(devices: &Value) -> bool {
    amd_panel(devices).is_some()
}

fn nvidia_external_enabled(devices: &Value) -> bool {
    devices.as_array().is_some_and(|cards| {
        cards.iter().any(|card| {
            card["vendor"] == "10de"
                && card["external"].as_array().is_some_and(|ports| {
                    ports
                        .iter()
                        .any(|port| port["status"] == "connected" && port["enabled"] == true)
                })
        })
    })
}

impl Switching {
    #[must_use]
    pub fn idle(&self) -> bool {
        self.pending.is_none()
            && self.required == Action::Nothing
            && self.reported == self.configured
    }

    #[must_use]
    pub fn previews(
        &self,
        sessions: Option<usize>,
        services: &Value,
        job_pending: Option<bool>,
        asus: AsusGraphics,
        devices: &Value,
    ) -> [Preview; 3] {
        let mut blockers = switch_blockers(services, job_pending);
        if let Some(reason) = BackendVendor::switch_blocker(self.vendor) {
            blockers.push(reason);
        }
        [Mode::Hybrid, Mode::Integrated, Mode::AsusMuxDgpu].map(|target| {
            let mut preview = self.preview(target, sessions);
            if let Some(reason) = asus.blocker(self.reported) {
                preview.blockers.push(reason);
                preview.action = None;
                preview.warnings.clear();
            }
            if self.reported != target || self.configured != target {
                preview.blockers.extend_from_slice(&blockers);
                if target == Mode::Integrated
                    && self.reported == Mode::Hybrid
                    && !amd_panel_enabled(devices)
                {
                    preview.blockers.push(
                        "Hybrid to Integrated requires a connected, enabled internal panel on AMD",
                    );
                }
                if target == Mode::Integrated && nvidia_external_enabled(devices) {
                    preview
                        .blockers
                        .push("Integrated may disconnect an enabled external display on NVIDIA");
                }
            }
            preview
        })
    }

    fn preview(&self, target: Mode, sessions: Option<usize>) -> Preview {
        use Mode::{AsusMuxDgpu, Hybrid, Integrated};
        let mut blockers = vec![];
        let mut warnings = vec![];
        if self.pending.is_some() || self.required != Action::Nothing {
            blockers.push("A backend transition or user action is pending");
        }
        if self.reported != self.configured {
            blockers.push("Reported and configured modes disagree");
        }
        if !self.supported.contains(&target) {
            blockers.push("Target not advertised in the current mode");
        }
        if self.reported != target || self.configured != target {
            match sessions {
                None => blockers.push("Graphical session state unavailable"),
                Some(0) => (),
                Some(_) => {
                    blockers.push("Graphical sessions open; save work before any transition");
                }
            }
        }
        let action = match (self.reported, target) {
            _ if self.reported != self.configured => None,
            (a, b) if a == b => Some(Action::Nothing),
            (Hybrid | Integrated, AsusMuxDgpu) | (AsusMuxDgpu, Hybrid | Integrated) => {
                warnings.push("MUX can change before reboot without waiting for logout");
                warnings.push("Verify display routing after reboot");
                if self.reported == AsusMuxDgpu {
                    warnings.push("Leaving dedicated initially changes only the MUX");
                    if target == Integrated {
                        blockers.push(
                            "Integrated startup can stop the NVIDIA power service, kill GPU clients, unload drivers and remove PCI devices",
                        );
                    } else {
                        warnings.push(
                            "Hybrid startup may rescan PCI, load drivers and start the NVIDIA power service",
                        );
                    }
                } else {
                    warnings.push(
                        "supergfxd may restore the NVIDIA Vulkan ICD and start nvidia-powerd",
                    );
                    if self.reported == Integrated {
                        warnings.push("supergfxd may clear its modprobe rules");
                    }
                }
                Some(Action::Reboot)
            }
            (Hybrid, Integrated) | (Integrated, Hybrid) => {
                if self.no_logind || self.always_reboot {
                    blockers.push("Backend may skip waiting for logout");
                }
                if target == Integrated {
                    blockers.push(
                        "Backend can kill GPU clients, unload drivers and remove PCI devices",
                    );
                } else {
                    blockers.push(
                        "If Hybrid fails, fallback to Integrated can kill GPU clients, unload drivers and remove PCI devices",
                    );
                }
                warnings.push("Display manager and NVIDIA power service may be interrupted");
                Some(if self.always_reboot {
                    Action::Reboot
                } else {
                    Action::Logout
                })
            }
            _ => {
                blockers.push("Unreviewed transition");
                None
            }
        };
        if action.is_some()
            && let Some(note) = self.hotplug_type.warning(self.reported, target)
        {
            warnings.push(note);
        }
        Preview {
            target,
            action,
            blockers,
            warnings,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Mode::{AsusMuxDgpu, Hybrid, Integrated};

    #[test]
    fn optimus_alone_does_not_distinguish_hybrid_from_integrated() {
        for mux_optimus in [None, Some(false), Some(true)] {
            for dgpu_disabled in [None, Some(false), Some(true)] {
                let flags = AsusGraphics {
                    mux_optimus,
                    dgpu_disabled,
                };
                assert_eq!(
                    flags.blocker(AsusMuxDgpu).is_none(),
                    mux_optimus == Some(false) && dgpu_disabled == Some(false)
                );
                assert_eq!(
                    flags.blocker(Hybrid).is_none(),
                    mux_optimus == Some(true) && dgpu_disabled == Some(false)
                );
                assert_eq!(
                    flags.blocker(Integrated).is_none(),
                    mux_optimus == Some(true) && dgpu_disabled.is_some()
                );
            }
        }
    }

    #[test]
    fn switch_requires_the_backend_to_identify_the_nvidia_dgpu() {
        let mut s = Switching {
            vendor: None,
            reported: Hybrid,
            configured: Hybrid,
            supported: vec![Hybrid, Integrated, AsusMuxDgpu],
            pending: None,
            required: Action::Nothing,
            always_reboot: false,
            no_logind: false,
            hotplug_type: Hotplug::None,
        };
        let asus = AsusGraphics {
            mux_optimus: Some(true),
            dgpu_disabled: Some(false),
        };
        for vendor in [
            None,
            Some(BackendVendor::Unknown),
            Some(BackendVendor::AsusDisabled),
            Some(BackendVendor::Intel),
            Some(BackendVendor::Amd),
            Some(BackendVendor::Nvidia),
        ] {
            s.vendor = vendor;
            let [same, integrated, dedicated] =
                s.previews(Some(0), &Value::Null, None, asus, &Value::Null);
            assert_eq!(same.blockers, Vec::<&str>::new());
            for p in [integrated, dedicated] {
                assert_eq!(
                    p.blockers.iter().any(|b| b.contains("dGPU vendor")),
                    vendor != Some(BackendVendor::Nvidia)
                );
            }
        }
    }

    #[test]
    fn integrated_needs_one_observed_amd_panel_regardless_of_connector_number() {
        let port =
            serde_json::json!({"connector":"card2-eDP-2","status":"connected","enabled":true});
        let mut devices = serde_json::json!([
            {"vendor":"10de","runtime":"suspended","edp":null},
            {"vendor":"1002","driver":"amdgpu","runtime":"active","edp":[port]}
        ]);
        assert!(amd_panel_enabled(&devices));
        for (field, value) in [
            ("driver", "other"),
            ("runtime", "suspended"),
            ("vendor", "10de"),
        ] {
            let mut invalid = devices.clone();
            invalid[1][field] = serde_json::json!(value);
            assert!(!amd_panel_enabled(&invalid));
        }
        devices[0]["edp"] = serde_json::json!([port]);
        assert!(!amd_panel_enabled(&devices));
        devices[0]["edp"][0]["enabled"] = serde_json::json!(false);
        assert!(amd_panel_enabled(&devices));
        devices[1]["edp"][0]["status"] = Value::Null;
        assert!(!amd_panel_enabled(&devices));
        devices[1]["edp"] = serde_json::json!([port, port]);
        assert!(!amd_panel_enabled(&devices));
        devices[1]["edp"] = Value::Null;
        assert!(!amd_panel_enabled(&devices));
    }

    #[test]
    fn external_display_dependency_is_specific_to_connected_enabled_nvidia_ports() {
        let mut devices = serde_json::json!([
            {"vendor":"1002","external":[{"status":"connected","enabled":true}]},
            {"vendor":"10de","edp":[{"status":"connected","enabled":true}],"external":null}
        ]);
        assert!(!nvidia_external_enabled(&devices));
        for (status, enabled, expected) in [
            ("connected", Some(true), true),
            ("connected", Some(false), false),
            ("disconnected", Some(true), false),
            ("unknown", Some(true), false),
            ("connected", None, false),
        ] {
            devices[1]["external"] = serde_json::json!([
                {"connector":"card2-DP-1","status":"disconnected","enabled":false},
                {"connector":"card2-HDMI-A-1","status":status,"enabled":enabled}
            ]);
            assert_eq!(nvidia_external_enabled(&devices), expected);
        }
    }

    #[test]
    fn switch_previews_require_quiet_writers_but_keep_backend_actions() {
        let mut s = Switching {
            vendor: Some(BackendVendor::Nvidia),
            reported: Hybrid,
            configured: Hybrid,
            supported: vec![Hybrid, Integrated, AsusMuxDgpu],
            pending: None,
            required: Action::Nothing,
            always_reboot: false,
            no_logind: false,
            hotplug_type: Hotplug::None,
        };
        let mut units = serde_json::json!({
            "supergfxd.service":"active", "asusd.service":"inactive",
            "asus-shutdown.service":"not_loaded", "lactd.service":"inactive",
            "nvidia-powerd.service":"inactive"
        });
        let mut asus = AsusGraphics {
            mux_optimus: Some(true),
            dgpu_disabled: Some(false),
        };
        let clean = s.previews(Some(0), &units, Some(false), asus, &Value::Null);
        assert_eq!(clean[2].blockers, Vec::<&str>::new());
        for (name, state, label) in [
            ("supergfxd.service", "deactivating", "supergfxd"),
            ("asusd.service", "active", "ASUS"),
            ("asus-shutdown.service", "activating", "ASUS"),
            ("lactd.service", "active", "LACT"),
            ("nvidia-powerd.service", "active", "NVIDIA"),
            ("tuf-powerd@other.service", "active", "NVIDIA"),
            ("tuf-powerd-session@other.service", "active", "NVIDIA"),
        ] {
            let mut busy = units.clone();
            busy[name] = serde_json::json!(state);
            let previews = s.previews(Some(0), &busy, Some(false), asus, &Value::Null);
            assert_eq!(previews[0].blockers, Vec::<&str>::new());
            for (p, baseline) in previews.iter().zip(&clean).skip(1) {
                assert_eq!(p.action, baseline.action);
                assert_eq!(p.warnings, baseline.warnings);
                assert!(p.blockers.iter().any(|b| b.starts_with(label)));
            }
        }
        assert!(
            s.previews(Some(0), &Value::Null, None, asus, &Value::Null)[2]
                .blockers
                .contains(&"Graphics service state unavailable")
        );
        units["asusd.service"] = serde_json::json!("active");
        s.reported = AsusMuxDgpu;
        s.configured = AsusMuxDgpu;
        asus.mux_optimus = Some(false);
        let out = s.previews(Some(0), &units, Some(true), asus, &Value::Null);
        assert_eq!(out[2].blockers, Vec::<&str>::new());
        for p in &out[..2] {
            assert!(p.blockers.contains(&"Graphics service job pending"));
            assert!(p.blockers.iter().any(|b| b.starts_with("ASUS")));
        }
    }

    #[test]
    fn pending_is_not_completion_and_preview_never_schedules_work() {
        let mut s = Switching {
            vendor: Some(BackendVendor::Nvidia),
            reported: Hybrid,
            configured: Hybrid,
            supported: vec![Hybrid, Integrated, AsusMuxDgpu],
            pending: Some(Integrated),
            required: Action::Logout,
            always_reboot: false,
            no_logind: false,
            hotplug_type: Hotplug::None,
        };
        let p = s.preview(Integrated, Some(0));
        assert_eq!(p.action, Some(Action::Logout));
        assert_eq!(p.blockers.len(), 2);
        assert!(!s.idle());
        s.pending = None;
        assert!(!s.idle());
        s.required = Action::Nothing;
        assert!(s.idle());
        assert_eq!(s.preview(Integrated, Some(0)).blockers.len(), 1);
        assert_eq!(s.preview(Hybrid, Some(0)).action, Some(Action::Nothing));
        s.always_reboot = true;
        assert_eq!(s.preview(Integrated, Some(0)).action, Some(Action::Reboot));
        assert_eq!(s.preview(Integrated, Some(0)).blockers.len(), 2);
        assert_eq!(s.preview(Integrated, Some(1)).blockers.len(), 3);
        assert_eq!(s.preview(Integrated, None).blockers.len(), 3);
        assert_eq!(s.reported, Hybrid);
    }

    #[test]
    fn hybrid_preview_blocks_destructive_fallback_even_without_sessions() {
        for (no_logind, always_reboot) in [(false, false), (true, false), (false, true)] {
            let s = Switching {
                vendor: Some(BackendVendor::Nvidia),
                reported: Integrated,
                configured: Integrated,
                supported: vec![Hybrid, Integrated, AsusMuxDgpu],
                pending: None,
                required: Action::Nothing,
                always_reboot,
                no_logind,
                hotplug_type: Hotplug::None,
            };
            let p = s.preview(Hybrid, Some(0));
            assert_eq!(
                p.action,
                Some(if always_reboot {
                    Action::Reboot
                } else {
                    Action::Logout
                })
            );
            assert!(
                p.blockers
                    .iter()
                    .any(|b| b.contains("fallback") && b.contains("kill GPU clients"))
            );
            assert_eq!(
                p.blockers.contains(&"Backend may skip waiting for logout"),
                no_logind || always_reboot
            );
            for target in [Integrated, AsusMuxDgpu] {
                assert_eq!(s.preview(target, Some(0)).blockers, Vec::<&str>::new());
            }
        }
    }

    #[test]
    fn hotplug_warnings_follow_the_configured_route() {
        for policy in [Hotplug::Std, Hotplug::Asus, Hotplug::None] {
            for source in [Hybrid, Integrated, AsusMuxDgpu] {
                let mut s = Switching {
                    vendor: Some(BackendVendor::Nvidia),
                    reported: source,
                    configured: source,
                    supported: vec![Hybrid, Integrated, AsusMuxDgpu],
                    pending: None,
                    required: Action::Nothing,
                    always_reboot: false,
                    no_logind: false,
                    hotplug_type: policy,
                };
                for target in [Hybrid, Integrated, AsusMuxDgpu] {
                    let notes = s.preview(target, Some(0)).warnings.join(" ");
                    let add = source == Integrated && target != Integrated;
                    let remove = source == Hybrid && target == Integrated;
                    assert_eq!(
                        notes.contains("turn on PCI slot power"),
                        policy == Hotplug::Std && add
                    );
                    assert_eq!(
                        notes.contains("turn off PCI slot power"),
                        policy == Hotplug::Std && remove
                    );
                    assert_eq!(
                        notes.contains("enable the dGPU via ASUS firmware"),
                        policy == Hotplug::Asus && add
                    );
                    assert_eq!(
                        notes.contains("disable the dGPU via ASUS firmware"),
                        policy == Hotplug::Asus && remove
                    );
                }
                if source == Integrated {
                    s.configured = Hybrid;
                    assert_eq!(s.preview(Hybrid, Some(0)).warnings, Vec::<&str>::new());
                }
            }
        }
    }

    #[test]
    fn dedicated_preview_distinguishes_work_before_reboot() {
        for source in [Hybrid, Integrated, AsusMuxDgpu] {
            let s = Switching {
                vendor: Some(BackendVendor::Nvidia),
                reported: source,
                configured: source,
                supported: vec![Hybrid, Integrated, AsusMuxDgpu],
                pending: None,
                required: Action::Nothing,
                always_reboot: false,
                no_logind: false,
                hotplug_type: Hotplug::None,
            };
            let p = s.preview(AsusMuxDgpu, Some(1));
            if source == AsusMuxDgpu {
                assert_eq!(p.action, Some(Action::Nothing));
                assert_eq!(p.warnings, Vec::<&str>::new());
                continue;
            }
            assert_eq!(p.action, Some(Action::Reboot));
            assert_eq!(
                p.blockers,
                ["Graphical sessions open; save work before any transition"]
            );
            let notes = p.warnings.join(" ");
            assert!(notes.contains("nvidia-powerd") && notes.contains("Vulkan"));
            assert!(notes.contains("before reboot") && notes.contains("logout"));
            assert_eq!(notes.contains("modprobe"), source == Integrated);
        }
    }

    #[test]
    fn conflicting_modes_never_predict_a_noop_or_a_transition() {
        let s = Switching {
            vendor: Some(BackendVendor::Nvidia),
            reported: AsusMuxDgpu,
            configured: Hybrid,
            supported: vec![AsusMuxDgpu],
            pending: Some(Integrated),
            required: Action::Logout,
            always_reboot: false,
            no_logind: false,
            hotplug_type: Hotplug::None,
        };
        for target in [AsusMuxDgpu, Integrated, Hybrid] {
            let p = s.preview(target, Some(1));
            assert_eq!(p.action, None, "{target:?}");
            assert_eq!(p.warnings, Vec::<&str>::new());
            assert!(
                p.blockers
                    .contains(&"Reported and configured modes disagree")
            );
            assert!(p.blockers.iter().any(|b| b.contains("pending")));
            assert!(p.blockers.iter().any(|b| b.contains("sessions open")));
            assert_eq!(
                p.blockers.iter().any(|b| b.contains("not advertised")),
                target != AsusMuxDgpu
            );
        }
    }

    #[test]
    fn dedicated_exit_distinguishes_integrated_startup_from_immediate_mux_work() {
        for hotplug_type in [Hotplug::None, Hotplug::Std, Hotplug::Asus] {
            let mut s = Switching {
                vendor: Some(BackendVendor::Nvidia),
                reported: AsusMuxDgpu,
                configured: AsusMuxDgpu,
                supported: vec![Hybrid, Integrated, AsusMuxDgpu],
                pending: None,
                required: Action::Nothing,
                always_reboot: false,
                no_logind: false,
                hotplug_type,
            };
            for sessions in [Some(0), Some(1), None] {
                let p = s.preview(Integrated, sessions);
                assert_eq!(p.action, Some(Action::Reboot));
                assert!(
                    p.warnings
                        .contains(&"Leaving dedicated initially changes only the MUX")
                );
                assert!(!p.warnings.iter().any(|w| w.contains("Hybrid startup")));
                assert!(
                    s.preview(Hybrid, sessions)
                        .warnings
                        .iter()
                        .any(|w| w.contains("Hybrid startup"))
                );
                assert!(p.blockers.iter().any(|b| b.contains("Integrated startup") && b.contains("kill GPU clients")));
                for target in [Hybrid, AsusMuxDgpu] {
                    assert!(
                        !s.preview(target, sessions)
                            .blockers
                            .iter()
                            .any(|b| b.contains("Integrated startup"))
                    );
                }
            }
            s.configured = Hybrid;
            assert!(
                !s.preview(Integrated, Some(0))
                    .blockers
                    .iter()
                    .any(|b| b.contains("Integrated startup"))
            );
        }
    }

    #[test]
    fn mux_only_supported_list_is_not_a_switch_authorization() {
        let mut s = Switching {
            vendor: Some(BackendVendor::Nvidia),
            reported: AsusMuxDgpu,
            configured: Hybrid,
            supported: vec![AsusMuxDgpu],
            pending: None,
            required: Action::Nothing,
            always_reboot: false,
            no_logind: false,
            hotplug_type: Hotplug::None,
        };
        assert!(!s.idle());
        assert_eq!(s.preview(Hybrid, Some(0)).blockers.len(), 2);
        s.configured = AsusMuxDgpu;
        let p = s.preview(Hybrid, Some(0));
        assert_eq!(p.action, Some(Action::Reboot));
        assert_eq!(p.blockers.len(), 1);
        assert!(
            p.warnings
                .contains(&"Leaving dedicated initially changes only the MUX")
        );
        assert!(!p.warnings.join(" ").contains("nvidia-powerd"));
        s.reported = Mode::Vfio;
        s.configured = Mode::Vfio;
        assert_eq!(s.preview(Hybrid, Some(0)).action, None);
    }
    #[test]
    fn action_without_target_is_retained_as_unresolved_evidence() {
        let mut t = Tracker::default();
        let mut s = Switching {
            vendor: Some(BackendVendor::Nvidia),
            reported: Hybrid,
            configured: Hybrid,
            supported: vec![Hybrid, Integrated, AsusMuxDgpu],
            pending: None,
            required: Action::Logout,
            always_reboot: false,
            no_logind: false,
            hotplug_type: Hotplug::None,
        };
        let observed = t.observe(Some(("a", &s))).expect("action is tracked");
        assert_eq!(observed.target, None);
        assert_eq!(observed.action, Action::Logout);
        assert_eq!(observed.progress, Progress::ActionPending);

        s.pending = Some(Integrated);
        t.observe(Some(("a", &s)));
        s.pending = None;
        let replaced = t.observe(Some(("b", &s))).unwrap();
        assert_eq!(replaced.target, None);
        assert_eq!(replaced.progress, Progress::ActionPending);

        let idle = Switching {
            required: Action::Nothing,
            ..s
        };
        assert_eq!(
            t.observe(Some(("b", &idle)))
                .expect("history is retained")
                .progress,
            Progress::ClearedWithoutTarget
        );
    }

    #[test]
    fn cleared_pending_is_not_a_cancellation_receipt() {
        let mut t = Tracker::default();
        let mut s = Switching {
            vendor: Some(BackendVendor::Nvidia),
            reported: Hybrid,
            configured: Hybrid,
            supported: vec![Hybrid, Integrated, AsusMuxDgpu],
            pending: None,
            required: Action::Nothing,
            always_reboot: false,
            no_logind: false,
            hotplug_type: Hotplug::None,
        };
        assert!(t.observe(Some(("a", &s))).is_none());
        s.pending = Some(Integrated);
        s.required = Action::Logout;
        assert_eq!(
            t.observe(Some(("a", &s))).unwrap().progress,
            Progress::Pending
        );
        s.pending = None;
        assert_eq!(
            t.observe(Some(("a", &s))).unwrap().progress,
            Progress::ConflictingReports
        );
        s.required = Action::Nothing;
        let cleared = t.observe(Some(("a", &s))).unwrap();
        assert_eq!(cleared.progress, Progress::ClearedWithoutTarget);
        assert_eq!(cleared.target, Some(Integrated));
        assert_eq!(cleared.action, Action::Logout);
        s.pending = Some(AsusMuxDgpu);
        s.required = Action::Reboot;
        assert_eq!(
            t.observe(Some(("a", &s))).unwrap().target,
            Some(AsusMuxDgpu)
        );
        s.pending = None;
        for _ in 0..2 {
            let conflict = t.observe(Some(("a", &s))).unwrap();
            assert_eq!(conflict.target, Some(AsusMuxDgpu));
            assert_eq!(conflict.progress, Progress::ConflictingReports);
        }
        s.required = Action::Nothing;
        s.configured = AsusMuxDgpu;
        assert_eq!(
            t.observe(Some(("a", &s))).unwrap().progress,
            Progress::ConflictingReports
        );
        s.reported = AsusMuxDgpu;
        assert_eq!(
            t.observe(Some(("a", &s))).unwrap().progress,
            Progress::TargetReported
        );
        assert_eq!(
            t.observe(Some(("b", &s))).unwrap().progress,
            Progress::ObservationInterrupted
        );
        assert_eq!(
            t.observe(None).unwrap().progress,
            Progress::BackendUnavailable
        );
        assert_eq!(
            t.observe(Some(("a", &s))).unwrap().progress,
            Progress::ObservationInterrupted
        );
    }
}
