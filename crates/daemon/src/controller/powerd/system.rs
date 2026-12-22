use super::{Paths, Preview, graphics};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use std::{
    io::{Error, Result},
    path::Path,
    thread,
    time::Duration,
};
use tuf_core::{
    graphics::{ClockEvents, Mode},
    powerd::Reading,
};
use tuf_hardware::{cooling, cpu, graphics::active_identity};
use zbus::{
    blocking::{Connection, Proxy, connection::Builder, fdo::DBusProxy},
    names::BusName,
    zvariant::{OwnedObjectPath, OwnedValue},
};

const MANAGER: &str = "org.freedesktop.systemd1";
const BUS: &str = "nvidia.powerd.server";
fn manager(c: &Connection) -> Result<Proxy<'_>> {
    Proxy::new(
        c,
        MANAGER,
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .map_err(Error::other)
}
pub(super) fn connect() -> Result<Connection> {
    Builder::system()
        .map_err(Error::other)?
        .method_timeout(Duration::from_millis(750))
        .build()
        .map_err(Error::other)
}
fn owner(c: &Connection) -> Result<Option<u32>> {
    let bus = DBusProxy::new(c).map_err(Error::other)?;
    let name = BusName::try_from(BUS).map_err(Error::other)?;
    if !bus.name_has_owner(name.clone()).map_err(Error::other)? {
        return Ok(None);
    }
    let owner = bus.get_name_owner(name).map_err(Error::other)?;
    let unique = BusName::try_from(owner.as_str()).map_err(Error::other)?;
    if bus
        .get_connection_unix_user(unique.clone())
        .map_err(Error::other)?
        != 0
    {
        return Err(Error::other("unexpected powerd peer"));
    }
    Ok(Some(
        bus.get_connection_unix_process_id(unique)
            .map_err(Error::other)?,
    ))
}
pub(super) fn unit(id: &str) -> Result<String> {
    let uuid = id.strip_prefix("session-").unwrap_or(id);
    if uuid.len() != 36
        || !uuid.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
    {
        return Err(Error::other("invalid powerd trial ID"));
    }
    let name = if id.starts_with("session-") {
        "tuf-powerd-session"
    } else {
        "tuf-powerd"
    };
    Ok(format!("{name}@{id}.service"))
}
fn state(c: &Connection, id: &str) -> Result<Option<graphics::UnitState>> {
    let name = unit(id)?;
    let mut states = graphics::unit_states(c, &[&name])
        .ok_or_else(|| Error::other("cannot inspect trial unit"))?;
    Ok(states.remove(&name))
}
pub(super) fn inactive(c: &Connection, id: &str) -> Result<bool> {
    let released = state(c, id)?
        .is_none_or(|s| !s.job_pending && matches!(s.active_state.as_str(), "inactive" | "failed"));
    Ok(released && owner(c)?.is_none())
}
pub(super) fn invocation(c: &Connection, id: &str) -> Result<Vec<u8>> {
    let path: OwnedObjectPath = manager(c)?
        .call("GetUnit", &(unit(id)?,))
        .map_err(Error::other)?;
    let p = Proxy::new(c, MANAGER, path.as_str(), "org.freedesktop.DBus.Properties")
        .map_err(Error::other)?;
    let get = |interface: &str, name: &str| {
        p.call::<_, _, OwnedValue>("Get", &(interface, name))
            .map_err(Error::other)
    };
    let pid =
        u32::try_from(get("org.freedesktop.systemd1.Service", "MainPID")?).map_err(Error::other)?;
    let bytes = Vec::<u8>::try_from(get("org.freedesktop.systemd1.Unit", "InvocationID")?)
        .map_err(Error::other)?;
    if pid < 2
        || bytes.len() != 16
        || bytes.iter().all(|&n| n == 0)
        || owner(c)? != Some(pid)
        || state(c, id)?.is_none_or(|s| s.active_state != "active")
    {
        return Err(Error::other("trial identity unavailable"));
    }
    Ok(bytes)
}
fn watchdog_enabled(c: &Connection) -> Result<()> {
    if manager(c)?
        .get_property::<bool>("ServiceWatchdogs")
        .map_err(Error::other)?
    {
        Ok(())
    } else {
        Err(Error::other("systemd service watchdogs disabled"))
    }
}

