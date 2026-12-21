use crate::{
    actions::{StagedAction, UserActionRequired},
    config::GfxConfig,
    controller::CtrlGraphics,
    error::GfxError,
    pci_device::{Device, GfxMode, HotplugType},
    CONFIG_PATH,
};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};
use zbus::{fdo, message::Header, Connection};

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
    Ok(config.mode)
}

pub(crate) async fn stage(
    ctrl: &CtrlGraphics,
    connection: &Connection,
    header: Header<'_>,
    target: GfxMode,
) -> Result<UserActionRequired, GfxError> {
    let owner = connection.unique_name().ok_or(GfxError::ParseMode)?;
    require(
        header
            .destination()
            .is_some_and(|dest| dest.as_str() == owner.as_str()),
    )?;
    let sender = header.sender().ok_or(GfxError::ParseMode)?;
    let bus = fdo::DBusProxy::new(connection).await?;
    require(bus.get_connection_unix_user(sender.clone().into()).await? == 0)?;
    let mut config = ctrl.config.lock().await;
    let action = match (config.mode, target) {
        (GfxMode::AsusMuxDgpu, GfxMode::Hybrid) => StagedAction::AsusMuxIgpu,
        (GfxMode::Hybrid, GfxMode::AsusMuxDgpu) => StagedAction::AsusMuxDgpu,
        _ => return Err(GfxError::ParseMode),
    };
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    let permit = fs::read_to_string(format!("{DIR}/permit"))?;
    require(permit == format!("{} {} {target:?}\n", boot.trim(), owner.as_str()))?;
    let mut gpu = ctrl.dgpu.lock().await;
    require(config.pending_mode.is_none() && load()?.mode == config.mode)?;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(ATTEMPT)?;
    action
        .perform(target, &mut gpu, Arc::new(AtomicBool::new(false)))
        .await?;
    verify(target)?;
    config.pending_mode = Some(target);
    config.pending_action = Some(UserActionRequired::Reboot);
    Ok(UserActionRequired::Reboot)
}
