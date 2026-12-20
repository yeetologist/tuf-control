use super::{Adapter, attribute};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn numbered(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|s| !s.is_empty() && s.len() <= 5 && s.bytes().all(|c| c.is_ascii_digit()))
}

fn scan(device: &Path) -> Option<Vec<Value>> {
    let mut panels = Vec::new();
    for (i, card) in fs::read_dir(device.join("drm")).ok()?.enumerate() {
        if i >= 16 {
            return None;
        }
        let card = card.ok()?;
        let name = card.file_name().into_string().ok()?;
        if !numbered(&name, "card") || !card.file_type().ok()?.is_dir() {
            continue;
        }
        let prefix = format!("{name}-eDP-");
        for (i, node) in fs::read_dir(card.path()).ok()?.enumerate() {
            if i >= 128 {
                return None;
            }
            let node = node.ok()?;
            let connector = node.file_name().into_string().ok()?;
            if !numbered(&connector, &prefix) || !node.file_type().ok()?.is_dir() {
                continue;
            }
            let dir = node.path();
            let status = attribute(&dir.join("status"))
                .filter(|v| matches!(v.as_str(), "connected" | "disconnected" | "unknown"));
            let enabled = match attribute(&dir.join("enabled")).as_deref() {
                Some("enabled") => Some(true),
                Some("disabled") => Some(false),
                _ => None,
            };
            panels.push(json!({"connector":connector,"status":status,"enabled":enabled}));
            if panels.len() > 8 {
                return None;
            }
        }
    }
    panels.sort_by(|a, b| a["connector"].as_str().cmp(&b["connector"].as_str()));
    Some(panels)
}

pub(super) fn observe(sys: &Path, gpu: &Adapter) -> Option<Vec<Value>> {
    if gpu.runtime != "active" || !matches!(gpu.driver.as_deref(), Some("nvidia" | "amdgpu")) {
        return None;
    }
    let device = sys.join("bus/pci/devices").join(&gpu.address);
    let panels = scan(&device)?;
    (scan(&device)? == panels).then_some(panels)
}
