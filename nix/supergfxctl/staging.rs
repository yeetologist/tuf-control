use crate::{
    actions::{StagedAction, UserActionRequired},
    controller::CtrlGraphics,
};
use std::sync::{atomic::AtomicBool, Arc};
use zbus::{message::Header, Connection};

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
