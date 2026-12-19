use super::{Controller, Paths, serve};
use crate::charge::{self, Record, Threshold};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    fs,
    io::{Error, Result, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::PathBuf,
    thread,
};
use tuf_protocol::{Message, Request};

struct Fixture(PathBuf);
impl Fixture {
    fn new(id: &str) -> Result<Self> {
        let root = std::env::temp_dir().join(format!("tuf-controller-{}-{id}", std::process::id()));
        fs::create_dir(&root)?;
        let f = Self(root);
        for (name, content) in [
            (
                "sys/class/dmi/id/product_name",
                "ASUS TUF Gaming A15 FA507UI_FA507UI",
            ),
            ("cpuinfo", "model name: AMD Ryzen 9 8945H"),
            ("boot", "fake-boot"),
            ("sys/class/power_supply/BAT9/type", "Battery"),
            ("sys/class/power_supply/BAT9/present", "1"),
            (
                "sys/class/power_supply/BAT9/charge_control_end_threshold",
                "100",
            ),
            ("sys/class/power_supply/BAT9/capacity", "64"),
            ("sys/class/power_supply/ACAD/type", "Mains"),
            ("sys/class/power_supply/ACAD/online", "1"),
        ] {
            let file = f.0.join(name);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, content)?;
        }
        Ok(f)
    }
    fn paths(&self) -> Paths {
        Paths {
            policy: |_| crate::upower::Policy::Absent,
            sys: self.0.join("sys"),
            cpuinfo: self.0.join("cpuinfo"),
            boot: self.0.join("boot"),
            journal: self.0.join("journal"),
            lock: self.0.join("lock"),
        }
    }
    fn threshold(&self) -> PathBuf {
        self.0
            .join("sys/class/power_supply/BAT9/charge_control_end_threshold")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn round_trip(c: &Controller, request: Request) -> Result<Value> {
    let (mut client, server) = UnixStream::pair()?;
    let bytes = serde_json::to_vec(&Message {
        version: 1,
        request,
    })?;
    client.write_all(&bytes)?;
    client.shutdown(Shutdown::Write)?;
    serve(server, c)?;
    Ok(serde_json::from_reader(client)?)
}
#[test]
fn observation_never_creates_state_or_uses_legacy_actions() -> Result<()> {
    let f = Fixture::new("observe")?;
    for mode in ["observe", "baseline"] {
        let c = Controller::new(f.paths(), mode);
        let v = round_trip(&c, Request::Status)?;
        assert_eq!(v["result"]["mode"], mode);
        assert_eq!(v["result"]["battery"]["writable"], false);
        assert_eq!(v["result"]["battery"]["telemetry"]["capacity_percent"], 64);
        for req in [
            Request::Safe,
            Request::ResetCo,
            Request::Charge { percent: 80 },
            Request::RestoreCharge,
        ] {
            assert!(round_trip(&c, req)?["error"].is_string());
        }
    }
    assert!(!f.paths().lock.exists());
    assert!(!f.paths().journal.exists());
    assert_eq!(fs::read_to_string(f.threshold())?, "100");
    Ok(())
}
#[test]
fn set_verify_noop_restart_and_restore() -> Result<()> {
    let f = Fixture::new("restore")?;
    let c = Controller::new(f.paths(), "managed");
    let set = |percent| round_trip(&c, Request::Charge { percent });
    assert!(set(39)?["error"].is_string());
    assert!(!f.paths().journal.exists());
    assert_eq!(set(80)?["result"]["verified"], true);
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "80");
    assert_eq!(set(80)?["result"]["changed"], false);
    let restarted = Controller::new(f.paths(), "managed");
    let status = round_trip(&restarted, Request::BatteryStatus)?;
    assert_eq!(status["result"]["previous_percent"], 100);
    assert_eq!(
        round_trip(&restarted, Request::RestoreCharge)?["result"]["threshold_percent"],
        100
    );
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    assert!(round_trip(&restarted, Request::RestoreCharge)?["error"].is_string());
    Ok(())
}
#[test]
fn rejects_changed_hardware_and_stale_restore() -> Result<()> {
    let f = Fixture::new("stale")?;
    let c = Controller::new(f.paths(), "managed");
    c.handle(&Request::Charge { percent: 60 })?;
    fs::write(f.threshold(), "75")?;
    assert!(c.handle(&Request::RestoreCharge).is_err());
    fs::write(f.threshold(), "60")?;
    fs::write(f.paths().boot, "different")?;
    assert!(c.handle(&Request::RestoreCharge).is_err());
    fs::write(f.paths().cpuinfo, "model name: other")?;
    assert!(c.handle(&Request::Charge { percent: 90 }).is_err());
    assert_eq!(fs::read_to_string(f.threshold())?, "60");
    Ok(())
}
#[test]
fn no_writes_on_persistence_failure_or_external_lock() -> Result<()> {
    let f = Fixture::new("lock")?;
    let c = Controller::new(f.paths(), "managed");
    let lock = fs::File::create(f.paths().lock)?;
    lock.lock()?;
    assert!(c.handle(&Request::Charge { percent: 60 }).is_err());
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                assert_eq!(
                    round_trip(&c, Request::Status).unwrap()["result"]["supported"],
                    true
                );
            });
        }
    });
    drop(lock);
    fs::create_dir(f.0.join("journal.new"))?;
    assert!(c.handle(&Request::Charge { percent: 60 }).is_err());
    fs::write(f.paths().journal, "{")?;
    c.sample()?;
    assert_eq!(c.handle(&Request::BatteryStatus)?["writable"], false);
    assert!(c.handle(&Request::Charge { percent: 60 }).is_err());
    assert_eq!(fs::read_to_string(f.threshold())?, "100");
    Ok(())
}
struct Fault {
    value: Cell<u8>,
    fail_restore: Cell<bool>,
}
impl Threshold for Fault {
    fn name(&self) -> &'static str {
        "BAT9"
    }
    fn read(&self) -> Result<u8> {
        Ok(self.value.get())
    }
    fn set(&self, target: u8) -> Result<()> {
        if target == 80 {
            self.value.set(80);
            return Err(Error::other("interrupted after write"));
        }
        if !self.fail_restore.get() {
            self.value.set(target);
        }
        Ok(())
    }
}
#[test]
fn partial_write_and_failed_rollback_block_until_verified_repair() -> Result<()> {
    let f = Fixture::new("failure")?;
    let device = Fault {
        value: Cell::new(100),
        fail_restore: Cell::new(false),
    };
    let file = f.paths().journal;
    let run = |v| charge::change(&device, &file, "boot", v);
    assert!(run(Some(80)).is_err());
    assert_eq!(device.value.get(), 100);
    assert!(!Record::load(&file)?.unwrap().pending());
    device.fail_restore.set(true);
    assert!(run(Some(80)).is_err());
    assert_eq!(device.value.get(), 80);
    assert!(Record::load(&file)?.unwrap().pending());
    assert!(run(Some(70)).is_err());
    assert!(run(None).is_err());
    assert!(Record::load(&file)?.unwrap().pending());
    device.fail_restore.set(false);
    assert_eq!(run(None)?["verified"], json!(true));
    assert_eq!(device.value.get(), 100);
    assert!(!Record::load(&file)?.unwrap().pending());
    Ok(())
}

