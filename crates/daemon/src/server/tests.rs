mod accessories;
mod activation;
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

fn without_asusd(upower: crate::upower::Policy) -> crate::upower::Writers {
    crate::upower::Writers {
        upower,
        asusd: Some(false),
        charge_service: Some(false),
    }
}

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
            cooling: false,
            display: false,
            lact: crate::controller::LactAccess::Profiles,
            graphics_switch: None,
            nvml: None,
            renderer: None,
            powerd: None,
            manual_sequence: None,
            accessories: false,
            ryzen: None,
            legacy: self.0.join("legacy"),
            benchmark: self.0.join("benchmark"),
            units: self.0.join("units"),
            now: || 100,
            policy: |_| without_asusd(crate::upower::Policy::Absent),
            check_writers: || Ok(()),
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
            Request::SaveCharge { percent: 80 },
            Request::FullOnce { minutes: 10 },
            Request::CancelFull,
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
    let run = |v| charge::change(&device, &file, "boot", v, None);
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
    paths.policy = |_| {
        without_asusd(Policy::Competing {
            enabled: true,
            end_percent: Some(80),
        })
    };
    let owner = Controller::new(paths, "managed");
    let snapshot = owner.handle(&Request::BatteryStatus)?;
    assert_eq!(snapshot["owner"], "shared");
    for request in [Request::Status, Request::Capabilities] {
        let reply = round_trip(&owner, request)?;
        let report = &reply["result"]["control_map"];
        assert_eq!(report["charge"]["state"], "shared");
        assert_eq!(report["charge"]["backend"], "sysfs");
        assert_eq!(report["gpu_switching"]["state"], "unmanaged");
        assert_eq!(report["gpu_tuning"]["state"], "unmanaged");
        assert_eq!(report["automation"]["state"], "preview");
        assert!(!f.paths().lock.exists());
    }
    assert_eq!(snapshot["writable"], false);
    assert_eq!(snapshot["threshold_percent"], 100);
    assert_eq!(snapshot["upower"]["end_percent"], 80);
    assert!(owner.handle(&Request::Charge { percent: 60 }).is_err());
    assert!(!f.paths().journal.exists());
    let mut paths = f.paths();
    paths.policy = |_| {
        without_asusd(Policy::NoControl {
            saved_enabled: true,
        })
    };
    let isolated = Controller::new(paths, "managed");
    isolated.handle(&Request::Charge { percent: 80 })?;
    let journal = fs::read(f.paths().journal)?;
    assert!(owner.handle(&Request::RestoreCharge).is_err());
    let mut paths = f.paths();
    paths.policy = |_| without_asusd(Policy::Unavailable);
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

fn full_session(f: &Fixture) -> Result<Controller> {
    let c = Controller::new(f.paths(), "managed");
    assert_eq!(
        round_trip(&c, Request::SaveCharge { percent: 80 })?["result"]["applied"],
        false
    );
    assert_eq!(fs::read_to_string(f.threshold())?, "100");
    assert!(!f.paths().journal.exists());
    assert!(c.handle(&Request::FullOnce { minutes: 1 }).is_err());
    c.handle(&Request::Charge { percent: 80 })?;
    assert_eq!(
        round_trip(&c, Request::FullOnce { minutes: 1 })?["result"]["verified"],
        true
    );
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    Ok(c)
}
#[test]
fn normal_limit_and_override_survive_restart_until_cancelled() -> Result<()> {
    let f = Fixture::new("cancel")?;
    let c = full_session(&f)?;
    for req in [
        Request::FullOnce { minutes: 1 },
        Request::SaveCharge { percent: 90 },
        Request::Charge { percent: 90 },
    ] {
        assert!(c.handle(&req).is_err());
    }
    let restarted = Controller::new(f.paths(), "managed");
    restarted.sample()?;
    let b = restarted.handle(&Request::BatteryStatus)?;
    assert_eq!(b["normal_percent"], 80);
    assert_eq!(b["full_once"]["remaining_seconds"], 60);
    assert_eq!(
        round_trip(&restarted, Request::CancelFull)?["result"]["threshold_percent"],
        80
    );
    assert!(restarted.handle(&Request::CancelFull).is_err());
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "80");
    let b = restarted.handle(&Request::BatteryStatus)?;
    assert_eq!(b["normal_percent"], 80);
    assert_eq!(b["journal"]["full"]["end"], "cancelled");
    assert!(b["full_once"].is_null());
    Ok(())
}
#[test]
fn expiry_never_replays_another_boot_or_replacement_device() -> Result<()> {
    let f = Fixture::new("expiry")?;
    full_session(&f)?;
    let expired = || {
        let mut p = f.paths();
        p.now = || 160;
        Controller::new(p, "managed")
    };
    fs::write(f.paths().boot, "other")?;
    let c = expired();
    c.sample()?;
    let b = c.handle(&Request::BatteryStatus)?;
    assert_eq!(b["expired_session"], true);
    assert_eq!(b["normal_percent"], 80);
    assert!(c.handle(&Request::RestoreCharge).is_err());
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    fs::write(f.paths().boot, "fake-boot")?;
    let bat = f.paths().sys.join("class/power_supply/BAT9");
    let old = f.0.join("disconnected");
    fs::rename(&bat, &old)?;
    fs::create_dir(&bat)?;
    for name in ["type", "present", "charge_control_end_threshold"] {
        fs::copy(old.join(name), bat.join(name))?;
    }
    let c = expired();
    c.sample()?;
    assert!(c.handle(&Request::RestoreCharge).is_err());
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    fs::remove_dir_all(&bat)?;
    fs::rename(old, bat)?;
    let c = expired();
    c.sample()?;
    c.sample()?;
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "80");
    assert_eq!(
        c.handle(&Request::BatteryStatus)?["journal"]["full"]["end"],
        "expired"
    );
    Ok(())
}
#[test]
fn asusd_ownership_defers_charge_restore_without_losing_unplug() -> Result<()> {
    use crate::upower::{Policy, Writers};
    let f = Fixture::new("asusd-unplug")?;
    full_session(&f)?;
    let port = f.paths().sys.join("class/power_supply/ACAD/online");
    let mut paths = f.paths();
    paths.policy = |_| Writers {
        upower: Policy::Absent,
        asusd: Some(true),
        charge_service: Some(false),
    };
    let shared = Controller::new(paths, "managed");
    fs::write(&port, "0")?;
    assert!(shared.sample().is_err());
    let state = shared.handle(&Request::BatteryStatus)?;
    assert_eq!(state["owner"], "shared");
    assert_eq!(state["full_once"]["end"], "unplugged");
    assert!(shared.handle(&Request::CancelFull).is_err());
    fs::write(port, "1")?;
    let mut paths = f.paths();
    paths.policy = |_| Writers {
        upower: Policy::Absent,
        asusd: None,
        charge_service: Some(false),
    };
    let unknown = Controller::new(paths, "managed");
    assert!(unknown.sample().is_err());
    assert_eq!(unknown.handle(&Request::BatteryStatus)?["owner"], "unknown");
    assert!(unknown.handle(&Request::RestoreCharge).is_err());
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    let clear = Controller::new(f.paths(), "managed");
    clear.sample()?;
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "80");
    assert_eq!(
        clear.handle(&Request::BatteryStatus)?["journal"]["full"]["end"],
        "unplugged"
    );
    Ok(())
}

#[test]
fn charge_service_conflict_blocks_writes_and_defers_unplug_restore() -> Result<()> {
    use crate::upower::{Policy, Writers};
    let f = Fixture::new("charge-service")?;
    full_session(&f)?;
    let port = f.paths().sys.join("class/power_supply/ACAD/online");
    let mut paths = f.paths();
    paths.policy = |_| Writers {
        upower: Policy::Absent,
        asusd: Some(false),
        charge_service: Some(true),
    };
    let shared = Controller::new(paths, "managed");
    fs::write(&port, "0")?;
    assert!(shared.sample().is_err());
    let state = shared.handle(&Request::BatteryStatus)?;
    assert_eq!(state["owner"], "shared");
    assert_eq!(state["writable"], false);
    assert_eq!(state["full_once"]["end"], "unplugged");
    assert!(shared.handle(&Request::Charge { percent: 80 }).is_err());
    assert!(shared.handle(&Request::CancelFull).is_err());
    fs::write(port, "1")?;
    let mut paths = f.paths();
    paths.policy = |_| Writers {
        upower: Policy::Absent,
        asusd: Some(false),
        charge_service: None,
    };
    let unknown = Controller::new(paths, "managed");
    assert!(unknown.sample().is_err());
    assert_eq!(unknown.handle(&Request::BatteryStatus)?["owner"], "unknown");
    assert!(unknown.handle(&Request::RestoreCharge).is_err());
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    let clear = Controller::new(f.paths(), "managed");
    clear.sample()?;
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "80");
    assert_eq!(
        clear.handle(&Request::BatteryStatus)?["journal"]["full"]["end"],
        "unplugged"
    );
    Ok(())
}

