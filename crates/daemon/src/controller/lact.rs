mod endpoint;
mod journal;
mod profiles;
use endpoint::Endpoint;
use profiles::Metadata;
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
use tuf_protocol::curve::UniqueValue;
use tuf_protocol::session::{receive, send};
use zbus::blocking::Connection;

struct Object<T>(T);

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> std::result::Result<Self, D::Error> {
        use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
        use std::{fmt, marker::PhantomData, result::Result};

        struct Fields<T>(PhantomData<T>);
        impl<'de, T: serde::Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a LACT object")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        input.deserialize_map(Fields(PhantomData))
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply<T> {
    status: String,
    data: T,
}

fn request_data<T: serde::de::DeserializeOwned>(
    socket: &mut UnixStream,
    request: &Value,
) -> Result<T> {
    send(socket, request)?;
    let Object(reply): Object<Reply<T>> = receive(socket, Duration::from_millis(500))
        .map_err(|_| Error::other("invalid or incomplete LACT reply"))?;
    if reply.status != "ok" {
        return Err(Error::other("LACT could not provide the requested data"));
    }
    Ok(reply.data)
}

fn ask(socket: &mut UnixStream, request: &Value) -> Result<Value> {
    let UniqueValue(data) = request_data(socket, request)?;
    Ok(data)
}

fn metadata(socket: &mut UnixStream) -> Result<Metadata> {
    let Object(profiles) = request_data(
        socket,
        &json!({"command":"list_profiles","args":{"include_state":false}}),
    )?;
    Ok(profiles)
}

pub(super) struct Session {
    endpoint: Endpoint,
    socket: UnixStream,
    metadata: Metadata,
    pub profiles: Value,
}

impl Session {
    pub(super) fn open(c: &Connection, private: bool) -> Option<Self> {
        let endpoint = Endpoint::read(c, private)?;
        let mut socket = endpoint.connect(c)?;
        let metadata = metadata(&mut socket).ok()?;
        let profiles = metadata.summary()?;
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

fn offset_range(offsets: &Value) -> Option<Limits> {
    if offsets.as_object()?.len() != 3 {
        return None;
    }
    i32::try_from(offsets.get("current")?.as_i64()?).ok()?;
    let limits = Limits {
        min_mhz: i32::try_from(offsets.get("min")?.as_i64()?).ok()?,
        max_mhz: i32::try_from(offsets.get("max")?.as_i64()?).ok()?,
    };
    limits.valid().then_some(limits)
}

fn p0(table: &Value) -> Option<Limits> {
    offset_range(table["gpu_offsets"].as_object()?.get("0")?)
}

fn valid_offsets(config: &Value, table: &Value) -> bool {
    for (map, reported) in [
        (config.get("gpu_clock_offsets"), false),
        (config.get("mem_clock_offsets"), false),
        (table.get("gpu_offsets"), true),
        (table.get("mem_offsets"), true),
    ] {
        let Some(map) = map else { continue };
        let Some(states) = map.as_object() else {
            return false;
        };
        for (key, value) in states {
            if !key
                .parse::<u8>()
                .is_ok_and(|n| n < 16 && n.to_string() == *key)
            {
                return false;
            }
            if reported {
                if offset_range(value).is_none() {
                    return false;
                }
            } else if value.as_i64().is_none_or(|v| i32::try_from(v).is_err()) {
                return false;
            }
        }
    }
    true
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
            key if tuf_core::powerd::managed_unit(key) => Exposure::TrialService,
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
        .ok_or_else(|| Error::other("LACT V/F readback unavailable"))?;
    if !points
        .as_array()
        .is_some_and(|rows| rows.iter().all(Value::is_object))
    {
        return Err(Error::other("invalid LACT V/F point shape"));
    }
    let reported: Vec<LactPoint> = serde_json::from_value(points.clone())
        .map_err(|_| Error::other("invalid LACT V/F readback"))?;
    let mut configured = BTreeMap::new();
    if let Some(curve) = config.get("nvidia_gpu_vf_curve") {
        let invalid = || Error::other("invalid LACT V/F configuration");
        for (key, point) in curve.as_object().ok_or_else(invalid)? {
            let index = key.parse::<u8>().map_err(|_| invalid())?;
            if index == u8::MAX || index.to_string() != *key || !point.is_object() {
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
        audit: Option<(&Path, &Path)>,
        mut recheck: impl FnMut() -> Result<()>,
    ) -> Result<Value> {
        let identity = lact_identity(sys)?;
        if !identity.0.ends_with(&format!("-{address}")) {
            return Err(Error::other("NVIDIA adapter changed"));
        }
        let socket = &mut self.socket;
        if ask(socket, &json!({"command":"system_info"}))?["version"] != "0.10.1" {
            return Err(Error::other("requires LACT 0.10.1"));
        }
        let mut stable = |socket: &mut UnixStream| -> Result<()> {
            if metadata(socket)? != self.metadata || !self.endpoint.stable(c) {
                return Err(Error::other("LACT profile, endpoint or adapter changed"));
            }
            recheck()?;
            if lact_identity(sys)? != identity {
                return Err(Error::other("LACT profile, endpoint or adapter changed"));
            }
            Ok(())
        };
        let config = json!({"command":"get_gpu_config","args":{"id":identity.0}});
        let before = ask(socket, &config)?;
        let read_clocks = json!({"command":"device_clocks_info","args":{"id":identity.0}});
        stable(socket)?;
        let clocks = ask(socket, &read_clocks)?;
        let mut result = compare(&before, &clocks)?;
        let table = &clocks["table"]["value"];
        let ev = evidence(&before, table, &self.profiles, services);
        result["evidence"] = json!(&ev);
        if let Some((path, state_dir)) = audit {
            stable(socket)?;
            if !self.endpoint.private {
                return Err(Error::other("private LACT session required"));
            }
            if !valid_offsets(&before, table) {
                return Err(Error::other("invalid LACT P-state offsets"));
            }
            let data = super::graphics::audit_sample(path, address)?;
            if data["lact_target"] != identity.0 {
                return Err(Error::other("NVML audit target differs from LACT"));
            }
            stable(socket)?;
            if ask(socket, &read_clocks)?["table"] != clocks["table"] {
                return Err(Error::other("LACT clocks changed during audit"));
            }
            let boot = journal::current_boot_id(Path::new("/proc/sys/kernel/random/boot_id"));
            let unresolved =
                journal::JournalStore::new(state_dir.to_path_buf()).has_unresolved(&boot);
            result["audit"] = tuf_core::vf::audit::coverage(&before, table, &data["settings"]);
            result["audit"]["private_transport"] = json!(true);
            result["audit"]["write_readiness"] = journal::write_readiness(&ev, unresolved);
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
    for value in [
        json!({"nvidia_gpu_vf_curve":{"01":{"clockspeed_offset":0}}}),
        json!({"nvidia_gpu_vf_curve":{"255":{"clockspeed_offset":0}}}),
        json!({"nvidia_gpu_vf_curve":{"37":{"clockspeed_offset":0,"voltage":0}}}),
        json!({"nvidia_gpu_vf_curve":{"37":{"clockspeed_offset":0,"extra":1}}}),
        json!({"nvidia_gpu_vf_curve":{"37":[830,30]}}),
        json!({"nvidia_gpu_vf_curve":{"37":{"voltage":830}}}),
    ] {
        assert!(compare(&value, &clocks).is_err(), "{value}");
    }
    for (key, value) in [
        ("index", json!(255)),
        ("extra", json!(1)),
        ("freq_offset", Value::Null),
    ] {
        let mut invalid = clocks.clone();
        invalid["table"]["value"]["gpu_vf_curve"][0][key] = value;
        assert!(compare(&config, &invalid).is_err(), "{key}");
    }
    for points in [
        json!([]),
        json!([[37, 830, 1710, 830, 1680, 45]]),
        json!({}),
    ] {
        clocks["table"]["value"]["gpu_vf_curve"] = points;
        assert!(compare(&config, &clocks).is_err());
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
        json!({"min":-10,"max":65}),
        json!({"min":-10,"max":65,"current":null}),
        json!({"min":4,"max":3,"current":0}),
        json!({"min":0,"max":i32::MAX,"current":0}),
        json!({"min":-100,"max":i64::from(i32::MAX) + 1,"current":0}),
        json!({"min":i64::from(i32::MIN) - 1,"max":100,"current":0}),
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

#[test]
fn audit_never_discards_invalid_offset_entries_as_absent() {
    let setting = json!({"gpu_clock_offsets":{"0":0,"15":-10}});
    let table = json!({"gpu_offsets":{"0":{"min":-10,"max":65,"current":777}}});
    assert!(valid_offsets(&Value::Null, &json!({})));
    assert!(valid_offsets(&setting, &table));
    for bad in [
        Value::Null,
        json!([]),
        json!({"00":0}),
        json!({"16":1}),
        json!({"0":null}),
        json!({"1":"0"}),
        json!({"15":u32::MAX}),
    ] {
        for key in ["gpu_clock_offsets", "mem_clock_offsets"] {
            assert!(!valid_offsets(&json!({key:bad}), &table), "{bad}");
        }
    }
    for bad in [
        Value::Null,
        json!([]),
        json!({"0":null}),
        json!({"0":{"min":-10,"max":65}}),
        json!({"16":table["gpu_offsets"]["0"]}),
    ] {
        for key in ["gpu_offsets", "mem_offsets"] {
            assert!(!valid_offsets(&setting, &json!({key:bad})), "{bad}");
        }
    }
}

#[test]
fn duplicate_lact_fields_are_rejected_before_comparison() -> Result<()> {
    use std::io::Write;
    let request = json!({"command":"get_gpu_config","args":{"id":"fixture"}});
    for data in [
        r#"{"mem_clock_offsets":{"0":null,"0":777}}"#,
        r#"{"nvidia_gpu_vf_curve":{"7":null,"\u0037":{"clockspeed_offset":60}}}"#,
        r#"{"private-setting":"private-content","private-setting":null}"#,
    ] {
        let (mut client, mut server) = UnixStream::pair()?;
        writeln!(server, "{{\"status\":\"ok\",\"data\":{data}}}")?;
        let error = ask(&mut client, &request).unwrap_err();
        assert_eq!(error.to_string(), "invalid or incomplete LACT reply");
    }
    Ok(())
}

#[test]
fn lact_requires_an_unambiguous_reply_object() -> Result<()> {
    use std::io::Write;
    let request = json!({"command":"system_info"});
    for reply in [
        r#"["ok",{"version":"0.10.1"}]"#,
        r#"{"status":"ok","data":{"version":"0.10.1"},"error":"private"}"#,
        r#"{"status":"error","status":"ok","data":{}}"#,
        r#"{"status":"ok","data":null,"data":{}}"#,
    ] {
        let (mut client, mut server) = UnixStream::pair()?;
        writeln!(server, "{reply}")?;
        let error = ask(&mut client, &request).unwrap_err();
        assert_eq!(error.to_string(), "invalid or incomplete LACT reply");
    }
    Ok(())
}

#[test]
fn lact_rejects_positional_profile_metadata() -> Result<()> {
    use std::io::Write;
    let (mut client, mut server) = UnixStream::pair()?;
    writeln!(
        server,
        "{}",
        json!({"status":"ok","data":[{}, {}, null, false, null]})
    )?;
    assert!(metadata(&mut client).is_err());
    Ok(())
}
