use super::*;
use tuf_core::{
    automation::Action,
    policy::{PlatformProfile, PolicyStore},
};
use tuf_protocol::automation::manual_activation;

fn save(c: &Controller) -> Result<()> {
    let mut store: PolicyStore =
        serde_json::from_value(c.handle(&Request::PolicyStatus)?["store"].clone())?;
    store.workloads.insert("desk".into(),serde_json::from_value(json!({
        "name":"Desk", "required":["platform","cooling"],
        "base":{"platform":{"mode":"set","value":"balanced"},"cooling":{"mode":"factory"},
        "cpu":{"mode":"unmanaged"},"gpu":{"mode":"unmanaged"},"display_hz":{"mode":"unmanaged"}},
        "variants":{"ac":{"platform":{"mode":"set","value":"quiet"}}}
    }))?);
    c.handle(&Request::PolicySave { store, note: None })?;
    Ok(())
}
fn select(c: &Controller) -> Result<Request> {
    let report = c.handle(&Request::AutomationPreview {
        change: Action::Select {
            workload: "desk".into(),
        },
    })?;
    assert_eq!(report["applied"], false);
    assert_eq!(
        report["manual_activation"],
        c.handle(&Request::Status)?["automation"]["manual_activation"]
    );
    let expected = manual_activation(&report).unwrap_or_else(|| panic!("{report}"));
    assert_eq!(expected.target.profile, PlatformProfile::Quiet);
    Ok(Request::WorkloadActivate { expected })
}

#[test]
fn manual_activation_requires_the_current_selection_and_actual_hardware() -> Result<()> {
    let f = Fixture::new("manual-activate")?;
    let c = Controller::new(cooling_fixture(&f)?, "managed");
    save(&c)?;
    let req = select(&c)?;
    let blocked = || -> Result<()> {
        let reply = round_trip(&c, req.clone())?;
        assert!(reply["error"].is_string(), "{reply}");
        assert!(!f.0.join("cooling.json").exists());
        Ok(())
    };
    let profile = f.paths().sys.join("firmware/acpi/platform_profile");
    for mode in ["observe", "baseline", "managed"] {
        assert!(round_trip(&Controller::new(f.paths(), mode), req.clone())?["error"].is_string());
    }
    let mut forged = req.clone();
    if let Request::WorkloadActivate { expected } = &mut forged {
        expected.target.profile = PlatformProfile::Performance;
    }
    assert!(round_trip(&c, forged)?["error"].is_string());
    let lock = fs::File::create(f.paths().lock)?;
    lock.try_lock().map_err(Error::other)?;
    blocked()?;
    drop(lock);
    fs::create_dir(f.paths().legacy)?;
    for marker in [
        f.paths().benchmark,
        f.paths().legacy.join("interrupted"),
        f.paths().legacy.join("undervolted"),
        f.paths().journal,
    ] {
        fs::write(&marker, "unresolved")?;
        blocked()?;
        fs::remove_file(marker)?;
    }
    fs::write(&profile, "performance")?;
    blocked()?;
    assert_eq!(fs::read_to_string(&profile)?, "performance");
    fs::write(&profile, "balanced")?;
    for change in [
        Action::Pin {
            workload: "desk".into(),
        },
        Action::Timed {
            workload: "desk".into(),
            minutes: 10,
        },
        Action::Release {},
    ] {
        assert!(manual_activation(&c.handle(&Request::AutomationPreview { change })?).is_none());
        blocked()?;
    }
    select(&c)?;
    save(&c)?;
    select(&c)?;
    blocked()?;
    let next = select(&c)?;
    assert_eq!(fs::read_to_string(&profile)?, "balanced");
    let reply = round_trip(&c, next.clone())?;
    let receipt = &reply["result"];
    assert_eq!(receipt["workload_applied"], true, "{reply}");
    assert_eq!(receipt["workload"], "desk");
    assert_eq!(receipt["automatic_restore"], false);
    assert_eq!(fs::read_to_string(&profile)?, "quiet");
    assert!(round_trip(&c, next)?["error"].is_string());
    let same = round_trip(&c, select(&c)?)?;
    assert_eq!(same["result"]["changed"], false);
    assert!(!f.0.join("cpu.json").exists());
    Ok(())
}

