use super::{Journal, Stage};
use std::io::{Error, Result};
use tuf_core::cpu::{Frequency, Limits, Policy};

pub(super) trait Backend {
    fn guard(&self) -> Result<()>;
    fn frequency(&self) -> Result<Frequency>;
    fn boost(&self, on: bool) -> Result<()>;
    fn epp(&self, id: usize, from: &Policy, to: &str) -> Result<()>;
    fn co(&self, steps: i8) -> Result<()>;
    fn limits(&self) -> Result<Limits>;
    fn set_limits(&self, limits: Limits) -> Result<()>;
    fn wait(&self, ms: u64);
}

pub(super) fn verify(hw: &impl Backend, expected: &Frequency) -> Result<()> {
    hw.guard()?;
    if hw.frequency()? != *expected {
        return Err(Error::other("boost, governor, topology or EPP changed"));
    }
    Ok(())
}
fn check_limits(hw: &impl Backend, expected: &Frequency, target: Limits) -> Result<bool> {
    verify(hw, expected)?;
    let observed = hw.limits()?;
    verify(hw, expected)?;
    Ok(observed == target)
}
fn wait_limits(hw: &impl Backend, expected: &Frequency, target: Limits) -> Result<()> {
    for ms in [400, 200, 400, 600] {
        hw.wait(ms);
        if check_limits(hw, expected, target)? {
            return Ok(());
        }
    }
    Err(Error::other("CPU limits did not converge after four reads"))
}
fn set_preferences(hw: &impl Backend, from: &Frequency, to: &Frequency) -> Result<()> {
    if !from.compatible() || !to.compatible() || from.policies.len() != to.policies.len() {
        return Err(Error::other("incompatible CPU policy snapshot"));
    }
    let mut expected = from.clone();
    for (id, p) in to.policies.iter().enumerate() {
        let old = &from.policies[id];
        if p.epp != old.epp {
            verify(hw, &expected)?;
            hw.epp(id, old, &p.epp)?;
            expected
                .policies
                .get_mut(id)
                .ok_or_else(|| Error::other("missing policy"))?
                .epp
                .clone_from(&p.epp);
        }
    }
    verify(hw, to)
}

pub(super) fn execute(
    hw: &impl Backend,
    j: &Journal,
    mut checkpoint: impl FnMut(Stage) -> Result<()>,
) -> Result<()> {
    let before = &j.before.frequency;
    let after = &j.target.frequency;
    checkpoint(Stage::DisablingBoost)?;
    verify(hw, before)?;
    if before.boost {
        hw.boost(false)?;
    }
    let off = before.with_boost(false);
    verify(hw, &off)?;
    checkpoint(Stage::ClearingCo)?;
    verify(hw, &off)?;
    hw.co(0)?;
    checkpoint(Stage::Preferences)?;
    let staged = after.with_boost(false);
    set_preferences(hw, &off, &staged)?;
    checkpoint(Stage::Limits)?;
    if !check_limits(hw, &staged, j.before.limits)? {
        return Err(Error::other("CPU limits changed before write"));
    }
    hw.set_limits(j.target.limits)?;
    wait_limits(hw, &staged, j.target.limits)?;
    checkpoint(Stage::Boost)?;
    verify(hw, &staged)?;
    if after.boost {
        hw.boost(true)?;
    }
    if !check_limits(hw, after, j.target.limits)? {
        return Err(Error::other("limits changed after boost"));
    }
    if j.co_steps < 0 {
        checkpoint(Stage::Undervolt)?;
        verify(hw, after)?;
        hw.co(j.co_steps)?;
        if !check_limits(hw, after, j.target.limits)? {
            return Err(Error::other("limits changed after CO request"));
        }
    }
    Ok(())
}

pub(super) fn reduce(hw: &impl Backend) -> Result<()> {
    let boost = hw.boost(false);
    let co = hw.co(0);
    boost?;
    co?;
    let now = hw.frequency()?;
    if now.boost || now.policies.iter().any(|p| p.boost) {
        return Err(Error::other("boost not fully disabled"));
    }
    Ok(())
}

pub(super) fn verify_reduction(hw: &impl Backend, target: &super::Snapshot) -> Result<()> {
    if !check_limits(hw, &target.frequency.with_boost(false), target.limits)? {
        return Err(Error::other("limits changed during reduction"));
    }
    Ok(())
}

pub(super) fn fallback(hw: &impl Backend, j: &Journal) -> Result<()> {
    reduce(hw)?;
    hw.guard()?;
    let current = hw.frequency()?;
    let before = j.before.frequency.with_boost(false);
    let target = j.target.frequency.with_boost(false);
    for (id, p) in current.policies.iter().enumerate() {
        if Some(p) != before.policies.get(id) && Some(p) != target.policies.get(id) {
            return Err(Error::other("unexpected policy during fallback"));
        }
    }
    set_preferences(hw, &current, &before)?;
    if hw.limits()? != j.before.limits {
        return Err(Error::other(
            "previous limits not confirmed; no automatic power increase",
        ));
    }
    verify(hw, &before)
}