#[test]
fn unplug_is_latched_across_upower_conflict_and_reconnect() -> Result<()> {
    let f = Fixture::new("unplug")?;
    full_session(&f)?;
    let port = f.paths().sys.join("class/power_supply/ACAD/online");
    let mut p = f.paths();
    p.policy = |_| without_asusd(crate::upower::Policy::Unavailable);
    let c = Controller::new(p, "managed");
    fs::write(&port, "0")?;
    assert!(c.sample().is_err());
    let b = c.handle(&Request::BatteryStatus)?;
    assert_eq!(b["full_once"]["end"], "unplugged");
    assert_eq!(b["writable"], false);
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    fs::write(port, "1")?;
    let c = Controller::new(f.paths(), "managed");
    c.sample()?;
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "80");
    assert!(c.handle(&Request::RestoreCharge).is_err());
    Ok(())
}
#[test]
fn drift_and_interruption_do_not_trigger_automatic_rewrites() -> Result<()> {
    let f = Fixture::new("drift")?;
    let c = full_session(&f)?;
    fs::write(f.threshold(), "90")?;
    fs::write(f.paths().sys.join("class/power_supply/ACAD/online"), "0")?;
    assert!(c.sample().is_err());
    assert_eq!(fs::read_to_string(f.threshold())?, "90");
    let mut journal = c.handle(&Request::BatteryStatus)?["journal"].clone();
    journal["stage"] = json!("pending");
    fs::write(f.paths().journal, serde_json::to_vec(&journal)?)?;
    fs::write(f.threshold(), "100")?;
    let c = Controller::new(f.paths(), "managed");
    c.sample()?;
    assert_eq!(fs::read_to_string(f.threshold())?, "100");
    assert!(c.handle(&Request::SaveCharge { percent: 60 }).is_err());
    c.handle(&Request::RestoreCharge)?;
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "80");
    Ok(())
}

#[test]
fn interrupted_power_wait_resamples_without_socket_failure_backoff() -> Result<()> {
    use std::io::ErrorKind;
    for kind in [
        ErrorKind::Interrupted,
        ErrorKind::WouldBlock,
        ErrorKind::TimedOut,
    ] {
        super::power_wait_error(Error::from(kind))?;
    }
    assert_eq!(
        super::power_wait_error(Error::from(ErrorKind::PermissionDenied))
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    Ok(())
}

#[test]
fn power_sample_survives_a_busy_controller_writer() -> Result<()> {
    use std::{sync::mpsc, time::Duration};
    let f = Fixture::new("busy-sample")?;
    let c = full_session(&f)?;
    c.handle(&Request::AutomationPreview {
        change: tuf_core::automation::Action::Select {
            workload: "gaming".into(),
        },
    })?;
    let held = c.hold_writer();
    fs::write(f.0.join("sys/class/power_supply/ACAD/online"), "0")?;
    thread::scope(|s| {
        let (tx, rx) = mpsc::channel();
        let controller = &c;
        let worker = s.spawn(move || tx.send(controller.sample()).unwrap());
        let pending = rx.recv_timeout(Duration::from_millis(100));
        drop(held);
        worker.join().unwrap();
        assert!(matches!(pending, Err(mpsc::RecvTimeoutError::Timeout)));
        rx.recv().unwrap()
    })?;
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "80");
    let report = c.handle(&Request::Explain {})?;
    assert_eq!(report["source"], "battery");
    assert!(report["manual_lifetime"].is_null());
    assert_eq!(
        c.handle(&Request::BatteryStatus)?["journal"]["full"]["end"],
        "unplugged"
    );
    Ok(())
}

#[test]
fn power_bursts_are_coalesced_and_cannot_supply_a_charge_target() -> Result<()> {
    let f = Fixture::new("events")?;
    let c = full_session(&f)?;
    let (tx, rx) = std::os::unix::net::UnixDatagram::pair()?;
    rx.set_read_timeout(Some(std::time::Duration::from_millis(10)))?;
    for _ in 0..4 {
        tx.send(b"charge 60")?;
    }
    assert!(!super::wait_for_power(&rx)?);
    let mut bytes = [0; 16];
    assert!(rx.recv(&mut bytes).is_err());
    c.sample()?;
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    Ok(())
}

#[test]
fn already_restored_limit_closes_override_without_writing() -> Result<()> {
    let f = Fixture::new("external-restore")?;
    let c = full_session(&f)?;
    fs::write(f.threshold(), "80\n")?;
    c.sample()?;
    let b = c.handle(&Request::BatteryStatus)?;
    assert!(b["full_once"].is_null());
    assert_eq!(b["journal"]["stage"], "restored");
    assert_eq!(fs::read_to_string(f.threshold())?, "80\n");
    assert!(c.handle(&Request::RestoreCharge).is_err());
    c.handle(&Request::FullOnce { minutes: 1 })?;
    fs::write(f.threshold(), "80\n")?;
    assert_eq!(c.handle(&Request::CancelFull)?["changed"], false);
    assert_eq!(fs::read_to_string(f.threshold())?, "80\n");
    Ok(())
}

#[test]
fn observed_drift_prevents_later_automatic_replay() -> Result<()> {
    let f = Fixture::new("drift-latch")?;
    let c = full_session(&f)?;
    fs::write(f.threshold(), "70")?;
    assert!(c.sample().is_err());
    fs::write(f.threshold(), "100")?;
    fs::write(f.paths().sys.join("class/power_supply/ACAD/online"), "0")?;
    let c = Controller::new(f.paths(), "managed");
    c.sample()?;
    let b = c.handle(&Request::BatteryStatus)?;
    assert_eq!(b["owner"], "unknown");
    assert_eq!(b["journal"]["stage"], "drifted");
    assert_eq!(b["writable"], false);
    let journal = fs::read(f.paths().journal)?;
    for req in [
        Request::SaveCharge { percent: 60 },
        Request::Charge { percent: 80 },
        Request::RestoreCharge,
        Request::FullOnce { minutes: 1 },
        Request::CancelFull,
    ] {
        assert!(c.handle(&req).is_err());
    }
    assert_eq!(fs::read(f.paths().journal)?, journal);
    assert!(b["full_once"].is_null());
    assert_eq!(fs::read_to_string(f.threshold())?, "100");
    Ok(())
}

#[test]
fn policy_read_only_in_observe_and_no_disk_writes() -> Result<()> {
    let f = Fixture::new("policy-observe")?;
    let c = Controller::new(f.paths(), "observe");
    let status = round_trip(&c, Request::PolicyStatus)?["result"].clone();
    assert_eq!(status["persisted"], false);
    assert_eq!(status["writable"], false);
    assert_eq!(status["store"]["revision"], 0);
    let plan = round_trip(
        &c,
        Request::PolicyPlan {
            id: "gaming".into(),
            draft: None,
            source: None,
        },
    )?["result"]
        .clone();
    assert_eq!(plan["source"], "ac");
    assert_eq!(plan["executable"], false);
    let dry = round_trip(
        &c,
        Request::PolicyMigrate {
            legacy: tuf_core::Config::default(),
            apply: false,
        },
    )?["result"]
        .clone();
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["saved"], false);
    for req in [
        Request::PolicySave {
            store: tuf_core::policy::PolicyStore::default(),
            note: None,
        },
        Request::PolicyMigrate {
            legacy: tuf_core::Config::default(),
            apply: true,
        },
        Request::PolicyImport {
            store: tuf_core::policy::PolicyStore::default(),
        },
        Request::PolicyRestoreRevision { revision: 0 },
    ] {
        assert!(round_trip(&c, req)?["error"].is_string());
    }
    let paths = f.paths();
    for file in [
        "battery.json",
        "policy.json",
        "policy-history.json",
        "policy-v1-backup.json",
    ] {
        assert!(!paths.journal.with_file_name(file).try_exists()?);
    }
    Ok(())
}

#[test]
fn policy_save_rejects_stale_and_restore_never_reactivates_revoked_permissions() -> Result<()> {
    let f = Fixture::new("policy-revisions")?;
    let c = Controller::new(f.paths(), "managed");
    let mut store: tuf_core::policy::PolicyStore =
        serde_json::from_value(c.handle(&Request::PolicyStatus)?["store"].clone())?;
    store.permissions.allow_undervolt = true;
    store
        .workloads
        .get_mut("compile")
        .ok_or_else(|| Error::other("missing compile"))?
        .description = "Custom build".into();
    let saved1 = round_trip(
        &c,
        Request::PolicySave {
            store: store.clone(),
            note: Some("enable undervolt".into()),
        },
    )?["result"]
        .clone();
    assert_eq!(saved1["revision"], 1);
    assert_eq!(saved1["applied"], false);
    assert!(
        round_trip(
            &c,
            Request::PolicySave {
                store: store.clone(),
                note: None,
            },
        )?["error"]
            .is_string()
    );
    store.revision = 1;
    store.permissions.allow_undervolt = false;
    store
        .workloads
        .get_mut("compile")
        .ok_or_else(|| Error::other("missing compile"))?
        .description = "Locked build".into();
    assert_eq!(
        round_trip(
            &c,
            Request::PolicySave {
                store: store.clone(),
                note: Some("revoke undervolt".into()),
            },
        )?["result"]["revision"],
        2
    );
    let restored =
        round_trip(&c, Request::PolicyRestoreRevision { revision: 1 })?["result"].clone();
    assert_eq!(restored["revision"], 3);
    assert_eq!(restored["permissions_clamped"], true);
    let current = c.handle(&Request::PolicyStatus)?["store"].clone();
    assert_eq!(current["permissions"]["allow_undervolt"], false);
    assert_eq!(
        current["workloads"]["compile"]["description"],
        "Custom build"
    );
    let history = c.handle(&Request::PolicyHistory)?;
    assert_eq!(history["entries"].as_array().map(Vec::len), Some(3));
    Ok(())
}

