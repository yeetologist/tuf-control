mod endpoint;
use endpoint::Endpoint;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Error, Result},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};
use tuf_core::vf::review::{Evidence, Exposure, Limits};
use tuf_hardware::graphics::lact_identity;
use tuf_protocol::session::{receive, send};
use zbus::blocking::Connection;

fn summary(data: &Value) -> Option<Value> {
    if !data["watcher_state"].is_null()
        || data.as_object()?.keys().any(|key| {
            !matches!(
                key.as_str(),
                "profiles" | "current_profile" | "profile_hooks" | "auto_switch" | "watcher_state"
            )
        })
    {
        return None;
    }
    let profiles = data.get("profiles")?.as_object()?;
    let selected = data.get("current_profile")?;
    let hooks = data.get("profile_hooks")?.as_object()?;
    if profiles.len() > 128
        || hooks.len() != profiles.len()
        || (!selected.is_null() && !profiles.contains_key(selected.as_str()?))
    {
        return None;
    }
    let mut hooked = Vec::new();
    for name in profiles.keys() {
        if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
            return None;
        }
        if !hooks.get(name)?.as_object()?.is_empty() {
            hooked.push(name);
        }
    }
    Some(
        json!({"names":profiles.keys().collect::<Vec<_>>(),"selected":selected,"auto_switch":data["auto_switch"].as_bool()?,"with_hooks":hooked}),
    )
}

fn ask(socket: &mut UnixStream, request: &Value) -> Result<Value> {
    send(socket, request)?;
    let mut reply: Value = receive(socket, Duration::from_millis(500))?;
    if reply["status"] != "ok" || reply.get("data").is_none() {
        return Err(Error::other("LACT could not provide the requested data"));
    }
    Ok(reply["data"].take())
}

fn metadata(socket: &mut UnixStream) -> Result<Value> {
    ask(
        socket,
        &json!({"command":"list_profiles","args":{"include_state":false}}),
    )
}

pub(super) struct Session {
    endpoint: Endpoint,
    socket: UnixStream,
    metadata: Value,
    pub profiles: Value,
}

