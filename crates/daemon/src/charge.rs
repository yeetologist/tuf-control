use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
    path::Path,
};
use tuf_core::charging::{End, FullCharge, valid_minutes};
use tuf_hardware::battery::Battery;

pub(super) trait Threshold {
    fn name(&self) -> &str;
    fn read(&self) -> Result<u8>;
    fn set(&self, target: u8) -> Result<()>;
}
impl Threshold for Battery {
    fn name(&self) -> &str {
        self.name()
    }
    fn read(&self) -> Result<u8> {
        self.threshold()
    }
    fn set(&self, target: u8) -> Result<()> {
        self.write_threshold(target)
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Pending,
    Verified,
    Restored,
    RolledBack,
    Drifted,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    boot: String,
    battery: String,
    before: u8,
    target: u8,
    stage: Stage,
    failure: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    full: Option<FullCharge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    identity: Option<(u64, u64)>,
}
fn valid(v: u8) -> bool {
    (40..=100).contains(&v)
}
impl Record {
    pub(super) fn load(file: &Path) -> Result<Option<Self>> {
        let bytes = match fs::read(file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let r: Self = serde_json::from_slice(&bytes)?;
        if !valid(r.before) || !valid(r.target) || r.boot.is_empty() || r.battery.is_empty() {
            return Err(Error::other("invalid battery journal"));
        }
        if r.full.is_some_and(|full| {
            !valid_minutes(full.minutes)
                || r.target != 100
                || r.before == 100
                || r.identity.is_none()
        }) {
            return Err(Error::other("invalid full charge journal"));
        }
        Ok(Some(r))
    }
    pub(super) fn matches(&self, device: &Battery, boot: &str) -> bool {
        self.boot == boot
            && self.battery == device.name()
            && (self.identity.is_none() || self.identity == device.identity())
    }
    pub(super) fn active(&self) -> Option<FullCharge> {
        self.full.filter(|_| self.stage == Stage::Verified)
    }
    pub(super) fn finish(&mut self, file: &Path, end: End) -> Result<()> {
        if let Some(ref mut full) = self.full
            && full.end.is_none()
        {
            full.end = Some(end);
            self.save(file)?;
        }
        Ok(())
    }
    pub(super) fn drift(&self) -> Option<&str> {
        (self.stage == Stage::Drifted).then(|| {
            self.failure
                .as_deref()
                .unwrap_or("Unexpected charge threshold; inspect ownership before recovery")
        })
    }
    pub(super) fn check_override(
        &mut self,
        file: &Path,
        device: &impl Threshold,
    ) -> Result<Option<u8>> {
        let current = device.read()?;
        if current == self.target {
            return Ok(None);
        }
        if current == self.before && device.read()? == current {
            self.stage = Stage::Restored;
            self.save(file)?;
            return Ok(Some(current));
        }
        let message = format!(
            "Full charge stopped: unexpected threshold {current}%; check for another writer before applying a limit"
        );
        self.stage = Stage::Drifted;
        self.failure = Some(message.clone());
        self.save(file)?;
        Err(Error::other(message))
    }
    pub(super) fn pending(&self) -> bool {
        self.stage == Stage::Pending
    }
    pub(super) fn previous(&self, boot: &str, name: &str, current: u8) -> Option<u8> {
        if self.boot == boot
            && self.battery == name
            && ((self.stage == Stage::Verified && current == self.target)
                || (self.pending() && [self.before, self.target].contains(&current)))
        {
            Some(self.before)
        } else {
            None
        }
    }
    fn save(&self, file: &Path) -> Result<()> {
        super::write(
            file.to_str()
                .ok_or_else(|| Error::other("invalid journal path"))?,
            &serde_json::to_vec(self)?,
        )
    }
}
fn apply(device: &impl Threshold, target: u8) -> Result<()> {
    device.set(target)?;
    let actual = device.read()?;
    if actual != target {
        return Err(Error::other(format!(
            "requested {target}%, observed {actual}%"
        )));
    }
    Ok(())
}
fn rollback(device: &impl Threshold, previous: u8, target: u8) -> Result<()> {
    match device.read()? {
        v if v == previous => Ok(()),
        v if v == target => apply(device, previous),
        v => Err(Error::other(format!(
            "unexpected charge limit {v}%; possible competing writer"
        ))),
    }
}
pub(super) fn change(
    device: &impl Threshold,
    file: &Path,
    boot: &str,
    requested: Option<u8>,
    once: Option<(FullCharge, u8, (u64, u64))>,
) -> Result<Value> {
    let last = Record::load(file)?;
    let before = device.read()?;
    if !valid(before) || boot.is_empty() {
        return Err(Error::other("no eligible charge snapshot"));
    }
    if once.is_some_and(|(_, normal, _)| before != normal || requested != Some(100)) {
        return Err(Error::other("normal limit changed during preflight"));
    }
    let target = match requested {
        Some(_) if last.as_ref().is_some_and(Record::pending) => {
            return Err(Error::other(
                "interrupted battery transaction; review and restore first",
            ));
        }
        Some(v) if valid(v) => v,
        Some(_) => return Err(Error::other("charge limit must be 40..=100")),
        None => last
            .as_ref()
            .and_then(|r| r.previous(boot, device.name(), before))
            .ok_or_else(|| {
                Error::other("no matching same-boot battery snapshot; inspect before restoring")
            })?,
    };
    let result = json!({"previous_percent":before,"threshold_percent":target,"verified":true,"changed":before!=target});
    if before == target && requested.is_some() {
        return Ok(result);
    }
    let mut record = if requested.is_none() {
        last.ok_or_else(|| Error::other("no snapshot"))?
    } else {
        Record {
            boot: boot.to_owned(),
            battery: device.name().to_owned(),
            before,
            target,
            stage: Stage::Pending,
            failure: None,
            full: once.map(|v| v.0),
            identity: once.map(|v| v.2),
        }
    };
    record.stage = Stage::Pending;
    record.save(file)?;
    if device.read()? != before {
        return Err(Error::other(
            "charge limit changed during preflight; no write performed",
        ));
    }
    if before != target
        && let Err(e) = apply(device, target)
    {
        let mut message = format!("charge verification failed: {e}");
        if requested.is_some() {
            match rollback(device, before, target) {
                Ok(()) => {
                    record.stage = Stage::RolledBack;
                    message.push_str("; previous threshold verified");
                }
                Err(err) => message = format!("{message}; recovery incomplete: {err}"),
            }
        } else {
            message.push_str("; recovery incomplete");
        }
        record.failure = Some(message.clone());
        record.save(file)?;
        return Err(Error::other(message));
    }
    record.stage = if requested.is_some() {
        Stage::Verified
    } else {
        Stage::Restored
    };
    record.save(file)?;
    Ok(result)
}
