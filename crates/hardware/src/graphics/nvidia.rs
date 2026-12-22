use super::{eligible, scan};
use nvml_wrapper::{
    Nvml,
    bitmasks::device::ThrottleReasons,
    enum_wrappers::device::{Clock, TemperatureSensor},
    error::{Bits, NvmlError},
    struct_wrappers::device::PciInfo,
};
use serde_json::{Value, json};
use std::{
    io::{Error, Result},
    path::Path,
};

fn matches_pci(address: &str, pci: &PciInfo) -> bool {
    let Some((slot, _)) = address.split_once('.') else {
        return false;
    };
    pci.pci_device_id == 0x2860_10de
        && slot.eq_ignore_ascii_case(&format!(
            "{:04x}:{:02x}:{:02x}",
            pci.domain, pci.bus, pci.device
        ))
        && (pci.bus_id.eq_ignore_ascii_case(address)
            || pci
                .bus_id
                .strip_prefix("0000")
                .is_some_and(|s| s.eq_ignore_ascii_case(address)))
}
fn matches_subsystem(address: &str, subsystem: Option<u32>, target: &str) -> bool {
    let Some(sub) = subsystem else { return false };
    let vendor = sub & 0xffff;
    let device = sub >> 16;
    !matches!(vendor, 0 | 0xffff)
        && !matches!(device, 0 | 0xffff)
        && format!("10DE:2860-{vendor:04X}:{device:04X}-{address}") == target
}

fn offsets(d: &nvml_wrapper::Device<'_>) -> Option<Value> {
    let mut states = d.supported_performance_states().ok()?;
    states.sort_by_key(nvml_wrapper::enum_wrappers::device::PerformanceState::as_c);
    if states.is_empty() || states.len() > 16 || states.windows(2).any(|w| w[0] == w[1]) {
        return None;
    }
    let mut data = json!({});
    for state in states {
        if state.as_c() > 15 {
            return None;
        }
        let read = |clock| {
            let v = d.clock_offset(clock, state).ok()?;
            if v.clock_type != clock
                || v.state != state
                || v.min_clock_offset_mhz > v.max_clock_offset_mhz
            {
                return None;
            }
            Some(
                json!({"min":v.min_clock_offset_mhz,"max":v.max_clock_offset_mhz,"current":v.clock_offset_mhz}),
            )
        };
        data[state.as_c().to_string()] =
            json!({"graphics":read(Clock::Graphics),"memory":read(Clock::Memory)});
    }
    Some(data)
}

fn settings(d: &nvml_wrapper::Device<'_>) -> Value {
    use nvml_wrapper::enum_wrappers::device::TemperatureThreshold;
    let fans = d.num_fans().ok().filter(|&count| count <= 16).map(|count| {
        (0..count)
            .map(|i| d.fan_control_policy(i).ok().map(|policy| policy.as_c()))
            .collect::<Vec<_>>()
    });
    json!({
        "offsets":offsets(d),
        "power_mizer":d.power_mizer_mode().ok().map(|mode|format!("{:?}",mode.current)),
        "acoustic_target_c":d.temperature_threshold(TemperatureThreshold::AcousticCurr).ok().filter(|v|(1..=150).contains(v)),
        "fan_policies":fans,
        "power_limit_mw":d.power_management_limit().ok().filter(|&n|n>0),
    })
}

