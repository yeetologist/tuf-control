use std::{
    fs::{self, File},
    io::{Error, Result, Write},
    os::unix::fs::MetadataExt,
    path::Path,
};

const BRIDGE: &str = "/sys/devices/pci0000:00/0000:00:12.0";
const BUS: &str = "pci_bus/0000:01";
const PAIR: [&str; 2] = ["0000:01:01.0", "0000:01:01.1"];

fn require(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::other("unexpected guest PCI topology"))
    }
}

fn identity(path: &Path, attrs: &[(&str, &str)]) -> Result<()> {
    require(path.symlink_metadata()?.is_dir())?;
    for (key, expected) in attrs {
        require(fs::read_to_string(path.join(key))?.trim_end() == *expected)?;
    }
    Ok(())
}

fn inode(path: &Path) -> Result<(u64, u64)> {
    let meta = path.symlink_metadata()?;
    Ok((meta.dev(), meta.ino()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestPair {
    Virtio,
    MixedHda,
}

impl GuestPair {
    fn check_function(self, path: &Path, index: usize) -> Result<()> {
        let (vendor, device, class, driver) = match (self, index) {
            (Self::Virtio, _) => ("0x1af4", "0x1005", "0x00ff00", Some("virtio-pci")),
            (Self::MixedHda, 0) => ("0x1b36", "0x0005", "0x00ff00", None),
            (Self::MixedHda, _) => ("0x8086", "0x2668", "0x040300", Some("snd_hda_intel")),
        };
        identity(
            path,
            &[("vendor", vendor), ("device", device), ("class", class)],
        )?;
        let link = path.join("driver");
        if let Some(name) = driver {
            require(link.canonicalize()? == Path::new("/sys/bus/pci/drivers").join(name))
        } else {
            require(
                link.symlink_metadata()
                    .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
            )
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Self::Virtio => "virtio",
            Self::MixedHda => "mixed-hda",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    fixture: GuestPair,
    bridge: (u64, u64),
    bus: (u64, u64),
    scan: (u64, u64),
    functions: [Option<(u64, u64)>; 2],
}

impl Snapshot {
    fn read(bridge: &Path, fixture: GuestPair) -> Result<Self> {
        identity(
            bridge,
            &[
                ("vendor", "0x1b36"),
                ("device", "0x0001"),
                ("class", "0x060400"),
                ("secondary_bus_number", "1"),
                ("subordinate_bus_number", "1"),
            ],
        )?;
        let bus = bridge.join(BUS);
        let scan = bus.join("rescan");
        require(bus.canonicalize()? == bus && bus.is_dir() && scan.symlink_metadata()?.is_file())?;
        let mut functions = [None; 2];
        for child in fs::read_dir(bridge)? {
            let child = child?;
            let name = child.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| Error::other("invalid PCI entry"))?;
            if !name.starts_with("0000:01:") {
                continue;
            }
            let index = PAIR
                .iter()
                .position(|s| *s == name)
                .ok_or_else(|| Error::other("shared guest bus"))?;
            let path = child.path();
            fixture.check_function(&path, index)?;
            functions[index] = Some(inode(&path)?);
        }
        Ok(Self {
            fixture,
            bridge: inode(bridge)?,
            bus: inode(&bus)?,
            scan: inode(&scan)?,
            functions,
        })
    }

    fn binding(&self) -> String {
        let (dev, bridge) = self.bridge;
        format!(
            "{}:{dev}:{bridge}:{}:{}",
            self.fixture.tag(),
            self.bus.1,
            self.scan.1
        )
    }

    fn baseline(&self) -> Result<String> {
        let [Some((_, first)), Some((_, second))] = self.functions else {
            return Err(Error::other("missing guest baseline function"));
        };
        Ok(format!("{} {first} {second}", self.binding()))
    }

    fn matches_baseline(&self, baseline: &str) -> bool {
        let mut parts = baseline.split(' ');
        if parts.next() != Some(self.binding().as_str()) {
            return false;
        }
        for function in self.functions {
            let Some(saved) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
                return false;
            };
            if saved == 0 || function.is_some_and(|(_, ino)| ino != saved) {
                return false;
            }
        }
        parts.next().is_none()
    }

    fn check_return(&self, after: &Self) -> Result<()> {
        require(self.fixture == after.fixture)?;
        require(self.bridge == after.bridge && self.bus == after.bus && self.scan == after.scan)?;
        for (prior, current) in self.functions.iter().zip(after.functions) {
            require(current.is_some() && (prior.is_none() || *prior == current))?;
        }
        Ok(())
    }
}

pub struct GuestScan {
    before: Snapshot,
    attribute: File,
}

impl GuestScan {
    #[doc = include_str!("../docs/guest-pci.md")]
    pub fn baseline(fixture: GuestPair) -> Result<String> {
        let path = Path::new(BRIDGE);
        let before = Snapshot::read(path, fixture)?;
        require(Snapshot::read(path, fixture)? == before)?;
        if fixture == GuestPair::MixedHda {
            require(crate::graphics::guest_playback_registered(
                &path.join(PAIR[1]),
            ))?;
        }
        before.baseline()
    }

    #[doc = include_str!("../docs/guest-pci.md")]
    pub fn prepare(fixture: GuestPair, baseline: &str) -> Result<Self> {
        let path = Path::new(BRIDGE);
        let before = Snapshot::read(path, fixture)?;
        require(before.matches_baseline(baseline))?;
        require(before.functions.iter().any(Option::is_none))?;
        let attribute = File::options()
            .write(true)
            .open(path.join(BUS).join("rescan"))?;
        let meta = attribute.metadata()?;
        require(before.scan == (meta.dev(), meta.ino()))?;
        Ok(Self { before, attribute })
    }

    #[doc = include_str!("../docs/guest-pci.md")]
    pub fn execute(mut self) -> Result<()> {
        let path = Path::new(BRIDGE);
        let fixture = self.before.fixture;
        require(Snapshot::read(path, fixture)? == self.before)?;
        self.attribute.write_all(b"1")?;
        let after = Snapshot::read(path, fixture)?;
        self.before.check_return(&after)?;
        if fixture == GuestPair::MixedHda {
            let audio = path.join(PAIR[1]);
            for _ in 0..50 {
                if crate::graphics::guest_playback_registered(&audio) {
                    return require(Snapshot::read(path, fixture)? == after);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
                require(Snapshot::read(path, fixture)? == after)?;
            }
            return Err(Error::other("guest playback endpoint did not return"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::symlink, path::PathBuf};

    struct Fixture(PathBuf);

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn bridge(path: &Path) -> Result<()> {
        fs::create_dir_all(path.join(BUS))?;
        for (attr, value) in [
            ("vendor", "0x1b36"),
            ("device", "0x0001"),
            ("class", "0x060400"),
            ("secondary_bus_number", "1"),
            ("subordinate_bus_number", "1"),
            ("pci_bus/0000:01/rescan", "untouched"),
        ] {
            fs::write(path.join(attr), value)?;
        }
        Ok(())
    }

    #[test]
    fn absent_replaced_and_wider_bridges_are_not_the_authorized_bus() -> Result<()> {
        let fixture = Fixture(
            std::env::temp_dir()
                .canonicalize()?
                .join(format!("guest-bridge-{}", std::process::id())),
        );
        fs::create_dir(&fixture.0)?;
        let path = fixture.0.join("bridge");
        assert!(Snapshot::read(&path, GuestPair::Virtio).is_err());
        bridge(&path)?;
        let before = Snapshot::read(&path, GuestPair::Virtio)?;
        fs::rename(&path, fixture.0.join("old"))?;
        bridge(&path)?;
        let replacement = Snapshot::read(&path, GuestPair::Virtio)?;
        assert_ne!(before, replacement);
        assert_ne!(before.bridge, replacement.bridge);
        fs::write(path.join("subordinate_bus_number"), "2")?;
        assert!(Snapshot::read(&path, GuestPair::Virtio).is_err());
        fs::write(path.join("subordinate_bus_number"), "1")?;
        fs::write(path.join("device"), "0xffff")?;
        assert!(Snapshot::read(&path, GuestPair::Virtio).is_err());
        fs::write(path.join("device"), "0x0001")?;
        let scan = path.join(BUS).join("rescan");
        fs::remove_file(&scan)?;
        symlink(fixture.0.join("old").join(BUS).join("rescan"), &scan)?;
        assert!(Snapshot::read(&path, GuestPair::Virtio).is_err());
        assert_eq!(fs::read_to_string(scan)?, "untouched");
        Ok(())
    }

    #[test]
    fn missing_or_replaced_surviving_function_blocks_return() -> Result<()> {
        let before = Snapshot {
            fixture: GuestPair::Virtio,
            bridge: (1, 2),
            bus: (1, 3),
            scan: (1, 4),
            functions: [Some((1, 5)), None],
        };
        assert!(before.check_return(&before).is_err());
        let mut after = Snapshot {
            functions: [Some((1, 5)), Some((1, 6))],
            ..before
        };
        assert!(before.baseline().is_err());
        let saved = after.baseline()?;
        assert!(before.matches_baseline(&saved));
        assert!(!before.matches_baseline("mixed-hda:1:2:3:4 5 6"));
        assert!(!before.matches_baseline("virtio:1:2:3:4 5"));
        assert!(!before.matches_baseline("virtio:1:8:3:4 5 6"));
        assert!(before.check_return(&after).is_ok());
        after.functions[0] = Some((1, 7));
        assert!(!after.matches_baseline(&saved));
        assert!(before.check_return(&after).is_err());
        Ok(())
    }
}
