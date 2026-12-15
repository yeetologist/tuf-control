//! systemd Accept=yes. No caller-selected programs or filesystem paths.
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Error, Result, Write},
    path::Path,
};
use tuf_core::{Active, Config, Limits, Profile};
use tuf_hardware::power::*;
use tuf_protocol::{Request, decode};
const DB: &str = "/var/lib/tuf-control/config.json";
const ACTIVE: &str = "/run/tuf-control.active";
const PENDING: &str = "/var/lib/tuf-control/undervolted";
const ORIGINAL: &str = "/run/tuf-control.snapshot";
const FAULT: &str = "/var/lib/tuf-control/interrupted";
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
    fs::File::open(Path::new(path).parent().unwrap())?.sync_all()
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
    c.revision += 1;
    let data = serde_json::to_vec_pretty(c)?;
    if data.len() > 200000 {
        return Err(Error::other("profile database exceeds size limit"));
    }
    if Path::new(DB).try_exists()? {
        write(&format!("{DB}.previous"), &fs::read(DB)?)?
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
fn activate(
    c: &Config,
    id: String,
    profile: Profile,
    pin: bool,
    auto: bool,
    src: usize,
) -> Result<Value> {
    check_model()?;
    if !c.valid_profile(&profile) {
        return Err(Error::other("invalid draft"));
    }
    let p = c.target(&profile, auto);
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
            return Err(e);
        }
    };
    if supply()? != src {
        let _ = safe();
        return Err(Error::other("power changed; check recovery"));
    }
    if p.cpu.0[4] == 0 {
        remove(PENDING)?;
        if profile.cpu.0[4] != 0 {
            warnings.push("undervolt blocked; CO 0 requested".into())
        }
    }
    if auto && p.hz.is_some() {
        warnings.push("display switching requires a desktop client".into())
    }
    let a = Active {
        id,
        profile: p,
        source: src,
        pin,
        warnings,
    };
    write(ACTIVE, &serde_json::to_vec(&a)?)?;
    remove(FAULT)?;
    Ok(json!(a))
}
fn restore() -> Result<()> {
    let (src, mode, limits, epp): (usize, String, Limits, Option<String>) =
        read(ORIGINAL)?.ok_or(Error::other("no snapshot this boot"))?;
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
fn handle(op: &str) -> Result<Value> {
    let lock = fs::File::create("/run/tuf-control.lock")?;
    if op == "auto" {
        lock.lock()?
    } else {
        lock.try_lock()
            .map_err(|_| Error::other("busy: transaction or benchmark in progress"))?;
    }
    if op == "shutdown" {
        remove(PENDING)?;
        return Ok(json!("shutdown"));
    }
    let req = if op == "auto" {
        None
    } else {
        Some(decode(io::stdin().lock())?)
    };
    if matches!(req, Some(Request::Safe | Request::Restore)) {
        write(FAULT, b"recovery requested")?;
        safe()?;
        let mut c = read::<Config>(DB)?.unwrap_or_default();
        c.automatic = false;
        c.allow_co = false;
        c.restore_co = false;
        save(&mut c)?;
        if matches!(req, Some(Request::Restore)) {
            restore()?;
        }
        remove(FAULT)?;
        return Ok(json!("automation disabled, CO 0 requested; GPU unchanged"));
    }
    let mut c: Config = read(DB)?.unwrap_or_default();
    if !c.valid() {
        return Err(Error::other("invalid stored profile data"));
    }
    let mut active: Option<Active> = read(ACTIVE)?;
    let blocked = Path::new(FAULT).try_exists()?;
    if Path::new(PENDING).try_exists()? && fs::read_to_string(PENDING)? != boot()? {
        c.restore_co = false;
        c.allow_co = false;
        save(&mut c)?;
        remove(PENDING)?;
    }
    match req {
        Some(Request::Status) => Ok(
            json!({"config":c,"active":active,"blocked":blocked,"source":supply().ok(),"platform":platform().ok(),"boost":fs::read_to_string("/sys/devices/system/cpu/cpufreq/boost")?.trim()}),
        ),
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
                return Err(Error::other("run tufctl recover safe first"));
            }
            let stored = c.profiles.get(&id).ok_or(Error::other("unknown profile"))?;
            activate(
                &c,
                id,
                draft.unwrap_or_else(|| stored.clone()),
                pin,
                false,
                supply()?,
            )
        }
        None => {
            if blocked {
                return Err(Error::other(
                    "automatic restore blocked by interrupted transaction",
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
            let p = active
                .map(|a| a.profile)
                .unwrap_or_else(|| c.profiles[&id].clone());
            activate(&c, id, p, pin, true, src)
        }
        _ => unreachable!(),
    }
}
fn main() {
    let op = std::env::args().nth(1).unwrap_or_default();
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
    println!("{reply}")
}