#[test]
fn policy_migrate_backs_up_v1_locks_permissions_and_plans_drafts() -> Result<()> {
    let f = Fixture::new("policy-migrate")?;
    let c = Controller::new(f.paths(), "managed");
    let mut legacy = tuf_core::Config {
        automatic: true,
        allow_co: true,
        restore_co: true,
        ..tuf_core::Config::default()
    };
    legacy
        .profiles
        .get_mut("compile")
        .ok_or_else(|| Error::other("missing compile"))?
        .cpu = tuf_core::Limits([30, 35, 45, 85, -15, 1]);
    let res = round_trip(
        &c,
        Request::PolicyMigrate {
            legacy: legacy.clone(),
            apply: true,
        },
    )?["result"]
        .clone();
    assert_eq!(res["saved"], true);
    assert_eq!(res["applied"], false);
    assert_eq!(res["backup_saved"], true);
    let backup_path = f.paths().journal.with_file_name("policy-v1-backup.json");
    let backup: tuf_core::Config = serde_json::from_slice(&fs::read(backup_path)?)?;
    assert!(backup.allow_co);
    let current = c.handle(&Request::PolicyStatus)?["store"].clone();
    assert_eq!(current["permissions"]["allow_undervolt"], false);
    assert_eq!(current["permissions"]["automatic_switching"], false);
    let mut draft: tuf_core::policy::Workload =
        serde_json::from_value(current["workloads"]["compile"].clone())?;
    draft.name = "Unsaved Draft".into();
    let plan = c.handle(&Request::PolicyPlan {
        id: "compile".into(),
        draft: Some(draft),
        source: Some(tuf_core::policy::PowerSource::Battery),
    })?;
    assert_eq!(plan["snapshot"]["workload_name"], "Unsaved Draft");
    assert_eq!(plan["snapshot"]["cpu"]["value"]["curve_optimizer_steps"], 0);
    assert_eq!(
        c.handle(&Request::PolicyStatus)?["store"]["workloads"]["compile"]["name"],
        "Compile"
    );
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    let export = c.handle(&Request::PolicyExport {
        id: "gaming".into(),
    })?;
    assert!(export["presets"]["cooling"]["turbo_rust"].is_object());
    let users = c.handle(&Request::PolicyPresetUsers {
        domain: tuf_core::policy::Domain::Cooling,
        id: "turbo_rust".into(),
    })?;
    assert_eq!(
        users["workloads"],
        serde_json::json!(["ai", "gaming", "render"])
    );
    Ok(())
}

fn cooling_fixture(f: &Fixture) -> Result<Paths> {
    use std::os::unix::fs::symlink;
    let mut p = f.paths();
    p.cooling = true;
    fs::create_dir(&p.units)?;
    for name in [
        "asusd",
        "asus-shutdown",
        "tlp",
        "lactd",
        "power-profiles-daemon",
        "auto-cpufreq",
        "tuned",
        "tuf-restore",
        "tuf-initialize",
    ] {
        symlink("/dev/null", p.units.join(format!("{name}.service")))?;
    }
    fs::write(p.sys.join("class/dmi/id/board_name"), "FA507UI")?;
    let acpi = p.sys.join("firmware/acpi");
    fs::create_dir_all(&acpi)?;
    fs::write(acpi.join("platform_profile"), "balanced")?;
    fs::write(
        acpi.join("platform_profile_choices"),
        "quiet balanced performance",
    )?;
    let path = p.sys.join("devices/platform/asus-nb-wmi/hwmon/hwmon7");
    fs::create_dir_all(&path)?;
    fs::create_dir_all(p.sys.join("class/hwmon"))?;
    symlink(&path, p.sys.join("class/hwmon/hwmon7"))?;
    fs::write(path.join("name"), "asus_custom_fan_curve")?;
    for n in 1..=2 {
        fs::write(path.join(format!("pwm{n}_enable")), "2")?;
        for i in 1..=8 {
            for kind in ["pwm", "temp"] {
                fs::write(path.join(format!("pwm{n}_auto_point{i}_{kind}")), "0")?;
            }
        }
    }
    Ok(p)
}

#[test]
fn cooling_socket_requires_explicit_isolation_and_fresh_revision() -> Result<()> {
    let f = Fixture::new("thermal-gate")?;
    let paths = cooling_fixture(&f)?;
    let c = Controller::new(paths, "managed");
    let info = c.handle(&Request::CoolingStatus)?;
    let target = serde_json::from_value(info["workloads"]["gaming"].clone())?;
    let request = tuf_protocol::cooling_request(&info, target, Some("gaming"))?;
    for mode in ["observe", "baseline", "managed"] {
        assert!(
            round_trip(&Controller::new(f.paths(), mode), request.clone())?["error"].is_string()
        );
    }
    c.handle(&Request::PolicySave {
        store: tuf_core::policy::PolicyStore::default(),
        note: None,
    })?;
    assert!(
        round_trip(&c, request.clone())?["error"]
            .as_str()
            .unwrap()
            .contains("stale")
    );
    fs::remove_file(f.paths().units.join("asusd.service"))?;
    assert!(
        round_trip(&c, request)?["error"]
            .as_str()
            .unwrap()
            .contains("not masked")
    );
    assert!(!f.0.join("cooling.json").exists());
    assert_eq!(
        fs::read_to_string(f.0.join("sys/firmware/acpi/platform_profile"))?,
        "balanced"
    );
    Ok(())
}

#[test]
fn absent_gpu_and_zero_duty_block_both_fans_before_writing() -> Result<()> {
    let f = Fixture::new("missing-gpu")?;
    let c = Controller::new(cooling_fixture(&f)?, "managed");
    let info = c.handle(&Request::CoolingStatus)?;
    let target = serde_json::from_value(info["workloads"]["gaming"].clone())?;
    let req = tuf_protocol::cooling_request(&info, target, None)?;
    let mut invalid = req.clone();
    if let Request::CoolingApply { target, .. } = &mut invalid {
        target.curves.as_mut().unwrap().gpu.duty_percent[0] = 0;
    }
    assert!(round_trip(&c, invalid)?["error"].is_string());
    let hw = f.0.join("sys/class/hwmon/hwmon7");
    fs::remove_file(hw.join("pwm2_auto_point8_pwm"))?;
    assert!(round_trip(&c, req)?["error"].is_string());
    assert_eq!(fs::read_to_string(hw.join("pwm1_enable"))?, "2");
    assert!(!f.0.join("cooling.json").exists());
    let status = c.handle(&Request::CoolingStatus)?;
    assert_eq!(status["writable"], false);
    assert!(status["gpu"].is_null());
    Ok(())
}

fn factory_fixture(f: &Fixture) -> Result<(Controller, Value)> {
    let c = Controller::new(cooling_fixture(f)?, "managed");
    let info = c.handle(&Request::CoolingStatus)?;
    let target = tuf_core::cooling::Target {
        profile: tuf_core::policy::PlatformProfile::Quiet,
        curves: None,
    };
    let request = tuf_protocol::cooling_request(&info, target, None)?;
    c.handle(&request)?;
    let mut record = c.handle(&Request::CoolingStatus)?["journal"].clone();
    record["identity"][0] = json!(record["identity"][0].as_u64().unwrap() + 1);
    Ok((c, record))
}

#[test]
fn same_boot_remount_preserves_identity_but_replaced_controller_or_parent_blocks() -> Result<()> {
    let f = Fixture::new("thermal-remount")?;
    let (c, mut record) = factory_fixture(&f)?;
    let path = f.0.join("cooling.json");
    fs::write(&path, serde_json::to_vec(&record)?)?;
    c.sample()?;
    assert_eq!(c.handle(&Request::CoolingStatus)?["writable"], true);
    for key in ["parent_inode", "identity"] {
        let mut invalid = record.clone();
        if key == "identity" {
            invalid[key][1] = json!(0);
        } else {
            invalid[key] = json!(0);
        }
        fs::write(&path, serde_json::to_vec(&invalid)?)?;
        c.sample()?;
        let status = c.handle(&Request::CoolingStatus)?;
        assert_eq!(status["writable"], false);
        assert_eq!(status["journal"]["stage"], "drifted");
        assert!(status["factory_review"].is_null());
    }
    record["target"]["profile"] = json!("performance");
    fs::write(&path, serde_json::to_vec(&record)?)?;
    c.sample()?;
    assert_eq!(c.handle(&Request::CoolingStatus)?["writable"], false);
    Ok(())
}

#[test]
fn factory_review_is_explicit_and_cannot_override_interruption_or_mismatch() -> Result<()> {
    let f = Fixture::new("thermal-review")?;
    let (c, mut record) = factory_fixture(&f)?;
    let path = f.0.join("cooling.json");
    record.as_object_mut().unwrap().remove("parent_inode");
    fs::write(&path, serde_json::to_vec(&record)?)?;
    c.sample()?;
    let status = c.handle(&Request::CoolingStatus)?;
    assert_eq!(status["writable"], false);
    assert_eq!(status["factory_review"], record["target"]);
    let request = Request::CoolingRevalidate {
        expected: serde_json::from_value(record["target"].clone())?,
    };
    let drift = status["journal"].clone();
    for (field, value) in [
        ("stage", json!("pending")),
        ("stage", json!("incomplete")),
        ("stage", json!("rolling_back")),
        ("boot", json!("other")),
        ("source", json!("battery")),
        ("identity", json!([1, 1])),
        ("failure", Value::Null),
    ] {
        let mut invalid = drift.clone();
        invalid[field] = value;
        let bytes = serde_json::to_vec(&invalid)?;
        fs::write(&path, &bytes)?;
        assert!(c.handle(&request).is_err());
        assert_eq!(fs::read(&path)?, bytes);
    }
    fs::write(&path, serde_json::to_vec(&drift)?)?;
    let hw = f.0.join("sys/class/hwmon/hwmon7");
    let flag = hw.join("pwm1_enable");
    fs::write(&flag, "1")?;
    assert!(c.handle(&request).is_err());
    assert_eq!(fs::read_to_string(&flag)?, "1");
    fs::write(&flag, "2\n")?;
    let reply = round_trip(&c, request.clone())?;
    assert_eq!(reply["result"]["hardware_changed"], false);
    assert_eq!(fs::read_to_string(&flag)?, "2\n");
    let reviewed = c.handle(&Request::CoolingStatus)?;
    assert_eq!(reviewed["journal"]["stage"], "revalidated");
    assert_eq!(reviewed["journal"]["failure"], drift["failure"]);
    assert_eq!(reviewed["writable"], true);
    assert!(c.handle(&request).is_err());
    Ok(())
}

