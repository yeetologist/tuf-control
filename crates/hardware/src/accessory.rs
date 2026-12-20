use crate::discovery::attribute;
use std::{
    fs::{self, File},
    io::{Error, Result, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};
use tuf_core::accessory::{Change, Device, Lighting, Observation, Speed};

const LED: &str = "devices/platform/asus-nb-wmi/leds/asus::kbd_backlight";
const PANEL: &str = "devices/virtual/firmware-attributes/asus-armoury/attributes/panel_overdrive";

fn command(effect: Lighting) -> String {
    let (mode, [r, g, b], speed) = match effect {
        Lighting::Static { rgb } => (0, rgb, Speed::Medium),
        Lighting::Breathe { rgb, speed } => (1, rgb, speed),
        Lighting::RainbowCycle { speed } => (2, [0; 3], speed),
        Lighting::RainbowWave { speed } => (3, [0; 3], speed),
        Lighting::Pulse { rgb, speed } => (10, rgb, speed),
    };
    let speed = match speed {
        Speed::Slow => 0,
        Speed::Medium => 1,
        Speed::Fast => 2,
    };
    format!("0 {mode} {r} {g} {b} {speed}")
}

pub struct Attribute {
    device: Device,
    class: PathBuf,
    expected: PathBuf,
    directory: File,
    root: PathBuf,
}
impl Attribute {
    #[doc = include_str!("../docs/accessory.md")]
    pub fn open(sys: &Path, device: Device) -> Result<Self> {
        let (class, expected) = match device {
            Device::Brightness | Device::Rgb => ("class/leds/asus::kbd_backlight", LED),
            Device::Overdrive => (
                "class/firmware-attributes/asus-armoury/attributes/panel_overdrive",
                PANEL,
            ),
        };
        let class = sys.join(class);
        let expected = sys.canonicalize()?.join(expected);
        if class.canonicalize()? != expected {
            return Err(Error::other("unexpected ASUS device"));
        }
        let directory = File::open(&class)?;
        let root = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
        Ok(Self {
            device,
            class,
            expected,
            directory,
            root,
        })
    }
    fn file(&self) -> PathBuf {
        self.root.join(match self.device {
            Device::Brightness => "brightness",
            Device::Overdrive => "current_value",
            Device::Rgb => "kbd_rgb_mode",
        })
    }
    #[doc = include_str!("../docs/accessory.md")]
    pub fn observe(&self) -> Result<Observation> {
        let path = self.class.canonicalize()?;
        let meta = self.directory.metadata()?;
        let current = fs::metadata(&path)?;
        if path != self.expected
            || (meta.dev(), meta.ino()) != (current.dev(), current.ino())
            || !self.file().symlink_metadata()?.is_file()
        {
            return Err(Error::other("ASUS device changed"));
        }
        let read = |key: &str| attribute(&self.root.join(key));
        let valid = match self.device {
            Device::Overdrive => {
                read("type").as_deref() == Some("enumeration")
                    && read("possible_values").as_deref() == Some("0;1")
            }
            Device::Brightness | Device::Rgb => {
                read("max_brightness").as_deref() == Some("3")
                    && read("trigger").is_some_and(|s| s.split_whitespace().any(|v| v == "[none]"))
                    && (self.device != Device::Rgb
                        || read("kbd_rgb_mode_index").as_deref()
                            == Some("cmd mode red green blue speed"))
            }
        };
        if !valid {
            return Err(Error::other(
                "unsupported attribute metadata or LED trigger",
            ));
        }
        let value = if self.device == Device::Rgb {
            None
        } else {
            let n = attribute(&self.file())
                .and_then(|v| v.parse::<u8>().ok())
                .filter(|n| self.device.accepts(*n))
                .ok_or_else(|| Error::other("invalid ASUS readback"))?;
            Some(n)
        };
        Ok(Observation {
            inode: meta.ino(),
            value,
        })
    }
    #[doc = include_str!("../docs/accessory.md")]
    pub fn write(&self, expected: Observation, change: &Change) -> Result<()> {
        let data = match change {
            Change::Set { device, value } | Change::Restore { device, value } => {
                if !device.accepts(*value) {
                    return Err(Error::other("invalid ASUS setting"));
                }
                value.to_string()
            }
            Change::Manual { lighting, .. } | Change::Preset { lighting, .. } => command(*lighting),
        };
        if self.device != change.device() || self.observe()? != expected {
            return Err(Error::other("ASUS setting changed before write"));
        }
        let mut f = File::options()
            .write(true)
            .truncate(true)
            .open(self.file())?;
        if f.write(data.as_bytes())? != data.len() {
            return Err(Error::other("short ASUS write"));
        }
        Ok(())
    }
}

#[test]
fn temporary_rgb_uses_kernel_mode_and_speed_indices() {
    let rgb = [1, 2, 255];
    assert_eq!(command(Lighting::Static { rgb }), "0 0 1 2 255 1");
    assert_eq!(
        command(Lighting::Breathe {
            rgb,
            speed: Speed::Slow
        }),
        "0 1 1 2 255 0"
    );
    assert_eq!(
        command(Lighting::RainbowCycle {
            speed: Speed::Medium
        }),
        "0 2 0 0 0 1"
    );
    assert_eq!(
        command(Lighting::RainbowWave { speed: Speed::Fast }),
        "0 3 0 0 0 2"
    );
    assert_eq!(
        command(Lighting::Pulse {
            rgb,
            speed: Speed::Fast
        }),
        "0 10 1 2 255 2"
    );
}