fn collect(address: &str, target: Option<&str>) -> Result<Value> {
    let lib = Nvml::builder()
        .lib_path("/run/opengl-driver/lib/libnvidia-ml.so.1".as_ref())
        .init()
        .map_err(|e| Error::other(format!("NVML initialization: {e}")))?;
    let d = lib
        .device_by_pci_bus_id(address)
        .map_err(|e| Error::other(format!("NVML lookup of {address}: {e}")))?;
    let pci = d.pci_info().map_err(Error::other)?;
    if !matches_pci(address, &pci) {
        return Err(Error::other("NVML identity mismatch"));
    }
    if let Some(target) = target {
        if !matches_subsystem(address, pci.pci_sub_system_id, target) {
            return Err(Error::other("NVML subsystem does not match LACT target"));
        }
        let first = settings(&d);
        let second = settings(&d);
        let after = d.pci_info().map_err(Error::other)?;
        if pci != after || first != second {
            return Err(Error::other(
                "NVIDIA settings or identity changed during audit",
            ));
        }
        return Ok(json!({"address":address,"lact_target":target,"settings":first}));
    }
    let memory = d
        .memory_info()
        .ok()
        .filter(|m| m.used <= m.total && m.total > 0);
    let (throttle, unknown_bits, throttle_error) = match d.current_throttle_reasons_strict() {
        Ok(flags) => (Some(flags), None, None),
        Err(NvmlError::IncorrectBits(Bits::U64(bits))) => (None, Some(bits), None),
        Err(e) => (None, None, Some(e.to_string())),
    };
    let util = d.utilization_rates().ok();
    let range = d
        .power_management_limit_constraints()
        .ok()
        .filter(|r| r.min_limit > 0 && r.min_limit <= r.max_limit);
    let data = json!({
        "address":address,
        "name":d.name().ok(),
        "busy_percent":util.as_ref().map(|u|u.gpu).filter(|&n|n<=100),
        "memory_busy_percent":util.map(|u|u.memory).filter(|&n|n<=100),
        "used_bytes":memory.as_ref().map(|m|m.used),"total_bytes":memory.map(|m|m.total),
        "temperature_c":d.temperature(TemperatureSensor::Gpu).ok(),
        "graphics_mhz":d.clock_info(Clock::Graphics).ok(),
        "memory_mhz":d.clock_info(Clock::Memory).ok(),
        "pstate":d.performance_state().ok().map(|p|p.as_c()).filter(|&n|n<=15).map(|n|format!("P{n}")),
        "unrecognized_throttle_mask":unknown_bits,
        "throttle_query_error":throttle_error,
        "throttle_reasons":throttle.map(|v|format!("{v:?}")),
        "software_power_cap":throttle.map(|flags|flags.contains(ThrottleReasons::SW_POWER_CAP)),
        "hardware_or_thermal_slowdown":throttle.map(|flags|flags.intersects(ThrottleReasons::HW_SLOWDOWN | ThrottleReasons::SW_THERMAL_SLOWDOWN | ThrottleReasons::HW_THERMAL_SLOWDOWN | ThrottleReasons::HW_POWER_BRAKE_SLOWDOWN)),
        "draw_mw":d.power_usage().ok(),
        "driver_limit_mw":d.power_management_limit().ok(),
        "default_limit_mw":d.power_management_limit_default().ok(),
        "enforced_limit_mw":d.enforced_power_limit().ok(),
        "min_limit_mw":range.as_ref().map(|r|r.min_limit),
        "max_limit_mw":range.map(|r|r.max_limit),
    });
    if d.pci_info().map_err(Error::other)? != pci {
        return Err(Error::other("GPU changed during NVML read"));
    }
    Ok(data)
}
fn checked(sys: &Path, expected: &str, read: impl FnOnce(&str) -> Result<Value>) -> Result<Value> {
    let devices = scan(sys)?;
    let gpu = eligible(&devices)
        .ok_or_else(|| Error::other("requires one active RTX 4070 Laptop on NVIDIA driver"))?;
    if expected != gpu.address {
        return Err(Error::other("NVIDIA target changed before inspection"));
    }
    let data = read(&gpu.address)?;
    if devices != scan(sys)? {
        return Err(Error::other("GPU changed during probe"));
    }
    Ok(data)
}
#[doc=include_str!("../../docs/telemetry.md")]
pub fn probe(expected: &str) -> Result<Value> {
    inspect(expected, false)
}

#[doc=include_str!("../../docs/telemetry.md")]
pub fn audit(expected: &str) -> Result<Value> {
    inspect(expected, true)
}

fn inspect(expected: &str, audit: bool) -> Result<Value> {
    let sys = Path::new("/sys");
    if !crate::discovery::supported(sys, Path::new("/proc/cpuinfo"))
        || crate::discovery::attribute(&sys.join("class/dmi/id/board_name")).as_deref()
            != Some("FA507UI")
    {
        return Err(Error::other("unsupported platform"));
    }
    if !audit {
        return checked(sys, expected, |address| collect(address, None));
    }
    let identity = super::lact_identity(sys)?;
    let data = checked(sys, expected, |address| collect(address, Some(&identity.0)))?;
    if super::lact_identity(sys)? != identity {
        return Err(Error::other("NVIDIA subsystem changed during audit"));
    }
    Ok(data)
}

