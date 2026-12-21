use super::{Paths, boot_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
    thread,
    time::Duration,
};
use tuf_core::accessory::{Change, Device, Observation};
use tuf_hardware::{accessory::Attribute, discovery};
use tuf_protocol::{Request, check_accessory};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Pending,
    Verified,
    Accepted,
    Incomplete,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    boot: String,
    sequence: u64,
    stage: Stage,
    before: Observation,
    requested: Change,
    error: Option<String>,
}
impl Record {
    fn valid(&self, device: Device) -> bool {
        self.sequence > 0
            && !self.boot.trim().is_empty()
            && self.before.inode > 0
            && self.requested.device() == device
            && self.error.is_none()
            && match self.requested {
                Change::Set { value, .. } | Change::Restore { value, .. } => {
                    self.stage == Stage::Verified
                        && device.accepts(value)
                        && self
                            .before
                            .value
                            .is_some_and(|v| device.accepts(v) && v != value)
                }
                Change::Manual { .. } | Change::Preset { .. } => {
                    self.stage == Stage::Accepted && self.before.value.is_none()
                }
            }
    }
    fn save(&mut self, paths: &Paths, stage: Stage) -> Result<()> {
        self.stage = stage;
        crate::write(
            &paths.accessory_file(self.requested.device())?,
            &serde_json::to_vec(self)?,
        )
    }
}
impl Paths {
    fn accessory_file(&self, device: Device) -> Result<String> {
        self.journal
            .with_file_name(format!("{}.json", device.name()))
            .into_os_string()
            .into_string()
            .map_err(|_| Error::other("invalid ASUS journal path"))
    }
    fn accessory_guard(&self) -> Result<()> {
        if !self.accessories
            || !discovery::supported(&self.sys, &self.cpuinfo)
            || fs::read_to_string(self.sys.join("class/dmi/id/board_name"))?.trim() != "FA507UI"
        {
            return Err(Error::other("requires opted-in FA507UI managed deployment"));
        }
        self.isolated()
    }
    fn accessory_item(&self, device: Device, info: &mut Value, managed: bool) -> Result<()> {
        let item = &mut info[device.name()];
        item["writable"] = json!(false);
        let observed = Attribute::open(&self.sys, device)?.observe()?;
        item["observed"] = json!(observed);
        if !managed || !self.accessories {
            return Ok(());
        }
        self.accessory_guard()?;
        let boot = boot_id(&self.boot)?;
        let last = crate::read::<Record>(&self.accessory_file(device)?)?;
        item["sequence"] = json!(last.as_ref().map_or(0, |r| r.sequence));
        item["journal"] = json!(last);
        if let Some(r) = last {
            if !r.valid(device) {
                return Err(Error::other(
                    "interrupted or invalid ASUS transaction; inspect journal",
                ));
            }
            if r.boot == boot
                && r.before.inode == observed.inode
                && let Change::Set { value, .. } = r.requested
                && Some(value) == observed.value
            {
                item["previous"] = json!(r.before.value);
            }
        }
        if device == Device::Rgb && !info["revision"].is_u64() {
            return Err(Error::other("lighting policy unavailable"));
        }
        info[device.name()]["writable"] = json!(true);
        Ok(())
    }
    pub(super) fn accessory_status(&self, managed: bool) -> Value {
        let mut info = json!({"enabled":managed && self.accessories,"rgb_readback":null,"power_states_writable":false});
        if managed
            && self.accessories
            && let Ok((store, _)) = self.load_policy()
        {
            info["revision"] = json!(store.revision);
            info["presets"] = json!(store.presets.lighting);
        }
        for device in [Device::Brightness, Device::Overdrive, Device::Rgb] {
            if let Err(e) = self.accessory_item(device, &mut info, managed) {
                info[device.name()]["error"] = json!(e.to_string());
            }
        }
        info
    }
    pub(super) fn accessory_change(&self, request: &Request) -> Result<Value> {
        let _lock = self.lock()?;
        self.accessory_guard()?;
        let Request::AccessoryApply {
            change,
            expected,
            sequence,
        } = request
        else {
            return Err(Error::other("invalid ASUS request"));
        };
        let info = self.accessory_status(true);
        check_accessory(&info, request)?;
        let attr = Attribute::open(&self.sys, change.device())?;
        if attr.observe()? != *expected {
            return Err(Error::other("ASUS attribute changed"));
        }
        if let Change::Set { value, .. } | Change::Restore { value, .. } = change
            && Some(*value) == expected.value
        {
            return Ok(
                json!({"changed":false,"verified":true,"requested":change,"observed":value}),
            );
        }
        (self.check_writers)()?;
        let mut record = Record {
            boot: boot_id(&self.boot)?,
            sequence: sequence
                .checked_add(1)
                .ok_or_else(|| Error::other("ASUS sequence exhausted"))?,
            before: *expected,
            requested: change.clone(),
            stage: Stage::Pending,
            error: None,
        };
        record.save(self, Stage::Pending)?;
        let result = self
            .accessory_guard()
            .and_then(|()| attr.write(*expected, change))
            .and_then(|()| verify(&attr, *expected, change));
        match result {
            Ok(value) => {
                let verified = value.is_some();
                record.save(
                    self,
                    if verified {
                        Stage::Verified
                    } else {
                        Stage::Accepted
                    },
                )?;
                Ok(
                    json!({"requested":change,"observed":value,"verified":verified,"command_accepted":true,"visual_confirmation_required":!verified}),
                )
            }
            Err(e) => {
                record.error = Some(e.to_string());
                record.save(self, Stage::Incomplete)?;
                Err(Error::other(format!(
                    "ASUS change unverified: {e}; inspect journal and hardware"
                )))
            }
        }
    }
}
fn verify(attr: &Attribute, expected: Observation, change: &Change) -> Result<Option<u8>> {
    let (Change::Set { value, .. } | Change::Restore { value, .. }) = change else {
        return Ok(None);
    };
    for ms in [40, 80, 160] {
        thread::sleep(Duration::from_millis(ms));
        let current = attr.observe()?;
        if current.inode != expected.inode {
            return Err(Error::other("device changed"));
        }
        if current.value == Some(*value) {
            thread::sleep(Duration::from_millis(40));
            if current == attr.observe()? {
                return Ok(current.value);
            }
            break;
        }
        if current.value != expected.value {
            break;
        }
    }
    Err(Error::other("ASUS attribute readback mismatch"))
}
