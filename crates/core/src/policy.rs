mod migrate;
mod plan;

pub use migrate::{MigrationReport, migrate_legacy, sanitize_import};
pub use plan::{
    Access, Capabilities, ExecutionPlan, PlanStep, Resolved, ResolvedCooling, ResolvedWorkload,
    StepStatus,
};

use crate::valid_id;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const POLICY_VERSION: u8 = 2;
pub const MAX_WORKLOADS: usize = 64;
pub const MAX_PRESETS: usize = 64;
pub const MAX_HISTORY: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerSource {
    Battery,
    UsbC,
    Ac,
}

impl PowerSource {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "battery" => Some(Self::Battery),
            "usb_c" | "usb-c" | "usbc" => Some(Self::UsbC),
            "ac" => Some(Self::Ac),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Battery => "battery",
            Self::UsbC => "usb_c",
            Self::Ac => "ac",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformProfile {
    Quiet,
    Balanced,
    Performance,
}

impl PlatformProfile {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "quiet" => Some(Self::Quiet),
            "balanced" => Some(Self::Balanced),
            "performance" => Some(Self::Performance),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Epp {
    Power,
    BalancePower,
    BalancePerformance,
    Performance,
    Platform,
}

impl Epp {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "power" => Some(Self::Power),
            "balance_power" => Some(Self::BalancePower),
            "balance_performance" => Some(Self::BalancePerformance),
            "performance" => Some(Self::Performance),
            "platform" => Some(Self::Platform),
            _ => None,
        }
    }

