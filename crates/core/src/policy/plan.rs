use super::{
    Control, CoolingPolicy, CoolingPreset, CpuPolicy, CpuSettings, Domain, GpuPolicy, Layer,
    PlatformProfile, PolicyStore, PowerSource, Workload,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Owned,
    Unmanaged,
    Shared,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub supported_hardware: bool,
    pub platform: Access,
    pub cooling: Access,
    pub cpu: Access,
    pub gpu: Access,
    pub display: Access,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            supported_hardware: false,
            platform: Access::Unmanaged,
            cooling: Access::Unmanaged,
            cpu: Access::Unmanaged,
            gpu: Access::Unmanaged,
            display: Access::Unmanaged,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "value", rename_all = "snake_case")]
pub enum Resolved<T> {
    Set(T),
    Stock,
    Preserve,
    Unmanaged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "value", rename_all = "snake_case")]
pub enum ResolvedCooling {
    Factory,
    Custom {
        preset_id: Option<String>,
        curves: CoolingPreset,
    },
    Preserve,
    Unmanaged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedWorkload {
    pub workload_id: String,
    pub workload_name: String,
    pub source: PowerSource,
    pub store_revision: u64,
    pub platform: Resolved<PlatformProfile>,
    pub cpu: Resolved<CpuSettings>,
    pub cooling: ResolvedCooling,
    pub gpu: Resolved<String>,
    #[serde(default)]
    pub dynamic_boost_trial: bool,
    pub display_hz: Resolved<u16>,
    pub required: Vec<Domain>,
    pub carryover_warnings: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "reason", rename_all = "snake_case")]
