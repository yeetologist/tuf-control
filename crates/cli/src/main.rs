use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
    process::Command,
};
use tuf_core::{Config, Fan, Profile};
use tuf_hardware::{Action, execute};
use tuf_protocol::{
    Request::{Apply, Inspect, ResetCo, Restore, Safe, Save, Status},
    call,
};
const HELP:&str="tufctl status [--json] | inspect | export | import FILE | defaults
profile list | show ID | apply ID [--pin] | duplicate ID NEW | rename ID NAME | delete ID | put ID FILE
fan list | put ID FILE | delete ID | verify ID
gpu list | mode Hybrid|AsusMuxDgpu|Integrated | charge 40..100 | screen 60|165
automation enable|disable|map BATTERY USB_C AC
undervolt lock|allow-experimental|restore-experimental|reset
recover safe|restore | benchmark [tuf-bench args]";
fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let a = args
        .iter()
        .map(String::as_str)
        .filter(|s| *s != "--json")
        .collect::<Vec<_>>();
    if a.is_empty() || a == ["--help"] {
        println!("{HELP}");
        return Ok(());
    }
    if let ["benchmark", rest @ ..] = a.as_slice() {
        let status = Command::new("/run/wrappers/bin/sudo")
            .arg("/run/current-system/sw/bin/tuf-bench")
            .args(rest)
            .status()?;
        std::process::exit(status.code().unwrap_or(1))
    }
    let out = match a.as_slice() {
        ["defaults"] => json!(Config::default()),
        ["status"] => call(Status)?,
        ["inspect"] => call(Inspect)?,
        ["recover", "safe"] => call(Safe)?,
        ["recover", "restore"] => call(Restore)?,
        ["undervolt", "reset"] => call(ResetCo)?,
        ["profile", "apply", id] | ["profile", "apply", id, "--pin"] => {
            let mut r = call(Apply {
                id: id.to_string(),
                draft: None,
                pin: a.len() == 4,
            })?;
            if let Some(hz) = r["profile"]["hz"].as_u64() {
                r["screen"] = json!(execute(Action::Screen(hz == 165)));
            }
            r
        }
        ["charge", v] => {
            json!(execute(Action::Charge(charge_limit(v)?)).map_err(Error::other)?)
        }
        ["screen", v @ ("60" | "165")] => {
            json!(execute(Action::Screen(*v == "165")).map_err(Error::other)?)
        }
        ["gpu", "list"] => call(Inspect)?["gpu_profiles"].clone(),
        ["gpu", "mode", v] => {
            let name = ["Hybrid", "AsusMuxDgpu", "Integrated"]
                .into_iter()
                .find(|x| x == v)
                .ok_or_else(|| Error::other("unknown mode"))?;
            json!(execute(Action::Graphics(name)).map_err(Error::other)?)
        }
        _ => return settings(&a),
    };
    show(&out)
}
fn charge_limit(value: &str) -> Result<i32> {
    value
        .parse()
        .ok()
        .filter(|n| (40..=100).contains(n))
        .ok_or_else(|| Error::other("Charge limit must be between 40 and 100"))
}
#[test]
fn charge_bounds() {
    for v in ["40", "100"] {
        assert!(charge_limit(v).is_ok());
    }
    for v in ["39", "101", "unknown"] {
        assert!(charge_limit(v).is_err());
    }
}
fn settings(a: &[&str]) -> Result<()> {
    let s = call(Status)?;
    let mut c: Config = serde_json::from_value(s["config"].clone())?;
    let get = |id: &str| {
        c.profiles
            .get(id)
            .cloned()
            .ok_or_else(|| Error::other("unknown profile"))
    };
    match a {
        ["export"] => return show(&s["config"]),
        ["import", path] => {
            let mut n: Config = serde_json::from_slice(&fs::read(path)?)?;
            n.revision = c.revision;
            n.automatic = false;
            n.allow_co = false;
            n.restore_co = false;
            c = n;
        }
        ["profile", "list"] => return show(&json!(c.profiles)),
        ["profile", "show", id] => return show(&json!(get(id)?)),
        ["profile", "duplicate", id, new] if !c.profiles.contains_key(*new) => {
            let mut p = get(id)?;
            p.name = new.to_string();
            c.profiles.insert(new.to_string(), p);
        }
        ["profile", "rename", id, name] => {
            let mut p = get(id)?;
            p.name = name.to_string();
            c.profiles.insert(id.to_string(), p);
        }
        ["profile", "delete", id] => {
            c.profiles.remove(*id);
        }
        ["profile", "put", id, file] => {
            let p: Profile = serde_json::from_slice(&fs::read(file)?)?;
            c.profiles.insert(id.to_string(), p);
        }
        ["fan", "list"] => return show(&json!(c.fans)),
        ["fan", "verify", id] => {
            tuf_hardware::power::verify_curve(
                c.fans
                    .get(*id)
                    .ok_or_else(|| Error::other("unknown fan preset"))?,
            )?;
            return show(&json!("curve points match"));
        }
        ["fan", "put", id, file] => {
            let f: Fan = serde_json::from_slice(&fs::read(file)?)?;
            c.fans.insert(id.to_string(), f);
        }
        ["fan", "delete", id] => {
            c.fans.remove(*id);
        }
        ["automation", "enable"] => c.automatic = true,
        ["automation", "disable"] => c.automatic = false,
        ["automation", "map", bat, usb, ac] => {
            c.mapping = [bat.to_string(), usb.to_string(), ac.to_string()];
        }
        ["undervolt", "lock"] => {
            c.allow_co = false;
            c.restore_co = false;
        }
        ["undervolt", "allow-experimental"] => c.allow_co = true,
        ["undervolt", "restore-experimental"] if c.allow_co => c.restore_co = true,
        _ => return Err(Error::other(HELP)),
    }
    show(&call(Save { config: c })?)
}
fn show(v: &Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}