fn cpu_fixture(f: &Fixture) -> Result<Paths> {
    let mut p = cooling_fixture(f)?;
    let smu = p.sys.join("kernel/ryzen_smu_drv");
    fs::create_dir_all(&smu)?;
    for (name, value) in [
        ("drv_version", "0.1.7"),
        ("pm_table", ""),
        ("pm_table_size", ""),
        ("smn", ""),
        ("fixture", "not executable"),
    ] {
        fs::write(smu.join(name), value)?;
    }
    p.ryzen = Some(smu.join("fixture"));
    let hw = p.sys.join("class/hwmon/hwmon4");
    fs::create_dir(&hw)?;
    for (name, value) in [
        ("name", "asus"),
        ("fan1_label", "cpu_fan"),
        ("fan2_label", "gpu_fan"),
        ("fan1_input", "2700"),
        ("fan2_input", "2900"),
    ] {
        fs::write(hw.join(name), value)?;
    }
    let cpu = p.sys.join("devices/system/cpu");
    fs::create_dir_all(cpu.join("amd_pstate"))?;
    fs::write(cpu.join("amd_pstate/status"), "active")?;
    fs::write(cpu.join("online"), "0-15")?;
    let freq = cpu.join("cpufreq");
    fs::create_dir(&freq)?;
    fs::write(freq.join("boost"), "1")?;
    for i in 0..16 {
        let root = freq.join(format!("policy{i}"));
        fs::create_dir(&root)?;
        fs::write(root.join("affected_cpus"), i.to_string())?;
        for (name, value) in [
            ("boost", "1"),
            ("scaling_driver", "amd-pstate-epp"),
            ("scaling_governor", "powersave"),
            ("energy_performance_preference", "power"),
            (
                "energy_performance_available_preferences",
                "power balance_power balance_performance performance",
            ),
        ] {
            fs::write(root.join(name), value)?;
        }
    }
    Ok(p)
}

#[test]
fn interrupted_benchmark_blocks_cached_previews_without_consuming_the_marker() -> Result<()> {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("benchmark-marker")?;
    let paths = cpu_fixture(&f)?;
    let dir = paths.benchmark.clone();
    let marker = dir.join("active.json");
    let c = Controller::new(paths, "managed");
    let preview = tuf_protocol::cpu_preview(&c.handle(&Request::CpuStatus)?, "balanced")?;
    let info = c.handle(&Request::CoolingStatus)?;
    let target = serde_json::from_value(info["workloads"]["gaming"].clone())?;
    let cooling = tuf_protocol::cooling_request(&info, target, Some("gaming"))?;
    let explain = || c.handle(&Request::Explain {});
    assert!(!dir.exists());
    symlink("missing", &dir)?;
    assert_eq!(explain()?["decision"]["reason"], "recovery");
    fs::remove_file(&dir)?;
    fs::create_dir(&dir)?;
    fs::write(dir.join("runs.jsonl"), "private history")?;
    assert_eq!(explain()?["decision"]["reason"], "disabled");
    symlink("missing", &marker)?;
    assert_eq!(explain()?["decision"]["reason"], "recovery");
    fs::remove_file(&marker)?;
    fs::write(&marker, "private malformed marker")?;
    let report = explain()?;
    assert_eq!(report["decision"]["reason"], "recovery");
    assert!(report["lines"].to_string().contains("legacy benchmark"));
    assert!(!report.to_string().contains("private"));
    for request in [
        cooling,
        Request::CpuApply {
            preview,
            confirm_co: false,
        },
    ] {
        let reply = round_trip(&c, request)?;
        assert!(
            reply["error"].as_str().unwrap().contains("benchmark"),
            "{reply}"
        );
    }
    assert!(!f.0.join("cpu.json").exists());
    assert!(!f.0.join("cooling.json").exists());
    assert_eq!(fs::read_to_string(&marker)?, "private malformed marker");
    fs::remove_file(marker)?;
    c.sample()?;
    assert_eq!(explain()?["decision"]["reason"], "disabled");
    Ok(())
}

#[test]
fn cpu_policy_preflight_rejects_stale_and_unconfirmed_undervolts_before_smu() -> Result<()> {
    use tuf_core::policy::{CpuPolicy, CpuSettings, PolicyStore};
    let f = Fixture::new("cpu-authorization")?;
    let c = Controller::new(cpu_fixture(&f)?, "managed");
    let info = c.handle(&Request::CpuStatus)?;
    let preview = tuf_protocol::cpu_preview(&info, "balanced")?;
    let mut store = PolicyStore::default();
    store.workloads.get_mut("balanced").unwrap().base.cpu = CpuPolicy::Inline(CpuSettings {
        curve_optimizer_steps: -5,
        ..CpuSettings::default()
    });
    c.handle(&Request::PolicySave {
        store: store.clone(),
        note: None,
    })?;
    assert!(tuf_protocol::cpu_preview(&c.handle(&Request::CpuStatus)?, "balanced").is_err());
    let reply = round_trip(
        &c,
        Request::CpuApply {
            preview,
            confirm_co: false,
        },
    )?;
    assert!(
        reply["error"].as_str().unwrap().contains("stale"),
        "{reply}"
    );
    store.revision = 1;
    store.permissions.allow_undervolt = true;
    c.handle(&Request::PolicySave { store, note: None })?;
    let info = c.handle(&Request::CpuStatus)?;
    let preview = tuf_protocol::cpu_preview(&info, "balanced")?;
    assert_eq!(preview.settings.curve_optimizer_steps, -5);
    assert_eq!(info["automatic_restore"], false);
    let reply = round_trip(
        &c,
        Request::CpuApply {
            preview,
            confirm_co: false,
        },
    )?;
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("separate authorization"),
        "{reply}"
    );
    assert!(!f.0.join("cpu.json").exists());
    Ok(())
}

