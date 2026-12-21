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

#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    bridge: (u64, u64),
    bus: (u64, u64),
    scan: (u64, u64),
    functions: [Option<(u64, u64)>; 2],
}

impl Snapshot {
    fn read(bridge: &Path) -> Result<Self> {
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
            identity(
                &path,
                &[
                    ("vendor", "0x1af4"),
                    ("device", "0x1005"),
                    ("class", "0x00ff00"),
                ],
            )?;
            require(
                fs::read_link(path.join("driver"))?
                    .file_name()
                    .is_some_and(|n| n == "virtio-pci"),
            )?;
            functions[index] = Some(inode(&path)?);
        }
        Ok(Self {
            bridge: inode(bridge)?,
            bus: inode(&bus)?,
            scan: inode(&scan)?,
            functions,
        })
    }

    fn binding(&self) -> String {
        let (dev, bridge) = self.bridge;
        format!("{dev}:{bridge}:{}:{}", self.bus.1, self.scan.1)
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
    pub fn baseline() -> Result<String> {
        let path = Path::new(BRIDGE);
        let before = Snapshot::read(path)?;
        require(Snapshot::read(path)? == before)?;
        before.baseline()
    }

    #[doc = include_str!("../docs/guest-pci.md")]
    pub fn prepare(baseline: &str) -> Result<Self> {
        let path = Path::new(BRIDGE);
        let before = Snapshot::read(path)?;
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
        require(Snapshot::read(path)? == self.before)?;
        self.attribute.write_all(b"1")?;
        self.before.check_return(&Snapshot::read(path)?)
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
        assert!(Snapshot::read(&path).is_err());
        bridge(&path)?;
        let before = Snapshot::read(&path)?;
        fs::rename(&path, fixture.0.join("old"))?;
        bridge(&path)?;
        let replacement = Snapshot::read(&path)?;
        assert_ne!(before, replacement);
        assert_ne!(before.bridge, replacement.bridge);
        fs::write(path.join("subordinate_bus_number"), "2")?;
        assert!(Snapshot::read(&path).is_err());
        fs::write(path.join("subordinate_bus_number"), "1")?;
        fs::write(path.join("device"), "0xffff")?;
        assert!(Snapshot::read(&path).is_err());
        fs::write(path.join("device"), "0x0001")?;
        let scan = path.join(BUS).join("rescan");
        fs::remove_file(&scan)?;
        symlink(fixture.0.join("old").join(BUS).join("rescan"), &scan)?;
        assert!(Snapshot::read(&path).is_err());
        assert_eq!(fs::read_to_string(scan)?, "untouched");
        Ok(())
    }

    #[test]
    fn missing_or_replaced_surviving_function_blocks_return() -> Result<()> {
        let before = Snapshot {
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
        assert!(!before.matches_baseline("1:2:3:4 5"));
        assert!(!before.matches_baseline("1:8:3:4 5 6"));
        assert!(before.check_return(&after).is_ok());
        after.functions[0] = Some((1, 7));
        assert!(!after.matches_baseline(&saved));
        assert!(before.check_return(&after).is_err());
        Ok(())
    }
}
