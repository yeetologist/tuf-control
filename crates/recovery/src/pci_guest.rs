mod gate;
use std::{
    fs::{self, File},
    io::{Error, Read, Result, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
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

fn private(dir: &Path) -> Result<()> {
    let meta = dir.symlink_metadata()?;
    require(meta.is_dir() && meta.uid() == 0 && meta.mode() & 0o777 == 0o700)
}

fn read_private(path: &Path) -> Result<(fs::Metadata, String)> {
    let before = path.symlink_metadata()?;
    require(
        before.is_file()
            && before.uid() == 0
            && before.mode() & 0o777 == 0o600
            && before.nlink() == 1,
    )?;
    let file = File::open(path)?;
    let meta = file.metadata()?;
    require(meta.ino() == before.ino() && meta.dev() == before.dev())?;
    let mut contents = String::new();
    file.take(256).read_to_string(&mut contents)?;
    Ok((meta, contents))
}

fn claim(session: &Path, expected: &str) -> Result<()> {
    let path = session.join("permit");
    let attempted = session.join("claimed");
    let (meta, contents) = read_private(&path)?;
    require(contents == expected)?;
    fs::hard_link(&path, &attempted)?;
    let claimed = attempted.symlink_metadata()?;
    require(claimed.ino() == meta.ino() && claimed.dev() == meta.dev() && claimed.nlink() == 2)?;
    fs::remove_file(path)?;
    require(
        attempted.symlink_metadata()?.nlink() == 1 && fs::read_to_string(attempted)? == expected,
    )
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
    private(session)?;
    private(state)?;
    let journal = state.join("unresolved");
    require(!journal.try_exists()?)?;
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    let baseline = session.join("baseline");
    if capture {
        let binding = GuestScan::baseline(fixture)?;
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(baseline)?;
        writeln!(file, "{} {binding}", boot.trim())?;
        return Ok(());
    }
    let (_, saved) = read_private(&baseline)?;
    let binding = saved
        .strip_prefix(&format!("{} ", boot.trim()))
        .and_then(|s| s.strip_suffix('\n'))
        .ok_or_else(|| Error::other("wrong guest boot"))?;
    let action = GuestScan::prepare(fixture, binding)?;
    let expected = format!("{} rescan-pair\n", saved.trim_end());
    claim(session, &expected)?;
    let mut record = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(journal)?;
    record.write_all(expected.as_bytes())?;
    record.sync_all()?;
    File::open(state)?.sync_all()?;
    action.execute()?;
    match fixture {
        GuestPair::Virtio => println!("guest pair bound; review required"),
        GuestPair::MixedHda => {
            println!("unbound endpoint and HDA playback observed; review required");
        }
    }
    Ok(())
}
