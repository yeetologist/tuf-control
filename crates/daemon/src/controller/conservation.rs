use super::{Paths, Record, boot_id, charge};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{Error, Result},
    path::PathBuf,
};
use tuf_core::charging::{End, FullCharge};
use tuf_hardware::{battery, discovery};
use tuf_protocol::Request;

impl Paths {
    fn preference(&self) -> PathBuf {
        self.journal.with_file_name("conservation.json")
    }
    pub(super) fn normal(&self) -> Result<Option<u8>> {
        let percent = crate::read::<u8>(
            self.preference()
                .to_str()
                .ok_or_else(|| Error::other("invalid preference path"))?,
        )?;
        if percent.is_some_and(|n| !(40..=100).contains(&n)) {
            return Err(Error::other("normal charge limit must be 40..=100"));
        }
        Ok(percent)
    }
    fn save_normal(&self, percent: u8) -> Result<Value> {
        if !(40..=100).contains(&percent) {
            return Err(Error::other("normal charge limit must be 40..=100"));
        }
        crate::write(
            self.preference()
                .to_str()
                .ok_or_else(|| Error::other("invalid preference path"))?,
            &serde_json::to_vec(&percent)?,
        )?;
        Ok(json!({"normal_percent":percent,"saved":true,"applied":false}))
    }
    pub(super) fn lock(&self) -> Result<File> {
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.lock)?;
        lock.try_lock()
            .map_err(|_| Error::other("busy: transaction or benchmark in progress"))?;
        Ok(lock)
    }
    fn guard(&self, device: &battery::Battery) -> Result<()> {
        if !discovery::supported(&self.sys, &self.cpuinfo) {
            return Err(Error::other("unsupported laptop"));
        }
        if let Some(reason) = (self.policy)(device.name()).blocker() {
            return Err(Error::other(reason));
        }
        Ok(())
    }
    fn external(&self) -> Option<bool> {
        discovery::power(&self.sys)["external"].as_bool()
    }
    pub(super) fn execute(&self, request: &Request) -> Result<Value> {
        let _lock = self.lock()?;
        let device = battery::discover(&self.sys)?;
        self.guard(&device)?;
        let boot = boot_id(&self.boot)?;
        let mut last = Record::load(&self.journal)?;
        let matched = last.as_mut().filter(|r| r.matches(&device, &boot));
        if let Some(reason) = matched.as_ref().and_then(|r| r.drift()) {
            return Err(Error::other(reason.to_owned()));
        }
        let active = matched.as_ref().and_then(|r| r.active()).is_some();
        if matches!(request, Request::RestoreCharge | Request::CancelFull) {
            let record =
                matched.ok_or_else(|| Error::other("no matching same-boot battery snapshot"))?;
            if matches!(request, Request::CancelFull) && !active {
                return Err(Error::other("no active full charge"));
            }
            if active {
                record.finish(&self.journal, End::Cancelled)?;
                if let Some(observed) = record.check_override(&self.journal, &device)? {
                    return Ok(
                        json!({"threshold_percent":observed,"previous_percent":observed,"verified":true,"changed":false}),
                    );
                }
            }
            return charge::change(&device, &self.journal, &boot, None, None);
        }
        if active {
            return Err(Error::other(
                "cancel full charge before changing the charge limit",
            ));
        }
        if last.is_some_and(|r| r.pending()) {
            return Err(Error::other("interrupted charge change; restore first"));
        }
        let normal = self.normal()?;
        match *request {
            Request::SaveCharge { percent } => self.save_normal(percent),
            Request::Charge { percent } => {
                charge::change(&device, &self.journal, &boot, Some(percent), None)
            }
            Request::FullOnce { minutes } => {
                let observed = device.threshold()?;
                let full = FullCharge::start(normal, observed, self.external(), (self.now)(), minutes)
                    .ok_or_else(|| Error::other("full charge needs external power, an applied saved limit below 100%, and 1..=1440 minutes"))?;
                let id = device
                    .identity()
                    .ok_or_else(|| Error::other("missing battery identity"))?;
                charge::change(
                    &device,
                    &self.journal,
                    &boot,
                    Some(100),
                    Some((full, observed, id)),
                )
            }
            _ => Err(Error::other("not a battery request")),
        }
    }
    pub(super) fn reconcile(&self) -> Result<()> {
        let _lock = self.lock()?;
        let Some(mut record) = Record::load(&self.journal)? else {
            return Ok(());
        };
        let Some(full) = record.active() else {
            return Ok(());
        };
        let end = full.due((self.now)(), self.external());
        let boot = boot_id(&self.boot)?;
        let device = battery::discover(&self.sys)?;
        if !record.matches(&device, &boot) {
            return Ok(());
        }
        if let Some(reason) = end {
            record.finish(&self.journal, reason)?;
        }
        if record.check_override(&self.journal, &device)?.is_some() || end.is_none() {
            return Ok(());
        }
        self.guard(&device)?;
        charge::change(&device, &self.journal, &boot, None, None)?;
        Ok(())
    }
}
