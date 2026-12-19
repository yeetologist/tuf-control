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
            now: || 100,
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
fn unplug_is_latched_across_upower_conflict_and_reconnect() -> Result<()> {
    let f = Fixture::new("unplug")?;
    full_session(&f)?;
    let port = f.paths().sys.join("class/power_supply/ACAD/online");
    let mut p = f.paths();
    p.policy = |_| crate::upower::Policy::Unavailable;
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
fn power_bursts_are_coalesced_and_cannot_supply_a_charge_target() -> Result<()> {
    let f = Fixture::new("events")?;
    let c = full_session(&f)?;
    let (tx, rx) = std::os::unix::net::UnixDatagram::pair()?;
    rx.set_read_timeout(Some(std::time::Duration::from_millis(10)))?;
    for _ in 0..4 {
        tx.send(b"charge 60")?;
    }
    super::wait_for_power(&rx)?;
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