#[test]
fn audit_binds_both_subsystem_halves_and_slot() {
    let address = "0000:0b:00.0";
    let target = "10DE:2860-1043:ABCD-0000:0b:00.0";
    assert!(matches_subsystem(address, Some(0xabcd_1043), target));
    for sub in [
        None,
        Some(0),
        Some(0xabce_1043),
        Some(0xabcd_1044),
        Some(0x1043_abcd),
    ] {
        assert!(!matches_subsystem(address, sub, target));
    }
    assert!(!matches_subsystem(
        "0000:0c:00.0",
        Some(0xabcd_1043),
        target
    ));
}

#[test]
fn nvml_identity_normalizes_only_extended_domain() {
    let mut pci = PciInfo {
        domain: 0,
        bus: 1,
        device: 10,
        bus_id: "0000:01:0a.0".into(),
        pci_device_id: 0x2860_10de,
        pci_sub_system_id: None,
    };
    let address = "0000:01:0a.0";
    assert!(matches_pci(address, &pci));
    pci.bus_id = "00000000:01:0A.0".into();
    assert!(matches_pci(address, &pci));
    assert!(!matches_pci("0000:01:0a.1", &pci));
    pci.pci_device_id = 0x2861_10de;
    assert!(!matches_pci(address, &pci));
}

#[test]
fn nvml_numeric_slot_must_match_the_text_address() {
    let address = "abcd:fe:1f.7";
    let pci = PciInfo {
        domain: 0xabcd,
        bus: 0xfe,
        device: 31,
        bus_id: "0000ABCD:FE:1F.7".into(),
        pci_device_id: 0x2860_10de,
        pci_sub_system_id: Some(0xabcd_1043),
    };
    assert!(matches_pci(address, &pci));
    for wrong in [
        PciInfo {
            domain: 0,
            ..pci.clone()
        },
        PciInfo {
            bus: 0x1fe,
            ..pci.clone()
        },
        PciInfo { device: 30, ..pci },
    ] {
        assert!(!matches_pci(address, &wrong));
    }
}

#[test]
fn sleeping_unknown_unbound_or_ambiguous_never_initializes_nvml() -> Result<()> {
    let f = super::tests::Fixture::new("sleep")?;
    let path = f.add("0000:01:00.0", "10de", "2860", "nvidia")?;
    let calls = std::cell::Cell::new(0);
    let read = |_: &str| {
        calls.set(calls.get() + 1);
        Ok(json!(42))
    };
    for power in [
        "suspended",
        "suspending",
        "resuming",
        "unsupported",
        "error",
        "Active",
        "active\ninvalid",
    ] {
        std::fs::write(path.join("power/runtime_status"), power)?;
        assert!(checked(&f.0, "0000:01:00.0", read).is_err());
    }
    std::fs::remove_file(path.join("power/runtime_status"))?;
    assert!(checked(&f.0, "0000:01:00.0", read).is_err());
    std::fs::write(path.join("power/runtime_status"), "active")?;
    assert!(checked(&f.0, "0000:02:00.0", read).is_err());
    assert_eq!(calls.get(), 0);
    assert_eq!(checked(&f.0, "0000:01:00.0", read)?, 42);
    assert!(
        checked(&f.0, "0000:01:00.0", |_| {
            std::fs::write(path.join("device"), "0x1234")?;
            Ok(json!(32))
        })
        .is_err()
    );
    assert!(checked(&f.0, "0000:01:00.0", read).is_err());
    std::fs::write(path.join("device"), "0x2860")?;
    std::fs::remove_file(path.join("driver"))?;
    assert!(checked(&f.0, "0000:01:00.0", read).is_err());
    std::os::unix::fs::symlink("nvidia", path.join("driver"))?;
    f.add("0000:02:00.0", "10de", "2860", "nvidia")?;
    assert!(checked(&f.0, "0000:01:00.0", read).is_err());
    assert_eq!(calls.get(), 1);
    Ok(())
}
