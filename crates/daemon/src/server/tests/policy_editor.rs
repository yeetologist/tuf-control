use super::{Controller, Fixture, round_trip};
use std::{
    fs,
    io::{Error, Result},
};
use tuf_core::{
    Config,
    policy::{
        CoolingCurve, CoolingPolicy, CoolingPreset, CpuPolicy, CpuSettings, Domain, PolicyStore,
        PowerSource, Workload,
    },
};
use tuf_protocol::Request;

fn assert_no_policy_files(fixture: &Fixture) -> Result<()> {
    let paths = fixture.paths();
    for file in [
        "battery.json",
        "policy.json",
        "policy-history.json",
        "policy-v1-backup.json",
    ] {
        assert!(
            !paths.journal.with_file_name(file).try_exists()?,
            "unexpected state file {file}"
        );
    }
    assert_eq!(fs::read_to_string(fixture.threshold())?.trim(), "100");
    Ok(())
}

#[test]
fn malformed_drafts_are_refused_without_disk_or_device_writes() -> Result<()> {
    let f = Fixture::new("policy-editor-malformed")?;
    let c = Controller::new(f.paths(), "managed");
    let store: PolicyStore =
        serde_json::from_value(c.handle(&Request::PolicyStatus)?["store"].clone())?;

    let mut bad_cpu_draft: Workload = store
        .workloads
        .get("compile")
        .cloned()
        .ok_or_else(|| Error::other("missing compile"))?;
    bad_cpu_draft.base.cpu = CpuPolicy::Inline(CpuSettings {
        sustained_power_w: 45,
        slow_ppt_w: 20,
        fast_ppt_w: 15,
        ..CpuSettings::default()
    });
    assert!(
        round_trip(
            &c,
            Request::PolicyPlan {
                id: "compile".into(),
                draft: Some(bad_cpu_draft),
                source: Some(PowerSource::Ac),
            },
        )?["error"]
            .is_string()
    );

    let mut bad_curve_store = store.clone();
    bad_curve_store.presets.cooling.insert(
        "broken".into(),
        CoolingPreset {
            cpu: CoolingCurve {
                temp_c: [80, 70, 60, 50, 40, 30, 20, 10],
                duty_percent: [10; 8],
            },
            gpu: CoolingPreset::default().gpu,
        },
    );
    let mut bad_perm_store = store.clone();
    bad_perm_store.permissions.allow_undervolt = false;
    bad_perm_store.permissions.allow_auto_undervolt = true;
    let mut bad_preset_ref = store;
    if let Some(wl) = bad_preset_ref.workloads.get_mut("compile") {
        wl.base.cooling = CoolingPolicy::Preset("nonexistent".into());
    }

    assert!(
        round_trip(
            &c,
            Request::PolicySave {
                store: bad_perm_store,
                note: None,
            },
        )?["error"]
            .is_string()
    );
    for invalid in [bad_curve_store, bad_preset_ref] {
        assert!(
            round_trip(
                &c,
                Request::PolicySave {
                    store: invalid.clone(),
                    note: None,
                },
            )?["error"]
                .is_string()
        );
        assert!(round_trip(&c, Request::PolicyImport { store: invalid })?["error"].is_string());
    }
    assert_no_policy_files(&f)?;
    Ok(())
}

#[test]
fn observe_and_baseline_allow_inspection_and_dry_run_only() -> Result<()> {
    for mode in ["observe", "baseline"] {
        let f = Fixture::new(&format!("policy-editor-{mode}"))?;
        let c = Controller::new(f.paths(), mode);
        let status = round_trip(&c, Request::PolicyStatus)?["result"].clone();
        assert_eq!(status["writable"], false);
        assert_eq!(status["persisted"], false);
        let plan = round_trip(
            &c,
            Request::PolicyPlan {
                id: "gaming".into(),
                draft: None,
                source: Some(PowerSource::Ac),
            },
        )?["result"]
            .clone();
        assert_eq!(plan["workload_id"], "gaming");
        assert_eq!(plan["executable"], false);
        let export = round_trip(
            &c,
            Request::PolicyExport {
                id: "gaming".into(),
            },
        )?["result"]
            .clone();
        assert!(export["workloads"]["gaming"].is_object());
        let users = round_trip(
            &c,
            Request::PolicyPresetUsers {
                domain: Domain::Cooling,
                id: "turbo_rust".into(),
            },
        )?["result"]
            .clone();
        assert_eq!(
            users["workloads"],
            serde_json::json!(["ai", "gaming", "render"])
        );
        let dry = round_trip(
            &c,
            Request::PolicyMigrate {
                legacy: Config::default(),
                apply: false,
            },
        )?["result"]
            .clone();
        assert_eq!(dry["dry_run"], true);
        assert_eq!(dry["saved"], false);
        for write in [
            Request::PolicySave {
                store: PolicyStore::default(),
                note: None,
            },
            Request::PolicyRestoreRevision { revision: 0 },
            Request::PolicyImport {
                store: PolicyStore::default(),
            },
            Request::PolicyMigrate {
                legacy: Config::default(),
                apply: true,
            },
        ] {
            assert!(round_trip(&c, write)?["error"].is_string());
        }
        assert_no_policy_files(&f)?;
    }
    Ok(())
}

