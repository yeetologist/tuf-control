mod gate;
mod permit;
use permit::{claim, private_dir, read_private};
use std::{
    fs::{self, File},
    io::{Error, Result, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
use tuf_hardware::guest_pci::{GuestPair, GuestScan};

const SESSION: &str = "/run/tuf-pci-guest";
const STATE: &str = "/var/lib/tuf-pci-guest";

fn require(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::other("guest recovery refused"))
    }
}

fn trial_leg(
    session: &Path,
    state: &Path,
    fixture: GuestPair,
    boot: &str,
    binding: &str,
) -> Result<&'static str> {
    if fixture != GuestPair::MixedHda {
        return Ok("rescan-pair");
    }
    let baseline = session.join("baseline.reviewed");
    let claim = session.join("claimed.reviewed");
    let record = state.join("unresolved.reviewed");
    if [&baseline, &claim, &record].iter().all(|path| {
        path.symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    }) {
        return Ok("rescan-pair");
    }
    let (_, saved) = read_private(&baseline, 0)?;
    let (bus, _) = binding
        .split_once(' ')
        .ok_or_else(|| Error::other("missing PCI baseline"))?;
    let ids = saved
        .strip_prefix(&format!("{boot} {bus} "))
        .and_then(|s| s.strip_suffix(" rescan-pair\n"))
        .ok_or_else(|| Error::other("wrong reviewed boot or bus"))?;
    let (a, b) = ids
        .split_once(' ')
        .ok_or_else(|| Error::other("missing reviewed identities"))?;
    require(
        [a, b]
            .iter()
            .all(|id| id.parse::<u64>().is_ok_and(|value| value > 0)),
    )?;
    let expected = format!("{boot} {bus} {ids} rescan-pair\n");
    require(read_private(&claim, 0)?.1 == expected && read_private(&record, 0)?.1 == expected)?;
    Ok("rescan-after-enable")
}

fn check_firmware(leg: &str) -> Result<()> {
    if leg == "rescan-after-enable" {
        let views = tuf_hardware::graphics::recovery_firmware(Path::new("/run/gfx/sys"));
        require(
            views
                .iter()
                .all(|view| view.blocker(tuf_core::graphics::Mode::Hybrid).is_none()),
        )?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let capture = match args.next() {
        None => false,
        Some(arg) if arg == "capture" && args.next().is_none() => true,
        _ => return Err(Error::other("unexpected guest arguments")),
    };
    let _lease = gate::exclusive()?;
    let command_line = fs::read_to_string("/proc/cmdline")?;
    let mut flags = command_line
        .split_ascii_whitespace()
        .filter_map(|v| v.strip_prefix("tuf_control.pci_fixture="));
    let fixture = match (flags.next(), flags.next()) {
        (Some("1"), None) => GuestPair::Virtio,
        (Some("mixed-hda"), None) => GuestPair::MixedHda,
        _ => return Err(Error::other("missing or ambiguous guest fixture")),
    };
    let session = Path::new(SESSION);
    let state = Path::new(STATE);
    private_dir(session, 0)?;
    private_dir(state, 0)?;
    let journal = state.join("unresolved");
    require(!journal.try_exists()?)?;
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    let boot = boot.trim();
    let baseline = session.join("baseline");
    if capture {
        let binding = GuestScan::baseline(fixture)?;
        let leg = trial_leg(session, state, fixture, boot, &binding)?;
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(baseline)?;
        writeln!(file, "{boot} {binding} {leg}")?;
        return Ok(());
    }
    let (_, saved) = read_private(&baseline, 0)?;
    let binding = saved
        .strip_prefix(&format!("{boot} "))
        .and_then(|s| s.strip_suffix('\n'))
        .ok_or_else(|| Error::other("wrong guest boot"))?;
    let (binding, leg) = binding
        .rsplit_once(' ')
        .ok_or_else(|| Error::other("missing trial leg"))?;
    require(leg == trial_leg(session, state, fixture, boot, binding)?)?;
    check_firmware(leg)?;
    let action = GuestScan::prepare(fixture, binding)?;
    claim(session, &saved, 0)?;
    let mut record = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(journal)?;
    record.write_all(saved.as_bytes())?;
    record.sync_all()?;
    File::open(state)?.sync_all()?;
    check_firmware(leg)?;
    action.execute()?;
    check_firmware(leg)?;
    match fixture {
        GuestPair::Virtio => println!("guest pair bound; review required"),
        GuestPair::MixedHda => {
            println!("unbound endpoint and HDA playback observed; review required");
        }
    }
    Ok(())
}