    #[must_use]
    pub const fn resolved_for(self, platform: Option<PlatformProfile>) -> Self {
        match self {
            Self::Platform => match platform {
                Some(PlatformProfile::Quiet) => Self::Power,
                Some(PlatformProfile::Performance) => Self::Performance,
                Some(PlatformProfile::Balanced) | None => Self::BalancePower,
            },
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Domain {
    Platform,
    Cooling,
    Cpu,
    Gpu,
    Display,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", content = "value", rename_all = "snake_case")]
pub enum Control<T> {
    Set(T),
    #[default]
    Inherit,
    Stock,
    Preserve,
    Unmanaged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CpuSettings {
    pub sustained_power_w: u16,
    pub slow_ppt_w: u16,
    pub fast_ppt_w: u16,
    pub temperature_limit_c: u8,
    pub curve_optimizer_steps: i8,
    pub boost: bool,
    pub epp: Epp,
}

impl Default for CpuSettings {
    fn default() -> Self {
        Self {
            sustained_power_w: 20,
            slow_ppt_w: 20,
            fast_ppt_w: 25,
            temperature_limit_c: 80,
            curve_optimizer_steps: 0,
            boost: false,
            epp: Epp::BalancePower,
        }
    }
}

impl CpuSettings {
    #[must_use]
    pub fn valid(&self) -> bool {
        (10..=45).contains(&self.sustained_power_w)
            && self.sustained_power_w <= self.slow_ppt_w
            && self.slow_ppt_w <= 50
            && self.slow_ppt_w <= self.fast_ppt_w
            && self.fast_ppt_w <= 55
            && (70..=95).contains(&self.temperature_limit_c)
            && (-30..=0).contains(&self.curve_optimizer_steps)
            && self.curve_optimizer_steps % 5 == 0
    }

    #[must_use]
    pub fn demands_cooling(&self) -> bool {
        self.boost || self.sustained_power_w > 25 || self.fast_ppt_w > 30
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoolingCurve {
    pub temp_c: [u8; 8],
    pub duty_percent: [u8; 8],
}

impl CoolingCurve {
    #[must_use]
    pub fn valid(&self) -> bool {
        self.temp_c[0] >= 20
            && self.temp_c[7] <= 90
            && self.temp_c.windows(2).all(|pair| pair[0] < pair[1])
            && self.duty_percent[7] == 100
            && self.duty_percent.windows(2).all(|pair| pair[0] <= pair[1])
            && self
                .temp_c
                .iter()
                .zip(self.duty_percent)
                .all(|(&temp, duty)| temp < 75 || duty >= 50)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoolingPreset {
    pub cpu: CoolingCurve,
    pub gpu: CoolingCurve,
}

impl Default for CoolingPreset {
    fn default() -> Self {
        let temp_c = [20, 56, 64, 70, 75, 80, 85, 88];
        Self {
            cpu: CoolingCurve {
                temp_c,
                duty_percent: [2, 13, 35, 47, 61, 71, 84, 100],
            },
            gpu: CoolingCurve {
                temp_c,
                duty_percent: [1, 13, 37, 51, 63, 74, 86, 100],
            },
        }
    }
}

impl CoolingPreset {
    #[must_use]
    pub fn valid(&self) -> bool {
        self.cpu.valid() && self.gpu.valid()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", content = "value", rename_all = "snake_case")]
pub enum CpuPolicy {
    Preset(String),
    Inline(CpuSettings),
    Stock,
    Preserve,
    Unmanaged,
    #[default]
    Inherit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", content = "value", rename_all = "snake_case")]
pub enum CoolingPolicy {
    Factory,
    Preset(String),
    Inline(CoolingPreset),
    Preserve,
    Unmanaged,
    #[default]
    Inherit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", content = "value", rename_all = "snake_case")]
pub enum GpuPolicy {
    Preset(String),
    Stock,
    Preserve,
    Unmanaged,
    #[default]
    Inherit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    #[serde(default)]
    pub platform: Control<PlatformProfile>,
    #[serde(default)]
    pub cpu: CpuPolicy,
    #[serde(default)]
    pub cooling: CoolingPolicy,
    #[serde(default)]
    pub gpu: GpuPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic_boost_trial: Option<bool>,
    #[serde(default)]
    pub display_hz: Control<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workload {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub base: Layer,
    #[serde(default)]
    pub variants: BTreeMap<PowerSource, Layer>,
    #[serde(default)]
    pub required: Vec<Domain>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Presets {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lighting: BTreeMap<String, crate::accessory::Lighting>,
    #[serde(default)]
    pub cpu: BTreeMap<String, CpuSettings>,
    #[serde(default)]
    pub cooling: BTreeMap<String, CoolingPreset>,
    #[serde(default)]
    pub gpu: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    #[serde(default)]
    pub allow_undervolt: bool,
    #[serde(default)]
    pub allow_auto_undervolt: bool,
    #[serde(default)]
    pub automatic_switching: bool,
}

impl Permissions {
    #[must_use]
    pub const fn valid(self) -> bool {
        !self.allow_auto_undervolt || self.allow_undervolt
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyStore {
    pub version: u8,
    pub revision: u64,
    pub workloads: BTreeMap<String, Workload>,
    pub presets: Presets,
    pub source_defaults: BTreeMap<PowerSource, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<crate::automation::Rule>,
    #[serde(default)]
    pub permissions: Permissions,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyExport {
    pub schema: String,
    pub version: u8,
    pub workloads: BTreeMap<String, Workload>,
    pub presets: Presets,
}

fn valid_text(value: &str, max_len: usize, allow_empty: bool) -> bool {
    (allow_empty || !value.trim().is_empty())
        && value.len() <= max_len
        && !value.chars().any(char::is_control)
}

fn valid_preset_id(id: &str) -> bool {
    valid_id(id) && !matches!(id, "factory" | "unchanged" | "stock" | "preserve")
}

fn valid_gpu_profile(id: &str) -> bool {
    valid_id(id) && !id.starts_with('-')
}

fn valid_layer(layer: &Layer, presets: &Presets, allow_inherit: bool) -> bool {
    let platform_ok = allow_inherit || !matches!(layer.platform, Control::Inherit);
    let cpu_ok = match &layer.cpu {
        CpuPolicy::Preset(id) => presets.cpu.contains_key(id),
        CpuPolicy::Inline(settings) => settings.valid(),
        CpuPolicy::Inherit => allow_inherit,
        CpuPolicy::Stock | CpuPolicy::Preserve | CpuPolicy::Unmanaged => true,
    };
    let cooling_ok = match &layer.cooling {
        CoolingPolicy::Preset(id) => presets.cooling.contains_key(id),
        CoolingPolicy::Inline(preset) => preset.valid(),
        CoolingPolicy::Inherit => allow_inherit,
        CoolingPolicy::Factory | CoolingPolicy::Preserve | CoolingPolicy::Unmanaged => true,
    };
    let gpu_ok = match &layer.gpu {
        GpuPolicy::Preset(id) => presets.gpu.contains_key(id),
        GpuPolicy::Inherit => allow_inherit,
        GpuPolicy::Stock | GpuPolicy::Preserve | GpuPolicy::Unmanaged => true,
    };
    let display_ok = match layer.display_hz {
        Control::Set(hz) => matches!(hz, 60 | 165),
        Control::Inherit => allow_inherit,
        Control::Stock | Control::Preserve | Control::Unmanaged => true,
    };
    platform_ok && cpu_ok && cooling_ok && gpu_ok && display_ok
}

fn layer_uses_preset(layer: &Layer, domain: Domain, id: &str) -> bool {
    match domain {
        Domain::Cpu => matches!(&layer.cpu, CpuPolicy::Preset(name) if name == id),
        Domain::Cooling => matches!(&layer.cooling, CoolingPolicy::Preset(name) if name == id),
        Domain::Gpu => matches!(&layer.gpu, GpuPolicy::Preset(name) if name == id),
        Domain::Platform | Domain::Display => false,
    }
}

fn cpu_preset(
    sustained_power_w: u16,
    slow_ppt_w: u16,
    fast_ppt_w: u16,
    temperature_limit_c: u8,
    boost: bool,
    epp: Epp,
) -> CpuSettings {
    CpuSettings {
        sustained_power_w,
        slow_ppt_w,
        fast_ppt_w,
        temperature_limit_c,
        curve_optimizer_steps: 0,
        boost,
        epp,
    }
}

fn template_workload(
    name: &str,
    description: &str,
    platform: PlatformProfile,
    cpu: CpuSettings,
    custom_fan: bool,
) -> Workload {
    let cooling = if custom_fan {
        CoolingPolicy::Preset("turbo_rust".to_owned())
    } else {
        CoolingPolicy::Factory
    };
    let mut required = vec![Domain::Platform, Domain::Cpu];
    if custom_fan || cpu.demands_cooling() {
        required.push(Domain::Cooling);
    }
    Workload {
        name: name.to_owned(),
        description: description.to_owned(),
        base: Layer {
            dynamic_boost_trial: None,
            platform: Control::Set(platform),
            cpu: CpuPolicy::Inline(cpu),
            cooling,
            gpu: GpuPolicy::Preserve,
            display_hz: Control::Preserve,
        },
        variants: BTreeMap::new(),
        required,
    }
}

impl PolicyStore {
    #[must_use]
    pub fn templates() -> BTreeMap<String, Workload> {
        [
            (
                "silent",
                "Silent",
                "Low noise and consumption",
                PlatformProfile::Quiet,
                cpu_preset(15, 15, 15, 75, false, Epp::Power),
                false,
            ),
            (
                "balanced",
                "Balanced",
                "General desktop use",
                PlatformProfile::Balanced,
                CpuSettings::default(),
                false,
            ),
            (
                "compile",
                "Compile",
                "Sustained CPU-intensive builds",
                PlatformProfile::Balanced,
                cpu_preset(20, 20, 20, 85, true, Epp::BalancePower),
                false,
            ),
            (
                "gaming",
                "Gaming",
                "GPU-heavy interactive workloads",
                PlatformProfile::Performance,
                cpu_preset(25, 25, 30, 85, false, Epp::BalancePerformance),
                true,
            ),
            (
                "render",
                "Render",
                "Sustained rendering workloads",
                PlatformProfile::Performance,
                cpu_preset(35, 35, 40, 90, true, Epp::Performance),
                true,
            ),
            (
                "ai",
                "AI",
                "GPU compute and inference",
                PlatformProfile::Performance,
                cpu_preset(15, 15, 20, 80, false, Epp::BalancePower),
                true,
            ),
        ]
        .into_iter()
        .map(|(id, name, desc, platform, cpu, custom_fan)| {
            (
                id.to_owned(),
                template_workload(name, desc, platform, cpu, custom_fan),
            )
        })
        .collect()
    }

    #[must_use]
    pub fn valid_workload(&self, workload: &Workload) -> bool {
        valid_text(&workload.name, 60, false)
            && valid_text(&workload.description, 240, true)
            && valid_layer(&workload.base, &self.presets, false)
            && workload
                .variants
                .values()
                .all(|layer| valid_layer(layer, &self.presets, true))
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.version == POLICY_VERSION
            && self.permissions.valid()
            && crate::automation::valid_rules(&self.rules, self)
            && self.workloads.len() <= MAX_WORKLOADS
            && self.presets.lighting.len() <= MAX_PRESETS
            && self.presets.lighting.keys().all(|id| valid_preset_id(id))
            && self.presets.cpu.len() <= MAX_PRESETS
            && self.presets.cooling.len() <= MAX_PRESETS
            && self.presets.gpu.len() <= MAX_PRESETS
            && self
                .presets
                .cpu
                .iter()
                .all(|(id, cpu)| valid_preset_id(id) && cpu.valid())
            && self
                .presets
                .cooling
                .iter()
                .all(|(id, cooling)| valid_preset_id(id) && cooling.valid())
            && self
                .presets
                .gpu
                .iter()
                .all(|(id, profile)| valid_preset_id(id) && valid_gpu_profile(profile))
            && self
                .workloads
                .iter()
                .all(|(id, workload)| valid_id(id) && self.valid_workload(workload))
            && self
                .source_defaults
                .values()
                .all(|id| self.workloads.contains_key(id))
    }

    #[must_use]
    pub fn shared_preset_users(&self, domain: Domain, preset_id: &str) -> Vec<String> {
        self.workloads
            .iter()
            .filter(|(_, workload)| {
                layer_uses_preset(&workload.base, domain, preset_id)
                    || workload
                        .variants
                        .values()
                        .any(|layer| layer_uses_preset(layer, domain, preset_id))
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    #[must_use]
    pub fn export_workload(&self, id: &str) -> Option<PolicyExport> {
        let workload = self.workloads.get(id)?.clone();
        let mut presets = Presets::default();
        for layer in std::iter::once(&workload.base).chain(workload.variants.values()) {
            if let CpuPolicy::Preset(name) = &layer.cpu
                && let Some(cpu) = self.presets.cpu.get(name)
            {
                presets.cpu.insert(name.clone(), *cpu);
            }
            if let CoolingPolicy::Preset(name) = &layer.cooling
                && let Some(cooling) = self.presets.cooling.get(name)
            {
                presets.cooling.insert(name.clone(), *cooling);
            }
            if let GpuPolicy::Preset(name) = &layer.gpu
                && let Some(gpu) = self.presets.gpu.get(name)
            {
                presets.gpu.insert(name.clone(), gpu.clone());
            }
        }
        Some(PolicyExport {
            schema: "tuf-control.workload-export".to_owned(),
            version: POLICY_VERSION,
            workloads: BTreeMap::from([(id.to_owned(), workload)]),
            presets,
        })
    }
}

impl Default for PolicyStore {
    fn default() -> Self {
        Self {
            version: POLICY_VERSION,
            revision: 0,
            workloads: Self::templates(),
            presets: Presets {
                lighting: BTreeMap::new(),
                cpu: BTreeMap::new(),
                cooling: BTreeMap::from([("turbo_rust".to_owned(), CoolingPreset::default())]),
                gpu: BTreeMap::new(),
            },
            rules: Vec::new(),
            source_defaults: BTreeMap::from([
                (PowerSource::Battery, "silent".to_owned()),
                (PowerSource::UsbC, "balanced".to_owned()),
                (PowerSource::Ac, "balanced".to_owned()),
            ]),
            permissions: Permissions::default(),
        }
    }
}

#[cfg(test)]
mod tests;
