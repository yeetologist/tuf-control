use crate::{
    gate, observation,
    permit::{claim, private_dir, read_bounded, read_private, require},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Error, Result, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::Command,
};
use tuf_core::graphics::recovery::AmdConsole;
use tuf_hardware::recovery::{DgpuEnable, PairLeg, PairTrial};

const RUN: &str = "/run/tuf-recover-pair";
const STATE: &str = "/var/lib/tuf-recover-pair";
const AUDIO: [&str; 9] = [
    "pipewire.socket",
    "pipewire-pulse.socket",
    "pipewire.service",
    "pipewire-pulse.service",
    "wireplumber.service",
    "wireplumber@main.service",
    "pipewire-session-manager.service",
    "pulseaudio.socket",
    "pulseaudio.service",
];

fn absent(path: &Path) -> Result<()> {
    require(
        path.symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        "conflicting device, socket or previous operation present",
    )
}

fn masks(user: bool) -> Result<()> {
    let mut cmd = Command::new("/run/current-system/sw/bin/timeout");
    cmd.env_clear().args([
        "--kill-after=1s",
        "4s",
        "/run/current-system/systemd/bin/systemctl",
    ]);
    if user {
        cmd.args(["--user", "--machine=1000@.host"]);
    }
    let out = cmd
        .args(["--no-pager", "show", "--property=LoadState,ActiveState,Job"])
        .args(AUDIO)
        .output()?;
    let raw = std::str::from_utf8(&out.stdout).map_err(Error::other)?;
    let mut seen = 0;
    for block in raw.trim().split("\n\n") {
        let mut lines = block.lines().collect::<Vec<_>>();
        lines.sort_unstable();
        require(
            lines == ["ActiveState=inactive", "Job=", "LoadState=masked"],
            "audio units not isolated",
        )?;
        seen += 1;
    }
    require(
        out.status.success() && seen == AUDIO.len(),
        "audio isolation incomplete",
    )
}

fn isolated() -> Result<()> {
    gate::isolated()?;
    masks(false)?;
    masks(true)?;
    for socket in [
        "/run/user/1000/pipewire-0",
        "/run/user/1000/pulse/native",
        "/run/pipewire-0",
        "/run/pulse/native",
    ] {
        absent(Path::new(socket))?;
    }
    for module in [
        "nvidia",
        "nvidia_drm",
        "nvidia_uvm",
        "nvidia_modeset",
        "nvidia_peermem",
        "nouveau",
        "nvidiafb",
    ] {
        absent(&Path::new("/sys/module").join(module))?;
    }
    Ok(())
}