pub(super) fn check_watchdog(c: &Connection, id: &str) -> Result<()> {
    watchdog_enabled(c)?;
    let path: OwnedObjectPath = manager(c)?
        .call("GetUnit", &(unit(id)?,))
        .map_err(Error::other)?;
    let service = Proxy::new(
        c,
        MANAGER,
        path.as_str(),
        "org.freedesktop.systemd1.Service",
    )
    .map_err(Error::other)?;
    if service
        .get_property::<u64>("WatchdogUSec")
        .map_err(Error::other)?
        != 8_000_000
    {
        return Err(Error::other("unexpected running session watchdog"));
    }
    Ok(())
}

pub(super) fn trusted_unit(c: &Connection, id: &str) -> Result<()> {
    let name = unit(id)?;
    let name = name.as_str();
    let path: OwnedObjectPath = manager(c)?
        .call("LoadUnit", &(name,))
        .map_err(Error::other)?;
    let p = Proxy::new(c, MANAGER, path.as_str(), "org.freedesktop.systemd1.Unit")
        .map_err(Error::other)?;
    let fragment: String = p.get_property("FragmentPath").map_err(Error::other)?;
    let session = id.starts_with("session-");
    let template = if session {
        "tuf-powerd-session@.service"
    } else {
        "tuf-powerd@.service"
    };
    let expected = Path::new("/etc/systemd/system")
        .join(template)
        .canonicalize()?;
    let overrides: Vec<String> = p.get_property("DropInPaths").map_err(Error::other)?;
    if !expected.starts_with("/nix/store")
        || Path::new(&fragment).canonicalize()? != expected
        || !overrides.is_empty()
        || p.get_property::<bool>("NeedDaemonReload")
            .map_err(Error::other)?
        || p.get_property::<String>("Id").map_err(Error::other)? != name
        || p.get_property::<String>("ActiveState")
            .map_err(Error::other)?
            != "inactive"
    {
        return Err(Error::other(
            "unexpected trial unit, overrides or pending reload",
        ));
    }
    if session {
        watchdog_enabled(c)?;
        let settings = std::fs::read_to_string(&expected)?;
        if !settings
            .lines()
            .filter(|line| line.starts_with("WatchdogSec="))
            .eq(["WatchdogSec=8"])
        {
            return Err(Error::other("unexpected configured session watchdog"));
        }
    }
    let service = Proxy::new(
        c,
        MANAGER,
        path.as_str(),
        "org.freedesktop.systemd1.Service",
    )
    .map_err(Error::other)?;
    if service
        .get_property::<u64>("RuntimeMaxUSec")
        .map_err(Error::other)?
        != if session {
            (tuf_core::powerd::SESSION_SECONDS + 1) * 1_000_000
        } else {
            16_000_000
        }
        || (session
            && service
                .get_property::<String>("NotifyAccess")
                .map_err(Error::other)?
                != "all")
        || service
            .get_property::<String>("Restart")
            .map_err(Error::other)?
            != "no"
        || service
            .get_property::<String>("BusName")
            .map_err(Error::other)?
            != BUS
    {
        return Err(Error::other("unbounded or unexpected powerd service"));
    }
    Ok(())
}
pub(super) fn start(c: &Connection, id: &str) -> Result<Vec<u8>> {
    if !inactive(c, id)? {
        return Err(Error::other("powerd already running"));
    }
    let name = unit(id)?;

    let _: OwnedObjectPath = manager(c)?
        .call("StartUnit", &(name, "fail"))
        .map_err(Error::other)?;
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(4) {
        thread::sleep(Duration::from_millis(120));
        let Some(s) = state(c, id)? else {
            break;
        };
        match s.active_state.as_str() {
            "active" if !s.job_pending => return invocation(c, id),
            "activating" => (),
            _ => break,
        }
    }
    Err(Error::other(
        "powerd startup unverified; inspect service and journal",
    ))
}
pub(super) fn stop(c: &Connection, id: &str, expected: &[u8]) -> Result<()> {
    if inactive(c, id)? {
        return Ok(());
    }
    let raw = owner(c)?
        .filter(|&n| n > 1)
        .ok_or_else(|| Error::other("no trusted powerd peer"))?;
    let pid = Some(raw)
        .and_then(|n| i32::try_from(n).ok())
        .and_then(Pid::from_raw)
        .ok_or_else(|| Error::other("no trusted powerd peer"))?;
    let handle = pidfd_open(pid, PidfdFlags::empty())?;
    if invocation(c, id)? != expected || owner(c)? != Some(raw) {
        return Err(Error::other(
            "refusing to stop a replaced powerd invocation",
        ));
    }
    pidfd_send_signal(&handle, Signal::TERM)?;
    let sent = std::time::Instant::now();
    while sent.elapsed() < Duration::from_secs(4) {
        thread::sleep(Duration::from_millis(160));
        if inactive(c, id)? {
            return Ok(());
        }
    }
    Err(Error::other("powerd shutdown unverified"))
}

