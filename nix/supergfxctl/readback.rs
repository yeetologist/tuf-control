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

static POST_WRITE: std::sync::OnceLock<GfxMode> = std::sync::OnceLock::new();

fn firmware_flag(attr: &str) -> Result<bool, GfxError> {
    let wmi = format!("/sys/devices/platform/asus-nb-wmi/{attr}");
    let mirror =
        format!("/sys/class/firmware-attributes/asus-armoury/attributes/{attr}/current_value");
    let read = |path| match fs::read_to_string(path)?.as_str() {
        "0" | "0\n" => Ok(false),
        "1" | "1\n" => Ok(true),
        _ => Err(GfxError::ParseMode),
    };
    let flag = read(wmi)?;
    require(read(mirror)? == flag)?;
    Ok(flag)
}

fn observed() -> Result<GfxMode, GfxError> {
    Device::find()?;
    let optimus = firmware_flag("gpu_mux_mode")?;
    require(!firmware_flag("dgpu_disable")?)?;
    Ok(if optimus {
        GfxMode::Hybrid
    } else {
        GfxMode::AsusMuxDgpu
    })
}

fn verify(mode: GfxMode) -> Result<(), GfxError> {
    require(observed()? == mode)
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
    if Path::new(ATTEMPT).try_exists().ok() != Some(config.pending_mode.is_some()) {
        return Err(fdo::Error::Failed("MUX attempt unresolved".into()));
    }
    let expected = match (config.pending_mode, POST_WRITE.get()) {
        (None, None) => config.mode,
        (Some(_), Some(mode)) => *mode,
        _ => return Err(fdo::Error::Failed("MUX readback unresolved".into())),
    };
    verify(expected).map_err(|_| fdo::Error::Failed("Graphics readback changed".into()))?;
    Ok(config.mode)
}
