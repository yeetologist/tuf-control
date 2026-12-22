use std::{
    fs::{self, File},
    io::{Error, Result},
    os::unix::fs::MetadataExt,
    path::Path,
    process::Command,
};

const UNITS: &[&str] = &[
    "tuf-controld.service",
    "tuf-controld.socket",
    "tuf-controld@recovery.service",
    "tuf-initialize.service",
    "tuf-restore.service",
    "tuf-clean-shutdown.service",
    "tuf-power.timer",
    "asusd.service",
    "asus-shutdown.service",
    "tlp.service",
    "lactd.service",
    "auto-cpufreq.service",
    "power-profiles-daemon.service",
    "tuned.service",
    "supergfxd.service",
    "nvidia-powerd.service",
];

fn verify_units(output: &str) -> Result<()> {
    let mut missing = UNITS.to_vec();
    for block in output.trim().split("\n\n") {
        let mut lines = block.lines();
        let id = lines
            .next()
            .and_then(|s| s.strip_prefix("Id="))
            .ok_or_else(|| Error::other("missing systemd unit identity"))?;
        let pos = missing
            .iter()
            .position(|name| *name == id)
            .ok_or_else(|| Error::other(format!("unexpected unit: {id}")))?;
        missing.swap_remove(pos);
        if lines.next() != Some("LoadState=masked")
            || lines.next() != Some("ActiveState=inactive")
            || lines.next().is_some()
        {
            return Err(Error::other(format!("{id} must be masked and inactive")));
        }
    }
    if !missing.is_empty() {
        return Err(Error::other("incomplete systemd response"));
    }
    Ok(())
}

pub(crate) fn isolated() -> Result<()> {
    let output = Command::new("/run/current-system/sw/bin/timeout")
        .env_clear()
        .args([
            "--kill-after=1s",
            "3s",
            "/run/current-system/systemd/bin/systemctl",
            "--system",
            "--no-pager",
            "show",
            "--property=Id,LoadState,ActiveState",
        ])
        .args(UNITS)
        .output()?;
    if !output.status.success() {
        return Err(Error::other("could not verify systemd isolation"));
    }
    verify_units(std::str::from_utf8(&output.stdout).map_err(Error::other)?)?;
    for path in ["/run/tuf-control.sock", "/run/tuf-control/control.sock"] {
        if Path::new(path).try_exists()? {
            return Err(Error::other("controller socket still present"));
        }
    }
    Ok(())
}

pub(super) fn recovery_boot() -> bool {
    fs::read_to_string("/proc/cmdline").is_ok_and(|s| {
        s.split_ascii_whitespace()
            .any(|arg| arg == "tuf_control.recovery=1")
    })
}

pub(super) fn exclusive() -> Result<File> {
    if !rustix::process::geteuid().is_root() {
        return Err(Error::other("safe recovery requires root"));
    }
    if !recovery_boot() {
        return Err(Error::other(
            "boot the tuf-recovery specialisation before requesting safe recovery",
        ));
    }
    let lock = File::options()
        .read(true)
        .write(true)
        .open("/run/tuf-control.lock")?;
    let meta = lock.metadata()?;
    if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o077 != 0 || meta.nlink() != 1 {
        return Err(Error::other("invalid recovery lock"));
    }
    lock.try_lock().map_err(|_| {
        Error::other("busy: another controller or benchmark holds the hardware lock")
    })?;
    isolated()?;
    Ok(lock)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_every_writer_masked_and_inactive() {
        let all = UNITS
            .iter()
            .map(|unit| format!("Id={unit}\nLoadState=masked\nActiveState=inactive"))
            .collect::<Vec<_>>()
            .join("\n\n");
        assert!(verify_units(&all).is_ok());
        for bad in [
            all.replacen("masked", "loaded", 1),
            all.replacen("inactive", "active", 1),
            all.replace(UNITS[0], UNITS[1]),
            all.split("\n\n").next().unwrap().to_owned(),
            String::new(),
        ] {
            assert!(verify_units(&bad).is_err());
        }
    }
}