pub(in crate::controller) fn check_native_writers() -> Result<()> {
    check_writers(&connect()?, false, None)
}

pub(in crate::controller) fn check_gpu_writers() -> Result<()> {
    let c = connect()?;
    check_writers(&c, true, None)?;
    if owner(&c)?.is_some() {
        return Err(Error::other("competing Dynamic Boost service"));
    }
    Ok(())
}

fn check_writers(c: &Connection, graphics_trial: bool, expected: Option<&str>) -> Result<()> {
    if Path::new("/run/tuf-control.sock").try_exists()? {
        return Err(Error::other("legacy controller socket still present"));
    }
    let mut names = super::super::thermal::WRITERS
        .map(|s| format!("{s}.service"))
        .to_vec();
    names.extend([
        "tuf-controld.socket".into(),
        "tuf-controld@*.service".into(),
        "tuf-clean-shutdown.service".into(),
        "tuf-power.timer".into(),
    ]);
    if graphics_trial {
        names.extend([
            "nvidia-powerd.service".into(),
            "tuf-powerd@*.service".into(),
            "tuf-powerd-session@*.service".into(),
            "supergfxd.service".into(),
        ]);
    }
    let states = graphics::unit_states(c, &names.iter().map(String::as_str).collect::<Vec<_>>())
        .ok_or_else(|| Error::other("unknown power service owners"))?;
    if states.values().any(|s| s.job_pending) {
        return Err(Error::other("power service job pending"));
    }
    if states.iter().any(|(name, s)| {
        Some(name.as_str()) != expected
            && !(graphics_trial && name == "supergfxd.service")
            && !matches!(s.active_state.as_str(), "inactive" | "failed")
    }) {
        return Err(Error::other("competing power service"));
    }
    match crate::asusd_owner(&DBusProxy::new(c).map_err(Error::other)?) {
        Some(false) => Ok(()),
        Some(true) => Err(Error::other("competing ASUS bus owner: xyz.ljones.Asusd")),
        None => Err(Error::other("cannot verify ASUS bus ownership")),
    }
}

pub(super) fn isolated(paths: &Paths, c: &Connection, trial: Option<&str>) -> Result<String> {
    paths.isolated()?;
    for name in [
        "nvidia-powerd.service",
        "tuf-controld.socket",
        "tuf-controld@.service",
    ] {
        if paths.units.join(name).canonicalize()? != Path::new("/dev/null") {
            return Err(Error::other(format!("{name} not masked")));
        }
    }
    let expected = trial.map(unit).transpose()?;
    check_writers(c, true, expected.as_deref())?;
    if trial.is_none() && owner(c)?.is_some() {
        return Err(Error::other("competing power service"));
    }
    let (key, s) =
        graphics::backend(c).ok_or_else(|| Error::other("supergfxd unavailable or changing"))?;
    if !s.idle() || s.reported != Mode::AsusMuxDgpu || !s.supported.contains(&s.reported) {
        return Err(Error::other("requires stable dedicated graphics"));
    }
    if let Some(reason) = tuf_hardware::graphics::asus_graphics(&paths.sys).blocker(s.reported) {
        return Err(Error::other(reason));
    }
    Ok(key)
}

