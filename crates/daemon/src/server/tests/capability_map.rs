use super::*;
use tuf_core::{automation::Action, policy::PolicyStore};
use tuf_protocol::automation::manual_activation;

fn passive_maps(c: &Controller, lock: &std::path::Path) -> Result<Value> {
    let status = round_trip(c, Request::Status)?["result"].clone();
    let caps = round_trip(c, Request::Capabilities)?["result"].clone();
    let inspect = round_trip(c, Request::Inspect)?["result"].clone();
    assert_eq!(status["control_map"], caps["control_map"]);
    assert_eq!(status["control_map"], inspect["control_map"]);
    assert!(caps.get("automation").is_none());
    assert!(inspect.get("automation").is_none());
    assert!(!lock.exists());
    Ok(status)
}

fn save_desk(c: &Controller) -> Result<()> {
    let mut store: PolicyStore =
        serde_json::from_value(c.handle(&Request::PolicyStatus)?["store"].clone())?;
    store.workloads.insert(
        "desk".into(),
        serde_json::from_value(json!({
            "name": "Desk",
            "required": ["platform", "cooling"],
            "base": {
                "platform": {"mode": "set", "value": "balanced"},
                "cooling": {"mode": "factory"},
                "cpu": {"mode": "unmanaged"},
                "gpu": {"mode": "unmanaged"},
                "display_hz": {"mode": "unmanaged"}
            },
            "variants": {"ac": {"platform": {"mode": "set", "value": "quiet"}}}
        }))?,
    );
    c.handle(&Request::PolicySave { store, note: None })?;
    Ok(())
}

#[test]
fn passive_gpu_switching_map_tracks_config_interruption_blockers_and_unknown_without_writes()
-> Result<()> {
    let f = Fixture::new("cap-map-mux")?;
    let mut paths = f.paths();
    let lock = paths.lock.clone();
    let disabled = Controller::new(paths, "managed");
    let map = passive_maps(&disabled, &lock)?["control_map"]["gpu_switching"].clone();
    assert_eq!(map["state"], "unmanaged");
    assert_eq!(map["verification"], "switching disabled");

    paths = f.paths();
    paths.graphics_switch = Some(PathBuf::from("/nix/store/fake-supergfx/bin/supergfxd"));
    let observe = Controller::new(paths, "observe");
    let map = passive_maps(&observe, &lock)?["control_map"]["gpu_switching"].clone();
    assert_eq!(map["state"], "unmanaged");
    assert_eq!(map["backend"], "pinned supergfxd");

    paths = f.paths();
    paths.graphics_switch = Some(PathBuf::from("/nix/store/fake-supergfx/bin/supergfxd"));
    let enabled = Controller::new(paths, "managed");
    let status = passive_maps(&enabled, &lock)?;
    let map = &status["control_map"]["gpu_switching"];
    assert_eq!(map["state"], "guarded_staging");
    assert_eq!(map["backend"], "pinned supergfxd");
    assert!(
        tuf_protocol::control_map::lines(&status)
            .iter()
            .any(|line| line.contains("GPU switching: guarded staging · pinned supergfxd"))
    );
    assert!(!f.paths().mux_journal.exists());

    fs::write(f.paths().mux_journal, "{}")?;
    enabled.sample()?;
    assert_eq!(
        passive_maps(&enabled, &lock)?["control_map"]["gpu_switching"]["state"],
        "review"
    );
    fs::remove_file(f.paths().mux_journal)?;

    paths = f.paths();
    paths.graphics_switch = Some(PathBuf::from("/nix/store/fake-supergfx/bin/supergfxd"));
    let blocked_parent = f.0.join("not-a-dir");
    fs::write(&blocked_parent, "file")?;
    paths.mux_journal = blocked_parent.join("unresolved.json");
    let unreadable = Controller::new(paths, "managed");
    assert_eq!(
        passive_maps(&unreadable, &lock)?["control_map"]["gpu_switching"]["state"],
        "unknown"
    );

    enabled.handle(&Request::SaveCharge { percent: 80 })?;
    enabled.handle(&Request::Charge { percent: 80 })?;
    enabled.handle(&Request::FullOnce { minutes: 10 })?;
    let _ = fs::remove_file(&lock);
    assert_eq!(
        passive_maps(&enabled, &lock)?["control_map"]["gpu_switching"]["state"],
        "blocked"
    );
    Ok(())
}

#[test]
fn passive_automation_map_distinguishes_preview_manual_session_blocked_review_and_unknown()
-> Result<()> {
    let f = Fixture::new("cap-map-auto")?;
    let lock = f.paths().lock;
    let preview_only = Controller::new(f.paths(), "managed");
    let map = passive_maps(&preview_only, &lock)?["control_map"]["automation"].clone();
    assert_eq!(map["state"], "preview");
    assert_eq!(map["backend"], "TUF Control");

    let c = Controller::new(cooling_fixture(&f)?, "managed");
    assert_eq!(
        passive_maps(&c, &lock)?["control_map"]["automation"]["state"],
        "blocked"
    );
    save_desk(&c)?;
    let _ = fs::remove_file(&lock);
    let idle = passive_maps(&c, &lock)?["control_map"]["automation"].clone();
    assert_eq!(idle["state"], "preview");
    assert_eq!(idle["backend"], "TUF Control (platform/cooling)");

    let selected = c.handle(&Request::AutomationPreview {
        change: Action::Select {
            workload: "desk".into(),
        },
    })?;
    let status = passive_maps(&c, &lock)?;
    assert_eq!(status["control_map"]["automation"]["state"], "manual");
    assert!(
        tuf_protocol::control_map::lines(&status)
            .iter()
            .any(|line| line.contains("Automation: manual · TUF Control (platform/cooling)"))
    );

    c.handle(&Request::AutomationPreview {
        change: Action::Pin {
            workload: "desk".into(),
        },
    })?;
    assert_eq!(
        passive_maps(&c, &lock)?["control_map"]["automation"]["state"],
        "blocked"
    );

    c.handle(&Request::AutomationPreview {
        change: Action::Select {
            workload: "desk".into(),
        },
    })?;
    let expected = manual_activation(&selected).unwrap_or_else(|| panic!("{selected}"));
    c.handle(&Request::WorkloadActivate { expected })?;
    let _ = fs::remove_file(&lock);
    assert_eq!(
        passive_maps(&c, &lock)?["control_map"]["automation"]["state"],
        "session"
    );

    fs::write(f.paths().benchmark, "active")?;
    assert_eq!(
        passive_maps(&c, &lock)?["control_map"]["automation"]["state"],
        "review"
    );
    fs::remove_file(f.paths().benchmark)?;

    c.wake()?;
    assert_eq!(
        passive_maps(&c, &lock)?["control_map"]["automation"]["state"],
        "blocked"
    );

    fs::write(f.paths().sys.join("class/power_supply/ACAD/online"), "bad")?;
    c.sample()?;
    assert_eq!(
        passive_maps(&c, &lock)?["control_map"]["automation"]["state"],
        "unknown"
    );
    Ok(())
}
