mod charge;
mod controller;
mod server;
mod upower;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Error, Read, Result, Write},
    path::Path,
};
use tuf_core::{Active, Config, Limits, Profile};
use tuf_hardware::power::{
    Failure, Machine, apply, boost_off, check_model, co, cooling, current, epps, inspect, platform,
    set_platform, supply, transaction,
};
use tuf_protocol::{Request, decode};
const DB: &str = "/var/lib/tuf-control/config.json";
const ACTIVE: &str = "/run/tuf-control.active";
const PENDING: &str = "/var/lib/tuf-control/undervolted";
const ORIGINAL: &str = "/run/tuf-control.snapshot";
const ROLLED_BACK: &str = "/var/lib/tuf-control/last-fallback";
const FAULT: &str = "/var/lib/tuf-control/interrupted";
const BENCHMARK: &str = "/var/lib/tuf-bench";
fn asusd_owner(bus: &zbus::blocking::fdo::DBusProxy<'_>) -> Option<bool> {
    let name = zbus::names::BusName::try_from("xyz.ljones.Asusd").ok()?;
    bus.name_has_owner(name).ok()
}
fn benchmark_clear(directory: &Path) -> Result<()> {
    use std::io::ErrorKind;
    match directory.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Ok(dir) if dir.is_dir() => (),
        _ => return Err(Error::other("legacy benchmark state directory unavailable")),
    }
    match directory.join("active.json").symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(Error::other(
            "legacy benchmark active or interrupted; inspect recovery state",
        )),
        Err(_) => Err(Error::other("legacy benchmark marker unavailable")),
    }
}
fn remove(path: &str) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}
fn write(path: &str, bytes: &[u8]) -> Result<()> {
    let tmp = format!("{path}.new");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(tmp, path)?;
    fs::File::open(
        Path::new(path)
            .parent()
            .ok_or_else(|| Error::other("missing parent directory"))?,
    )?
    .sync_all()
}
fn read<T: serde::de::DeserializeOwned>(path: &str) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(serde_json::from_slice(&b)?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn save(c: &mut Config) -> Result<()> {
    if !c.valid() {
        return Err(Error::other("invalid settings"));
    }
    c.revision = c
        .revision
        .checked_add(1)
        .ok_or_else(|| Error::other("revision exhausted"))?;
    let data = serde_json::to_vec_pretty(c)?;
    if data.len() > 200_000 {
        return Err(Error::other("profile database exceeds size limit"));
    }
    if Path::new(DB).try_exists()? {
        write(&format!("{DB}.previous"), &fs::read(DB)?)?;
    }
    write(DB, &data)
}
fn boot() -> Result<String> {
    fs::read_to_string("/proc/sys/kernel/random/boot_id")
}
fn safe() -> Result<()> {
    check_model()?;
    let b = boost_off();
    let c = co(0);
    let f = platform().and_then(|m| cooling(&m, None));
    remove(ACTIVE)?;
    b.and(c).and(f)?;
    remove(PENDING)
}
fn failure_state(failure: &Failure, fault: &str, fallback: &str, pending: &str) -> Result<()> {
    let message = failure.to_string();
    if failure.fallback.is_ok() {
        write(fallback, message.as_bytes())?;
        remove(pending)?;
        remove(fault)
    } else {
        write(fault, message.as_bytes())
    }
}

fn notice(blocked: bool) -> Option<String> {
    let path = if blocked { FAULT } else { ROLLED_BACK };
    fs::read_to_string(path)
        .ok()
        .map(|message| message.chars().take(1024).collect())
}

fn activate(
    c: &Config,
    id: String,
    profile: &Profile,
    pin: bool,
    auto: bool,
    src: usize,
) -> Result<Value> {
    check_model()?;
    if !c.valid_profile(profile) {
        return Err(Error::other("invalid draft"));
    }
    let p = c.target(profile, auto);
    if src != supply()? {
        return Err(Error::other("supply changed"));
    }
    let initial = platform()?;
    let before = current()?;
    let epp = epps(None)?.first().cloned();
    if !Path::new(ORIGINAL).try_exists()? {
        write(
            ORIGINAL,
            &serde_json::to_vec(&(src, &initial, before, &epp))?,
        )?;
    }
    write(FAULT, b"incomplete profile transaction")?;
    if p.cpu.0[4] < 0 {
        write(PENDING, boot()?.as_bytes())?;
    }
    let mut machine = Machine {
        p: &p,
        fan: c.fans.get(&p.fan),
        src,
        original: initial,
        before,
        epp,
    };
    let mut warnings = match transaction(&mut machine) {
        Ok(w) => w,
        Err(e) => {
            remove(ACTIVE)?;
            failure_state(&e, FAULT, ROLLED_BACK, PENDING)?;
            return Err(Error::other(e.to_string()));
        }
    };
    if supply()? != src {
        write(FAULT, b"Power source changed after applying the profile")?;
        safe()?;
        return Err(Error::other("power changed; check recovery"));
    }
    if p.cpu.0[4] == 0 {
        remove(PENDING)?;
        if profile.cpu.0[4] != 0 {
            warnings.push("undervolt blocked; CO 0 requested".into());
        }
    }
    if auto && p.hz.is_some() {
        warnings.push("display switching requires a desktop client".into());
    }
    let a = Active {
        id,
        profile: p,
        source: src,
        pin,
        warnings,
    };
    write(ACTIVE, &serde_json::to_vec(&a)?)?;
    remove(ROLLED_BACK)?;
    remove(FAULT)?;
    Ok(json!(a))
}
fn restore() -> Result<()> {
    let (src, mode, limits, epp): (usize, String, Limits, Option<String>) =
        read(ORIGINAL)?.ok_or_else(|| Error::other("no snapshot this boot"))?;
    if supply()? != src {
        return Err(Error::other("original power source required"));
    }
    set_platform(&mode)?;
    cooling(&mode, None)?;
    if let Some(e) = epp {
        epps(Some(&e))?;
    }
    apply(limits, &format!("{src}:{mode}"))?;
    remove(ORIGINAL)
}
fn legacy_charge(percent: u8) -> Result<Value> {
    if !(40..=100).contains(&percent) {
        return Err(Error::other("charge limit must be 40..=100"));
    }
    check_model()?;
    tuf_hardware::execute(tuf_hardware::Action::Charge(i32::from(percent)))
        .map_err(Error::other)?;
    let actual = tuf_hardware::battery::discover(Path::new("/sys"))?.threshold()?;
    if actual != percent {
        return Err(Error::other("legacy charge limit mismatch"));
    }
    Ok(json!({"threshold_percent":actual,"verified":true,"owner":"asusd"}))
}
fn handle(op: &str) -> Result<Value> {
    let lock = fs::File::create("/run/tuf-control.lock")?;
    if op == "auto" {
        lock.lock()?;
    } else {
        lock.try_lock()
            .map_err(|_| Error::other("busy: transaction or benchmark in progress"))?;
    }
    if op == "shutdown" {
        if fs::read_to_string(PENDING).ok().as_deref() == Some(boot()?.as_str()) {
            remove(PENDING)?;
        }
        return Ok(json!("shutdown"));
    }
    let req = if op == "auto" {
        None
    } else {
        Some(decode(io::stdin().lock())?)
    };
    dispatch(req)
}
fn is_central_only(req: &Request) -> bool {
    matches!(
        req,
        Request::Charge { .. }
            | Request::SaveCharge { .. }
            | Request::FullOnce { .. }
            | Request::CancelFull
            | Request::RestoreCharge
            | Request::BenchmarkHistory {}
            | Request::BenchmarkSensors {}
            | Request::BenchmarkWindow {}
            | Request::BenchmarkCandidate { .. }
            | Request::BenchmarkBaseline {}
            | Request::BenchmarkGpu { .. }
            | Request::CpuStatus
            | Request::CpuProbe
            | Request::CpuApply { .. }
            | Request::CpuRestore { .. }
            | Request::CpuRestoreReduced { .. }
            | Request::CpuReduceKeep { .. }
            | Request::CpuReduce
            | Request::CoolingStatus
            | Request::CoolingRevalidate { .. }
            | Request::CoolingApply { .. }
            | Request::BatteryStatus
            | Request::AccessoriesStatus
            | Request::AccessoryApply { .. }
            | Request::GpuStatus {}
            | Request::GpuProbe {}
            | Request::GpuCurve {}
            | Request::GpuAudit {}
            | Request::GpuSwitch { .. }
            | Request::GpuReviewMux { .. }
            | Request::PowerdStatus {}
            | Request::PowerdPreview { .. }
            | Request::RenderStart { .. }
            | Request::RenderPulse { .. }
            | Request::RenderFinish { .. }
            | Request::PowerdSessionPreview {}
            | Request::PowerdSessionStart { .. }
            | Request::PowerdStart { .. }
            | Request::PowerdRevert { .. }
            | Request::DisplayPolicy
            | Request::Capabilities
            | Request::Explain {}
            | Request::CommandPreview { .. }
            | Request::ApplicationRules {}
            | Request::ExplainApps { .. }
            | Request::WorkloadRestore { .. }
            | Request::WorkloadActivate { .. }
            | Request::AutomationPreview { .. }
            | Request::PolicyStatus
            | Request::PolicyPlan { .. }
            | Request::PolicySave { .. }
            | Request::PolicyHistory
            | Request::PolicyRestoreRevision { .. }
            | Request::PolicyMigrate { .. }
            | Request::PolicyImport { .. }
            | Request::PolicyExport { .. }
            | Request::PolicyPresetUsers { .. }
    )
}
fn dispatch(req: Option<Request>) -> Result<Value> {
    if let Some(Request::Charge { percent }) = req {
        return legacy_charge(percent);
    }
    let benchmark = benchmark_clear(Path::new(BENCHMARK));
    if matches!(req, None | Some(Request::Apply { .. } | Request::Restore))
        && let Err(e) = benchmark
    {
        return Err(e);
    }
    if let Some(Request::Safe | Request::Restore) = req {
        return recover(matches!(req, Some(Request::Restore)));
    }
    if req.as_ref().is_some_and(is_central_only) {
        return Err(Error::other("requires central deployment"));
    }
    let mut c: Config = read(DB)?.unwrap_or_default();
    if !c.valid() {
        return Err(Error::other("invalid stored profile data"));
    }
    let active: Option<Active> = read(ACTIVE)?;
    let blocked = Path::new(FAULT).try_exists()?;
    if Path::new(PENDING).try_exists()? && fs::read_to_string(PENDING)? != boot()? {
        c.restore_co = false;
        c.allow_co = false;
        if !matches!(req, Some(Request::Status | Request::Inspect)) {
            save(&mut c)?;
            remove(PENDING)?;
        }
    }
    match req {
        Some(Request::Status) => Ok(json!({
            "config": c,
            "active": active,
            "blocked": blocked || benchmark.is_err(),
            "benchmark_blocker": benchmark.err().map(|e| e.to_string()),
            "failure": notice(blocked),
            "source": supply().ok(),
            "platform": platform().ok(),
            "boost": fs::read_to_string("/sys/devices/system/cpu/cpufreq/boost")?.trim()
        })),
        Some(Request::Inspect) => Ok(inspect()),
        Some(Request::ResetCo) => {
            check_model()?;
            co(0)?;
            remove(PENDING)?;
            remove(ACTIVE)?;
            Ok(json!("CO 0 requested"))
        }
        Some(Request::Save { config: mut new }) => {
            if new.revision != c.revision || !new.valid() {
                return Err(Error::other("invalid or stale settings; reload first"));
            }
            if c.allow_co && !new.allow_co {
                check_model()?;
                co(0)?;
                remove(PENDING)?;
                remove(ACTIVE)?;
            }
            save(&mut new)?;
            Ok(json!("saved; apply to activate"))
        }
        Some(Request::Apply { id, draft, pin }) => {
            if blocked {
                let reason =
                    notice(true).unwrap_or_else(|| "interrupted profile transaction".into());
                return Err(Error::other(format!(
                    "{reason}; run tufctl recover safe first"
                )));
            }
            let stored = c
                .profiles
                .get(&id)
                .ok_or_else(|| Error::other("unknown profile"))?;
            activate(
                &c,
                id,
                draft.as_ref().unwrap_or(stored),
                pin,
                false,
                supply()?,
            )
        }
        None => automatic(&c, active, blocked),
        Some(Request::Safe | Request::Restore) => Err(Error::other("unexpected recovery request")),
        Some(_) => Err(Error::other("requires central deployment")),
    }
}
fn recover(restore_snapshot: bool) -> Result<Value> {
    write(FAULT, b"recovery requested")?;
    safe()?;
    let mut c = read::<Config>(DB)?.unwrap_or_default();
    c.automatic = false;
    c.allow_co = false;
    c.restore_co = false;
    save(&mut c)?;
    if restore_snapshot {
        restore()?;
    }
    remove(ROLLED_BACK)?;
    remove(FAULT)?;
    Ok(json!("automation disabled, CO 0 requested; GPU unchanged"))
}
fn automatic(c: &Config, mut active: Option<Active>, blocked: bool) -> Result<Value> {
    if blocked {
        return Err(Error::other(
            "automatic restore blocked by interrupted transaction",
        ));
    }
    if Path::new(ROLLED_BACK).try_exists()? {
        return Ok(json!(
            "automatic restore paused after fallback; apply manually or recover"
        ));
    }
    let src = supply()?;
    if active.as_ref().is_some_and(|a| a.source != src) {
        remove(ACTIVE)?;
        active = None;
        if !c.automatic {
            safe()?;
            return Ok(json!("source changed; safe mode"));
        }
    }
    let Some(id) = c.select(src, active.as_ref()) else {
        return Ok(json!("no automatic policy"));
    };
    let pin = active.as_ref().is_some_and(|a| a.pin);
    let profile = active
        .as_ref()
        .filter(|a| a.id == id)
        .map(|a| &a.profile)
        .or_else(|| c.profiles.get(&id))
        .ok_or_else(|| Error::other("unknown automatic profile"))?;
    activate(c, id, profile, pin, true, src)
}
fn main() {
    let op = std::env::args().nth(1).unwrap_or_default();
    if op == "boost-guard" {
        let id = std::env::args().nth(2).unwrap_or_default();
        if let Err(error) = controller::powerd::session::guard(&id) {
            eprintln!("Boost guard stopped: {error}");
            std::process::exit(1);
        }
        return;
    }
    if op == "nvml-sample" {
        let mut address = String::new();
        let v = io::stdin()
            .take(19)
            .read_to_string(&mut address)
            .and_then(|_| match address.strip_prefix("audit:") {
                Some(bdf) => tuf_hardware::graphics::audit(bdf),
                None => tuf_hardware::graphics::probe(&address),
            })
            .unwrap_or_else(|e| json!({"error":e.to_string()}));
        println!("{v}");
        return;
    }
    if matches!(op.as_str(), "power-event" | "resume-event") {
        if let Err(e) = server::notify(op == "resume-event") {
            eprintln!("power event failed: {e}");
            std::process::exit(1);
        }
        return;
    }
    if matches!(op.as_str(), "observe" | "managed" | "baseline") {
        if let Err(e) = server::run(&op) {
            eprintln!("controller failed: {e}");
            std::process::exit(1)
        }
        return;
    }
    let reply = match handle(&op) {
        Ok(result) => json!({"result":result}),
        Err(e) => {
            eprintln!("{e}");
            if !op.is_empty() {
                std::process::exit(1)
            }
            json!({"error":e.to_string()})
        }
    };
    println!("{reply}");
}

#[test]
fn fallback_marker_lifecycle() -> Result<()> {
    use tuf_hardware::power::Stage;
    let root = std::env::temp_dir().join(format!("tuf-state-{}", std::process::id()));
    fs::create_dir(&root)?;
    let path = |name: &str| root.join(name).to_string_lossy().into_owned();
    let fault = path("fault");
    let fallback = path("fallback");
    let pending = path("pending");
    write(&fault, b"interrupted")?;
    write(&pending, b"pending")?;
    let mut failure = Failure {
        stage: Stage::Cpu,
        cause: Error::other("STAPM mismatch"),
        fallback: Err(Error::other("power changed")),
    };
    failure_state(&failure, &fault, &fallback, &pending)?;
    assert!(fs::read_to_string(&fault)?.contains("fallback failed"));
    assert!(Path::new(&pending).try_exists()?);
    assert!(!Path::new(&fallback).try_exists()?);
    failure.fallback = Ok(());
    failure_state(&failure, &fault, &fallback, &pending)?;
    assert!(!Path::new(&fault).try_exists()?);
    assert!(!Path::new(&pending).try_exists()?);
    assert!(fs::read_to_string(&fallback)?.contains("STAPM mismatch"));
    fs::remove_dir_all(root)
}
