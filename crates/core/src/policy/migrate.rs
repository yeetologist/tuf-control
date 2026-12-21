use super::{
    Control, CoolingCurve, CoolingPolicy, CoolingPreset, CpuPolicy, CpuSettings, Domain, Epp,
    GpuPolicy, Layer, POLICY_VERSION, Permissions, PlatformProfile, PolicyStore, PowerSource,
    Presets, Workload,
};
use crate::{Config, Profile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationReport {
    pub store: PolicyStore,
    pub source_version: u8,
    pub warnings: Vec<String>,
}

fn convert_cpu(limits: crate::Limits, epp: &str) -> Result<CpuSettings, String> {
    let [sustained, slow, fast, temperature, co, boost] = limits.0;
    let settings = CpuSettings {
        sustained_power_w: u16::try_from(sustained)
            .map_err(|_| "invalid sustained power".to_owned())?,
        slow_ppt_w: u16::try_from(slow).map_err(|_| "invalid slow PPT".to_owned())?,
        fast_ppt_w: u16::try_from(fast).map_err(|_| "invalid fast PPT".to_owned())?,
        temperature_limit_c: u8::try_from(temperature)
            .map_err(|_| "invalid temperature limit".to_owned())?,
        curve_optimizer_steps: i8::try_from(co)
            .map_err(|_| "invalid Curve Optimizer offset".to_owned())?,
        boost: boost == 1,
        epp: Epp::parse(epp).ok_or_else(|| format!("unknown EPP: {epp}"))?,
    };
    if !settings.valid() {
        return Err("CPU limits out of range".to_owned());
    }
    Ok(settings)
}

fn convert_profile(
    id: &str,
    profile: &Profile,
    presets: &mut Presets,
    warnings: &mut Vec<String>,
) -> Result<Workload, String> {
    let platform = PlatformProfile::parse(&profile.mode)
        .ok_or_else(|| format!("unknown platform profile: {}", profile.mode))?;
    let cpu = convert_cpu(profile.cpu, &profile.epp)?;
    if cpu.curve_optimizer_steps < 0 {
        warnings.push(format!(
            "Workload '{id}' retains a {} Curve Optimizer request as saved data only; it will remain clamped to 0 until re-authorized.",
            cpu.curve_optimizer_steps
        ));
    }
    let cooling = match profile.fan.as_str() {
        "factory" => CoolingPolicy::Factory,
        "unchanged" => CoolingPolicy::Preserve,
        other => CoolingPolicy::Preset(other.to_owned()),
    };
    let gpu = match &profile.gpu {
        Some(name) => {
            presets.gpu.insert(name.clone(), name.clone());
            GpuPolicy::Preset(name.clone())
        }
        None => GpuPolicy::Preserve,
    };
    let mut required = vec![Domain::Platform, Domain::Cpu];
    if matches!(cooling, CoolingPolicy::Preset(_)) || cpu.demands_cooling() {
        required.push(Domain::Cooling);
    }
    if matches!(gpu, GpuPolicy::Preset(_)) {
        required.push(Domain::Gpu);
    }
    Ok(Workload {
        name: profile.name.clone(),
        description: String::new(),
        base: Layer {
            dynamic_boost_trial: None,
            platform: Control::Set(platform),
            cpu: CpuPolicy::Inline(cpu),
            cooling,
            gpu,
            display_hz: profile.hz.map_or(Control::Preserve, Control::Set),
        },
        variants: BTreeMap::new(),
        required,
    })
}

#[doc = include_str!("../../docs/migrate.md")]
pub fn migrate_legacy(legacy: &Config) -> Result<MigrationReport, String> {
    if !legacy.valid() {
        return Err("legacy v1 configuration failed validation".to_owned());
    }
    let mut warnings = Vec::new();
    if legacy.automatic {
        warnings.push(
            "Automatic switching was disabled during migration; re-enable explicitly after review."
                .to_owned(),
        );
    }
    if legacy.allow_co || legacy.restore_co {
        warnings.push("Experimental Curve Optimizer permissions were locked during migration; renew opt-in before applying negative offsets.".to_owned());
    }
    let mut presets = Presets::default();
    for (id, fan) in &legacy.fans {
        presets.cooling.insert(
            id.clone(),
            CoolingPreset {
                cpu: CoolingCurve {
                    temp_c: fan.temp,
                    duty_percent: fan.cpu,
                },
                gpu: CoolingCurve {
                    temp_c: fan.temp,
                    duty_percent: fan.gpu,
                },
            },
        );
    }
    let mut workloads = BTreeMap::new();
    for (id, profile) in &legacy.profiles {
        workloads.insert(
            id.clone(),
            convert_profile(id, profile, &mut presets, &mut warnings)?,
        );
    }
    let source_defaults = BTreeMap::from([
        (PowerSource::Battery, legacy.mapping[0].clone()),
        (PowerSource::UsbC, legacy.mapping[1].clone()),
        (PowerSource::Ac, legacy.mapping[2].clone()),
    ]);
    let store = PolicyStore {
        version: POLICY_VERSION,
        revision: 0,
        workloads,
        presets,
        source_defaults,
        rules: Vec::new(),
        permissions: Permissions::default(),
    };
    if !store.valid() {
        return Err("migrated policy failed validation".to_owned());
    }
    Ok(MigrationReport {
        store,
        source_version: legacy.version,
        warnings,
    })
}

#[doc = include_str!("../../docs/migrate.md")]
pub fn sanitize_import(mut incoming: PolicyStore) -> Result<MigrationReport, String> {
    let mut warnings = Vec::new();
    if incoming.permissions.automatic_switching {
        warnings.push(
            "Imported automatic switching was disabled; enable explicitly after review.".to_owned(),
        );
    }
    if incoming.permissions.allow_undervolt || incoming.permissions.allow_auto_undervolt {
        warnings.push("Imported experimental undervolt permissions were locked; renew opt-in before applying negative offsets.".to_owned());
    }
    incoming.permissions = Permissions::default();
    incoming.revision = 0;
    if !incoming.valid() {
        return Err("imported policy failed validation".to_owned());
    }
    Ok(MigrationReport {
        store: incoming,
        source_version: POLICY_VERSION,
        warnings,
    })
}
