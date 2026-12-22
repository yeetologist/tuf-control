use super::{Mode, Switching};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Difference {
    Same,
    Different,
    Incomplete,
}

fn difference<T: PartialEq>(before: Option<&T>, after: Option<&T>) -> Difference {
    match (before, after) {
        (Some(a), Some(b)) if a == b => Difference::Same,
        (Some(_), Some(_)) => Difference::Different,
        _ => Difference::Incomplete,
    }
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub mode: Difference,
    pub adapters: Difference,
    pub runtime: Difference,
    pub connectors: Difference,
    pub services: Difference,
    pub before: Evidence,
    pub after: Evidence,
}

#[derive(Debug, Serialize)]
pub struct Evidence {
    pub mode: Option<Mode>,
    pub adapters: BTreeMap<String, String>,
    pub runtime: BTreeMap<String, String>,
    pub connectors: BTreeMap<String, String>,
    pub services: BTreeMap<String, String>,
    pub connectors_complete: bool,
    pub services_complete: bool,
}

fn idle_mode(value: &Value) -> Option<Mode> {
    let s: Switching = serde_json::from_value(value.clone()).ok()?;
    (value == &serde_json::to_value(&s).ok()?
        && s.idle()
        && s.supported.contains(&s.reported)
        && matches!(
            s.reported,
            Mode::Hybrid | Mode::Integrated | Mode::AsusMuxDgpu
        ))
    .then_some(s.reported)
}

fn hex(s: &str, digits: usize) -> bool {
    s.len() == digits
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn adapter(device: &Value) -> Option<(&str, String)> {
    let address = device["address"].as_str()?;
    let mut fields = address.split([':', '.']);
    let (domain, bus, slot, function) = (
        fields.next()?,
        fields.next()?,
        fields.next()?,
        fields.next()?,
    );
    let vendor = device["vendor"].as_str()?;
    let id = device["device"].as_str()?;
    (hex(domain, 4)
        && hex(bus, 2)
        && hex(slot, 2)
        && slot <= "1f"
        && hex(function, 1)
        && function <= "7"
        && address == format!("{domain}:{bus}:{slot}.{function}")
        && hex(vendor, 4)
        && hex(id, 4))
    .then(|| (address, format!("{vendor}:{id}")))
}

fn numbered(s: &str) -> bool {
    (1..=5).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn port_name(node: &Value, internal: bool) -> Option<&str> {
    let (card, port) = node["connector"]
        .as_str()?
        .strip_prefix("card")?
        .split_once('-')?;
    let (kind, index) = port.rsplit_once('-')?;
    (numbered(card)
        && numbered(index)
        && match kind {
            "eDP" => internal,
            "DP" | "HDMI-A" => !internal,
            _ => false,
        })
    .then_some(port)
}

impl Evidence {
    fn ports(&mut self, device: &Value, address: &str) -> Option<()> {
        if device["runtime"] != "active"
            || !matches!(device["driver"].as_str(), Some("amdgpu" | "nvidia"))
        {
            self.connectors_complete = false;
            return Some(());
        }
        for (key, limit) in [("edp", 8), ("external", 32)] {
            let Some(nodes) = device[key].as_array() else {
                self.connectors_complete = false;
                continue;
            };
            if nodes.len() > limit {
                return None;
            }
            for node in nodes {
                let name = port_name(node, key == "edp")?;
                let state = match (node["status"].as_str(), node["enabled"].as_bool()) {
                    (Some("connected"), Some(true)) => "connected, enabled",
                    (Some("connected"), Some(false)) => "connected, disabled",
                    (Some("disconnected"), Some(false)) => "disconnected, disabled",
                    _ => {
                        self.connectors_complete = false;
                        "unresolved"
                    }
                };
                if self
                    .connectors
                    .insert(format!("{address} {name}"), state.to_owned())
                    .is_some()
                {
                    return None;
                }
            }
        }
        Some(())
    }

    fn stable_runtime(&self) -> Option<&BTreeMap<String, String>> {
        self.runtime
            .values()
            .all(|s| matches!(s.as_str(), "active" | "suspended"))
            .then_some(&self.runtime)
    }

    fn read(sample: &Value) -> Option<Self> {
        let devices = sample["devices"].as_array()?;
        if devices.len() > 16 || sample["writable"] != false || sample["owner"] != "unmanaged" {
            return None;
        }
        let mut evidence = Self {
            mode: idle_mode(&sample["supergfxd"]),
            adapters: BTreeMap::new(),
            runtime: BTreeMap::new(),
            connectors: BTreeMap::new(),
            services: BTreeMap::new(),
            connectors_complete: true,
            services_complete: sample["graphics_service_job_pending"] == false,
        };
        for device in devices {
            let (address, id) = adapter(device)?;
            if evidence.adapters.insert(address.to_owned(), id).is_some() {
                return None;
            }
            let runtime = device["runtime"]
                .as_str()
                .filter(|v| {
                    matches!(
                        *v,
                        "active"
                            | "suspended"
                            | "suspending"
                            | "resuming"
                            | "unsupported"
                            | "error"
                    )
                })
                .unwrap_or("unknown");
            evidence
                .runtime
                .insert(address.to_owned(), runtime.to_owned());
            evidence.ports(device, address)?;
        }
        evidence.connectors_complete &= !evidence.connectors.is_empty();
        let units = &sample["services"];
        for name in [
            "supergfxd",
            "nvidia-powerd",
            "lactd",
            "asusd",
            "asus-shutdown",
        ] {
            match units[format!("{name}.service")].as_str() {
                Some(state @ ("active" | "inactive" | "not_loaded")) => {
                    evidence.services.insert(name.to_owned(), state.to_owned());
                }
                _ => evidence.services_complete = false,
            }
        }
        if units
            .as_object()
            .is_some_and(|m| m.keys().any(|k| crate::powerd::managed_unit(k)))
        {
            evidence.services_complete = false;
        }
        Some(evidence)
    }
}

#[must_use]
pub fn compare(before: &Value, after: &Value) -> Option<Comparison> {
    let before = Evidence::read(before)?;
    let after = Evidence::read(after)?;
    let adapters = difference(
        (!before.adapters.is_empty()).then_some(&before.adapters),
        (!after.adapters.is_empty()).then_some(&after.adapters),
    );
    let runtime = if adapters == Difference::Same {
        difference(before.stable_runtime(), after.stable_runtime())
    } else {
        Difference::Incomplete
    };
    let connectors = if adapters == Difference::Same {
        difference(
            before.connectors_complete.then_some(&before.connectors),
            after.connectors_complete.then_some(&after.connectors),
        )
    } else {
        Difference::Incomplete
    };
    Some(Comparison {
        mode: difference(before.mode.as_ref(), after.mode.as_ref()),
        adapters,
        runtime,
        connectors,
        services: difference(
            before.services_complete.then_some(&before.services),
            after.services_complete.then_some(&after.services),
        ),
        before,
        after,
    })
}