fn checkpoint() -> Result<AmdConsole> {
    isolated()?;
    for attempt in 0..4 {
        let (v, state) = observation();
        if state != AmdConsole::Unconfirmed {
            return Ok(state);
        }
        if attempt == 3
            || v["nvidia_audio_clients"] != "incomplete"
            || v["dgpu_branch"] != "pair_observed"
            || v["power"]["source"] != "ac"
        {
            return Err(Error::other(format!(
                "unverified AMD console: return={}, branch={}, clients={}, link={}, endpoints={}, power={}",
                v["dgpu_return"],
                v["dgpu_branch"],
                v["nvidia_audio_clients"],
                v["nvidia_audio_runtime_link"],
                v["nvidia_audio_endpoints"],
                v["power"]["source"]
            )));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Err(Error::other("audio visibility unavailable"))
}

fn record(path: &Path, contents: &str) -> Result<()> {
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    File::open(STATE)?.sync_all()
}

fn no_conflicts() -> Result<()> {
    for path in [
        "/var/lib/tuf-mux/unresolved.json",
        "/var/lib/tuf-recover-dgpu/unresolved",
        "/var/lib/tuf-bench/active.json",
        "/var/lib/tuf-control/interrupted",
        "/var/lib/tuf-control/undervolted",
    ] {
        absent(Path::new(path))?;
    }
    Ok(())
}

fn review(boot: &str, operation: PairLeg, identity: &str, evidence: &Value) -> Result<()> {
    let state = Path::new(STATE);
    no_conflicts()?;
    absent(&state.join("eco.intent"))?;
    absent(&state.join("eco.observed"))?;
    if operation != PairLeg::EcoHold {
        absent(&state.join("firmware.intent"))?;
        absent(&state.join("firmware.observed"))?;
    }
    if operation == PairLeg::Pci {
        absent(&state.join("pair.baseline"))?;
        absent(&state.join("pair.intent"))?;
        return absent(&state.join("pair.observed"));
    }
    let (_, baseline) = read_bounded(&state.join("pair.baseline"), 0, 131_072)?;
    require(
        baseline == serde_json::to_string(evidence)?,
        "neighbor, controller or power policy drift between legs",
    )?;
    let (prior, review) = match operation {
        PairLeg::EcoHold => ("firmware", "firmware-reviewed"),
        _ => ("pair", "reviewed"),
    };
    let read = |file: &str| read_private(&state.join(file), 0).map(|(_, s)| s);
    let (_, reviewed) = read_private(&Path::new(RUN).join(review), 0)?;
    let observed = read(&format!("{prior}.observed"))?;
    let intent = read(&format!("{prior}.intent"))?;
    let (_, claimed) = read_private(&Path::new(RUN).join(prior).join("claimed"), 0)?;
    require(
        intent == claimed
            && intent.starts_with(&format!("{boot} {prior} "))
            && observed == format!("{boot} {prior}-returned {identity}\n")
            && observed == reviewed,
        "reviewed same-boot return required",
    )?;
    if operation == PairLeg::EcoHold {
        let previous = read("pair.observed")?;
        let (_, reviewed) = read_private(&Path::new(RUN).join("reviewed"), 0)?;
        let (_, claim) = read_private(&Path::new(RUN).join("pair/claimed"), 0)?;
        require(
            previous == reviewed
                && previous.starts_with(&format!("{boot} pair-returned "))
                && read("pair.intent")? == claim
                && claim.starts_with(&format!("{boot} pair "))
                && previous.replacen(" pair-returned ", " firmware ", 1) == intent,
            "broken PCI review chain",
        )?;
    }
    Ok(())
}

fn trial_boot() -> Result<String> {
    let cmdline = fs::read_to_string("/proc/cmdline")?;
    require(
        cmdline
            .split_ascii_whitespace()
            .any(|s| s == "tuf_control.pair_trial=1"),
        "not a trial boot",
    )?;
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    require(!boot.trim().is_empty(), "missing boot identity")?;
    Ok(boot.trim().to_owned())
}

fn disable_origin(state: &Path) -> Result<(String, String)> {
    let read = |name: &str| read_private(&state.join(name), 0).map(|(_, data)| data);
    let pair = read("pair.observed")?;
    let firmware = read("firmware.intent")?;
    let (boot, identity) = pair
        .split_once(" pair-returned ")
        .ok_or_else(|| Error::other("invalid PCI receipt"))?;
    require(
        !boot.is_empty()
            && !identity.trim().is_empty()
            && firmware == format!("{boot} firmware {identity}")
            && read("pair.intent")?.starts_with(&format!("{boot} pair ")),
        "broken PCI recovery chain",
    )?;
    if state.join("eco.intent").try_exists()? {
        let eco = read("eco.intent")?;
        require(
            eco.starts_with(&format!("{boot} eco "))
                && read("firmware.observed")? == eco.replacen(" eco ", " firmware-returned ", 1),
            "broken firmware return chain",
        )?;
        Ok((boot.to_owned(), "eco".into()))
    } else {
        absent(&state.join("eco.intent"))?;
        absent(&state.join("eco.observed"))?;
        absent(&state.join("firmware.observed"))?;
        Ok((boot.to_owned(), "firmware".into()))
    }
}

pub(super) fn missing_bridge() -> Result<(Value, u8)> {
    use crate::dgpu;
    let _lease = gate::exclusive()?;
    let boot = trial_boot()?;
    let state = Path::new(STATE);
    let session = Path::new(dgpu::SESSION);
    let journal = Path::new(dgpu::STATE);
    for dir in [state, session, journal] {
        private_dir(dir, 0)?;
    }
    no_conflicts()?;
    let (origin, leg) = disable_origin(state)?;
    let expected = format!("{boot} enable-missing-bridge {origin} {leg}\n");
    let (_, raw) = read_bounded(&state.join("pair.baseline"), 0, 131_072)?;
    let baseline = serde_json::from_str(&raw).map_err(Error::other)?;
    let action = DgpuEnable::missing_bridge(&baseline)?;
    for _ in 0..3 {
        isolated()?;
        let (v, _) = observation();
        require(
            AmdConsole::isolated_panel(&v)
                && v["dgpu_return"] == "disabled_absent"
                && v["dgpu_branch"] == "unconfirmed",
            "AMD recovery panel or firmware not confirmed",
        )?;
        action.verify()?;
    }
    no_conflicts()?;
    dgpu::apply(action, session, journal, &expected, 0)
}

pub(super) fn verify_eco() -> Result<(Value, u8)> {
    let _lease = gate::exclusive()?;
    let boot = trial_boot()?;
    let state = Path::new(STATE);
    private_dir(state, 0)?;
    no_conflicts()?;
    let (_, intent) = read_private(&state.join("eco.intent"), 0)?;
    let (_, observed) = read_private(&state.join("eco.observed"), 0)?;
    let (_, previous) = read_private(&state.join("firmware.observed"), 0)?;
    let (origin, identity) = intent
        .split_once(" eco ")
        .ok_or_else(|| Error::other("invalid Eco intent"))?;
    require(
        !origin.is_empty()
            && origin != boot
            && !identity.trim().is_empty()
            && previous == format!("{origin} firmware-returned {identity}")
            && observed == format!("{origin} eco-held {identity}"),
        "expected an observed Eco hold on a different boot",
    )?;
    for _ in 0..3 {
        require(
            checkpoint()? == AmdConsole::EmptyFlagSet,
            "Eco not independently confirmed on this boot",
        )?;
        DgpuEnable::prepare(Path::new("/sys"), Path::new("/proc/cpuinfo"))?.verify()?;
    }
    Ok((
        json!({"origin_boot":origin,"observed_boot":boot,"eco_observed":true,"applied":false,"review_required":true}),
        0,
    ))
}

pub(super) fn run(operation: PairLeg, apply: bool) -> Result<(Value, u8)> {
    let _lease = gate::exclusive()?;
    let boot = trial_boot()?;
    let leg = match operation {
        PairLeg::Pci => "pair",
        PairLeg::FirmwareCycle => "firmware",
        PairLeg::EcoHold => "eco",
    };
    let session = Path::new(RUN).join(leg);
    for path in [Path::new(RUN), Path::new(STATE), session.as_path()] {
        private_dir(path, 0)?;
    }
    absent(&session.join("claimed"))?;
    require(
        checkpoint()? == AmdConsole::PairObserved,
        "AMD console baseline unavailable",
    )?;
    let trial = PairTrial::prepare(operation)?;
    let identity = trial.identity()?;
    let expected = format!("{boot} {leg} {identity}\n");
    review(&boot, operation, &identity, &trial.evidence())?;
    if !apply {
        return Ok((json!({"leg":leg,"consent":expected,"applied":false}), 0));
    }
    claim(&session, &expected, 0)?;
    let evidence = trial.evidence();
    review(&boot, operation, &trial.identity()?, &evidence)?;
    if operation == PairLeg::Pci {
        record(
            &Path::new(STATE).join("pair.baseline"),
            &evidence.to_string(),
        )?;
    }
    record(&Path::new(STATE).join(format!("{leg}.intent")), &expected)?;
    let report = match trial.execute(checkpoint) {
        Ok(report) => report,
        Err(err) => {
            let message = format!(
                "{leg} attempt incomplete; do not retry; inspect firmware and devices: {err}"
            );
            if operation != PairLeg::FirmwareCycle {
                return Err(Error::other(message));
            }
            let mut report = crate::inspect();
            report["outcome"] = json!("recovery_incomplete");
            report["error"] = json!(message);
            report["review_required"] = json!(true);
            return Ok((report, 1));
        }
    };
    if operation == PairLeg::EcoHold {
        require(
            checkpoint()? == AmdConsole::EmptyFlagSet,
            "Eco hold not confirmed",
        )?;
        record(
            &Path::new(STATE).join("eco.observed"),
            &format!("{boot} eco-held {identity}\n"),
        )?;
        return Ok((report, 2));
    }
    let restored = PairTrial::prepare(PairLeg::Pci)?;
    require(
        restored.evidence() == evidence && checkpoint()? == AmdConsole::PairObserved,
        "post-return drift",
    )?;
    let after = restored.identity()?;
    let receipt = format!("{boot} {leg}-returned {after}\n");
    record(&Path::new(STATE).join(format!("{leg}.observed")), &receipt)?;
    Ok((report, 2))
}
