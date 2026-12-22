use super::{AudioClients, DgpuBranch, DgpuReturn, bound, matches_device};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AmdConsole {
    Unconfirmed,
    PairObserved,
    DisplayOnly,
    EmptyFlagClear,
    EmptyFlagSet,
}

fn panel_only(amd: &Value) -> bool {
    let Some([panel]) = amd["edp"].as_array().map(Vec::as_slice) else {
        return false;
    };
    panel["enabled"] == true
        && panel["status"] == "connected"
        && amd["external"].as_array().is_some_and(|ports| {
            !ports.is_empty()
                && ports
                    .iter()
                    .all(|port| port["enabled"] == false && port["status"] == "disconnected")
        })
}

fn unbound(display: &Value) -> bool {
    matches_device(display, "0000:01:00.0", "10de", "2860")
        && display.get("driver").is_some_and(Value::is_null)
        && matches!(display["runtime"].as_str(), Some("active" | "suspended"))
}

impl AmdConsole {
    #[must_use]
    pub fn isolated_panel(report: &Value) -> bool {
        report["recovery_boot"] == true
            && report["power"]["source"] == "ac"
            && report["graphics"]["devices"]
                .as_array()
                .and_then(|cards| cards.last())
                .is_some_and(panel_only)
    }

    #[must_use]
    pub fn observe(
        report: &Value,
        firmware: DgpuReturn,
        branch: DgpuBranch,
        link: Option<bool>,
        clients: AudioClients,
        endpoints: &Value,
    ) -> Self {
        let graphics = &report["graphics"];
        let (Some(cards), Some(audio)) = (
            graphics["devices"].as_array(),
            graphics["nvidia_audio"].as_array(),
        ) else {
            return Self::Unconfirmed;
        };
        if !Self::isolated_panel(report) {
            return Self::Unconfirmed;
        }
        if let ([display, _], [sound]) = (cards.as_slice(), audio.as_slice()) {
            return if firmware == DgpuReturn::BindingsUnconfirmed
                && branch == DgpuBranch::PairObserved
                && unbound(display)
                && bound(sound, "snd_hda_intel")
                && link == Some(true)
                && clients == AudioClients::NoneObserved
                && *endpoints == json!({"playback":[3,7,8,9],"capture":[]})
            {
                Self::PairObserved
            } else {
                Self::Unconfirmed
            };
        }
        if !audio.is_empty()
            || link.is_some()
            || clients != AudioClients::Incomplete
            || !endpoints.is_null()
        {
            return Self::Unconfirmed;
        }
        match (firmware, branch, cards.as_slice()) {
            (DgpuReturn::IncompletePciPair, DgpuBranch::DisplayOnly, [display, _])
                if unbound(display) =>
            {
                Self::DisplayOnly
            }
            (DgpuReturn::IncompletePciPair, DgpuBranch::EmptyObserved, [_]) => Self::EmptyFlagClear,
            (DgpuReturn::DisabledAbsent, DgpuBranch::EmptyObserved, [_]) => Self::EmptyFlagSet,
            _ => Self::Unconfirmed,
        }
    }
}