pub enum StepStatus {
    Ready,
    Blocked(String),
    Unchanged,
    OptionalUnavailable(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStep {
    pub domain: String,
    pub action: String,
    pub required: bool,
    pub rollback_boundary: String,
    pub status: StepStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionPlan {
    pub workload_id: String,
    pub source: PowerSource,
    pub executable: bool,
    pub snapshot: ResolvedWorkload,
    pub steps: Vec<PlanStep>,
    pub blockers: Vec<String>,
    pub unchanged: Vec<String>,
    pub optional_unavailable: Vec<String>,
}

struct PlanBuilder {
    steps: Vec<PlanStep>,
    blockers: Vec<String>,
    unchanged: Vec<String>,
    optional_unavailable: Vec<String>,
}

impl PlanBuilder {
    fn new(source: PowerSource, supported_hardware: bool) -> Self {
        let mut blockers = Vec::new();
        let preflight = if supported_hardware {
            StepStatus::Ready
        } else {
            let reason = "hardware identity not confirmed for FA507UI / 8945H".to_owned();
            blockers.push(reason.clone());
            StepStatus::Blocked(reason)
        };
        let steps = vec![
            PlanStep {
                domain: "preflight".to_owned(),
                action: format!(
                    "Confirm supported hardware and {} power source",
                    source.as_str()
                ),
                required: true,
                rollback_boundary: "none".to_owned(),
                status: preflight,
            },
            PlanStep {
                domain: "snapshot".to_owned(),
                action: "Capture recoverable current hardware state before writes".to_owned(),
                required: true,
                rollback_boundary: "journal".to_owned(),
                status: StepStatus::Ready,
            },
        ];
        Self {
            steps,
            blockers,
            unchanged: Vec::new(),
            optional_unavailable: Vec::new(),
        }
    }

    fn push(
        &mut self,
        domain: &str,
        action: Option<String>,
        required: bool,
        access: Access,
        rollback: &str,
    ) {
        let Some(action) = action else {
            self.unchanged.push(domain.to_owned());
            self.steps.push(PlanStep {
                domain: domain.to_owned(),
                action: "Leave unchanged".to_owned(),
                required: false,
                rollback_boundary: "none".to_owned(),
                status: StepStatus::Unchanged,
            });
            return;
        };
        let status = match access {
            Access::Owned => StepStatus::Ready,
            other => {
                let label = match other {
                    Access::Unmanaged => "unmanaged in current deployment",
                    Access::Shared => "shared with another writer",
                    Access::Unavailable => "backend unavailable",
                    Access::Owned => "owned",
                };
                let message = format!("{domain}: {label}");
                if required {
                    self.blockers.push(message.clone());
                    StepStatus::Blocked(message)
                } else {
                    self.optional_unavailable.push(message.clone());
                    StepStatus::OptionalUnavailable(message)
                }
            }
        };
        self.steps.push(PlanStep {
            domain: domain.to_owned(),
            action,
            required,
            rollback_boundary: rollback.to_owned(),
            status,
        });
    }
}

fn resolve_control<T: Copy>(base: &Control<T>, variant: Option<&Control<T>>) -> Resolved<T> {
    let effective = match variant {
        Some(Control::Inherit) | None => base,
        Some(other) => other,
    };
    match effective {
        Control::Set(value) => Resolved::Set(*value),
        Control::Stock => Resolved::Stock,
        Control::Preserve | Control::Inherit => Resolved::Preserve,
        Control::Unmanaged => Resolved::Unmanaged,
    }
}

fn resolve_cpu(
    store: &PolicyStore,
    layer: &Layer,
    variant: Option<&Layer>,
    platform: &Resolved<PlatformProfile>,
    automatic: bool,
    warnings: &mut Vec<String>,
) -> Result<Resolved<CpuSettings>, String> {
    let effective = match variant.map(|v| &v.cpu) {
        Some(CpuPolicy::Inherit) | None => &layer.cpu,
        Some(other) => other,
    };
    let mut settings = match effective {
        CpuPolicy::Preset(id) => *store
            .presets
            .cpu
            .get(id)
            .ok_or_else(|| format!("missing CPU preset '{id}'"))?,
        CpuPolicy::Inline(cpu) => *cpu,
        CpuPolicy::Stock => return Ok(Resolved::Stock),
        CpuPolicy::Preserve | CpuPolicy::Inherit => return Ok(Resolved::Preserve),
        CpuPolicy::Unmanaged => return Ok(Resolved::Unmanaged),
    };
    if !settings.valid() {
        return Err("CPU settings out of validated bounds".to_owned());
    }
    let platform_value = match platform {
        Resolved::Set(profile) => Some(*profile),
        _ => None,
    };
    settings.epp = settings.epp.resolved_for(platform_value);
    if settings.curve_optimizer_steps < 0 {
        let allowed = store.permissions.allow_undervolt
            && (!automatic || store.permissions.allow_auto_undervolt);
        if !allowed {
            warnings.push(format!(
                "Curve Optimizer request ({}) clamped to 0 because experimental authorization is locked.",
                settings.curve_optimizer_steps
            ));
            settings.curve_optimizer_steps = 0;
        }
    }
    Ok(Resolved::Set(settings))
}

fn resolve_cooling(
    store: &PolicyStore,
    layer: &Layer,
    variant: Option<&Layer>,
) -> Result<ResolvedCooling, String> {
    let effective = match variant.map(|v| &v.cooling) {
        Some(CoolingPolicy::Inherit) | None => &layer.cooling,
        Some(other) => other,
    };
    match effective {
        CoolingPolicy::Factory => Ok(ResolvedCooling::Factory),
        CoolingPolicy::Preset(id) => {
            let curves = *store
                .presets
                .cooling
                .get(id)
                .ok_or_else(|| format!("missing cooling preset '{id}'"))?;
            if !curves.valid() {
                return Err(format!("invalid cooling preset '{id}'"));
            }
            Ok(ResolvedCooling::Custom {
                preset_id: Some(id.clone()),
                curves,
            })
        }
        CoolingPolicy::Inline(curves) => {
            if !curves.valid() {
                return Err("invalid inline cooling curves".to_owned());
            }
            Ok(ResolvedCooling::Custom {
                preset_id: None,
                curves: *curves,
            })
        }
        CoolingPolicy::Preserve | CoolingPolicy::Inherit => Ok(ResolvedCooling::Preserve),
        CoolingPolicy::Unmanaged => Ok(ResolvedCooling::Unmanaged),
    }
}

fn resolve_gpu(
    store: &PolicyStore,
    layer: &Layer,
    variant: Option<&Layer>,
) -> Result<Resolved<String>, String> {
    let effective = match variant.map(|v| &v.gpu) {
        Some(GpuPolicy::Inherit) | None => &layer.gpu,
        Some(other) => other,
    };
    match effective {
        GpuPolicy::Preset(id) => {
            let profile = store
                .presets
                .gpu
                .get(id)
                .ok_or_else(|| format!("missing GPU preset '{id}'"))?;
            Ok(Resolved::Set(profile.clone()))
        }
        GpuPolicy::Stock => Ok(Resolved::Stock),
        GpuPolicy::Preserve | GpuPolicy::Inherit => Ok(Resolved::Preserve),
        GpuPolicy::Unmanaged => Ok(Resolved::Unmanaged),
    }
}

fn domain_actions(snapshot: &ResolvedWorkload) -> [Option<String>; 5] {
    let platform = match snapshot.platform {
        Resolved::Set(p) => Some(format!("Set platform profile to {p:?}")),
        Resolved::Stock => Some("Restore firmware default platform profile".to_owned()),
        Resolved::Preserve | Resolved::Unmanaged => None,
    };
    let cooling = match &snapshot.cooling {
        ResolvedCooling::Factory => Some("Release custom curves to factory cooling".to_owned()),
        ResolvedCooling::Custom { preset_id, .. } => Some(match preset_id {
            Some(name) => format!("Apply and verify CPU/GPU fan curves from preset '{name}'"),
            None => "Apply and verify inline CPU/GPU fan curves".to_owned(),
        }),
        ResolvedCooling::Preserve | ResolvedCooling::Unmanaged => None,
    };
    let cpu = match snapshot.cpu {
        Resolved::Set(s) => Some(format!(
            "Apply CPU limits {}/{}/{} W, {} C, CO {}, boost {}, EPP {:?}",
            s.sustained_power_w,
            s.slow_ppt_w,
            s.fast_ppt_w,
            s.temperature_limit_c,
            s.curve_optimizer_steps,
            s.boost,
            s.epp
        )),
        Resolved::Stock => Some("Restore stock CPU policy".to_owned()),
        Resolved::Preserve | Resolved::Unmanaged => None,
    };
    let gpu = match &snapshot.gpu {
        Resolved::Set(profile) => Some(format!("Apply GPU profile '{profile}'")),
        Resolved::Stock => Some("Restore stock GPU tuning".to_owned()),
        Resolved::Preserve | Resolved::Unmanaged => None,
    };
    let display = match snapshot.display_hz {
        Resolved::Set(hz) => Some(format!("Request {hz} Hz via unprivileged session agent")),
        Resolved::Stock => Some("Restore default display refresh rate".to_owned()),
        Resolved::Preserve | Resolved::Unmanaged => None,
    };
    [platform, cooling, cpu, gpu, display]
}

impl PolicyStore {
    #[doc = include_str!("../../docs/plan.md")]
    pub fn resolve_workload(
        &self,
        id: &str,
        workload: &Workload,
        source: PowerSource,
        automatic: bool,
    ) -> Result<ResolvedWorkload, String> {
        if !self.valid_workload(workload) {
            return Err(format!("workload '{id}' failed validation"));
        }
        let variant = workload.variants.get(&source);
        let platform = resolve_control(&workload.base.platform, variant.map(|v| &v.platform));
        let mut warnings = Vec::new();
        let cpu = resolve_cpu(
            self,
            &workload.base,
            variant,
            &platform,
            automatic,
            &mut warnings,
        )?;
        let cooling = resolve_cooling(self, &workload.base, variant)?;
        let gpu = resolve_gpu(self, &workload.base, variant)?;
        let dynamic_boost_trial = variant
            .and_then(|v| v.dynamic_boost_trial)
            .or(workload.base.dynamic_boost_trial)
            .unwrap_or(false);
        if dynamic_boost_trial {
            warnings.push(
                "Dynamic Boost is an explicit AC-only trial, never started by workload execution"
                    .into(),
            );
        }
        let display_hz = resolve_control(&workload.base.display_hz, variant.map(|v| &v.display_hz));
        let mut required: BTreeSet<Domain> = workload.required.iter().copied().collect();
        if matches!(cooling, ResolvedCooling::Custom { .. })
            || matches!(cpu, Resolved::Set(s) if s.demands_cooling())
        {
            required.insert(Domain::Cooling);
        }
        let mut carryover_warnings = Vec::new();
        for (name, preserved) in [
            ("platform", matches!(platform, Resolved::Preserve)),
            ("cpu", matches!(cpu, Resolved::Preserve)),
            ("cooling", matches!(cooling, ResolvedCooling::Preserve)),
            ("gpu", matches!(gpu, Resolved::Preserve)),
            ("display", matches!(display_hz, Resolved::Preserve)),
        ] {
            if preserved {
                carryover_warnings.push(format!(
                    "{name} is set to Preserve and may retain previous hardware tuning."
                ));
            }
        }
        Ok(ResolvedWorkload {
            workload_id: id.to_owned(),
            workload_name: workload.name.clone(),
            source,
            store_revision: self.revision,
            platform,
            cpu,
            cooling,
            gpu,
            dynamic_boost_trial,
            display_hz,
            required: required.into_iter().collect(),
            carryover_warnings,
            warnings,
        })
    }

    #[doc = include_str!("../../docs/plan.md")]
    pub fn plan_workload(
        &self,
        id: &str,
        draft: Option<&Workload>,
        source: PowerSource,
        automatic: bool,
        caps: Capabilities,
    ) -> Result<ExecutionPlan, String> {
        let workload = match draft {
            Some(w) => w,
            None => self
                .workloads
                .get(id)
                .ok_or_else(|| format!("unknown workload '{id}'"))?,
        };
        let snapshot = self.resolve_workload(id, workload, source, automatic)?;
        let [platform, cooling, cpu, gpu, display] = domain_actions(&snapshot);
        let mut builder = PlanBuilder::new(source, caps.supported_hardware);
        if snapshot.dynamic_boost_trial {
            builder.push(
                "dynamic_boost",
                Some("Manual NVIDIA service trial only".into()),
                true,
                Access::Unavailable,
                "stop only the owned trial and verify baseline",
            );
        }
        let needs_pair = platform.is_some() || snapshot.required.contains(&Domain::Cooling);
        if needs_pair && cooling.is_none() {
            builder.blockers.push("cooling: explicit factory or custom cooling required before platform or dependent power changes".to_owned());
        }
        if let ResolvedCooling::Custom { curves, .. } = snapshot.cooling
            && [curves.cpu, curves.gpu]
                .iter()
                .any(|fan| fan.duty_percent[0] == 0)
        {
            builder
                .blockers
                .push("cooling: custom zero duty is not supported".to_owned());
        }
        let req = |domain: Domain| snapshot.required.contains(&domain);
        builder.push(
            "platform",
            platform,
            req(Domain::Platform),
            caps.platform,
            "restore previous platform profile",
        );
        builder.push(
            "cooling",
            cooling,
            needs_pair,
            caps.cooling,
            "restore previous curves or release to factory",
        );
        builder.push(
            "cpu",
            cpu,
            req(Domain::Cpu),
            caps.cpu,
            "disable boost, request CO zero; previous limits require explicit verified restore",
        );
        builder.push(
            "gpu",
            gpu,
            req(Domain::Gpu),
            caps.gpu,
            "restore previous GPU profile",
        );
        builder.push(
            "display",
            display,
            req(Domain::Display),
            caps.display,
            "restore previous output mode",
        );
        builder.steps.push(PlanStep {
            domain: "verify".to_owned(),
            action: "Read back verified state independently of requests".to_owned(),
            required: true,
            rollback_boundary: "rollback or conservative recovery".to_owned(),
            status: StepStatus::Ready,
        });
        Ok(ExecutionPlan {
            workload_id: id.to_owned(),
            source,
            executable: builder.blockers.is_empty(),
            snapshot,
            steps: builder.steps,
            blockers: builder.blockers,
            unchanged: builder.unchanged,
            optional_unavailable: builder.optional_unavailable,
        })
    }
}

impl ResolvedWorkload {
    #[must_use]
    pub fn outdated(&self, store: &PolicyStore, automatic: bool) -> bool {
        let Some(workload) = store.workloads.get(&self.workload_id) else {
            return true;
        };
        let Ok(fresh) = store.resolve_workload(&self.workload_id, workload, self.source, automatic)
        else {
            return true;
        };
        self.workload_name != fresh.workload_name
            || self.platform != fresh.platform
            || self.cpu != fresh.cpu
            || self.cooling != fresh.cooling
            || self.gpu != fresh.gpu
            || self.dynamic_boost_trial != fresh.dynamic_boost_trial
            || self.display_hz != fresh.display_hz
            || self.required != fresh.required
    }
}
