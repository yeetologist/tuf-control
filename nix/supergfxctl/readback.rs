use crate::{
    config::GfxConfig,
    error::GfxError,
    pci_device::{Device, GfxMode, HotplugType},
    CONFIG_PATH,
};
use std::{fs, os::unix::fs::MetadataExt, path::Path};
use zbus::fdo;

const DIR: &str = "/run/tuf-mux";
const ATTEMPT: &str = "/run/tuf-mux/attempted";

fn require(ok: bool) -> Result<(), GfxError> {
    if ok {
        Ok(())
    } else {
        Err(GfxError::NotSupported("FA507UI staging refused".into()))
    }
}

fn verify(mode: GfxMode) -> Result<(), GfxError> {
    Device::find()?;
    let mux = match mode {
        GfxMode::AsusMuxDgpu => "0",
        GfxMode::Hybrid => "1",
        _ => return Err(GfxError::ParseMode),
    };
    for (attr, expected) in [("gpu_mux_mode", mux), ("dgpu_disable", "0")] {
        let wmi = format!("/sys/devices/platform/asus-nb-wmi/{attr}");
        let mirror =
            format!("/sys/class/firmware-attributes/asus-armoury/attributes/{attr}/current_value");
        for path in [wmi, mirror] {
            let value = fs::read_to_string(path)?;
            require(value == expected || value == format!("{expected}\n"))?;
        }
    }
    Ok(())
}

pub fn load() -> Result<GfxConfig, GfxError> {
    let dir = fs::symlink_metadata(DIR)?;
    require(dir.is_dir() && dir.uid() == 0 && dir.mode() & 0o777 == 0o700)?;
    require(!Path::new(ATTEMPT).try_exists()?)?;
    require(crate::get_kernel_cmdline_mode()?.is_none())?;
    let config: GfxConfig =
        serde_json::from_slice(&fs::read(CONFIG_PATH)?).map_err(|_| GfxError::ParseMode)?;
    require(
        !config.vfio_enable
            && !config.vfio_save
            && !config.always_reboot
            && !config.no_logind
            && config.hotplug_type == HotplugType::None,
    )?;
    verify(config.mode)?;
    Ok(config)
}

pub(crate) fn reported(config: &GfxConfig) -> fdo::Result<GfxMode> {
    if config.pending_mode.is_none() && Path::new(ATTEMPT).try_exists().unwrap_or(true) {
        return Err(fdo::Error::Failed("MUX attempt unresolved".into()));
    }
    if config.pending_mode.is_none() {
        verify(config.mode).map_err(|_| fdo::Error::Failed("Graphics readback changed".into()))?;
    }
    Ok(config.mode)
}
