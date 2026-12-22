use super::attribute;
use rustix::fs::makedev;
use serde_json::{Value, json};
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
    playback: BTreeSet<u32>,
    capture: BTreeSet<u32>,
}

fn pcm(name: &str, index: u32) -> Option<(u32, bool)> {
    let value = name.strip_prefix(&format!("pcmC{index}D"))?;
    let (digits, playback) = if let Some(device) = value.strip_suffix('p') {
        (device, true)
    } else {
        (value.strip_suffix('c')?, false)
    };
    let number = digits.parse::<u32>().ok()?;
    (digits == number.to_string()).then_some((number, playback))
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
    registered_card(&pci)
}

pub(crate) fn peer(pci: &Path, display: bool) -> Option<Value> {
    let card = registered_card(pci)?;
    let expected = if display {
        ([3].into(), BTreeSet::new())
    } else {
        ([0].into(), [0].into())
    };
    if (card.playback, card.capture) != expected {
        return None;
    }
    Some(json!([card.inode, card.devices]))
}

fn registered_card(pci: &Path) -> Option<Card> {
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
    let mut playback = BTreeSet::new();
    let mut capture = BTreeSet::new();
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
        if name.starts_with("pcm") {
            let (number, output) = pcm(&name, index)?;
            if output {
                playback.insert(number);
            } else {
                capture.insert(number);
            }
        }
        control |= name == format!("controlC{index}");
    }
    control.then_some(Card {
        inode: node.metadata().ok()?.ino(),
        devices,
        playback,
        capture,
    })
}

#[cfg(feature = "guest-pci")]
pub(crate) fn guest_playback_registered(pci: &Path) -> bool {
    registered_card(pci)
        .is_some_and(|card| card.playback == BTreeSet::from([0]) && card.capture.is_empty())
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
pub fn nvidia_audio(sys: &Path) -> (AudioClients, Value) {
    let Some(before) = card(sys) else {
        return (AudioClients::Incomplete, Value::Null);
    };
    let result = scan(Path::new("/proc"), &before.devices);
    if card(sys).as_ref() != Some(&before) {
        return (AudioClients::Incomplete, Value::Null);
    }
    (
        result,
        json!({"playback":before.playback, "capture":before.capture}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Result, os::unix::fs::symlink};

    #[test]
    fn pcm_is_card_local_and_directional() {
        assert_eq!(pcm("pcmC12D7p", 12), Some((7, true)));
        assert_eq!(pcm("pcmC12D0c", 12), Some((0, false)));
        for bad in [
            "pcmC1D7p",
            "pcmC12D",
            "pcmC12D7",
            "pcmC12D01p",
            "pcmC12D+1c",
            "pcmC12D1pc",
        ] {
            assert_eq!(pcm(bad, 12), None);
        }
    }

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
