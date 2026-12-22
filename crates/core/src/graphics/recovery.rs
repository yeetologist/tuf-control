mod console;
use super::{AsusGraphics, amd_panel};
pub use console::AmdConsole;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioClients {
    Incomplete,
    InUse,
    NoneObserved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DgpuBranch {
    Unconfirmed,
    EmptyObserved,
    AudioOnly,
    DisplayOnly,
    PairObserved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DgpuReturn {
    Unsupported,
    FirmwareUnavailable,
    FirmwareConflict,
    FirmwareChanged,
    DedicatedMux,
    InventoryUnavailable,
    AmdPanelUnconfirmed,
    DisabledAbsent,
    DisabledWithDevices,
    IncompletePciPair,
    BindingsUnconfirmed,
    HybridBindingsObserved,
}

pub(crate) fn matches_device(row: &Value, address: &str, vendor: &str, id: &str) -> bool {
    row["address"] == address && row["vendor"] == vendor && row["device"] == id
}

fn bound(row: &Value, driver: &str) -> bool {
    row["driver"] == driver && matches!(row["runtime"].as_str(), Some("active" | "suspended"))
}

impl DgpuReturn {
    #[must_use]
    pub fn observe(
        supported: bool,
        before: [AsusGraphics; 2],
        after: [AsusGraphics; 2],
        inventory: &Value,
    ) -> Self {
        if !supported {
            return Self::Unsupported;
        }
        if before != after {
            return Self::FirmwareChanged;
        }
        let [wmi, armoury] = before;
        let (Some(optimus), Some(disabled), Some(_), Some(_)) = (
            wmi.mux_optimus,
            wmi.dgpu_disabled,
            armoury.mux_optimus,
            armoury.dgpu_disabled,
        ) else {
            return Self::FirmwareUnavailable;
        };
        if wmi != armoury || (!optimus && disabled) {
            return Self::FirmwareConflict;
        }
        if !optimus {
            return Self::DedicatedMux;
        }
        let (Some(cards), Some(audio)) = (
            inventory["devices"].as_array(),
            inventory["nvidia_audio"].as_array(),
        ) else {
            return Self::InventoryUnavailable;
        };
        if !amd_panel(&inventory["devices"])
            .is_some_and(|d| matches_device(d, "0000:66:00.0", "1002", "1900"))
        {
            return Self::AmdPanelUnconfirmed;
        }
        if disabled {
            return if cards.len() == 1 && audio.is_empty() {
                Self::DisabledAbsent
            } else {
                Self::DisabledWithDevices
            };
        }
        let ([display, _], [sound]) = (cards.as_slice(), audio.as_slice()) else {
            return Self::IncompletePciPair;
        };
        if !matches_device(display, "0000:01:00.0", "10de", "2860")
            || !matches_device(sound, "0000:01:00.1", "10de", "22bd")
        {
            return Self::IncompletePciPair;
        }
        if !bound(display, "nvidia") || !bound(sound, "snd_hda_intel") {
            return Self::BindingsUnconfirmed;
        }
        Self::HybridBindingsObserved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn firmware(optimus: bool, disabled: bool) -> [AsusGraphics; 2] {
        [AsusGraphics {
            mux_optimus: Some(optimus),
            dgpu_disabled: Some(disabled),
        }; 2]
    }

    pub(super) fn pair() -> Value {
        json!({"devices":[
            {"address":"0000:01:00.0","vendor":"10de","device":"2860","driver":"nvidia","runtime":"active"},
            {"address":"0000:66:00.0","vendor":"1002","device":"1900","driver":"amdgpu","runtime":"active",
             "edp":[{"connector":"card2-eDP-2","enabled":true,"status":"connected"}]}],
            "nvidia_audio":[{"address":"0000:01:00.1","vendor":"10de","device":"22bd","driver":"snd_hda_intel","runtime":"active"}]})
    }

    #[test]
    fn firmware_and_enumeration_are_independent() {
        use DgpuReturn as R;
        let disabled = firmware(true, true);
        let enabled = firmware(true, false);
        let mut data = pair();
        assert_eq!(R::observe(false, enabled, enabled, &data), R::Unsupported);
        assert_eq!(
            R::observe(true, disabled, enabled, &data),
            R::FirmwareChanged
        );
        for (settings, result) in [
            (disabled, R::DisabledWithDevices),
            (firmware(false, true), R::FirmwareConflict),
            (firmware(false, false), R::DedicatedMux),
            ([enabled[0], disabled[1]], R::FirmwareConflict),
            (
                [enabled[0], AsusGraphics::default()],
                R::FirmwareUnavailable,
            ),
        ] {
            assert_eq!(R::observe(true, settings, settings, &data), result);
        }
        data["nvidia_audio"] = Value::Null;
        assert_eq!(
            R::observe(true, disabled, disabled, &data),
            R::InventoryUnavailable
        );
        data["nvidia_audio"] = json!([]);
        assert_eq!(
            R::observe(true, enabled, enabled, &data),
            R::IncompletePciPair
        );
        data["devices"] = json!([data["devices"][1]]);
        assert_eq!(
            R::observe(true, disabled, disabled, &data),
            R::DisabledAbsent
        );
        assert_eq!(
            R::observe(true, enabled, enabled, &data),
            R::IncompletePciPair
        );
    }

    #[test]
    fn stable_audio_sleep_does_not_erase_a_binding() {
        use DgpuReturn as R;
        let enabled = firmware(true, false);
        let observe = |v: &Value| R::observe(true, enabled, enabled, v);
        for (state, result) in [
            ("active", R::HybridBindingsObserved),
            ("suspended", R::HybridBindingsObserved),
            ("suspending", R::BindingsUnconfirmed),
            ("unknown", R::BindingsUnconfirmed),
        ] {
            let mut data = pair();
            data["nvidia_audio"][0]["runtime"] = json!(state);
            assert_eq!(observe(&data), result);
        }
        let mut data = pair();
        data["nvidia_audio"][0]["driver"] = Value::Null;
        assert_eq!(observe(&data), R::BindingsUnconfirmed);
        data["nvidia_audio"][0]["device"] = json!("1234");
        assert_eq!(observe(&data), R::IncompletePciPair);
        data["devices"][1]["address"] = json!("0000:03:00.0");
        assert_eq!(observe(&data), R::AmdPanelUnconfirmed);
    }
}

#[cfg(test)]
mod console_tests;
