use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speed {
    Slow,
    Medium,
    Fast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case", deny_unknown_fields)]
pub enum Lighting {
    Static { rgb: [u8; 3] },
    Breathe { rgb: [u8; 3], speed: Speed },
    RainbowCycle { speed: Speed },
    RainbowWave { speed: Speed },
    Pulse { rgb: [u8; 3], speed: Speed },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    Brightness,
    Overdrive,
    Rgb,
}

impl Device {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Brightness => "brightness",
            Self::Overdrive => "overdrive",
            Self::Rgb => "rgb",
        }
    }
    #[must_use]
    pub const fn accepts(self, value: u8) -> bool {
        match self {
            Self::Brightness => value <= 3,
            Self::Overdrive => value <= 1,
            Self::Rgb => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "action", deny_unknown_fields)]
pub enum Change {
    Set {
        device: Device,
        value: u8,
    },
    Restore {
        device: Device,
        value: u8,
    },
    Manual {
        revision: u64,
        lighting: Lighting,
    },
    Preset {
        id: String,
        revision: u64,
        lighting: Lighting,
    },
}
impl Change {
    #[must_use]
    pub const fn device(&self) -> Device {
        match self {
            Self::Set { device, .. } | Self::Restore { device, .. } => *device,
            Self::Manual { .. } | Self::Preset { .. } => Device::Rgb,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub inode: u64,
    pub value: Option<u8>,
}