#[test]
fn source_loss_invalidates_activation_before_the_first_write() -> Result<()> {
    let f = Fixture::new("activate-source")?;
    let c = Controller::new(cooling_fixture(&f)?, "managed");
    save(&c)?;
    let req = select(&c)?;
    let source = f.paths().sys.join("class/power_supply/ACAD/online");
    for online in ["0", "1"] {
        fs::write(&source, online)?;
        assert!(round_trip(&c, req.clone())?["error"].is_string());
    }
    assert_eq!(
        fs::read_to_string(f.paths().sys.join("firmware/acpi/platform_profile"))?,
        "balanced"
    );
    assert!(!f.0.join("cooling.json").exists());
    Ok(())
}

#[test]
fn wake_invalidates_the_pre_sleep_selection_even_on_matching_ac() -> Result<()> {
    let f = Fixture::new("wake-source")?;
    let c = Controller::new(cooling_fixture(&f)?, "managed");
    save(&c)?;
    let req = select(&c)?;
    let (tx, rx) = std::os::unix::net::UnixDatagram::pair()?;
    tx.send(b"power")?;
    tx.send(b"resume")?;
    tx.send(b"power")?;
    super::super::wait_for_sample(&c, &rx)?;
    c.sample()?;
    let reply = round_trip(&c, req)?;
    assert!(reply["error"].is_string(), "{reply}");
    assert!(!f.0.join("cooling.json").exists());
    assert!(c.handle(&Request::Explain {})?["manual_lifetime"].is_null());
    let report = c.handle(&Request::AutomationPreview {
        change: Action::Select {
            workload: "desk".into(),
        },
    })?;
    assert_eq!(report["source_confirmed"], false);
    assert_eq!(
        report["coverage"]["activation_blocker"],
        "Wait for a confirming power sample"
    );
    assert!(manual_activation(&report).is_none());
    Ok(())
}

#[test]
fn manual_preview_explains_ineligible_selections_without_applying() -> Result<()> {
    let f = Fixture::new("activation-reasons")?;
    let c = Controller::new(cooling_fixture(&f)?, "managed");
    save(&c)?;
    let stale = select(&c)?;
    for (change, reason) in [
        (
            Action::Pin {
                workload: "desk".into(),
            },
            "Pinned",
        ),
        (
            Action::Timed {
                workload: "desk".into(),
                minutes: 10,
            },
            "Timed",
        ),
        (
            Action::Select {
                workload: "balanced".into(),
            },
            "CPU",
        ),
    ] {
        let report = c.handle(&Request::AutomationPreview { change })?;
        let blocker = &report["coverage"]["activation_blocker"];
        assert!(
            blocker.as_str().is_some_and(|s| s.contains(reason)),
            "{blocker}"
        );
        let denied = round_trip(&c, stale.clone())?;
        let expected = if reason == "CPU" {
            "not selected"
        } else {
            reason
        };
        assert!(
            denied["error"]
                .as_str()
                .is_some_and(|s| s.contains(expected)),
            "{denied}"
        );
        assert!(report["lines"].to_string().contains(reason));
        assert!(manual_activation(&report).is_none());
        assert_eq!(report["coverage"]["activation_available"], false);
        assert_eq!(
            report["coverage"],
            c.handle(&Request::Explain {})?["coverage"]
        );
    }
    select(&c)?;
    assert!(c.handle(&Request::Explain {})?["coverage"]["activation_blocker"].is_null());
    assert!(!f.0.join("cooling.json").exists());
    assert!(!f.0.join("cpu.json").exists());
    Ok(())
}

#[test]
fn unreadable_dynamic_boost_state_explains_and_blocks_a_saved_offer() -> Result<()> {
    let f = Fixture::new("blocked-graphics")?;
    let mut paths = cooling_fixture(&f)?;
    let journal = f.0.join("powerd.json");
    paths.powerd = Some(journal.clone());
    paths.nvml = Some(f.0.join("unused"));
    let c = Controller::new(paths, "managed");
    save(&c)?;
    let stale = select(&c)?;
    fs::write(&journal, "incomplete-private-record")?;
    let report = c.handle(&Request::Explain {})?;
    assert_eq!(report["decision"]["reason"], "recovery");
    assert_eq!(
        report["session_blocker"],
        "Dynamic Boost status unavailable"
    );
    assert_eq!(
        report["session_blocker"],
        c.handle(&Request::Status)?["automation"]["session_blocker"]
    );
    assert!(report["lines"].to_string().contains("Dynamic Boost"));
    assert!(!report.to_string().contains("private-record"));
    assert!(manual_activation(&report).is_none());
    assert!(round_trip(&c, stale)?["error"].is_string());
    assert_eq!(fs::read_to_string(journal)?, "incomplete-private-record");
    assert!(!f.0.join("cooling.json").exists());
    Ok(())
}