pub(in crate::controller) fn check_telemetry(v: &serde_json::Value) -> Result<()> {
    if v.get("driver_limit_mw").is_none() {
        return Err(Error::other("missing NVIDIA driver limit field"));
    }
    match ClockEvents::from_sample(v) {
        ClockEvents::Reported(_) => Ok(()),
        diagnostic => Err(Error::other(diagnostic.to_string())),
    }
}

pub(super) fn observe(paths: &Paths, p: &Preview) -> Result<Reading> {
    if active_identity(&paths.sys)? != (p.address.clone(), p.adapter_inode) {
        return Err(Error::other("NVIDIA identity changed"));
    }
    let v = graphics::sample(
        paths
            .nvml
            .as_deref()
            .ok_or_else(|| Error::other("NVML disabled"))?,
        &p.address,
    )?;
    check_telemetry(&v)?;
    if active_identity(&paths.sys)? != (p.address.clone(), p.adapter_inode) {
        return Err(Error::other("NVIDIA changed during trial sample"));
    }
    serde_json::from_value(v).map_err(Error::other)
}

pub(super) fn context(
    paths: &Paths,
    c: &Connection,
    trial: Option<&str>,
    sequence: u64,
    workload: Option<(String, u64)>,
) -> Result<Preview> {
    if crate::charge::Record::load(&paths.journal)?
        .is_some_and(|r| r.active().is_some() || r.pending() || r.drift().is_some())
    {
        return Err(Error::other(
            "active charge override or unresolved battery journal",
        ));
    }
    paths.trial_cpu_clear()?;
    let (cooling, source) = paths.verified_cooling()?;
    let limit = if trial.is_some() { 86_000 } else { 72_000 };
    if source != tuf_core::policy::PowerSource::Ac
        || cooling::rpm(&paths.sys)
            .iter()
            .any(|r| !matches!(r, Some(1001..=7999)))
        || !(10_000..limit).contains(&cpu::tctl(&paths.sys)?)
    {
        return Err(Error::other(
            "requires conventional AC, spinning fans and CPU thermal headroom",
        ));
    }
    let (address, adapter_inode) = active_identity(&paths.sys)?;
    let p = Preview {
        boot: super::boot_id(&paths.boot)?,
        address,
        adapter_inode,
        supergfx_owner: isolated(paths, c, trial)?,
        cooling,
        frequency: cpu::frequency(&paths.sys)?,
        bounds_khz: cpu::bounds(&paths.sys)?,
        sequence,
        workload,
    };
    if !p.valid() {
        return Err(Error::other(
            "requires Balanced, factory fans and compatible boosted AMD P-State",
        ));
    }
    Ok(p)
}

#[test]
fn a_clear_slowdown_flag_requires_complete_clock_event_evidence() {
    use serde_json::{Value, json};
    let clean = json!({
        "driver_limit_mw":null,
        "hardware_or_thermal_slowdown":false,
        "unrecognized_throttle_mask":null,
        "throttle_query_error":null,
        "throttle_reasons":"ThrottleReasons(GPU_IDLE)"
    });
    assert!(check_telemetry(&clean).is_ok());
    for (field, bad) in [
        ("unrecognized_throttle_mask", json!(1_u64 << 40)),
        ("unrecognized_throttle_mask", json!("unknown")),
        ("throttle_query_error", json!("Not Supported")),
        ("throttle_query_error", json!(false)),
        ("throttle_reasons", Value::Null),
        ("throttle_reasons", json!("")),
        ("throttle_reasons", json!("  ")),
    ] {
        let mut sample = clean.clone();
        sample[field] = bad;
        assert!(check_telemetry(&sample).is_err(), "{field}");
        sample.as_object_mut().unwrap().remove(field);
        assert!(check_telemetry(&sample).is_err(), "missing {field}");
    }
}