#[test]
fn upower_conflict_blocks_writes_and_undo_without_losing_journal() -> Result<()> {
    use crate::upower::Policy;
    let f = Fixture::new("upower")?;
    let mut paths = f.paths();
    paths.policy = |_| Policy::Competing {
        enabled: true,
        end_percent: Some(80),
    };
    let owner = Controller::new(paths, "managed");
    let snapshot = owner.handle(&Request::BatteryStatus)?;
    assert_eq!(snapshot["owner"], "shared");
    assert_eq!(snapshot["writable"], false);
    assert_eq!(snapshot["threshold_percent"], 100);
    assert_eq!(snapshot["upower"]["end_percent"], 80);
    assert!(owner.handle(&Request::Charge { percent: 60 }).is_err());
    assert!(!f.paths().journal.exists());
    let mut paths = f.paths();
    paths.policy = |_| Policy::NoControl {
        saved_enabled: true,
    };
    let isolated = Controller::new(paths, "managed");
    isolated.handle(&Request::Charge { percent: 80 })?;
    let journal = fs::read(f.paths().journal)?;
    assert!(owner.handle(&Request::RestoreCharge).is_err());
    let mut paths = f.paths();
    paths.policy = |_| Policy::Unavailable;
    let unknown = Controller::new(paths, "managed");
    assert_eq!(unknown.handle(&Request::BatteryStatus)?["owner"], "unknown");
    assert!(unknown.handle(&Request::Charge { percent: 70 }).is_err());
    assert!(unknown.handle(&Request::RestoreCharge).is_err());
    assert_eq!(fs::read(f.paths().journal)?, journal);
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "80");
    isolated.handle(&Request::RestoreCharge)?;
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    Ok(())
}
