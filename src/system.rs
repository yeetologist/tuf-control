use crate::{Limits, Policy};
use std::{
    fs,
    io::{Read, Write},
    os::unix::net::UnixStream,
    process::Command,
    time::Duration,
};
fn read(p: &str) -> String {
    fs::read_to_string(p).unwrap_or_default().trim().into()
}
fn sensor(kind: &str, field: &str, scale: f32, unit: &str) -> String {
    for i in 0..32 {
        let h = format!("/sys/class/hwmon/hwmon{i}");
        if read(&format!("{h}/name")) == kind {
            if let Ok(v) = read(&format!("{h}/{field}")).parse::<f32>() {
                return format!("{:.1} {unit}", v / scale);
            }
        }
    }
    "—".into()
}
pub fn ac() -> bool {
    read("/sys/class/power_supply/ACAD/online") == "1"
}
pub fn stats() -> [String; 6] {
    [
        sensor("k10temp", "temp1_input", 1000., "°C"),
        sensor("amdgpu", "power1_average", 1e6, "W"),
        sensor("amdgpu", "temp1_input", 1000., "°C"),
        format!("{}%", read("/sys/class/power_supply/BAT1/capacity")),
        if read("/sys/devices/system/cpu/cpufreq/boost") == "1" {
            "On"
        } else {
            "Off"
        }
        .into(),
        format!(
            "{}%",
            read("/sys/class/power_supply/BAT1/charge_control_end_threshold")
        ),
    ]
}
#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Apply(Limits),
    Configure(Policy),
    Restore,
    Safe,
    Charge(i32),
    Screen(bool),
    Graphics(&'static str),
}
pub fn status() -> Result<Option<Policy>, String> {
    let response = cpu("status")?;
    if response == "OK" {
        return Ok(None);
    }
    response
        .strip_prefix("POLICY ")
        .and_then(|s| s.strip_suffix("\nOK"))
        .and_then(Policy::decode)
        .map(Some)
        .ok_or("Invalid policy reply".into())
}
fn cpu(command: &str) -> Result<String, String> {
    let mut stream = UnixStream::connect("/run/tuf-control.sock").map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "Socket access denied. Log out and back in for tuf-control group membership."
                .to_string()
        }
        _ => format!("CPU service unavailable. Activate the NixOS module: {e}"),
    })?;
    let mut response = String::new();
    let send = || -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(20)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(command.as_bytes())?;
        stream.shutdown(std::net::Shutdown::Write)?;
        stream.take(512).read_to_string(&mut response)?;
        Ok(())
    };
    send().map_err(|e| format!("CPU response lost; check hardware state: {e}"))?;
    match response.trim() {
        "OK" => Ok("OK".into()),
        r if command == "status" && r.ends_with("\nOK") => Ok(r.to_string()),
        "" => Err("CPU service ended without a reply; verify settings".into()),
        other => Err(other.into()),
    }
}
fn run(bin: &str, args: &[String]) -> Result<String, String> {
    let out = Command::new("/run/current-system/sw/bin/timeout")
        .arg("90")
        .arg(bin)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        return Err(if msg.trim().is_empty() {
            "Cancelled or timed out. Check current settings.".into()
        } else {
            msg.trim().chars().take(130).collect()
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().into())
}
pub fn gpu() -> String {
    run("/run/current-system/sw/bin/supergfxctl", &["-g".into()])
        .unwrap_or_else(|_| "Unavailable".into())
}
fn panel(json: &str) -> Result<String, String> {
    let outputs: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    outputs
        .as_object()
        .and_then(|o| {
            o.iter()
                .find(|(name, v)| name.starts_with("eDP-") && v["current_mode"].is_number())
        })
        .map(|(name, _)| name.clone())
        .ok_or_else(|| "No active internal display found".into())
}
#[test]
fn detects_active_screen() {
    for name in ["eDP-1", "eDP-2"] {
        let json = serde_json::json!({(name):{"current_mode":0},"DP-1":{"current_mode":1},"eDP-3":{"current_mode":null}});
        assert_eq!(panel(&json.to_string()).unwrap(), name);
    }
    assert!(panel("{}").is_err());
}
pub fn execute(a: Action) -> Result<String, String> {
    use Action::*;
    match a {
        Configure(p) => {
            cpu(&format!("configure {}", p.encode()))?;
            Ok(match p.mode {
                0 => "Automation disabled · current hardware unchanged",
                1 => "Draft applied · future successful CPU applies will be remembered",
                _ => "Saved · source profiles take effect on boot, resume or power change",
            }
            .into())
        }
        Charge(v) => {
            run(
                "/run/current-system/sw/bin/asusctl",
                &["battery".into(), "limit".into(), v.to_string()],
            )?;
            Ok(format!("Charge limit requested: {v}%"))
        }
        Screen(high) => {
            let hz = if high { "165.003" } else { "60.000" };
            run(
                "/run/current-system/sw/bin/niri",
                &[
                    "msg".into(),
                    "output".into(),
                    panel(&run(
                        "/run/current-system/sw/bin/niri",
                        &["msg".into(), "-j".into(), "outputs".into()],
                    )?)?,
                    "mode".into(),
                    format!("2560x1440@{hz}"),
                ],
            )?;
            Ok(format!("Panel set to {hz} Hz"))
        }
        Graphics(mode) => {
            let s = run(
                "/run/current-system/sw/bin/supergfxctl",
                &["-m".into(), mode.into()],
            )?;
            Ok(format!(
                "{mode} requested. Logout or reboot may be required. {s}"
            ))
        }
        _ => {
            let mut args = Vec::new();
            let msg = match a {
                Apply(x) => {
                    args.push("apply".into());
                    args.extend(x.args());
                    format!(
                        "Applied {} / {} / {} W · CO {} acknowledged",
                        x.0[0], x.0[1], x.0[2], x.0[4]
                    )
                }
                Safe => {
                    args.push("safe".into());
                    "Automation off · boost off · CO reset acknowledged".into()
                }
                Restore => {
                    args.push("restore".into());
                    "Automation off · originals restored · CO reset acknowledged".into()
                }
                _ => unreachable!(),
            };
            cpu(&args.join(" "))?;
            Ok(msg)
        }
    }
}
