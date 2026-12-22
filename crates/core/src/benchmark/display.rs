use crate::graphics::{AsusGraphics, Mode, recovery::matches_device};
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct DisplayContext {
    firmware: [AsusGraphics; 2],
    devices: Vec<Value>,
    routing: Option<Mode>,
}

impl DisplayContext {
    #[must_use]
    pub const fn routing(&self) -> Option<Mode> {
        self.routing
    }

    #[must_use]
    pub fn observe(firmware: [AsusGraphics; 2], devices: Vec<Value>) -> Self {
        Self {
            routing: routing(firmware, &devices),
            firmware,
            devices,
        }
    }
}

fn routing([wmi, mirror]: [AsusGraphics; 2], devices: &[Value]) -> Option<Mode> {
    let [nv, amd] = devices else { return None };
    if wmi != mirror
        || wmi.dgpu_disabled != Some(false)
        || !matches_device(nv, "0000:01:00.0", "10de", "2860")
        || nv["driver"] != "nvidia"
        || !matches_device(amd, "0000:66:00.0", "1002", "1900")
        || amd["driver"] != "amdgpu"
    {
        return None;
    }
    let optimus = wmi.mux_optimus?;
    let mut observed = None;
    for gpu in devices {
        if gpu["runtime"] != "active" {
            return None;
        }
        for panel in gpu["edp"].as_array()? {
            match (panel["status"].as_str()?, panel["enabled"].as_bool()?) {
                ("connected" | "disconnected", false) => (),
                ("connected", true) if observed.is_none() => {
                    observed = Some(gpu["vendor"] == "1002");
                }
                _ => return None,
            }
        }
    }
    (observed == Some(optimus)).then_some(if optimus {
        Mode::Hybrid
    } else {
        Mode::AsusMuxDgpu
    })
}

#[test]
fn routing_requires_two_matching_flags_and_one_panel_on_the_expected_gpu() {
    use serde_json::json;
    let dedicated = AsusGraphics {
        mux_optimus: Some(false),
        dgpu_disabled: Some(false),
    };
    let hybrid = AsusGraphics {
        mux_optimus: Some(true),
        ..dedicated
    };
    let mut cards = [
        json!({"address":"0000:01:00.0","vendor":"10de","device":"2860","runtime":"active","driver":"nvidia",
            "edp":[{"connector":"card0-eDP-1","enabled":true,"status":"connected"}]}),
        json!({"address":"0000:66:00.0","vendor":"1002","device":"1900","runtime":"active","driver":"amdgpu",
            "edp":[{"connector":"card1-eDP-2","enabled":false,"status":"disconnected"}]}),
    ];
    assert_eq!(routing([dedicated; 2], &cards), Some(Mode::AsusMuxDgpu));
    assert_eq!(routing([dedicated, hybrid], &cards), None);
    assert_eq!(routing([hybrid; 2], &cards), None);
    cards[1]["edp"][0]["enabled"] = json!(true);
    cards[1]["edp"][0]["status"] = json!("connected");
    assert_eq!(routing([hybrid; 2], &cards), None);
    cards[0]["edp"][0]["enabled"] = json!(false);
    assert_eq!(routing([hybrid; 2], &cards), Some(Mode::Hybrid));
    for firmware in [
        AsusGraphics::default(),
        AsusGraphics {
            dgpu_disabled: Some(true),
            ..hybrid
        },
    ] {
        assert_eq!(routing([firmware; 2], &cards), None);
    }
    for (card, key, bad) in [
        (0, "driver", Value::Null),
        (1, "device", json!("0000")),
        (0, "runtime", json!("suspended")),
        (1, "edp", Value::Null),
    ] {
        let mut incomplete = cards.clone();
        incomplete[card][key] = bad;
        assert_eq!(routing([hybrid; 2], &incomplete), None);
    }
}
