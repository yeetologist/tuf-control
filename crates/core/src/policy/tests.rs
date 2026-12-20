use super::*;
use crate::{Config, Limits};

#[test]
fn migrate_v1_preserves_tuning_locks_permissions_and_keeps_null_gpu_preserved() {
    let mut legacy = Config {
        automatic: true,
        allow_co: true,
        restore_co: true,
        ..Config::default()
    };
    legacy.profiles.get_mut("compile").unwrap().cpu = Limits([30, 35, 45, 85, -15, 1]);
    legacy.profiles.get_mut("gaming").unwrap().gpu = Some("lact_gaming".to_owned());
    legacy.profiles.get_mut("gaming").unwrap().hz = Some(165);

    let report = migrate_legacy(&legacy).unwrap();
    assert!(report.store.valid());
    assert_eq!(report.source_version, 1);
    assert!(!report.store.permissions.automatic_switching);
    assert!(!report.store.permissions.allow_undervolt);
    assert!(!report.store.permissions.allow_auto_undervolt);
    assert!(report.warnings.len() >= 3);

    let compile = &report.store.workloads["compile"];
    assert_eq!(compile.base.gpu, GpuPolicy::Preserve);
    assert_eq!(compile.base.display_hz, Control::Preserve);
    let CpuPolicy::Inline(cpu) = compile.base.cpu else {
        panic!("expected inline CPU settings");
    };
    assert_eq!(cpu.sustained_power_w, 30);
    assert_eq!(cpu.slow_ppt_w, 35);
    assert_eq!(cpu.fast_ppt_w, 45);
    assert_eq!(cpu.curve_optimizer_steps, -15);
    assert!(cpu.boost);

    let gaming = &report.store.workloads["gaming"];
    assert_eq!(gaming.base.gpu, GpuPolicy::Preset("lact_gaming".to_owned()));
    assert_eq!(gaming.base.display_hz, Control::Set(165));
    assert_eq!(
        report
            .store
            .presets
            .gpu
            .get("lact_gaming")
            .map(String::as_str),
        Some("lact_gaming")
    );
}

#[test]
fn variants_inherit_shallowly_and_clamp_locked_undervolts() {
    let mut store = PolicyStore::default();
    store.presets.cpu.insert(
        "battery_quiet".to_owned(),
        CpuSettings {
            sustained_power_w: 12,
            slow_ppt_w: 15,
            fast_ppt_w: 15,
            temperature_limit_c: 75,
            curve_optimizer_steps: -10,
            boost: false,
            epp: Epp::Platform,
        },
    );
    let gaming = store.workloads.get_mut("gaming").unwrap();
    gaming.base.display_hz = Control::Set(165);
    gaming.variants.insert(
        PowerSource::Battery,
        Layer {
            dynamic_boost_trial: None,
            platform: Control::Set(PlatformProfile::Quiet),
            cpu: CpuPolicy::Preset("battery_quiet".to_owned()),
            cooling: CoolingPolicy::Factory,
            gpu: GpuPolicy::Stock,
            display_hz: Control::Set(60),
        },
    );
    assert!(store.valid());

    let ac = store
        .resolve_workload("gaming", &store.workloads["gaming"], PowerSource::Ac, false)
        .unwrap();
    assert_eq!(ac.display_hz, Resolved::Set(165));
    assert_eq!(ac.gpu, Resolved::Preserve);
    assert_eq!(ac.carryover_warnings.len(), 1);

    let bat = store
        .resolve_workload(
            "gaming",
            &store.workloads["gaming"],
            PowerSource::Battery,
            false,
        )
        .unwrap();
    assert_eq!(bat.platform, Resolved::Set(PlatformProfile::Quiet));
    assert_eq!(bat.display_hz, Resolved::Set(60));
    assert_eq!(bat.gpu, Resolved::Stock);
    assert_eq!(bat.carryover_warnings, Vec::<String>::new());
    let Resolved::Set(cpu) = bat.cpu else {
        panic!("expected resolved CPU");
    };
    assert_eq!(cpu.curve_optimizer_steps, 0);
    assert_eq!(cpu.epp, Epp::Power);
    assert_eq!(bat.warnings.len(), 1);
}

#[test]
fn preset_edits_do_not_mutate_frozen_snapshot_and_are_flagged_outdated() {
    let mut store = PolicyStore::default();
    let users = store.shared_preset_users(Domain::Cooling, "turbo_rust");
    assert_eq!(users, vec!["ai", "gaming", "render"]);

    let frozen = store
        .resolve_workload("gaming", &store.workloads["gaming"], PowerSource::Ac, false)
        .unwrap();
    assert!(!frozen.outdated(&store, false));

    store
        .presets
        .cooling
        .get_mut("turbo_rust")
        .unwrap()
        .cpu
        .duty_percent[0] = 10;
    assert!(frozen.outdated(&store, false));
    let ResolvedCooling::Custom { curves, .. } = frozen.cooling else {
        panic!("expected custom cooling");
    };
    assert_eq!(curves.cpu.duty_percent[0], 2);

    let export = store.export_workload("gaming").unwrap();
    assert!(export.presets.cooling.contains_key("turbo_rust"));
    assert_eq!(export.workloads.len(), 1);
}