#[test]
fn cpu_previews_require_all_policies_and_unchanged_cooling_and_source() -> Result<()> {
    let f = Fixture::new("cpu-context")?;
    let paths = cpu_fixture(&f)?;
    let sys = paths.sys.clone();
    let c = Controller::new(paths, "managed");
    let preview = tuf_protocol::cpu_preview(&c.handle(&Request::CpuStatus)?, "balanced")?;
    for (name, invalid) in [
        ("class/power_supply/ACAD/online", "0"),
        ("firmware/acpi/platform_profile", "quiet"),
        ("class/hwmon/hwmon4/fan1_input", "0"),
        ("devices/system/cpu/cpufreq/policy7/boost", "0"),
        (
            "devices/system/cpu/cpufreq/policy9/scaling_governor",
            "performance",
        ),
        ("devices/system/cpu/online", "0-12"),
    ] {
        let path = sys.join(name);
        let prior = fs::read(&path)?;
        fs::write(&path, invalid)?;
        let reply = round_trip(
            &c,
            Request::CpuApply {
                preview: preview.clone(),
                confirm_co: false,
            },
        )?;
        assert!(reply["error"].is_string(), "{reply}");
        assert!(!f.0.join("cpu.json").exists());
        assert_eq!(fs::read_to_string(&path)?, invalid);
        fs::write(&path, prior)?;
    }
    for mode in ["observe", "baseline", "managed"] {
        let controller = Controller::new(f.paths(), mode);
        assert!(controller.handle(&Request::CpuProbe).is_err());
        assert!(
            controller
                .handle(&Request::CpuApply {
                    preview: preview.clone(),
                    confirm_co: false
                })
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn session_policy_is_managed_only_and_resolved_for_current_power() -> Result<()> {
    use tuf_core::policy::{Control, PolicyStore};
    let f = Fixture::new("display-policy")?;
    fs::write(f.0.join("sys/class/dmi/id/board_name"), "FA507UI")?;
    assert!(
        Controller::new(f.paths(), "managed")
            .handle(&Request::DisplayPolicy)
            .is_err()
    );
    let mut paths = f.paths();
    paths.display = true;
    assert!(
        Controller::new(paths, "observe")
            .handle(&Request::DisplayPolicy)
            .is_err()
    );
    let mut paths = f.paths();
    paths.display = true;
    let c = Controller::new(paths, "managed");
    let mut store = PolicyStore::default();
    store.workloads.get_mut("gaming").unwrap().base.display_hz = Control::Set(165);
    c.handle(&Request::PolicySave { store, note: None })?;
    let r = round_trip(&c, Request::DisplayPolicy)?;
    assert_eq!(
        r["result"],
        json!({"revision":1,"source":"ac","workloads":{"gaming":165}})
    );
    fs::write(f.0.join("sys/class/power_supply/ACAD/online"), "?")?;
    assert_eq!(c.handle(&Request::DisplayPolicy)?["workloads"], json!({}));
    let lock = fs::File::create(f.paths().lock)?;
    lock.try_lock().map_err(Error::other)?;
    assert!(c.handle(&Request::DisplayPolicy).is_err());
    drop(lock);
    fs::create_dir(f.paths().benchmark)?;
    let marker = f.paths().benchmark.join("active.json");
    fs::write(&marker, "private")?;
    let refused = round_trip(&c, Request::DisplayPolicy)?;
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("benchmark"))
    );
    assert_eq!(fs::read_to_string(&marker)?, "private");
    fs::remove_file(marker)?;
    assert!(c.handle(&Request::DisplayPolicy).is_ok());
    let mut paths = f.paths();
    paths.display = true;
    let journal = f.0.join("powerd.json");
    fs::write(&journal, "interrupted")?;
    paths.powerd = Some(journal);
    let c = Controller::new(paths, "managed");
    assert!(c.handle(&Request::DisplayPolicy).is_err());
    Ok(())
}

#[test]
fn gpu_probe_is_disabled_without_managed_opt_in() -> Result<()> {
    let f = Fixture::new("probe-disabled")?;
    for mode in ["managed", "baseline", "observe"] {
        let mut paths = f.paths();
        if mode != "managed" {
            paths.nvml = Some(f.0.join("unexpected"));
            paths.lact = crate::controller::LactAccess::Private;
        }
        let c = Controller::new(paths, mode);
        assert_eq!(
            round_trip(&c, Request::GpuAudit {})?["error"],
            "private LACT audit disabled"
        );
        assert_eq!(
            round_trip(&c, Request::GpuCurve {})?["error"],
            "LACT V/F inspection disabled"
        );
        assert_eq!(
            round_trip(&c, Request::GpuProbe {})?["error"],
            "NVML inspection disabled"
        );
        assert!(
            round_trip(&c, Request::Status)?["result"]
                .get("nvml")
                .is_none()
        );
    }
    assert!(!f.paths().journal.exists());
    Ok(())
}

#[test]
fn powerd_refuses_non_managed_or_missing_opt_in_and_corrupt_recovery() -> Result<()> {
    let f = Fixture::new("powerd-disabled")?;
    let file = f.0.join("powerd.json");
    for mode in ["observe", "baseline", "managed"] {
        let mut paths = f.paths();
        paths.cooling = true;
        paths.nvml = Some(f.0.join("unexpected"));
        paths.powerd = (mode != "managed").then(|| file.clone());
        let c = Controller::new(paths, mode);
        assert_eq!(
            round_trip(&c, Request::PowerdStatus {})?["result"]["enabled"],
            false
        );
        assert!(round_trip(&c, Request::RenderPulse { id: "x".into() })?["error"].is_string());
        assert!(round_trip(&c, Request::RenderFinish { id: "x".into() })?["error"].is_string());
        assert!(round_trip(&c, Request::PowerdPreview { workload: None })?["error"].is_string());
        assert!(round_trip(&c, Request::PowerdRevert { id: "x".into() })?["error"].is_string());
    }
    assert!(!file.exists());
    let mut paths = f.paths();
    paths.cooling = true;
    paths.nvml = Some(f.0.join("unexpected"));
    paths.powerd = Some(file.clone());
    fs::write(&file, "{}")?;
    let c = Controller::new(paths, "managed");
    assert!(round_trip(&c, Request::PowerdStatus {})?["result"]["error"].is_string());
    assert!(round_trip(&c, Request::Charge { percent: 80 })?["error"].is_string());
    assert_eq!(fs::read_to_string(file)?, "{}");
    Ok(())
}

#[test]
fn audit_rejects_shared_access_and_transaction_contention() -> Result<()> {
    let f = Fixture::new("audit-disabled")?;
    let mut paths = f.paths();
    paths.nvml = Some(f.0.join("unused"));
    paths.lact = crate::controller::LactAccess::Curve;
    let shared = Controller::new(paths, "managed");
    assert_eq!(
        round_trip(&shared, Request::GpuAudit {})?["error"],
        "private LACT audit disabled"
    );
    let mut paths = f.paths();
    paths.nvml = Some(f.0.join("unused"));
    paths.lact = crate::controller::LactAccess::Private;
    let lock = fs::File::create(&paths.lock)?;
    lock.try_lock().map_err(Error::other)?;
    let private = Controller::new(paths, "managed");
    assert_eq!(
        round_trip(&private, Request::GpuAudit {})?["error"],
        "busy: transaction or benchmark in progress"
    );
    Ok(())
}

#[test]
fn preview_reports_cached_domain_blockers_without_probing() -> Result<()> {
    use tuf_core::automation::Action;
    let f = Fixture::new("preview-coverage")?;
    let c = Controller::new(cpu_fixture(&f)?, "managed");
    let pin = |id: &str| {
        c.handle(&Request::AutomationPreview {
            change: Action::Pin {
                workload: id.into(),
            },
        })
    };
    assert!(c.handle(&Request::Explain {})?["coverage"].is_null());
    let balanced = pin("balanced")?;
    assert_eq!(balanced["coverage"]["blockers"], json!([]));
    assert_eq!(balanced["applied"], false);
    assert_eq!(balanced["coverage"]["activation_available"], false);
    let gaming = pin("gaming")?;
    assert_eq!(
        gaming["coverage"]["blockers"],
        json!(["cpu: backend unavailable"])
    );
    assert!(
        gaming["lines"]
            .to_string()
            .contains("cpu: backend unavailable")
    );
    assert_eq!(
        c.handle(&Request::Status)?["automation"]["coverage"],
        gaming["coverage"]
    );
    assert!(!f.0.join("cpu.json").exists());
    assert!(!f.0.join("cooling.json").exists());
    Ok(())
}

#[test]
fn preview_uses_controller_samples_and_never_applies() -> Result<()> {
    use tuf_core::automation::Action;
    let f = Fixture::new("preview")?;
    let c = Controller::new(f.paths(), "managed");
    let explain = || c.handle(&Request::Explain {});
    let action = |change| c.handle(&Request::AutomationPreview { change });
    let supply = f.0.join("sys/class/power_supply/ACAD/online");
    let pin = Request::AutomationPreview {
        change: Action::Pin {
            workload: "gaming".into(),
        },
    };
    assert_eq!(explain()?["decision"]["reason"], "disabled");
    for mode in ["observe", "baseline"] {
        let observer = Controller::new(f.paths(), mode);
        assert_eq!(observer.handle(&Request::Explain {})?["applied"], false);
        assert!(observer.handle(&pin).is_err());
    }
    let mut store = tuf_core::policy::PolicyStore::default();
    store
        .workloads
        .get_mut("gaming")
        .ok_or_else(|| Error::other("missing gaming"))?
        .variants
        .insert(
            tuf_core::policy::PowerSource::Battery,
            tuf_core::policy::Layer {
                display_hz: tuf_core::policy::Control::Set(60),
                ..Default::default()
            },
        );
    let file = f.paths().journal.with_file_name("policy.json");
    let saved = serde_json::to_vec(&store)?;
    fs::write(&file, &saved)?;
    let report = round_trip(&c, pin)?["result"].clone();
    assert_eq!(report["variant"], false);
    assert_eq!(report["decision"]["reason"], "pinned");
    assert_eq!(report["battery_percent"], 64);
    assert_eq!(report["preview_only"], true);
    assert_eq!(report["applied"], false);
    assert_eq!(
        c.handle(&Request::Status)?["automation"]["lines"],
        report["lines"]
    );
    fs::write(&supply, "0")?;
    assert!(action(Action::Pause {}).is_err());
    c.sample()?;
    let battery = explain()?;
    assert_eq!(battery["source"], "battery");
    assert_eq!(battery["decision"], report["decision"]);
    assert_eq!(battery["variant"], true);
    assert_eq!(battery["snapshot"]["display_hz"]["value"], 60);
    action(Action::Select {
        workload: "compile".into(),
    })?;
    action(Action::Pause {})?;
    fs::write(&supply, "1")?;
    c.sample()?;
    fs::write(&supply, "0")?;
    c.sample()?;
    assert_eq!(explain()?["decision"]["reason"], "paused");
    action(Action::Resume {})?;
    assert_eq!(explain()?["decision"]["reason"], "disabled");
    fs::write(supply, "?")?;
    c.sample()?;
    assert!(explain().is_err());
    assert!(c.handle(&Request::Status)?["automation"]["error"].is_string());
    assert_eq!(fs::read_to_string(f.threshold())?, "100");
    assert!(!f.paths().journal.exists());
    assert_eq!(fs::read(file)?, saved);
    Ok(())
}

#[test]
fn preview_rules_use_saved_revision_and_do_not_expose_app_ids() -> Result<()> {
    use tuf_core::automation::Action;
    let f = Fixture::new("preview-rules")?;
    let c = Controller::new(f.paths(), "managed");
    let mut store = tuf_core::policy::PolicyStore::default();
    store.permissions.automatic_switching = true;
    store.rules = serde_json::from_value(json!([
        {"id":"private","priority":100,"workload":"gaming","when":{"running":"private.application"}},
        {"id":"build","priority":50,"workload":"compile","when":{"source":"ac","battery_above":63}}
    ]))?;
    c.handle(&Request::AutomationPreview {
        change: Action::Pin {
            workload: "silent".into(),
        },
    })?;
    c.handle(&Request::PolicySave { store, note: None })?;
    let report = round_trip(&c, Request::Explain {})?["result"].clone();
    assert_eq!(report["decision"]["rule"], "build");
    assert_eq!(report["revision"], 1);
    assert!(!report.to_string().contains("private.application"));
    assert!(report["manual_lifetime"].is_null());
    fs::write(f.paths().journal, "broken")?;
    c.sample()?;
    let blocked = c.handle(&Request::Explain {})?;
    assert_eq!(blocked["decision"]["reason"], "recovery");
    assert!(blocked["snapshot"].is_null());
    assert_eq!(fs::read_to_string(f.paths().journal)?, "broken");
    Ok(())
}

#[test]
fn app_samples_are_revision_bound_and_never_reused() -> Result<()> {
    use tuf_core::automation::Applications;
    let f = Fixture::new("app-sample")?;
    let mut paths = f.paths();
    paths.display = true;
    let c = Controller::new(paths, "managed");
    let rules = Request::ApplicationRules {};
    assert!(c.handle(&rules).is_err());
    let mut store = tuf_core::policy::PolicyStore::default();
    store.permissions.automatic_switching = true;
    store.rules = serde_json::from_value(json!([
        {"id":"opened","priority":40,"workload":"compile","when":{"running":"Private.editor"}},
        {"id":"front","priority":80,"workload":"render","when":{"focused":"Private.editor"}}
    ]))?;
    c.handle(&Request::PolicySave { store, note: None })?;
    assert_eq!(
        round_trip(&c, rules.clone())?["result"],
        json!({"ids":["Private.editor"],"revision":1})
    );
    let query = |revision, running: &[&str], focused: Option<&str>| Request::ExplainApps {
        apps: Applications {
            revision,
            running: running.iter().map(|s| (*s).to_owned()).collect(),
            focused: focused.map(str::to_owned),
        },
    };
    let id = "Private.editor";
    let focused = query(1, &[id], Some(id));
    let disabled = Controller::new(f.paths(), "managed");
    assert!(disabled.handle(&rules).is_err());
    assert!(disabled.handle(&focused).is_err());
    for bad in [
        query(0, &[id], None),
        query(1, &["other"], None),
        query(1, &[], Some(id)),
        query(1, &[id, id], None),
    ] {
        assert!(round_trip(&c, bad)?["error"].is_string());
    }
    let baseline = c.handle(&Request::Explain {})?;
    for (req, winner) in [
        (focused.clone(), "front"),
        (query(1, &[id], None), "opened"),
    ] {
        let report = round_trip(&c, req)?["result"].clone();
        assert_eq!(report["decision"]["rule"], winner);
        assert_eq!(report["application_sample"], true);
        assert_eq!(report["applied"], false);
        assert!(!report.to_string().contains(id));
        assert_eq!(
            c.handle(&Request::Status)?["automation"]["decision"],
            baseline["decision"]
        );
    }
    c.handle(&Request::AutomationPreview {
        change: tuf_core::automation::Action::Pause {},
    })?;
    assert_eq!(c.handle(&focused)?["decision"]["reason"], "paused");
    assert!(!f.paths().journal.exists());
    Ok(())
}

#[test]
fn command_scope_releases_on_disconnect_and_cannot_steal_a_pin() -> Result<()> {
    use tuf_core::automation::Action;
    let f = Fixture::new("command-scope")?;
    let c = Controller::new(f.paths(), "managed");
    let scope = |id: &str| -> Result<(UnixStream, Value)> {
        let (mut client, server) = UnixStream::pair()?;
        let request = Request::CommandPreview {
            workload: id.into(),
        };
        client.write_all(&serde_json::to_vec(&Message {
            version: 1,
            request,
        })?)?;
        client.shutdown(Shutdown::Write)?;
        client.set_read_timeout(Some(std::time::Duration::from_secs(1)))?;
        serve(server, &c)?;
        let reply =
            serde::Deserialize::deserialize(&mut serde_json::Deserializer::from_reader(&client))?;
        Ok((client, reply))
    };
    let action = |change| c.handle(&Request::AutomationPreview { change });
    let explain = || c.handle(&Request::Explain {});
    if rustix::process::geteuid().is_root() {
        assert!(
            scope("compile")?.1["error"]
                .as_str()
                .is_some_and(|e| e.contains("unprivileged"))
        );
        return Ok(());
    }
    let lock = fs::File::create(f.paths().lock)?;
    lock.try_lock().map_err(Error::other)?;
    assert!(!f.paths().benchmark.exists());
    let reply = scope("compile")?.1;
    assert!(
        reply["error"]
            .as_str()
            .is_some_and(|s| s.contains("benchmark")),
        "{reply}"
    );
    assert!(explain()?["command_preview"].is_null());
    drop(lock);
    assert!(scope("unknown")?.1["error"].is_string());
    action(Action::Pin {
        workload: "gaming".into(),
    })?;
    assert!(scope("compile")?.1["error"].is_string());
    action(Action::Release {})?;
    action(Action::Pause {})?;
    let (handle, receipt) = scope("compile")?;
    assert_eq!(receipt["result"]["decision"]["reason"], "command");
    assert_eq!(receipt["result"]["applied"], false);
    assert!(scope("gaming")?.1["error"].is_string());
    assert_eq!(explain()?["command_preview"], "compile");
    action(Action::Pin {
        workload: "silent".into(),
    })?;
    assert_eq!(explain()?["decision"]["reason"], "pinned");
    action(Action::Release {})?;
    fs::write(f.0.join("sys/class/power_supply/ACAD/online"), "0")?;
    c.sample()?;
    let battery = c.handle(&Request::Status)?["automation"].clone();
    assert_eq!(battery["source"], "battery");
    assert_eq!(battery["decision"]["workload"], "compile");
    drop(handle);
    assert_eq!(explain()?["decision"]["reason"], "paused");
    let (next, _) = scope("gaming")?;
    c.handle(&Request::PolicySave {
        store: tuf_core::policy::PolicyStore::default(),
        note: None,
    })?;
    assert!(explain()?["command_preview"].is_null());
    let (last, _) = scope("render")?;
    drop(next);
    assert_eq!(explain()?["decision"]["workload"], "render");
    drop(last);
    fs::write(f.paths().journal, "broken")?;
    c.sample()?;
    assert!(scope("compile")?.1["error"].is_string());
    assert_eq!(explain()?["decision"]["reason"], "recovery");
    assert_eq!(fs::read_to_string(f.threshold())?, "100");
    Ok(())
}

#[test]
fn benchmark_sensors_never_probe_or_export_the_counter() -> Result<()> {
    let f = Fixture::new("sensors")?;
    let paths = cpu_fixture(&f)?;
    let sys = paths.sys.clone();
    let request = Request::BenchmarkSensors {};
    assert!(
        Controller::new(f.paths(), "managed")
            .handle(&request)
            .is_err()
    );
    let c = Controller::new(paths, "managed");
    let read = || c.handle(&request);
    let missing = read()?;
    assert!(missing["tctl_mc"].is_null());
    assert_eq!(missing["package_meter_available"], false);
    let zone = sys.join("class/powercap/intel-rapl:0");
    fs::create_dir_all(&zone)?;
    fs::write(zone.join("name"), "package-0")?;
    fs::write(zone.join("max_energy_range_uj"), "5000")?;
    for (value, expected) in [
        ("0", true),
        ("4999", true),
        ("5000", false),
        ("broken", false),
    ] {
        fs::write(zone.join("energy_uj"), value)?;
        let sample = round_trip(&c, request.clone())?;
        assert_eq!(sample["result"]["package_meter_available"], expected);
        assert!(sample["result"].get("energy_uj").is_none());
    }
    fs::write(sys.join("devices/system/cpu/cpufreq/policy7/boost"), "0")?;
    assert!(read().is_err());
    assert!(!f.0.join("cpu.json").exists());
    assert!(!f.0.join("cooling.json").exists());
    Ok(())
}

fn window_fixture(f: &Fixture) -> Result<Paths> {
    let paths = cpu_fixture(f)?;
    for id in 0..16 {
        let policy = paths
            .sys
            .join(format!("devices/system/cpu/cpufreq/policy{id}"));
        fs::write(policy.join("scaling_min_freq"), "400000")?;
        fs::write(policy.join("scaling_max_freq"), "5000000")?;
    }
    fs::write(paths.sys.join("class/power_supply/BAT9/status"), "Full")?;
    let hw = paths.sys.join("class/hwmon/hwmon2");
    fs::create_dir(&hw)?;
    fs::write(hw.join("name"), "k10temp")?;
    fs::write(hw.join("temp1_label"), "Tctl")?;
    fs::write(hw.join("temp1_input"), "45000")?;
    Ok(paths)
}

#[test]
fn window_requires_valid_scaling_bounds_for_each_policy() -> Result<()> {
    let f = Fixture::new("window-bounds")?;
    let paths = window_fixture(&f)?;
    let min = paths
        .sys
        .join("devices/system/cpu/cpufreq/policy9/scaling_min_freq");
    let c = Controller::new(paths, "managed");
    for value in ["0", "5000001", "invalid", "4294967296"] {
        fs::write(&min, value)?;
        assert!(round_trip(&c, Request::BenchmarkWindow {})?["error"].is_string());
    }
    fs::remove_file(&min)?;
    assert!(round_trip(&c, Request::BenchmarkWindow {})?["error"].is_string());
    fs::write(min, "5000000")?;
    let report = round_trip(&c, Request::BenchmarkWindow {})?;
    let bounds = &report["result"]["scaling_bounds_khz"];
    assert_eq!(bounds[9], json!([5_000_000, 5_000_000]));
    assert_eq!(bounds[10], json!([400_000, 5_000_000]));
    Ok(())
}

#[test]
fn timed_conditions_are_read_only_and_never_authorize_a_run() -> Result<()> {
    let f = Fixture::new("window")?;
    let c = Controller::new(window_fixture(&f)?, "managed");
    let window = || round_trip(&c, Request::BenchmarkWindow {});
    let data = window()?;
    let report = &data["result"];
    assert_eq!(report["samples"], 5, "{data}");
    assert_eq!(report["min_mc"], 45000);
    assert_eq!(report["peak_mc"], 45000);
    assert_eq!(report["min_rpm"], json!([2700, 2900]));
    assert_eq!(report["battery_status"], "Full");
    assert_eq!(report["package_meter_available"], false);
    assert_eq!(report["run_available"], false);
    let summary = tuf_protocol::benchmark::sensor_summary(report);
    assert!(summary.contains("5 samples") && summary.contains("No benchmark started"));
    let (client, server) = UnixStream::pair()?;
    if !rustix::process::geteuid().is_root() {
        c.command_preview("compile", &server)?;
        assert!(
            window()?["error"]
                .as_str()
                .unwrap()
                .contains("active command")
        );
    }
    drop(client);
    fs::write(
        f.paths().sys.join("class/hwmon/hwmon2/temp1_input"),
        "92000",
    )?;
    assert!(window()?["error"].as_str().unwrap().contains("cutoff"));
    fs::write(f.paths().sys.join("class/power_supply/ACAD/online"), "0")?;
    assert!(
        window()?["error"]
            .as_str()
            .unwrap()
            .contains("conventional AC")
    );
    assert!(!f.0.join("cpu.json").exists());
    assert!(!f.0.join("cooling.json").exists());
    assert!(!f.paths().journal.exists());
    Ok(())
}

#[test]
fn cancelled_or_changed_conditions_release_the_transaction() -> Result<()> {
    use std::time::{Duration, Instant};
    let f = Fixture::new("window-cancel")?;
    let c = Controller::new(window_fixture(&f)?, "managed");
    let status = f.paths().sys.join("class/power_supply/BAT9/status");
    for reason in ["cancelled", "environment changed", "wake"] {
        let (client, server) = UnixStream::pair()?;
        client.shutdown(Shutdown::Write)?;
        thread::scope(|scope| -> Result<()> {
            let handle = scope.spawn(|| c.benchmark_window(&server));
            let deadline = Instant::now() + Duration::from_secs(2);
            while !f.paths().lock.exists() {
                assert!(Instant::now() < deadline && !handle.is_finished());
                thread::sleep(Duration::from_millis(5));
            }
            thread::sleep(Duration::from_millis(100));
            assert!(c.handle(&Request::BenchmarkSensors {}).is_err());
            let during = c.handle(&Request::Explain {})?;
            assert_eq!(during["decision"]["reason"], "exclusive");
            assert!(
                during["lines"]
                    .to_string()
                    .contains("CPU benchmark session")
            );
            assert!(fs::File::open(f.paths().lock)?.try_lock().is_err());
            if reason == "cancelled" {
                drop(client);
            } else if reason == "wake" {
                c.wake()?;
            } else {
                fs::write(&status, "Charging")?;
            }
            let err = handle.join().unwrap().unwrap_err();
            assert!(err.to_string().contains(reason), "{err}");
            Ok(())
        })?;
        c.handle(&Request::BenchmarkSensors {})?;
        assert_eq!(c.handle(&Request::Explain {})?["benchmark_active"], false);
        fs::remove_file(f.paths().lock)?;
    }
    Ok(())
}

#[test]
fn cpu_baseline_requires_duplex_even_on_managed() -> Result<()> {
    let f = Fixture::new("baseline-framing")?;
    let c = Controller::new(window_fixture(&f)?, "managed");
    let reply = round_trip(&c, Request::BenchmarkBaseline {})?;
    assert!(reply["error"].as_str().unwrap().contains("open stream"));
    let (mut client, server) = UnixStream::pair()?;
    client.write_all(br#"{"version":1,"request":{"op":"cpu_reduce"}}"#)?;
    client.write_all(&[0])?;
    serve(server, &c)?;
    let reply: Value = serde_json::from_reader(client)?;
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("unexpected duplex")
    );
    assert!(!f.0.join("cpu.json").exists());
    Ok(())
}

#[test]
fn cpu_baseline_aborts_before_the_next_permit() -> Result<()> {
    use std::io::Read;
    let f = Fixture::new("baseline-abort")?;
    let c = Controller::new(window_fixture(&f)?, "managed");
    let sensor = f.paths().sys.join("class/hwmon/hwmon2/temp1_input");
    for reason in ["acknowledgement", "cutoff", "disconnect", "timeout", "wake"] {
        fs::write(&sensor, "45000")?;
        let (mut client, server) = UnixStream::pair()?;
        client.write_all(br#"{"version":1,"request":{"op":"benchmark_baseline"}}"#)?;
        client.write_all(&[0])?;
        thread::scope(|scope| -> Result<()> {
            let controller = &c;
            let handle = scope.spawn(move || serve(server, controller));
            let mut permit = [0; 9];
            client.read_exact(&mut permit)?;
            if rustix::process::geteuid().is_root() {
                assert_eq!(permit[0], b'{');
                return handle.join().unwrap();
            }
            assert_eq!(permit[0], 1);
            let bytes = fs::read(f.0.join("cpu-baselines-v1.json"))?;
            let pending: Value = serde_json::from_slice(&bytes)?;
            assert_eq!(
                pending.as_array().unwrap().last().unwrap()["supervision"]["state"],
                "unfinished"
            );
            assert!(c.handle(&Request::BenchmarkHistory {}).is_err());
            let during = c.handle(&Request::Explain {})?;
            assert_eq!(during["decision"]["reason"], "exclusive");
            assert_eq!(during["benchmark_active"], true);
            let blocked = tuf_protocol::automation::selected_activation(
                &during,
                "desk",
                during["revision"].as_u64().unwrap(),
            );
            assert!(blocked.is_err_and(|reason| reason.contains("CPU benchmark session active")));
            let status = c.handle(&Request::Status)?;
            assert_eq!(status["automation"]["decision"], during["decision"]);
            assert!(fs::File::open(f.paths().lock)?.try_lock().is_err());
            match reason {
                "disconnect" => {
                    drop(client);
                    let _ = handle.join().unwrap();
                    return Ok(());
                }
                "cutoff" => {
                    fs::write(&sensor, "92000")?;
                    client.write_all(&[1])?;
                }
                "timeout" => (),
                "wake" => {
                    c.wake()?;
                    client.write_all(&[1])?;
                }
                _ => client.write_all(&[2])?,
            }
            let reply: Value = serde_json::from_reader(client)?;
            let error = reply["error"].as_str().unwrap();
            assert!(reason == "timeout" || error.contains(reason), "{error}");
            handle.join().unwrap()
        })?;
        if !rustix::process::geteuid().is_root() {
            let history = c.handle(&Request::BenchmarkHistory {})?;
            let stopped = &history["entries"][0]["supervision"];
            assert_eq!(stopped["state"], "stopped");
            let expected = match reason {
                "timeout" => "deadline",
                "disconnect" => "client_disconnected",
                "acknowledgement" => "invalid_acknowledgement",
                _ => "conditions_or_io",
            };
            assert_eq!(stopped["reason"], expected);
            assert!(stopped.get("elapsed_ms").is_none());
        }
        let after = c.handle(&Request::Explain {})?;
        assert_eq!(after["benchmark_active"], false);
        assert_eq!(after["decision"]["reason"], "disabled");
        c.handle(&Request::BenchmarkSensors {})?;
        fs::File::open(f.paths().lock)?
            .try_lock()
            .map_err(Error::other)?;
    }
    assert!(!f.0.join("cpu.json").exists());
    Ok(())
}

#[test]
fn cpu_baseline_only_reports_aggregate_package_energy() -> Result<()> {
    use std::io::Read;
    use tuf_core::benchmark::BASELINE_BATCHES;
    let f = Fixture::new("baseline-energy")?;
    let paths = window_fixture(&f)?;
    let meter = paths.sys.join("class/powercap/intel-rapl:0");
    fs::create_dir_all(&meter)?;
    fs::write(meter.join("name"), "package-0")?;
    fs::write(meter.join("max_energy_range_uj"), "65532610987")?;
    let counter = meter.join("energy_uj");
    let c = Controller::new(paths, "managed");
    for mode in ["complete", "loss", "reset", "replaced"] {
        fs::write(&counter, "123456789")?;
        let (mut client, server) = UnixStream::pair()?;
        client.write_all(br#"{"version":1,"request":{"op":"benchmark_baseline"}}"#)?;
        client.write_all(&[0])?;
        thread::scope(|scope| -> Result<()> {
            let controller = &c;
            let handle = scope.spawn(move || serve(server, controller));
            if rustix::process::geteuid().is_root() {
                let reply: Value = serde_json::from_reader(client)?;
                assert!(reply["error"].is_string());
                return handle.join().unwrap();
            }
            for index in 1..=BASELINE_BATCHES {
                let mut permit = [0; 9];
                client.read_exact(&mut permit)?;
                assert_eq!(permit[0], index);
                let value = 123_456_789 + u64::from(index) * 1500;
                match (index, mode) {
                    (13, "loss") => fs::remove_file(&counter)?,
                    (13, "reset") => fs::write(&counter, "0")?,
                    (13, "replaced") => {
                        fs::rename(&counter, meter.join("old"))?;
                        fs::write(&counter, value.to_string())?;
                    }
                    _ => fs::write(&counter, value.to_string())?,
                }
                client.write_all(&[index])?;
            }
            let reply: Value = serde_json::from_reader(client)?;
            let data = &reply["result"];
            assert_eq!(data["environment_rechecked"], true, "{reply}");
            let h = c.handle(&Request::BenchmarkHistory {})?;
            let last = &h["entries"][0];
            assert_eq!(last["sequence"], data["sequence"]);
            assert_eq!(last["supervision"]["state"], "rechecked");
            assert_eq!(last["supervision"]["package_mj"], data["package_mj"]);
            assert_eq!(h["client_correctness_verified"], false);
            for private in [
                "123456789",
                "65532610987",
                "work_us",
                "outcome",
                "fake-boot",
            ] {
                assert!(!h.to_string().contains(private));
            }
            assert!(data.get("outcome").is_none());
            if mode == "complete" {
                assert_eq!(data["package_mj"], 48);
                assert_eq!(data["meter"], "cpu_package_counter");
            } else {
                assert!(data["package_mj"].is_null() && data["meter"].is_null());
            }
            assert!(!reply.to_string().contains("123456789"));
            assert!(!reply.to_string().contains("65532610987"));
            handle.join().unwrap()
        })?;
    }
    Ok(())
}

fn display_fixture(paths: &Paths) -> Result<PathBuf> {
    let wmi = paths.sys.join("devices/platform/asus-nb-wmi");
    let mirror = paths
        .sys
        .join("class/firmware-attributes/asus-armoury/attributes");
    for key in ["gpu_mux_mode", "dgpu_disable"] {
        fs::write(wmi.join(key), "0")?;
        fs::create_dir_all(mirror.join(key))?;
        fs::write(mirror.join(key).join("current_value"), "0")?;
    }
    let pci = paths.sys.join("bus/pci/devices");
    for (address, vendor, id, driver, card) in [
        ("0000:01:00.0", "10de", "2860", "nvidia", "card0"),
        ("0000:66:00.0", "1002", "1900", "amdgpu", "card1"),
    ] {
        let p = pci.join(address);
        fs::create_dir_all(p.join("power"))?;
        fs::write(p.join("power/runtime_status"), "active")?;
        fs::write(p.join("class"), "0x030000")?;
        fs::write(p.join("vendor"), format!("0x{vendor}"))?;
        fs::write(p.join("device"), format!("0x{id}"))?;
        std::os::unix::fs::symlink(driver, p.join("driver"))?;
        let drm = p.join("drm").join(card);
        for port in ["eDP-1", "DP-1"] {
            let output = drm.join(format!("{card}-{port}"));
            fs::create_dir_all(&output)?;
            let nv = driver == "nvidia";
            fs::write(
                output.join("status"),
                if nv { "connected" } else { "disconnected" },
            )?;
            fs::write(
                output.join("enabled"),
                if nv { "enabled" } else { "disabled" },
            )?;
        }
    }
    Ok(pci.join("0000:01:00.0/drm/card0/card0-DP-1/enabled"))
}

#[test]
fn cpu_baseline_rejects_a_display_change_before_certifying_conditions() -> Result<()> {
    use std::io::Read;
    use tuf_core::benchmark::BASELINE_BATCHES;
    let f = Fixture::new("baseline-display")?;
    let paths = window_fixture(&f)?;
    let dp = display_fixture(&paths)?;
    let c = Controller::new(paths, "managed");
    let (mut client, server) = UnixStream::pair()?;
    client.write_all(br#"{"version":1,"request":{"op":"benchmark_baseline"}}"#)?;
    client.write_all(&[0])?;
    thread::scope(|scope| -> Result<()> {
        let controller = &c;
        let handle = scope.spawn(move || serve(server, controller));
        if !rustix::process::geteuid().is_root() {
            for index in 1..=BASELINE_BATCHES {
                let mut permit = [0; 9];
                client.read_exact(&mut permit)?;
                assert_eq!(permit[0], index);
                if index == BASELINE_BATCHES {
                    fs::write(&dp, "disabled")?;
                }
                client.write_all(&[index])?;
            }
        }
        let reply: Value = serde_json::from_reader(client)?;
        assert!(
            reply.get("result").is_none(),
            "unexpected receipt: {}",
            reply["result"]["environment_rechecked"]
        );
        if !rustix::process::geteuid().is_root() {
            assert!(reply["error"].as_str().unwrap().contains("graphics"));
        }
        handle.join().unwrap()
    })?;
    assert_eq!(c.handle(&Request::Explain {})?["benchmark_active"], false);
    Ok(())
}

#[test]
fn history_is_read_only_bounded_and_rejects_corrupt_storage() -> Result<()> {
    use tuf_core::benchmark::BASELINE_FIXTURE;
    let f = Fixture::new("history")?;
    let file = f.0.join("cpu-baselines-v1.json");
    let c = Controller::new(window_fixture(&f)?, "managed");
    let read = || round_trip(&c, Request::BenchmarkHistory {});
    let empty = read()?;
    assert_eq!(empty["result"]["fixture"], BASELINE_FIXTURE);
    assert_eq!(empty["result"]["entries"], json!([]));
    assert!(!file.exists());
    for mode in ["observe", "baseline", "managed"] {
        assert!(
            Controller::new(f.paths(), mode)
                .handle(&Request::BenchmarkHistory {})
                .is_err()
        );
    }
    let entry = json!({"sequence":42,"unix_seconds":1,"platform":"balanced","boost":true,
        "routing":null,"min_mc":41000,"window_peak_mc":42000,"supervision":{"state":"unfinished"}});
    for invalid in [
        json!([entry, entry]),
        json!(vec![entry.clone(); 17]),
        json!([{"command":"untrusted"}]),
        json!("x".repeat(33000)),
    ] {
        let bytes = serde_json::to_vec(&invalid)?;
        fs::write(&file, &bytes)?;
        assert!(read()?["error"].is_string());
        assert_eq!(fs::read(&file)?, bytes);
    }
    fs::write(&file, serde_json::to_vec(&json!([entry]))?)?;
    let result = read()?;
    assert_eq!(result["result"]["entries"], json!([entry]));
    assert!(tuf_protocol::benchmark::sensor_summary(&result["result"]).contains("Unfinished"));
    assert!(!f.paths().lock.exists());
    Ok(())
}

#[test]
fn baseline_rejects_acknowledgements_sent_before_their_permits() -> Result<()> {
    use std::io::Read;
    use tuf_core::benchmark::BASELINE_BATCHES;
    if rustix::process::geteuid().is_root() {
        return Ok(());
    }
    let f = Fixture::new("baseline-early-ack")?;
    let c = Controller::new(window_fixture(&f)?, "managed");
    for stop_at in [1, BASELINE_BATCHES] {
        let (mut client, server) = UnixStream::pair()?;
        client.write_all(br#"{"version":1,"request":{"op":"benchmark_baseline"}}"#)?;
        client.write_all(&[0])?;
        thread::scope(|scope| -> Result<()> {
            let controller = &c;
            let handle = scope.spawn(move || serve(server, controller));
            for index in 1..=stop_at {
                let mut permit = [0; 9];
                client.read_exact(&mut permit)?;
                assert_eq!(permit[0], index);
                if index == stop_at {
                    let end = if index == BASELINE_BATCHES {
                        index + 1
                    } else {
                        BASELINE_BATCHES
                    };
                    client.write_all(&(index..=end).collect::<Vec<_>>())?;
                } else {
                    client.write_all(&[index])?;
                }
            }
            let mut response = Vec::new();
            let _ = client.read_to_end(&mut response);
            assert!(response.is_empty() || response.first() == Some(&b'{'));
            handle.join().unwrap()
        })?;
        let report = c.handle(&Request::BenchmarkHistory {})?;
        let supervision = &report["entries"][0]["supervision"];
        assert_eq!(supervision["state"], "stopped", "{supervision}");
        assert_eq!(supervision["reason"], "invalid_acknowledgement");
        assert_eq!(c.handle(&Request::Explain {})?["benchmark_active"], false);
    }
    Ok(())
}

#[test]
fn changed_scaling_cap_invalidates_the_final_baseline_batch() -> Result<()> {
    use std::io::Read;
    use tuf_core::benchmark::BASELINE_BATCHES;
    let f = Fixture::new("baseline-cap")?;
    let paths = window_fixture(&f)?;
    let cap = paths
        .sys
        .join("devices/system/cpu/cpufreq/policy15/scaling_max_freq");
    let c = Controller::new(paths, "managed");
    let (mut client, server) = UnixStream::pair()?;
    client.write_all(br#"{"version":1,"request":{"op":"benchmark_baseline"}}"#)?;
    client.write_all(&[0])?;
    thread::scope(|scope| -> Result<()> {
        let handle = scope.spawn(|| serve(server, &c));
        if !rustix::process::geteuid().is_root() {
            for index in 1..=BASELINE_BATCHES {
                let mut permit = [0; 9];
                client.read_exact(&mut permit)?;
                assert_eq!(permit[0], index);
                if index == BASELINE_BATCHES {
                    fs::write(&cap, "3000000")?;
                }
                client.write_all(&[index])?;
            }
        }
        let reply: Value = serde_json::from_reader(client)?;
        assert!(
            reply.get("result").is_none(),
            "unexpected recheck: {}",
            reply["result"]["environment_rechecked"]
        );
        if !rustix::process::geteuid().is_root() {
            assert!(
                reply["error"]
                    .as_str()
                    .unwrap()
                    .contains("environment changed")
            );
            assert_eq!(fs::read_to_string(cap)?, "3000000");
            let history = c.handle(&Request::BenchmarkHistory {})?;
            assert_eq!(history["entries"][0]["supervision"]["state"], "stopped");
        }
        handle.join().unwrap()
    })
}
