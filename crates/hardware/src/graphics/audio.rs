use super::attribute;
use rustix::fs::makedev;
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::Path,
};
use tuf_core::graphics::recovery::AudioClients;

#[derive(PartialEq, Eq)]
struct Card {
    inode: u64,
    devices: BTreeSet<u64>,
}

fn card(sys: &Path) -> Option<Card> {
    let pci = sys.join("bus/pci/devices/0000:01:00.1");
    if attribute(&sys.join("class/dmi/id/board_name"))? != "FA507UI"
        || attribute(&pci.join("vendor"))? != "0x10de"
        || attribute(&pci.join("device"))? != "0x22bd"
        || attribute(&pci.join("class"))? != "0x040300"
        || fs::read_link(pci.join("driver")).ok()?.file_name()? != "snd_hda_intel"
    {
        return None;
    }
    let mut cards = fs::read_dir(pci.join("sound")).ok()?;
    let node = cards.next()?.ok()?;
    if cards.next().is_some() || !node.file_type().ok()?.is_dir() {
        return None;
    }
    let index = attribute(&node.path().join("number"))?
        .parse::<u32>()
        .ok()?;
    if node.file_name().to_str()? != format!("card{index}") {
        return None;
    }
    let mut devices = BTreeSet::new();
    let mut control = false;
    for child in fs::read_dir(node.path()).ok()? {
        let child = child.ok()?;
        let name = child.file_name().into_string().ok()?;
        if !child.file_type().ok()?.is_dir() || name == "power" || name.starts_with("input") {
            continue;
        }
        let id = attribute(&child.path().join("dev"))?;
        let minor = id.strip_prefix("116:")?.parse::<u32>().ok()?;
        if minor >= 256 || !devices.insert(makedev(116, minor)) {
            return None;
        }
        control |= name == format!("controlC{index}");
    }
    control.then_some(Card {
        inode: node.metadata().ok()?.ino(),
        devices,
    })
}

fn scan(proc: &Path, devices: &BTreeSet<u64>) -> AudioClients {
    let Ok(processes) = fs::read_dir(proc) else {
        return AudioClients::Incomplete;
    };
    let mut incomplete = false;
    let mut budget = 65_536;
    for (index, process) in processes.enumerate() {
        if index >= 8192 {
            return AudioClients::Incomplete;
        }
        let Ok(process) = process else {
            incomplete = true;
            continue;
        };
        if !process
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
        {
            continue;
        }
        let Ok(files) = fs::read_dir(process.path().join("fd")) else {
            incomplete = true;
            continue;
        };
        for file in files {
            if budget == 0 {
                return AudioClients::Incomplete;
            }
            budget -= 1;
            let Ok(meta) = file.and_then(|f| fs::metadata(f.path())) else {
                incomplete = true;
                continue;
            };
            if meta.file_type().is_char_device() && devices.contains(&meta.rdev()) {
                return AudioClients::InUse;
            }
        }
    }
    if incomplete {
        AudioClients::Incomplete
    } else {
        AudioClients::NoneObserved
    }
}

#[must_use]
pub fn nvidia_audio_clients(sys: &Path) -> AudioClients {
    let Some(before) = card(sys) else {
        return AudioClients::Incomplete;
    };
    let result = scan(Path::new("/proc"), &before.devices);
    if card(sys).as_ref() == Some(&before) {
        result
    } else {
        AudioClients::Incomplete
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Result, os::unix::fs::symlink};

    #[test]
    fn positive_evidence_survives_partial_visibility() -> Result<()> {
        let root = std::env::temp_dir().join(format!("audio-users-{}", std::process::id()));
        fs::create_dir(&root)?;
        let devices = BTreeSet::from([fs::metadata("/dev/null")?.rdev()]);
        fs::create_dir_all(root.join("10/fd"))?;
        symlink("/dev/zero", root.join("10/fd/5"))?;
        assert_eq!(scan(&root, &devices), AudioClients::NoneObserved);
        fs::create_dir(root.join("20"))?;
        assert_eq!(scan(&root, &devices), AudioClients::Incomplete);
        symlink("/dev/null", root.join("10/fd/6"))?;
        assert_eq!(scan(&root, &devices), AudioClients::InUse);
        fs::remove_dir_all(&root)?;
        assert_eq!(scan(&root, &devices), AudioClients::Incomplete);
        Ok(())
    }
}