#[test]
fn changed_workload_offers_a_single_explicit_restore_after_release() -> Result<()> {
    let f = Fixture::new("activation-undo")?;
    let c = Controller::new(cooling_fixture(&f)?, "managed");
    save(&c)?;
    let before = c.handle(&Request::CoolingStatus)?["observed"].clone();
    let receipt = c.handle(&select(&c)?)?;
    assert!(receipt["restore_id"].is_string());
    c.handle(&Request::AutomationPreview {
        change: Action::Release {},
    })?;
    let info = c.handle(&Request::Explain {})?;
    assert_eq!(info["workload_restore"]["id"], receipt["restore_id"]);
    assert_eq!(info["workload_restore"]["restore"], before);
    let expected = tuf_protocol::automation::workload_restore(&info).unwrap();
    let restore = Request::WorkloadRestore {
        expected: expected.clone(),
    };
    let mut forged = expected;
    forged.restore.profile = PlatformProfile::Performance;
    assert!(round_trip(&c, Request::WorkloadRestore { expected: forged })?["error"].is_string());
    let restored = &round_trip(&c, restore.clone())?["result"];
    assert_eq!(restored["workload_restored"], true, "{restored}");
    assert_eq!(restored["observed"], before);
    assert_eq!(c.handle(&Request::CoolingStatus)?["observed"], before);
    assert!(round_trip(&c, restore)?["error"].is_string());
    assert!(c.handle(&Request::Explain {})?["workload_restore"].is_null());
    Ok(())
}

fn restore_request(c: &Controller) -> Result<Request> {
    let report = c.handle(&Request::Explain {})?;
    let expected = tuf_protocol::automation::workload_restore(&report)
        .ok_or_else(|| Error::other("expected a valid restore"))?;
    Ok(Request::WorkloadRestore { expected })
}

#[test]
fn restore_reconstructs_validated_custom_curves_and_invalidates_old_offers() -> Result<()> {
    let f = Fixture::new("restore-curves")?;
    let c = Controller::new(cooling_fixture(&f)?, "managed");
    save(&c)?;
    let before = c.handle(&Request::CoolingStatus)?;
    let custom = tuf_protocol::cooling_request(
        &before,
        tuf_core::cooling::Target {
            profile: PlatformProfile::Balanced,
            curves: Some(tuf_core::policy::CoolingPreset::default()),
        },
        None,
    )?;
    let baseline = c.handle(&custom)?["observed"].clone();
    assert_eq!(baseline["cpu"]["enabled"], true);
    c.handle(&select(&c)?)?;
    let undo = restore_request(&c)?;
    assert_eq!(c.handle(&undo)?["observed"], baseline);
    assert_eq!(c.handle(&Request::CoolingStatus)?["observed"], baseline);
    c.handle(&select(&c)?)?;
    let next = restore_request(&c)?;
    assert!(c.handle(&undo).is_err());
    c.wake()?;
    assert!(c.handle(&next).is_err());
    assert!(restore_request(&c).is_err());
    Ok(())
}

#[test]
fn restore_refuses_interrupted_foreign_or_changed_state() -> Result<()> {
    for cause in [
        "power", "boot", "marker", "journal", "drift", "revision", "restart",
    ] {
        let f = Fixture::new(&format!("restore-{cause}"))?;
        let c = Controller::new(cooling_fixture(&f)?, "managed");
        save(&c)?;
        c.handle(&select(&c)?)?;
        let undo = restore_request(&c)?;
        let path = f.0.join("cooling.json");
        let profile = f.paths().sys.join("firmware/acpi/platform_profile");
        let c = match cause {
            "restart" => {
                let mut p = f.paths();
                p.cooling = true;
                Controller::new(p, "managed")
            }
            _ => c,
        };
        match cause {
            "power" => fs::write(f.paths().sys.join("class/power_supply/ACAD/online"), "0")?,
            "boot" => fs::write(&f.paths().boot, "other-boot")?,
            "marker" => fs::write(f.paths().benchmark, "busy")?,
            "journal" => {
                let mut j: Value = serde_json::from_slice(&fs::read(&path)?)?;
                j["stage"] = json!("incomplete");
                fs::write(&path, serde_json::to_vec(&j)?)?;
            }
            "drift" => fs::write(&profile, "performance")?,
            "revision" => save(&c)?,
            _ => (),
        }
        let original = fs::read(&path)?;
        let observed = fs::read(&profile)?;
        assert!(round_trip(&c, undo)?["error"].is_string(), "{cause}");
        assert_eq!(fs::read(&path)?, original);
        assert_eq!(fs::read(&profile)?, observed);
    }
    Ok(())
}
