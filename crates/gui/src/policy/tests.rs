use super::state::{PlanPreview, State, format_plan, format_write_receipt};
use serde_json::json;
use tuf_core::{
    Config,
    policy::{
        Capabilities, Control, CoolingPolicy, CpuPolicy, CpuSettings, Domain, GpuPolicy,
        PlatformProfile, PolicyStore, PowerSource,
    },
};
use tuf_protocol::Request;

fn status_payload(
    store: &PolicyStore,
    persisted: bool,
    writable: bool,
    history_count: usize,
) -> serde_json::Value {
    json!({
        "store": store,
        "persisted": persisted,
        "writable": writable,
        "history_count": history_count,
    })
}

#[test]
fn read_only_observe_allows_inspection_and_dry_run_but_refuses_writes() {
    let mut state = State::default();
    let store = PolicyStore::default();
    assert!(
        state
            .apply_status(&status_payload(&store, false, false, 0), false)
            .is_ok()
    );
    assert!(
        state
            .apply_history(&json!({"current_revision": 0, "entries": []}))
            .is_ok()
    );
    assert!(state.plan_request(true).is_ok());
    assert!(state.plan_request(false).is_ok());
    assert!(state.save_request(false, &json!({}), None).is_err());
    assert!(state.restore_request(false, 0).is_err());
    assert!(state.import_request(false).is_err());
    assert!(state.migrate_apply_request(false).is_err());
}

#[test]
fn malformed_drafts_and_json_are_rejected_before_requests() {
    let mut state = State::default();
    let store = PolicyStore::default();
    assert!(
        state
            .apply_status(&status_payload(&store, true, true, 0), false)
            .is_ok()
    );
    if let Some(draft) = state.draft.as_mut() {
        draft.permissions.allow_undervolt = false;
        draft.permissions.allow_auto_undervolt = true;
    }
    assert!(state.validation_error().is_some());
    assert!(state.save_request(true, &json!({}), None).is_err());

    state.discard_draft();
    assert!(state.validation_error().is_none());
    if let Some(wl) = state
        .draft
        .as_mut()
        .and_then(|s| s.workloads.get_mut(&state.selected))
    {
        wl.base.cpu = CpuPolicy::Inline(CpuSettings {
            sustained_power_w: 45,
            slow_ppt_w: 20,
            fast_ppt_w: 15,
            ..CpuSettings::default()
        });
    }
    assert!(state.validation_error().is_some());
    assert!(state.plan_request(true).is_err());
    assert!(state.save_request(true, &json!({}), None).is_err());
    assert!(state.stage_import_json("{not json").is_err());
    assert!(State::parse_legacy_json("{not json").is_err());
}

#[test]
fn stale_revision_detection_refuses_save_and_preserves_draft() {
    let mut state = State::default();
    let store = PolicyStore::default();
    assert!(
        state
            .apply_status(&status_payload(&store, true, true, 1), false)
            .is_ok()
    );
    state.cycle_platform();
    assert!(state.is_dirty());
    let advanced = json!({"automation": {"revision": 1}});
    assert!(state.is_stale(&advanced));
    assert!(state.save_request(true, &advanced, None).is_err());
    assert!(state.is_dirty());
    let matching = json!({"automation": {"revision": 0}});
    assert!(!state.is_stale(&matching));
    assert!(matches!(
        state.save_request(true, &matching, Some("edit".to_owned())),
        Ok(Request::PolicySave { store: saved, .. }) if saved.revision == 0
    ));
}

