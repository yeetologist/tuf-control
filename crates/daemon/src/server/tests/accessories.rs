use super::{
    Controller, Fixture, Paths, Request, Result, Value, cooling_fixture, fs, json, round_trip,
};
use std::os::unix::fs::symlink;
use tuf_core::{
    accessory::{Change, Device, Lighting},
    policy::PolicyStore,
};
use tuf_protocol::accessory_request;

const LED: &str = "sys/class/leds/asus::kbd_backlight";
const PANEL: &str = "sys/class/firmware-attributes/asus-armoury/attributes/panel_overdrive";
fn fixture(name: &str) -> Result<(Fixture, Paths)> {
    let f = Fixture::new(name)?;
    let mut p = cooling_fixture(&f)?;
    p.accessories = true;
    for (class, real, files) in [
        (
            LED,
            "devices/platform/asus-nb-wmi/leds/asus::kbd_backlight",
            &[
                ("brightness", "0"),
                ("trigger", "[none] timer"),
                ("max_brightness", "3"),
                ("kbd_rgb_mode_index", "cmd mode red green blue speed"),
                ("kbd_rgb_mode", "untouched"),
                ("kbd_rgb_state", "untouched"),
            ][..],
        ),
        (
            PANEL,
            "devices/virtual/firmware-attributes/asus-armoury/attributes/panel_overdrive",
            &[
                ("current_value", "1"),
                ("type", "enumeration"),
                ("possible_values", "0;1"),
            ][..],
        ),
    ] {
        let dir = p.sys.join(real);
        fs::create_dir_all(&dir)?;
        let class = f.0.join(class);
        fs::create_dir_all(class.parent().unwrap())?;
        symlink(&dir, class)?;
        for (file, value) in files {
            fs::write(dir.join(file), value)?;
        }
    }
    Ok((f, p))
}
fn status(c: &Controller) -> Result<Value> {
    Ok(round_trip(c, Request::AccessoriesStatus)?["result"].take())
}
#[test]
fn numeric_restore_requires_unchanged_boot_device_and_sequence() -> Result<()> {
    let (f, p) = fixture("asus-set")?;
    let c = Controller::new(p, "managed");
    let device = Device::Brightness;
    let path = f.0.join(LED).join("brightness");
    let before = status(&c)?;
    let req = accessory_request(&before, Change::Set { device, value: 2 })?;
    let noop = accessory_request(&before, Change::Set { device, value: 0 })?;
    assert_eq!(round_trip(&c, noop)?["result"]["changed"], false);
    assert!(!f.0.join("brightness.json").exists());
    fs::write(&path, "1")?;
    assert!(round_trip(&c, req.clone())?["error"].is_string());
    assert_eq!(fs::read_to_string(&path)?, "1");
    fs::write(&path, "0")?;
    assert_eq!(round_trip(&c, req.clone())?["result"]["verified"], true);
    assert_eq!(fs::read_to_string(&path)?, "2");
    let restore = accessory_request(&status(&c)?, Change::Restore { device, value: 0 })?;
    fs::write(f.paths().boot, "new-boot")?;
    assert!(round_trip(&c, restore.clone())?["error"].is_string());
    assert_eq!(fs::read_to_string(&path)?, "2");
    fs::write(f.paths().boot, "fake-boot")?;
    assert_eq!(round_trip(&c, restore.clone())?["result"]["observed"], 0);
    assert!(status(&c)?["brightness"]["previous"].is_null());
    assert!(round_trip(&c, req)?["error"].is_string());
    assert!(round_trip(&c, restore)?["error"].is_string());
    assert_eq!(fs::read_to_string(&path)?, "0");
    Ok(())
}
#[test]
fn named_rgb_checks_revision_and_content_even_for_manual_id() -> Result<()> {
    let (f, p) = fixture("asus-rgb")?;
    let c = Controller::new(p, "managed");
    let led = f.0.join(LED);
    let lighting = Lighting::Static { rgb: [33, 45, 250] };
    let stale = accessory_request(
        &status(&c)?,
        Change::Manual {
            revision: 0,
            lighting,
        },
    )?;
    let mut store = PolicyStore::default();
    store.presets.lighting.insert("manual".into(), lighting);
    c.handle(&Request::PolicySave { store, note: None })?;
    assert!(round_trip(&c, stale)?["error"].is_string());
    let req = accessory_request(
        &status(&c)?,
        Change::Preset {
            id: "manual".into(),
            revision: 1,
            lighting,
        },
    )?;
    let mut forged = req.clone();
    if let Request::AccessoryApply {
        change: Change::Preset { lighting, .. },
        ..
    } = &mut forged
    {
        *lighting = Lighting::Static { rgb: [0; 3] };
    }
    assert!(round_trip(&c, forged)?["error"].is_string());
    assert_eq!(fs::read_to_string(led.join("kbd_rgb_mode"))?, "untouched");
    let result = round_trip(&c, req.clone())?;
    assert_eq!(result["result"]["verified"], false);
    assert_eq!(result["result"]["visual_confirmation_required"], true);
    assert!(result["result"]["observed"].is_null());
    assert_eq!(status(&c)?["rgb"]["journal"]["stage"], "accepted");
    assert!(round_trip(&c, req)?["error"].is_string());
    assert_eq!(
        fs::read_to_string(led.join("kbd_rgb_mode"))?,
        "0 0 33 45 250 1"
    );
    assert_eq!(fs::read_to_string(led.join("kbd_rgb_state"))?, "untouched");
    Ok(())
}
#[test]
fn partial_support_and_interruption_isolate_only_affected_devices() -> Result<()> {
    let (f, p) = fixture("asus-partial")?;
    let led = f.0.join(LED);
    let panel = f.0.join(PANEL);
    fs::remove_file(led.join("kbd_rgb_mode"))?;
    let c = Controller::new(p, "managed");
    let info = status(&c)?;
    assert_eq!(info["rgb"]["writable"], false);
    assert_eq!(info["brightness"]["writable"], true);
    let req = accessory_request(
        &info,
        Change::Set {
            device: Device::Overdrive,
            value: 0,
        },
    )?;
    assert_eq!(round_trip(&c, req)?["result"]["observed"], 0);
    let mut interrupted = status(&c)?["overdrive"]["journal"].take();
    interrupted["stage"] = json!("pending");
    fs::write(f.0.join("overdrive.json"), interrupted.to_string())?;
    c.sample()?;
    let info = status(&c)?;
    assert_eq!(info["overdrive"]["writable"], false);
    assert_eq!(info["brightness"]["writable"], true);
    fs::write(led.join("trigger"), "none [timer]")?;
    let req = accessory_request(
        &info,
        Change::Set {
            device: Device::Brightness,
            value: 3,
        },
    )?;
    assert!(round_trip(&c, req)?["error"].is_string());
    assert_eq!(fs::read_to_string(led.join("brightness"))?, "0");
    assert_eq!(fs::read_to_string(panel.join("current_value"))?, "0");
    Ok(())
}
#[test]
fn accessory_fail_closed_without_ownership_or_canonical_target() -> Result<()> {
    let (f, p) = fixture("asus-gates")?;
    let c = Controller::new(p, "managed");
    let req = accessory_request(
        &status(&c)?,
        Change::Set {
            device: Device::Brightness,
            value: 1,
        },
    )?;
    for mode in ["observe", "baseline", "managed"] {
        let mut p = f.paths();
        p.cooling = true;
        p.accessories = mode != "managed";
        assert!(round_trip(&Controller::new(p, mode), req.clone())?["error"].is_string());
    }
    let lock = fs::File::create(f.paths().lock)?;
    lock.lock()?;
    assert!(round_trip(&c, req.clone())?["error"].is_string());
    drop(lock);
    let board = f.paths().sys.join("class/dmi/id/board_name");
    fs::write(&board, "other")?;
    assert!(round_trip(&c, req.clone())?["error"].is_string());
    fs::write(board, "FA507UI")?;
    let unit = f.paths().units.join("asusd.service");
    fs::remove_file(&unit)?;
    assert!(round_trip(&c, req.clone())?["error"].is_string());
    symlink("/dev/null", unit)?;
    let led = f.0.join(LED);
    let dir = led.canonicalize()?;
    fs::remove_file(&led)?;
    symlink(f.0.join(PANEL), &led)?;
    assert!(round_trip(&c, req)?["error"].is_string());
    assert_eq!(fs::read_to_string(dir.join("brightness"))?, "0");
    assert!(!f.0.join("brightness.json").exists());
    Ok(())
}
