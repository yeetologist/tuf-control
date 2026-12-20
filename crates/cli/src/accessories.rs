use serde_json::{Value, json};
use std::io::{Error, Result};
use tuf_core::accessory::{Change, Device, Lighting, Speed};
use tuf_protocol::{Request, accessory_request, call};

fn rgb(s: &str) -> Result<[u8; 3]> {
    let raw = s
        .strip_prefix('#')
        .filter(|v| v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| Error::other("RGB requires #RRGGBB"))?;
    let [_, r, g, b] = u32::from_str_radix(raw, 16)
        .map_err(Error::other)?
        .to_be_bytes();
    Ok([r, g, b])
}
fn speed(s: &str) -> Result<Speed> {
    match s {
        "slow" => Ok(Speed::Slow),
        "medium" => Ok(Speed::Medium),
        "fast" => Ok(Speed::Fast),
        _ => Err(Error::other("speed must be slow, medium or fast")),
    }
}
fn lighting(args: &[&str]) -> Result<Lighting> {
    Ok(match args {
        ["static", color] => Lighting::Static { rgb: rgb(color)? },
        ["breathe", color, sp] => Lighting::Breathe {
            rgb: rgb(color)?,
            speed: speed(sp)?,
        },
        ["rainbow-cycle", sp] => Lighting::RainbowCycle { speed: speed(sp)? },
        ["rainbow-wave", sp] => Lighting::RainbowWave { speed: speed(sp)? },
        ["pulse", color, sp] => Lighting::Pulse {
            rgb: rgb(color)?,
            speed: speed(sp)?,
        },
        _ => return Err(Error::other(super::HELP)),
    })
}
fn setting(info: &Value, args: &[&str]) -> Result<Change> {
    let revision = || {
        info["revision"]
            .as_u64()
            .ok_or_else(|| Error::other("lighting policy unavailable"))
    };
    Ok(match args {
        ["brightness", v @ ("0" | "1" | "2" | "3")] => Change::Set {
            device: Device::Brightness,
            value: v.parse().map_err(Error::other)?,
        },
        ["overdrive", v @ ("on" | "off")] => Change::Set {
            device: Device::Overdrive,
            value: u8::from(*v == "on"),
        },
        ["brightness" | "overdrive", "restore"] => {
            let device = if args[0] == "brightness" {
                Device::Brightness
            } else {
                Device::Overdrive
            };
            Change::Restore {
                device,
                value: serde_json::from_value(info[device.name()]["previous"].clone())
                    .map_err(|_| Error::other("no matching previous setting"))?,
            }
        }
        ["rgb", "preset", id] => Change::Preset {
            id: (*id).into(),
            revision: revision()?,
            lighting: serde_json::from_value(info["presets"][*id].clone())
                .map_err(|_| Error::other("unknown lighting preset"))?,
        },
        ["rgb", args @ ..] => Change::Manual {
            revision: revision()?,
            lighting: lighting(args)?,
        },
        _ => return Err(Error::other(super::HELP)),
    })
}
fn prepare(info: &Value, args: &[&str]) -> Result<(Request, bool)> {
    let (args, apply) = match args {
        [rest @ .., "--apply"] => (rest, true),
        _ => (args, false),
    };
    if info["age_ms"].as_u64().is_none_or(|v| v >= 15_000) {
        return Err(Error::other("stale ASUS status"));
    }
    Ok((accessory_request(info, setting(info, args)?)?, apply))
}
pub(super) fn run(args: &[&str]) -> Result<Value> {
    let status = call(Request::AccessoriesStatus)?;
    if args == ["status"] {
        return Ok(status);
    }
    let (req, apply) = prepare(&status, args)?;
    if apply {
        return call(req);
    }
    let Request::AccessoryApply {
        change,
        expected,
        sequence,
    } = req
    else {
        return Err(Error::other("invalid ASUS preview"));
    };
    let visual = change.device() == Device::Rgb;
    Ok(
        json!({"applied":false,"requested":change,"observed":expected,"sequence":sequence,"visual_confirmation_required":visual,"readback_supported":!visual}),
    )
}

#[test]
fn previews_require_explicit_apply_and_strict_rgb() -> Result<()> {
    let info = json!({"enabled":true,"age_ms":1,"revision":4,"rgb":{"writable":true,"sequence":0,"observed":{"inode":2,"value":null}},"brightness":{"writable":true,"sequence":5,"observed":{"inode":2,"value":0},"previous":1}});
    assert!(!prepare(&info, &["brightness", "1"])?.1);
    assert!(prepare(&info, &["brightness", "restore", "--apply"])?.1);
    assert!(!prepare(&info, &["rgb", "static", "#12ABef"])?.1);
    assert_eq!(rgb("#12ABef")?, [18, 171, 239]);
    for color in ["#aé123", "#12345g", "123456", "#+12345", "#123"] {
        assert!(rgb(color).is_err());
    }
    for args in [
        &["brightness", "4"][..],
        &["brightness", "+1"],
        &["overdrive", "restore"],
        &["rgb", "static", "#123456", "fast"],
        &["rgb", "preset", "missing"],
        &["brightness", "1", "--apply", "--apply"],
    ] {
        assert!(prepare(&info, args).is_err());
    }
    Ok(())
}
