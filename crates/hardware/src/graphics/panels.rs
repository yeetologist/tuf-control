use super::{Adapter, attribute};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn numbered(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|s| !s.is_empty() && s.len() <= 5 && s.bytes().all(|c| c.is_ascii_digit()))
}

#[derive(Default)]
pub(super) struct Connectors {
    pub(super) edp: Option<Vec<Value>>,
    pub(super) external: Option<Vec<Value>>,
}

fn scan(device: &Path) -> Option<Connectors> {
    let mut edp = Vec::new();
    let mut external = Vec::new();
    for (i, card) in fs::read_dir(device.join("drm")).ok()?.enumerate() {
        if i >= 16 {
            return None;
        }
        let card = card.ok()?;
        let name = card.file_name().into_string().ok()?;
        if !numbered(&name, "card") || !card.file_type().ok()?.is_dir() {
            continue;
        }
        let prefix = format!("{name}-");
        for (i, node) in fs::read_dir(card.path()).ok()?.enumerate() {
            if i >= 128 {
                return None;
            }
            let node = node.ok()?;
            let connector = node.file_name().into_string().ok()?;
            let Some(port) = connector.strip_prefix(&prefix) else {
                continue;
            };
            let (outputs, limit) = if numbered(port, "eDP-") {
                (&mut edp, 8)
            } else if numbered(port, "DP-") || numbered(port, "HDMI-A-") {
                (&mut external, 32)
            } else {
                continue;
            };
            if !node.file_type().ok()?.is_dir() {
                continue;
            }
            if outputs.len() >= limit {
                return None;
            }
            let dir = node.path();
            let status = attribute(&dir.join("status"))
                .filter(|v| matches!(v.as_str(), "connected" | "disconnected" | "unknown"));
            let enabled = match attribute(&dir.join("enabled")).as_deref() {
                Some("enabled") => Some(true),
                Some("disabled") => Some(false),
                _ => None,
            };
            outputs.push(json!({"connector":connector,"status":status,"enabled":enabled}));
        }
    }
    for outputs in [&mut edp, &mut external] {
        outputs.sort_by(|a, b| a["connector"].as_str().cmp(&b["connector"].as_str()));
    }
    Some(Connectors {
        edp: Some(edp),
        external: Some(external),
    })
}

pub(super) fn observe(sys: &Path, gpu: &Adapter) -> Connectors {
    if gpu.runtime != "active" || !matches!(gpu.driver.as_deref(), Some("nvidia" | "amdgpu")) {
        return Connectors::default();
    }
    let device = sys.join("bus/pci/devices").join(&gpu.address);
    let Some(mut first) = scan(&device) else {
        return Connectors::default();
    };
    let second = scan(&device).unwrap_or_default();
    if first.edp != second.edp {
        first.edp = None;
    }
    if first.external != second.external {
        first.external = None;
    }
    first
}
