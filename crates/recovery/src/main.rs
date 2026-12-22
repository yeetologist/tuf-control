mod dgpu;
mod gate;
mod pair;
mod permit;
use serde_json::{Value, json};
use std::{
    io::{self, Error, Result, Write},
    path::Path,
    process::ExitCode,
};
use tuf_core::graphics::recovery::{AmdConsole, DgpuReturn};
use tuf_hardware::{battery, discovery, graphics, recovery::PairLeg};

fn inspect() -> Value {
    observation().0
}
fn observation() -> (Value, AmdConsole) {
    let sys = Path::new("/sys");
    let mut v = discovery::snapshot(sys, Path::new("/proc/cpuinfo"));
    v["recovery_boot"] = json!(gate::recovery_boot());
    let before = graphics::recovery_firmware(sys);
    v["graphics"] = graphics::inventory(sys).unwrap_or_else(|e| json!({"error":e.to_string()}));
    let (branch, audio_link) = graphics::dgpu_topology(sys);
    v["dgpu_branch"] = json!(branch);
    v["nvidia_audio_runtime_link"] = json!(audio_link);
    let (clients, endpoints) = graphics::nvidia_audio(sys);
    let after = graphics::recovery_firmware(sys);
    v["asus_graphics"] = json!(after[0]);
    v["armoury_graphics"] = json!(after[1]);
    let observed = DgpuReturn::observe(v["supported"] == true, before, after, &v["graphics"]);
    v["dgpu_return"] = json!(observed);
    let console = AmdConsole::observe(&v, observed, branch, audio_link, clients, &endpoints);
    v["amd_console"] = json!(console);
    v["nvidia_audio_clients"] = json!(clients);
    v["nvidia_audio_endpoints"] = endpoints;
    v["battery"] = match battery::discover(sys) {
        Ok(device) => {
            json!({"name":device.name(),"threshold_percent":device.threshold().ok(),"telemetry":device.telemetry()})
        }
        Err(e) => json!({"error":e.to_string()}),
    };
    (v, console)
}

fn run(op: &str) -> Result<(Value, u8)> {
    match op {
        "inspect" => Ok((inspect(), 0)),
        "safe" => {
            let _lease = gate::exclusive()?;
            let report = tuf_hardware::recovery::reduce_demand(
                Path::new("/sys"),
                Path::new("/proc/cpuinfo"),
            )?;
            Ok((report, 2))
        }
        "enable-dgpu" => dgpu::enable(),
        "enable-missing-bridge" => pair::missing_bridge(),
        "preview-pair" => pair::run(PairLeg::Pci, false),
        "trial-pair" => pair::run(PairLeg::Pci, true),
        "preview-firmware" => pair::run(PairLeg::FirmwareCycle, false),
        "trial-firmware" => pair::run(PairLeg::FirmwareCycle, true),
        "preview-eco" => pair::run(PairLeg::EcoHold, false),
        "trial-eco" => pair::run(PairLeg::EcoHold, true),
        "verify-eco" => pair::verify_eco(),
        _ => Err(Error::other(
            "usage: tuf-recover inspect | safe | enable-dgpu | enable-missing-bridge | preview-pair | trial-pair | preview-firmware | trial-firmware | preview-eco | trial-eco | verify-eco",
        )),
    }
}
fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let arg = args.next();
    let op = arg
        .as_deref()
        .and_then(|v| v.to_str())
        .filter(|_| args.next().is_none())
        .unwrap_or("");
    let (report, code) =
        run(op).unwrap_or_else(|e| (json!({"outcome":"rejected","error":e.to_string()}), 1));
    if writeln!(io::stdout().lock(), "{report}").is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::from(code)
}
