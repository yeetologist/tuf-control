use super::attribute;
use std::{fs, os::unix::fs::MetadataExt, path::Path};
use tuf_core::graphics::recovery::DgpuBranch;

const BRIDGE: &str = "0000:00:01.1";
const DISPLAY: &str = "0000:01:00.0";
const AUDIO: &str = "0000:01:00.1";

type Node = (u64, u64);

#[derive(Debug, PartialEq, Eq)]
struct Branch {
    bridge: Node,
    bus: Node,
    display: Option<Node>,
    audio: Option<Node>,
}

fn node(path: &Path) -> Option<Node> {
    let meta = path.symlink_metadata().ok()?;
    meta.is_dir().then_some((meta.dev(), meta.ino()))
}

fn matches(path: &Path, attr: &str, expected: &str) -> bool {
    attribute(&path.join(attr)).as_deref() == Some(expected)
}

fn children(path: &Path) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(path).ok()? {
        let name = entry.ok()?.file_name().into_string().ok()?;
        if name.starts_with("0000:01:") {
            if !matches!(name.as_str(), DISPLAY | AUDIO) {
                return None;
            }
            names.push(name);
        }
    }
    names.sort();
    Some(names)
}

fn observe(sys: &Path) -> Option<Branch> {
    let pci = sys.join("bus/pci/devices");
    let bridge = sys.join("devices/pci0000:00").join(BRIDGE);
    let bus = bridge.join("pci_bus/0000:01");
    if !matches(sys, "class/dmi/id/board_name", "FA507UI")
        || pci.join(BRIDGE).canonicalize().ok()? != bridge
        || sys.join("class/pci_bus/0000:01").canonicalize().ok()? != bus
        || !matches(&bridge, "class", "0x060400")
        || !matches(&bridge, "vendor", "0x1022")
        || !matches(&bridge, "device", "0x14ed")
        || !matches(&bridge, "subsystem_vendor", "0x1043")
        || !matches(&bridge, "subsystem_device", "0x1c23")
        || !matches(&bridge, "secondary_bus_number", "1")
        || !matches(&bridge, "subordinate_bus_number", "1")
    {
        return None;
    }
    let mut result = Branch {
        bridge: node(&bridge)?,
        bus: node(&bus)?,
        display: None,
        audio: None,
    };
    let names = children(&bridge)?;
    if children(&pci)? != names {
        return None;
    }
    for name in names {
        let path = bridge.join(&name);
        if pci.join(&name).canonicalize().ok()? != path
            || !matches(&path, "vendor", "0x10de")
            || !matches(&path, "subsystem_vendor", "0x1043")
            || !matches(&path, "subsystem_device", "0x35a8")
        {
            return None;
        }
        match name.as_str() {
            DISPLAY
                if matches(&path, "device", "0x2860")
                    && (matches(&path, "class", "0x030000")
                        || matches(&path, "class", "0x030200")) =>
            {
                result.display = Some(node(&path)?);
            }
            AUDIO if matches(&path, "device", "0x22bd") && matches(&path, "class", "0x040300") => {
                result.audio = Some(node(&path)?);
            }
            _ => return None,
        }
    }
    Some(result)
}

#[must_use]
pub fn dgpu_branch(sys: &Path) -> DgpuBranch {
    let Some(first) = observe(sys) else {
        return DgpuBranch::Unconfirmed;
    };
    if observe(sys).as_ref() != Some(&first) {
        return DgpuBranch::Unconfirmed;
    }
    match (first.display, first.audio) {
        (Some(_), Some(_)) => DgpuBranch::PairObserved,
        (Some(_), None) => DgpuBranch::DisplayOnly,
        (None, Some(_)) => DgpuBranch::AudioOnly,
        (None, None) => DgpuBranch::EmptyObserved,
    }
}