impl Session {
    pub(super) fn open(c: &Connection, private: bool) -> Option<Self> {
        let endpoint = Endpoint::read(c, private)?;
        let mut socket = endpoint.connect(c)?;
        let metadata = metadata(&mut socket).ok()?;
        let profiles = summary(&metadata)?;
        endpoint.stable(c).then_some(Self {
            endpoint,
            socket,
            metadata,
            profiles,
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LactPoint {
    index: u8,
    voltage: u16,
    freq: u16,
    base_voltage: u16,
    base_freq: u16,
    freq_offset: i32,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LactSetting {
    voltage: Option<u16>,
    clockspeed_offset: i32,
}

impl From<LactPoint> for tuf_core::vf::Point {
    fn from(p: LactPoint) -> Self {
        Self {
            index: p.index,
            voltage_mv: p.voltage,
            frequency_mhz: p.freq,
            base_voltage_mv: p.base_voltage,
            base_frequency_mhz: p.base_freq,
            offset_mhz: p.freq_offset,
        }
    }
}

fn p0(table: &Value) -> Option<Limits> {
    let offsets = table["gpu_offsets"].as_object()?.get("0")?;
    let min = offsets.get("min")?.as_i64()?;
    let max = offsets.get("max")?.as_i64()?;
    if min != i64::from(i32::try_from(min).ok()?) || max != i64::from(i32::try_from(max).ok()?) {
        return None;
    }
    let limits = Limits {
        min_mhz: i32::try_from(min).ok()?,
        max_mhz: i32::try_from(max).ok()?,
    };
    limits.valid().then_some(limits)
}

fn evidence(config: &Value, table: &Value, profiles: &Value, services: &Value) -> Evidence {
    let mut exposures = BTreeSet::new();
    if let Some(obj) = config.as_object() {
        for (name, value) in obj {
            let exposure = match name.as_str() {
                "nvidia_gpu_vf_curve" => continue,
                "fan_control_enabled" if value == false => continue,
                "fan_control_enabled" | "fan_control_settings" => Exposure::Fans,
                "power_cap" => Exposure::PowerCap,
                "power_mizer_mode" => Exposure::PowerMizer,
                "min_core_clock" | "max_core_clock" | "min_memory_clock" | "max_memory_clock" => {
                    Exposure::ClockLocks
                }
                "gpu_clock_offsets" => Exposure::CoreOffsets,
                "mem_clock_offsets" => Exposure::MemoryOffsets,
                "voltage_boost" => Exposure::VoltageBoost,
                "nvidia_thermal_options" => Exposure::ThermalTarget,
                _ => Exposure::OtherSettings,
            };
            exposures.insert(exposure);
        }
    } else {
        exposures.insert(Exposure::NoGpuConfig);
    }
    if profiles["auto_switch"] == true {
        exposures.insert(Exposure::AutomaticProfiles);
    }
    if profiles["with_hooks"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
    {
        exposures.insert(Exposure::ProfileHooks);
    }
    for (key, state) in services.as_object().into_iter().flatten() {
        if matches!(state.as_str(), Some("inactive" | "not_loaded")) {
            continue;
        }
        let exposure = match key.as_str() {
            "nvidia-powerd.service" => Exposure::NvidiaPowerd,
            "asusd.service" | "asus-shutdown.service" => Exposure::AsusServices,
            key if key.starts_with("tuf-powerd@") => Exposure::TrialService,
            _ => continue,
        };
        exposures.insert(exposure);
    }
    Evidence {
        graphics_p0: p0(table),
        exposures,
    }
}

fn compare(config: &Value, clocks: &Value) -> Result<Value> {
    let table = &clocks["table"];
    if table["type"] != "nvidia"
        || !(config.is_null() || config.is_object())
        || !table["value"].is_object()
    {
        return Err(Error::other("unexpected LACT device response"));
    }
    let points = table["value"]
        .get("gpu_vf_curve")
        .filter(|value| value.is_array())
        .ok_or_else(|| Error::other("LACT V/F readback unavailable"))?;
    let reported: Vec<LactPoint> = serde_json::from_value(points.clone())
        .map_err(|_| Error::other("invalid LACT V/F readback"))?;
    let mut configured = BTreeMap::new();
    if let Some(curve) = config.get("nvidia_gpu_vf_curve") {
        let invalid = || Error::other("invalid LACT V/F configuration");
        for (key, point) in curve.as_object().ok_or_else(invalid)? {
            let index = key.parse::<u8>().map_err(|_| invalid())?;
            if index == u8::MAX {
                return Err(invalid());
            }
            if index.to_string() != *key {
                return Err(invalid());
            }
            let setting: LactSetting =
                serde_json::from_value(point.clone()).map_err(|_| invalid())?;
            if setting.voltage.is_some_and(|mv| mv == 0) {
                return Err(invalid());
            }
            configured.insert(
                index,
                tuf_core::vf::Setting {
                    voltage_mv: setting.voltage,
                    offset_mhz: setting.clockspeed_offset,
                },
            );
        }
    }
    if reported.iter().any(|p| p.index == u8::MAX) {
        return Err(Error::other("unsupported LACT V/F point index"));
    }
    let rows = tuf_core::vf::compare(reported.into_iter().map(Into::into).collect(), configured)
        .ok_or_else(|| Error::other("empty or inconsistent LACT V/F readback"))?;
    Ok(
        json!({"points":rows,"config_present":config.is_object(),"source":"LACT 0.10.1","writable":false}),
    )
}

impl Session {
    pub(super) fn curve(
        &mut self,
        c: &Connection,
        sys: &Path,
        address: &str,
        services: &Value,
        audit: Option<&Path>,
    ) -> Result<Value> {
        let identity = lact_identity(sys)?;
        if !identity.0.ends_with(&format!("-{address}")) {
            return Err(Error::other("NVIDIA adapter changed"));
        }
        let socket = &mut self.socket;
        if ask(socket, &json!({"command":"system_info"}))?["version"] != "0.10.1" {
            return Err(Error::other("requires LACT 0.10.1"));
        }
        let stable = |socket: &mut UnixStream| -> Result<()> {
            if metadata(socket)? != self.metadata
                || !self.endpoint.stable(c)
                || lact_identity(sys)? != identity
            {
                return Err(Error::other("LACT profile, endpoint or adapter changed"));
            }
            Ok(())
        };
        let config = json!({"command":"get_gpu_config","args":{"id":identity.0}});
        let before = ask(socket, &config)?;
        stable(socket)?;
        let request = json!({"command":"device_clocks_info","args":{"id":identity.0}});
        let clocks = ask(socket, &request)?;
        let mut result = compare(&before, &clocks)?;
        let table = &clocks["table"]["value"];
        result["evidence"] = json!(evidence(&before, table, &self.profiles, services));
        if let Some(path) = audit {
            stable(socket)?;
            if !self.endpoint.private {
                return Err(Error::other("private LACT session required"));
            }
            let data = super::graphics::audit_sample(path, address)?;
            stable(socket)?;
            if ask(socket, &request)?["table"] != clocks["table"] {
                return Err(Error::other("LACT clocks changed during audit"));
            }
            result["audit"] = tuf_core::vf::audit::coverage(&before, table, &data["settings"]);
            result["audit"]["private_transport"] = json!(true);
        }
        if ask(socket, &config)? != before {
            return Err(Error::other(
                "LACT GPU configuration changed during inspection",
            ));
        }
        stable(socket)?;
        Ok(result)
    }
}

#[test]
fn vf_readback_does_not_export_private_settings_or_assume_zero() -> Result<()> {
    let mut clocks = json!({"table":{"type":"nvidia","value":{"gpu_vf_curve":[{"index":37,"voltage":830,"freq":1710,"base_freq":1680,"base_voltage":830,"freq_offset":45}],"mem_offsets":{"0":{"current":500}}}}});
    let config = json!({"private":"secret","nvidia_gpu_vf_curve":{"37":{"clockspeed_offset":30,"voltage":830}}});
    let data = compare(&config, &clocks)?;
    assert_eq!(data["points"][0]["comparison"], "offset_changed");
    assert_eq!(data["config_present"], true);
    let absent = compare(&Value::Null, &clocks)?;
    assert_eq!(absent["config_present"], false);
    assert!(absent["points"][0]["configured"].is_null());
    let mut offline = clocks.clone();
    offline["table"]["value"]["gpu_vf_curve"][0] = data["points"][0]["reported"].clone();
    assert!(compare(&config, &offline).is_err());
    assert!(!data.to_string().contains("secret") && !data.to_string().contains("mem_offsets"));
    assert_eq!(
        compare(&Value::Null, &clocks)?["points"][0]["comparison"],
        "no_setting"
    );
    assert!(
        compare(
            &json!({"nvidia_gpu_vf_curve":{"01":{"clockspeed_offset":0}}}),
            &clocks
        )
        .is_err()
    );
    clocks["table"]["value"]["gpu_vf_curve"][0]["freq_offset"] = Value::Null;
    assert!(compare(&config, &clocks).is_err());
    clocks["table"]["value"]["gpu_vf_curve"] = json!([]);
    assert!(compare(&config, &clocks).is_err());
    let mut unsupported = json!({"table":{"type":"nvidia","value":{"gpu_vf_curve":[{"index":37,"voltage":830,"freq":1710,"base_freq":1680,"base_voltage":830,"freq_offset":45}]}}});
    unsupported["table"]["value"]["gpu_vf_curve"][0]["index"] = json!(255);
    assert!(compare(&Value::Null, &unsupported).is_err());
    let mut extra = json!({"table":{"type":"nvidia","value":{"gpu_vf_curve":[{"index":37,"voltage":830,"freq":1710,"base_freq":1680,"base_voltage":830,"freq_offset":45}]}}});
    extra["table"]["value"]["gpu_vf_curve"][0]["extra"] = json!(1);
    assert!(compare(&Value::Null, &extra).is_err());
    for value in [
        json!({"nvidia_gpu_vf_curve":{"255":{"clockspeed_offset":0}}}),
        json!({"nvidia_gpu_vf_curve":{"37":{"clockspeed_offset":0,"voltage":0}}}),
        json!({"nvidia_gpu_vf_curve":{"37":{"clockspeed_offset":0,"extra":1}}}),
    ] {
        assert!(compare(&value, &clocks).is_err());
    }
    for value in [
        json!({"table":{"type":"amd","value":{}}}),
        json!({"table":{"type":"nvidia","value":null}}),
    ] {
        assert!(compare(&Value::Null, &value).is_err());
    }
    Ok(())
}

#[test]
fn profile_summary_never_exports_rules_or_commands() {
    let mut reply = json!({"status":"ok","data":{"profiles":{"A":{"type":"process","filter":"private"}},"profile_hooks":{"A":{"activated":"private"}},"current_profile":null,"auto_switch":false}});
    assert_eq!(
        summary(&reply["data"]),
        Some(json!({"names":["A"],"selected":null,"auto_switch":false,"with_hooks":["A"]}))
    );
    reply["data"]["watcher_state"] = Value::Null;
    assert_eq!(summary(&reply["data"]).unwrap()["names"], json!(["A"]));
    reply["data"]["watcher_state"] = json!({"processes":["private"]});
    assert!(summary(&reply["data"]).is_none());
    reply["data"]["watcher_state"] = Value::Null;
    reply["data"]["current_profile"] = json!("B");
    assert_eq!(summary(&reply["data"]), None);
    reply["data"]["current_profile"] = json!("A");
    assert_eq!(summary(&reply["data"]).unwrap()["selected"], "A");
    reply["data"]["profile_hooks"] = json!({});
    assert_eq!(summary(&reply["data"]), None);
    reply["data"]["profile_hooks"] = json!({"A":{}});
    reply["data"]["unexpected"] = json!(true);
    assert_eq!(summary(&reply["data"]), None);
}

#[test]
fn evidence_only_reports_p0_bounds_and_redacted_preservation_domains() {
    let mut table = json!({"gpu_offsets":{"0":{"min":-100,"max":1000,"current":777},"1":{"min":-50,"max":900}},"mem_offsets":{"0":{"min":-200,"max":200}}});
    let config = json!({"unrecognized_secret":"private","mem_clock_offsets":{"0":500},"power_mizer_mode":"private","fan_control_enabled":false,"nvidia_gpu_vf_curve":{}});
    let profiles = json!({"auto_switch":true,"with_hooks":["private"]});
    let services = json!({"nvidia-powerd.service":"active","asusd.service":"not_loaded","tuf-powerd@private.service":"activating"});
    let e = evidence(&config, &table, &profiles, &services);
    assert_eq!(
        e.graphics_p0,
        Some(Limits {
            min_mhz: -100,
            max_mhz: 1000
        })
    );
    assert_eq!(
        e.exposures,
        BTreeSet::from([
            Exposure::OtherSettings,
            Exposure::MemoryOffsets,
            Exposure::PowerMizer,
            Exposure::AutomaticProfiles,
            Exposure::ProfileHooks,
            Exposure::NvidiaPowerd,
            Exposure::TrialService
        ])
    );
    assert!(!json!(e).to_string().contains("private"));
    for invalid in [
        Value::Null,
        json!({"min":0}),
        json!({"min":4,"max":3}),
        json!({"min":0,"max":i32::MAX}),
        json!({"min":i64::from(i32::MAX) + 1,"max":100}),
        json!({"min":-100,"max":i64::from(i32::MIN) - 1}),
    ] {
        table["gpu_offsets"]["0"] = invalid;
        assert_eq!(p0(&table), None);
    }
    assert!(
        evidence(&Value::Null, &table, &profiles, &services)
            .exposures
            .contains(&Exposure::NoGpuConfig)
    );
}
