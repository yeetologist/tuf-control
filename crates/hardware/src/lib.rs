use std::{fs, process::Command};
use tuf_core::graphics::BackendVendor;

const SUPERGFXCTL: &str = "/run/current-system/sw/bin/supergfxctl";
fn read(p: &str) -> String {
    fs::read_to_string(p).unwrap_or_default().trim().into()
}
fn sensor(kind: &str, field: &str, scale: f32, unit: &str) -> String {
    for i in 0..32 {
        let h = format!("/sys/class/hwmon/hwmon{i}");
        if read(&format!("{h}/name")) == kind
            && let Ok(v) = read(&format!("{h}/{field}")).parse::<f32>()
        {
            return format!("{:.1} {unit}", v / scale);
        }
    }
    "—".into()
}
#[must_use]
pub fn ac() -> bool {
    read("/sys/class/power_supply/ACAD/online") == "1"
}
#[must_use]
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
#[must_use]
pub fn fans() -> [String; 2] {
    [
        sensor("asus", "fan1_input", 1., "rpm"),
        sensor("asus", "fan2_input", 1., "rpm"),
    ]
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Charge(i32),
    Screen(bool),
    Graphics(&'static str),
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
#[must_use]
pub fn gpu() -> String {
    run(SUPERGFXCTL, &["-g".into()]).unwrap_or_else(|_| "Unavailable".into())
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
fn detects_active_screen() -> Result<(), String> {
    for name in ["eDP-1", "eDP-2"] {
        let json = serde_json::json!({
            (name): {"current_mode": 0},
            "DP-1": {"current_mode": 1},
            "eDP-3": {"current_mode": null}
        });
        assert_eq!(panel(&json.to_string())?, name);
    }
    assert!(panel("{}").is_err());
    Ok(())
}
#[doc = include_str!("../docs/devices.md")]
pub fn execute(a: Action) -> Result<String, String> {
    use Action::{Charge, Graphics, Screen};
    match a {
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
            let vendor = run(SUPERGFXCTL, &["--vendor".into()])
                .ok()
                .and_then(BackendVendor::decode);
            if let Some(reason) = BackendVendor::switch_blocker(vendor) {
                return Err(format!("GPU mode request blocked: {reason}"));
            }
            let s = run(SUPERGFXCTL, &["-m".into(), mode.into()])?;
            Ok(format!(
                "{mode} requested. Logout or reboot may be required. {s}"
            ))
        }
    }
}
pub mod power;

pub mod accessory;
pub mod battery;
pub mod cooling;
pub mod cpu;
pub mod discovery;
pub mod graphics;
#[cfg(feature = "guest-pci")]
pub mod guest_pci;
pub mod recovery;