#[test]
fn dry_run_and_stale_save_refusal() -> Result<()> {
    let f = Fixture::new("policy-editor-parity")?;
    let c = Controller::new(f.paths(), "managed");
    let mut store: PolicyStore =
        serde_json::from_value(c.handle(&Request::PolicyStatus)?["store"].clone())?;

    let mut unsaved_draft = store
        .workloads
        .get("compile")
        .cloned()
        .ok_or_else(|| Error::other("missing compile"))?;
    unsaved_draft.name = "Unsaved Preview".into();
    let draft_plan = round_trip(
        &c,
        Request::PolicyPlan {
            id: "compile".into(),
            draft: Some(unsaved_draft),
            source: Some(PowerSource::UsbC),
        },
    )?["result"]
        .clone();
    assert_eq!(draft_plan["snapshot"]["workload_name"], "Unsaved Preview");
    assert_no_policy_files(&f)?;

    store.permissions.allow_undervolt = true;
    store.permissions.allow_auto_undervolt = true;
    store.permissions.automatic_switching = true;
    let first = round_trip(
        &c,
        Request::PolicySave {
            store: store.clone(),
            note: Some("enable all opt-ins".into()),
        },
    )?["result"]
        .clone();
    assert_eq!(first["revision"], 1);
    assert_eq!(first["applied"], false);

    let stale = round_trip(
        &c,
        Request::PolicySave {
            store,
            note: Some("stale concurrent edit".into()),
        },
    )?;
    assert!(
        stale["error"]
            .as_str()
            .is_some_and(|e| e.contains("stale policy revision"))
    );

    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    Ok(())
}

#[test]
fn revoked_opt_ins_and_cli_gui_parity() -> Result<()> {
    let f = Fixture::new("policy-editor-revoked")?;
    let c = Controller::new(f.paths(), "managed");
    let mut store: PolicyStore =
        serde_json::from_value(c.handle(&Request::PolicyStatus)?["store"].clone())?;
    store.permissions.allow_undervolt = true;
    store.permissions.allow_auto_undervolt = true;
    store.permissions.automatic_switching = true;
    assert_eq!(
        round_trip(
            &c,
            Request::PolicySave {
                store: store.clone(),
                note: Some("enable all opt-ins".into()),
            },
        )?["result"]["revision"],
        1
    );
    store.revision = 1;
    store.permissions.allow_undervolt = false;
    store.permissions.allow_auto_undervolt = false;
    store.permissions.automatic_switching = false;
    let second = round_trip(
        &c,
        Request::PolicySave {
            store,
            note: Some("revoke all opt-ins".into()),
        },
    )?["result"]
        .clone();
    assert_eq!(second["revision"], 2);

    let restored =
        round_trip(&c, Request::PolicyRestoreRevision { revision: 1 })?["result"].clone();
    assert_eq!(restored["revision"], 3);
    assert_eq!(restored["permissions_clamped"], true);
    assert_eq!(restored["applied"], false);
    let after_restore = c.handle(&Request::PolicyStatus)?["store"].clone();
    assert_eq!(after_restore["permissions"]["allow_undervolt"], false);
    assert_eq!(after_restore["permissions"]["allow_auto_undervolt"], false);
    assert_eq!(after_restore["permissions"]["automatic_switching"], false);

    let mut imported_store = PolicyStore::default();
    imported_store.permissions.allow_undervolt = true;
    imported_store.permissions.automatic_switching = true;
    let imported = round_trip(
        &c,
        Request::PolicyImport {
            store: imported_store,
        },
    )?["result"]
        .clone();
    assert_eq!(imported["revision"], 4);
    assert_eq!(imported["applied"], false);
    let after_import = c.handle(&Request::PolicyStatus)?["store"].clone();
    assert_eq!(after_import["permissions"]["allow_undervolt"], false);
    assert_eq!(after_import["permissions"]["automatic_switching"], false);

    let cli_plan = c.handle(&Request::PolicyPlan {
        id: "gaming".into(),
        draft: None,
        source: Some(PowerSource::Ac),
    })?;
    let gui_plan = round_trip(
        &c,
        Request::PolicyPlan {
            id: "gaming".into(),
            draft: None,
            source: Some(PowerSource::Ac),
        },
    )?["result"]
        .clone();
    assert_eq!(cli_plan, gui_plan);
    assert_eq!(fs::read_to_string(f.threshold())?.trim(), "100");
    Ok(())
}