#[test]
fn revoked_opt_ins_stay_locked_in_permissions_import_and_restore_receipts() {
    let mut state = State::default();
    let mut store = PolicyStore::default();
    store.permissions.allow_undervolt = true;
    store.permissions.allow_auto_undervolt = true;
    store.permissions.automatic_switching = true;
    assert!(
        state
            .apply_status(&status_payload(&store, true, true, 1), false)
            .is_ok()
    );
    state.toggle_allow_undervolt();
    assert_eq!(
        state.draft.as_ref().map(|s| s.permissions.allow_undervolt),
        Some(false)
    );
    assert_eq!(
        state
            .draft
            .as_ref()
            .map(|s| s.permissions.allow_auto_undervolt),
        Some(false)
    );
    let raw = serde_json::to_string(&store).unwrap_or_default();
    assert!(state.stage_import_json(&raw).is_ok());
    assert!(
        state
            .import_candidate
            .as_ref()
            .is_some_and(|c| c.warnings.len() >= 2)
    );
    let receipt = format_write_receipt(&json!({
        "revision": 3,
        "restored_from": 1,
        "saved": true,
        "applied": false,
        "permissions_clamped": true
    }));
    assert!(receipt.contains("Revoked permissions remained locked"));
    assert!(receipt.contains("hardware unchanged"));
}

#[test]
fn draft_edits_maintain_cpu_bounds_variants_and_delete_guards() {
    let mut state = State::default();
    let store = PolicyStore::default();
    assert!(
        state
            .apply_status(&status_payload(&store, false, true, 0), false)
            .is_ok()
    );
    assert!(state.delete_selected().is_err());
    let dup = state.duplicate_selected();
    assert!(dup.is_ok());
    state.toggle_variant(PowerSource::Battery);
    assert_eq!(state.layer, Some(PowerSource::Battery));
    state.cycle_platform();
    state.cycle_cpu_mode();
    state.edit_cpu_power(0, 30);
    state.edit_cpu_temp(20);
    state.edit_cpu_co(-12);
    state.toggle_cpu_boost();
    state.cycle_cpu_epp();
    state.cycle_cooling();
    state.cycle_gpu();
    state.cycle_display_hz();
    assert!(state.validation_error().is_none());
    let layer = state.active_layer();
    assert!(layer.is_some());
    if let Some(l) = layer {
        assert_eq!(l.platform, Control::Set(PlatformProfile::Quiet));
        assert!(matches!(l.cooling, CoolingPolicy::Factory));
        assert!(matches!(l.gpu, GpuPolicy::Preserve));
    }
    assert!(state.delete_selected().is_ok());
}

#[test]
fn dry_run_migration_and_plan_formatting_match_cli_semantics() {
    let mut state = State::default();
    let store = PolicyStore::default();
    assert!(
        state
            .apply_status(&status_payload(&store, false, true, 0), false)
            .is_ok()
    );
    let legacy = Config {
        automatic: true,
        allow_co: true,
        ..Config::default()
    };
    let report = tuf_core::policy::migrate_legacy(&legacy);
    assert!(report.is_ok());
    if let Ok(report) = report {
        let dry_resp = json!({
            "dry_run": true,
            "saved": false,
            "applied": false,
            "report": report,
        });
        assert!(state.apply_migrate_dry_run(legacy, &dry_resp).is_ok());
        assert!(matches!(
            state.migrate_apply_request(true),
            Ok(Request::PolicyMigrate { apply: true, .. })
        ));
    }
    let plan = store.plan_workload(
        "gaming",
        None,
        PowerSource::Ac,
        false,
        Capabilities::default(),
    );
    assert!(plan.is_ok());
    if let Ok(plan) = plan {
        let lines = format_plan(&PlanPreview {
            from_draft: true,
            plan,
        });
        assert!(
            lines
                .first()
                .is_some_and(|l| l.contains("Plan: gaming (ac)"))
        );
        assert!(lines.first().is_some_and(|l| l.contains("Executable: no")));
        assert!(lines.first().is_some_and(|l| l.contains("unsaved draft")));
    }
    assert!(
        state
            .apply_preset_users(&json!({
                "domain": Domain::Cooling,
                "id": "turbo_rust",
                "workloads": ["ai", "gaming", "render"]
            }))
            .is_ok()
    );
    assert_eq!(
        state.preset_users.as_ref().map(|u| u.workloads.len()),
        Some(3)
    );
}
