use crate::policy::PowerSource;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mode {
    pub width: u16,
    pub height: u16,
    pub refresh_rate: u32,
    pub is_preferred: bool,
}

impl Mode {
    #[must_use]
    pub fn hz(self) -> String {
        format!(
            "{}.{:03}",
            self.refresh_rate / 1000,
            self.refresh_rate % 1000
        )
    }
    fn valid(self) -> bool {
        self.width > 0 && self.height > 0 && (1..=1_000_000).contains(&self.refresh_rate)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub transform: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Output {
    pub name: String,
    pub make: String,
    pub model: String,
    pub serial: Option<String>,
    pub physical_size: Option<(u32, u32)>,
    pub modes: Vec<Mode>,
    pub current_mode: Option<usize>,
    pub is_custom_mode: bool,
    pub logical: Option<Layout>,
    pub vrr_supported: bool,
    pub vrr_enabled: bool,
}

impl Output {
    #[must_use]
    pub fn current(&self) -> Option<Mode> {
        self.modes
            .get(self.current_mode?)
            .copied()
            .filter(|m| m.valid())
    }
    #[must_use]
    pub fn rates(&self) -> Vec<u32> {
        let Some(mode) = self.current() else {
            return Vec::new();
        };
        let mut rates: Vec<_> = self
            .modes
            .iter()
            .filter(|m| m.valid() && (m.width, m.height) == (mode.width, mode.height))
            .map(|m| m.refresh_rate)
            .collect();
        rates.sort_unstable();
        rates.dedup();
        rates
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Desktop {
    pub outputs: BTreeMap<String, Output>,
    pub compositor_pid: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Refresh(u32),
    Vrr(bool),
    Workload(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    pub revision: u64,
    pub source: Option<PowerSource>,
    pub workloads: BTreeMap<String, u16>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    pub before: Desktop,
    pub policy: Policy,
    pub change: Change,
}

fn internal(name: &str) -> bool {
    name.strip_prefix("eDP-")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|n| n.is_ascii_digit()))
}

impl Desktop {
    #[must_use]
    pub fn panel(&self) -> Option<&Output> {
        if self.outputs.iter().any(|(name, o)| {
            name != &o.name
                || name.is_empty()
                || name.chars().any(char::is_control)
                || o.current_mode.is_some() && o.current().is_none()
        }) {
            return None;
        }
        let mut candidates = self.outputs.values().filter(|o| internal(&o.name));
        let panel = candidates.next()?;
        if candidates.next().is_some()
            || panel.is_custom_mode
            || panel.current().is_none()
            || panel.vrr_enabled && !panel.vrr_supported
        {
            return None;
        }
        let layout = panel.logical.as_ref()?;
        (layout.width > 0
            && layout.height > 0
            && layout.scale > 0.0
            && layout.scale.is_finite()
            && !layout.transform.is_empty())
        .then_some(panel)
    }
}

impl Preview {
    #[must_use]
    pub fn target(&self) -> Option<Desktop> {
        let panel = self.before.panel()?;
        let mut target = self.before.clone();
        let out = target.outputs.get_mut(&panel.name)?;
        let rate = match &self.change {
            Change::Refresh(rate) => *rate,
            Change::Workload(id) => {
                self.policy.source?;
                let nominal = u32::from(*self.policy.workloads.get(id)?) * 1000;
                let matches: Vec<_> = panel
                    .rates()
                    .into_iter()
                    .filter(|rate| rate.abs_diff(nominal) < 500)
                    .collect();
                let [rate] = matches[..] else { return None };
                rate
            }
            Change::Vrr(enabled) => {
                if !out.vrr_supported {
                    return None;
                }
                out.vrr_enabled = *enabled;
                return Some(target);
            }
        };
        let mode = panel.current()?;
        let index = |rate| {
            let mut choices = panel.modes.iter().enumerate().filter(|(_, m)| {
                m.valid() && (m.width, m.height, m.refresh_rate) == (mode.width, mode.height, rate)
            });
            let (i, _) = choices.next()?;
            choices.next().is_none().then_some(i)
        };
        index(mode.refresh_rate)?;
        out.current_mode = Some(index(rate)?);
        Some(target)
    }
}
