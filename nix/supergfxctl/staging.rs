use crate::{
    actions::{StagedAction, UserActionRequired},
    controller::CtrlGraphics,
};
use std::{
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    sync::{atomic::AtomicBool, Arc},
};
use zbus::{message::Header, Connection};

const PERMIT: &str = "/run/tuf-mux/permit";

const STATE: &str = "/var/lib/tuf-mux";
const JOURNAL: &str = "/var/lib/tuf-mux/unresolved.json";

fn writable_state() -> Result<(), GfxError> {
    let dir = fs::symlink_metadata(STATE)?;
    require(dir.is_dir() && dir.uid() == 0 && dir.mode() & 0o777 == 0o700)?;
    require(!Path::new(JOURNAL).try_exists()?)
}

fn record_attempt(boot: &str, source: GfxMode, target: GfxMode) -> Result<(), GfxError> {
    let record = serde_json::json!({
        "boot": boot,
        "source": source,
        "target": target,
        "stage": "attempted",
    });
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(JOURNAL)?;
    file.write_all(record.to_string().as_bytes())?;
    file.sync_all()?;
    fs::File::open(STATE)?.sync_all()?;
    Ok(())
}

fn check_permit(file: &fs::File, expected: &str) -> Result<(), GfxError> {
    let meta = file.metadata()?;
    require(meta.is_file() && meta.uid() == 0 && meta.nlink() == 1)?;
    let mut contents = String::new();
    file.take(expected.len() as u64 + 1)
        .read_to_string(&mut contents)?;
    require(contents == expected)
}

fn claim(permit: &fs::File, expected: &str) -> Result<(), GfxError> {
    fs::hard_link(PERMIT, ATTEMPT)?;
    let claimed = fs::symlink_metadata(ATTEMPT)?;
    let original = permit.metadata()?;
    require(claimed.dev() == original.dev() && claimed.ino() == original.ino())?;
    fs::remove_file(PERMIT)?;
    check_permit(&fs::File::open(ATTEMPT)?, expected)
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
    let expected = format!("{} {} {target:?}\n", boot.trim(), owner.as_str());
    require(fs::symlink_metadata(PERMIT)?.is_file())?;
    let permit = fs::File::open(PERMIT)?;
    check_permit(&permit, &expected)?;
    let mut gpu = ctrl.dgpu.lock().await;
    require(config.pending_mode.is_none() && load()?.mode == config.mode)?;
    writable_state()?;
    claim(&permit, &expected)?;
    record_attempt(boot.trim(), config.mode, target)?;
    verify(config.mode)?;
    action
        .perform(target, &mut gpu, Arc::new(AtomicBool::new(false)))
        .await?;
    let readback = observed()?;
    require(readback == config.mode || readback == target)?;
    require(POST_WRITE.set(readback).is_ok())?;
    config.pending_mode = Some(target);
    config.pending_action = Some(UserActionRequired::Reboot);
    Ok(UserActionRequired::Reboot)
}