#[test]
fn planner_orders_domains_enforces_cooling_prerequisite_and_blocks_unowned_required_steps() {
    let mut store = PolicyStore::default();
    let render = store.workloads.get_mut("render").unwrap();
    render.required = vec![Domain::Cpu];
    render.base.display_hz = Control::Set(165);

    let unowned = store
        .plan_workload(
            "render",
            None,
            PowerSource::Ac,
            false,
            Capabilities::default(),
        )
        .unwrap();
    assert!(!unowned.executable);
    assert!(unowned.snapshot.required.contains(&Domain::Cooling));
    let domains: Vec<&str> = unowned.steps.iter().map(|s| s.domain.as_str()).collect();
    assert_eq!(
        domains,
        vec![
            "preflight",
            "snapshot",
            "platform",
            "cooling",
            "cpu",
            "gpu",
            "display",
            "verify"
        ]
    );
    assert!(unowned.blockers.iter().any(|b| b.starts_with("cooling:")));
    assert!(
        unowned
            .optional_unavailable
            .iter()
            .any(|b| b.starts_with("display:"))
    );

    let owned_core = Capabilities {
        supported_hardware: true,
        platform: Access::Owned,
        cooling: Access::Owned,
        cpu: Access::Owned,
        gpu: Access::Unmanaged,
        display: Access::Unavailable,
    };
    let ready = store
        .plan_workload("render", None, PowerSource::Ac, false, owned_core)
        .unwrap();
    assert!(ready.executable);
    assert_eq!(ready.blockers, Vec::<String>::new());
    assert!(
        ready
            .optional_unavailable
            .iter()
            .any(|b| b.starts_with("display:"))
    );
}

#[test]
fn sanitize_import_always_locks_permissions_and_resets_revision() {
    let incoming = PolicyStore {
        revision: 42,
        permissions: Permissions {
            allow_undervolt: true,
            allow_auto_undervolt: true,
            automatic_switching: true,
        },
        ..PolicyStore::default()
    };
    let report = sanitize_import(incoming).unwrap();
    assert_eq!(report.store.revision, 0);
    assert_eq!(report.store.permissions, Permissions::default());
    assert_eq!(report.warnings.len(), 2);
}

#[test]
fn preserve_and_unmanaged_cannot_satisfy_cooling_prerequisites() {
    let mut store = PolicyStore::default();
    let owned = Capabilities {
        supported_hardware: true,
        platform: Access::Owned,
        cooling: Access::Owned,
        cpu: Access::Owned,
        ..Capabilities::default()
    };
    for cooling in [CoolingPolicy::Preserve, CoolingPolicy::Unmanaged] {
        store.workloads.get_mut("render").unwrap().base.cooling = cooling;
        let plan = store
            .plan_workload("render", None, PowerSource::Ac, false, owned)
            .unwrap();
        assert!(!plan.executable);
        assert!(plan.blockers.iter().any(|b| b.starts_with("cooling:")));
    }
}

#[test]
fn powerd_is_manual_opt_in_and_variants_can_decline() {
    let mut store = PolicyStore::default();
    let resolve = |s: &PolicyStore, source| {
        s.resolve_workload("balanced", &s.workloads["balanced"], source, false)
            .unwrap()
    };
    let old = resolve(&store, PowerSource::Ac);
    assert!(!old.dynamic_boost_trial);
    store
        .workloads
        .get_mut("balanced")
        .unwrap()
        .base
        .dynamic_boost_trial = Some(true);
    assert!(old.outdated(&store, false));
    assert!(crate::powerd::eligible(&resolve(&store, PowerSource::Ac)));
    assert!(!crate::powerd::eligible(&resolve(
        &store,
        PowerSource::Battery
    )));
    let caps = Capabilities {
        supported_hardware: true,
        platform: Access::Owned,
        cooling: Access::Owned,
        cpu: Access::Owned,
        gpu: Access::Owned,
        display: Access::Owned,
    };
    for automatic in [true, false] {
        let plan = store
            .plan_workload("balanced", None, PowerSource::Ac, automatic, caps)
            .unwrap();
        assert!(
            !plan.executable
                && plan
                    .blockers
                    .iter()
                    .any(|b| b.starts_with("dynamic_boost:"))
        );
    }
    let w = store.workloads.get_mut("balanced").unwrap();
    w.variants
        .entry(PowerSource::Ac)
        .or_default()
        .dynamic_boost_trial = Some(false);
    assert!(!resolve(&store, PowerSource::Ac).dynamic_boost_trial);
    let w = store.workloads.get_mut("balanced").unwrap();
    w.variants.clear();
    w.base.gpu = GpuPolicy::Stock;
    assert!(!crate::powerd::eligible(&resolve(&store, PowerSource::Ac)));
}
