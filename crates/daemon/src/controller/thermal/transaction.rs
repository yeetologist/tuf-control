use super::{Journal, Paths, Stage};
use serde_json::{Value, json};
use std::io::{Error, Result};
use tuf_core::{
    cooling::{FanState, State},
    policy::PlatformProfile,
};
use tuf_hardware::cooling::Device;

pub(super) trait Backend {
    fn read(&self) -> Result<State>;
    fn profile(&self, profile: PlatformProfile) -> Result<()>;
    fn points(&self, gpu: bool, fan: FanState) -> Result<()>;
    fn activate(&self, gpu: bool, enabled: bool) -> Result<()>;
}
impl Backend for Device<'_> {
    fn read(&self) -> Result<State> {
        self.state()
    }
    fn profile(&self, p: PlatformProfile) -> Result<()> {
        self.set_profile(p)
    }
    fn points(&self, gpu: bool, fan: FanState) -> Result<()> {
        self.stage(gpu, fan)
    }
    fn activate(&self, gpu: bool, enabled: bool) -> Result<()> {
        self.enable(gpu, enabled)
    }
}
fn verify(device: &impl Backend, target: State) -> Result<()> {
    if device.read()? != target {
        return Err(Error::other(
            "platform, curve points or enable flags mismatch",
        ));
    }
    Ok(())
}

fn release(device: &impl Backend, force: bool) -> Result<State> {
    let mut now = device.read()?;
    if force || now.cpu.enabled {
        device.activate(false, false)?;
        now = device.read()?;
    }
    if now.gpu.enabled {
        device.activate(true, false)?;
        now = device.read()?;
    }
    if now != now.factory() {
        return Err(Error::other("factory cooling release failed"));
    }
    Ok(now)
}

fn apply(
    device: &impl Backend,
    from: State,
    to: State,
    mut checkpoint: impl FnMut(Stage) -> Result<()>,
    started: &mut bool,
) -> Result<()> {
    verify(device, from)?;
    let mut current = from;
    if current.profile != to.profile {
        checkpoint(Stage::Profile)?;
        verify(device, from)?;
        *started = true;
        device.profile(to.profile)?;
        current = device.read()?;
        if current.profile != to.profile {
            return Err(Error::other("profile transition failed"));
        }
    }
    if current != to {
        checkpoint(Stage::Staging)?;
        verify(device, current)?;
        *started = true;
        let released = release(device, false)?;
        if released.profile != to.profile {
            return Err(Error::other("profile changed during cooling release"));
        }
        if released.cpu != to.factory().cpu {
            device.points(false, to.cpu)?;
        }
        if released.gpu != to.factory().gpu {
            device.points(true, to.gpu)?;
        }
        verify(device, to.factory())?;
        if to.cpu.enabled || to.gpu.enabled {
            checkpoint(Stage::Activating)?;
            verify(device, to.factory())?;
            if to.cpu.enabled {
                device.activate(false, true)?;
            }
            verify(
                device,
                State {
                    cpu: to.cpu,
                    ..to.factory()
                },
            )?;
            if to.gpu.enabled {
                device.activate(true, true)?;
            }
        }
    }
    verify(device, to)?;
    verify(device, to)
}

fn guard(paths: &Paths, journal: &Journal) -> Result<()> {
    paths.isolated()?;
    (paths.check_writers)()?;
    if paths.detected_source()? != journal.source {
        return Err(Error::other(
            "power source changed during cooling transaction",
        ));
    }
    Ok(())
}

fn recover(device: &impl Backend, paths: &Paths, journal: &mut Journal) -> Result<Stage> {
    paths.isolated()?;
    let baseline = release(device, true)?;
    if guard(paths, journal).is_ok()
        && apply(
            device,
            baseline,
            journal.before,
            |_| guard(paths, journal),
            &mut false,
        )
        .is_ok()
    {
        return Ok(Stage::RolledBack);
    }
    paths.isolated()?;
    let released = release(device, true)?;
    verify(device, released)?;
    Ok(Stage::FactoryFallback)
}

pub(super) fn run(device: &impl Backend, paths: &Paths, journal: &mut Journal) -> Result<Value> {
    guard(paths, journal)?;
    verify(device, journal.before)?;
    let changed = journal.before != journal.target;
    if changed {
        journal.save(paths, Stage::Pending)?;
        let mut started = false;
        let result = apply(
            device,
            journal.before,
            journal.target,
            |stage| {
                guard(paths, journal)?;
                journal.save(paths, stage)
            },
            &mut started,
        )
        .and_then(|()| guard(paths, journal));
        if let Err(error) = result {
            journal.failure = Some(error.to_string());
            if !started {
                journal.save(paths, Stage::Drifted)?;
                return Err(error);
            }
            let _ = journal.save(paths, Stage::RollingBack);
            let outcome = recover(device, paths, journal).unwrap_or(Stage::Incomplete);
            journal.save(paths, outcome)?;
            return Err(Error::other(format!(
                "cooling failed: {error}; rollback: {outcome:?}"
            )));
        }
        journal.save(paths, Stage::Verified)?;
    }
    Ok(
        json!({"changed":changed,"cooling_verified":true,"observed":journal.target,"physical_response_verified":false,"workload_applied":false}),
    )
}

#[cfg(test)]
mod tests;
