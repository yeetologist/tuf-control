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
use tuf_hardware::recovery::PairTrial;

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

fn review(boot: &str, firmware: bool, identity: &str, evidence: &Value) -> Result<()> {
    let state = Path::new(STATE);
    for path in [
        "/var/lib/tuf-mux/unresolved.json",
        "/var/lib/tuf-recover-dgpu/unresolved",
        "/var/lib/tuf-bench/active.json",
        "/var/lib/tuf-control/interrupted",
        "/var/lib/tuf-control/undervolted",
    ] {
        absent(Path::new(path))?;
    }
    absent(&state.join("firmware.intent"))?;
    absent(&state.join("firmware.observed"))?;
    if !firmware {
        absent(&state.join("pair.baseline"))?;
        absent(&state.join("pair.intent"))?;
        return absent(&state.join("pair.observed"));
    }
    let (_, baseline) = read_bounded(&state.join("pair.baseline"), 0, 131_072)?;
    require(
        baseline == serde_json::to_string(evidence)?,
        "neighbor, controller or power policy drift between legs",
    )?;
    let (_, intent) = read_private(&state.join("pair.intent"), 0)?;
    let (_, observed) = read_private(&state.join("pair.observed"), 0)?;
    require(
        intent.starts_with(&format!("{boot} pair "))
            && observed == format!("{boot} pair-returned {identity}\n"),
        "no matching same-boot PCI return",
    )?;
    let (_, reviewed) = read_private(&Path::new(RUN).join("reviewed"), 0)?;
    require(
        reviewed == observed,
        "independent PCI return review required",
    )
}

pub(super) fn run(firmware: bool, apply: bool) -> Result<(Value, u8)> {
    let _lease = gate::exclusive()?;
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    let boot = boot.trim();
    let leg = if firmware { "firmware" } else { "pair" };
    let session = Path::new(RUN).join(leg);
    for path in [Path::new(RUN), Path::new(STATE), session.as_path()] {
        private_dir(path, 0)?;
    }
    let cmdline = fs::read_to_string("/proc/cmdline")?;
    require(
        cmdline
            .split_ascii_whitespace()
            .any(|s| s == "tuf_control.pair_trial=1"),
        "not a trial boot",
    )?;
    absent(&session.join("claimed"))?;
    require(
        checkpoint()? == AmdConsole::PairObserved,
        "AMD console baseline unavailable",
    )?;
    let trial = PairTrial::prepare(firmware)?;
    let identity = trial.identity()?;
    let expected = format!("{boot} {leg} {identity}\n");
    review(boot, firmware, &identity, &trial.evidence())?;
    if !apply {
        return Ok((json!({"leg":leg,"consent":expected,"applied":false}), 0));
    }
    claim(&session, &expected, 0)?;
    let evidence = trial.evidence();
    review(boot, firmware, &trial.identity()?, &evidence)?;
    if !firmware {
        record(
            &Path::new(STATE).join("pair.baseline"),
            &evidence.to_string(),
        )?;
    }
    record(&Path::new(STATE).join(format!("{leg}.intent")), &expected)?;
    let report = trial.execute(checkpoint).map_err(|err| {
        Error::other(format!(
            "{leg} attempt incomplete; do not retry; inspect firmware and devices: {err}"
        ))
    })?;
    let restored = PairTrial::prepare(false)?;
    require(
        restored.evidence() == evidence && checkpoint()? == AmdConsole::PairObserved,
        "post-return drift",
    )?;
    let after = restored.identity()?;
    let receipt = format!("{boot} {leg}-returned {after}\n");
    record(&Path::new(STATE).join(format!("{leg}.observed")), &receipt)?;
    Ok((report, 2))
}
