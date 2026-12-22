use super::*;
use crate::policy::{Control, CpuPolicy, CpuSettings, Layer, Resolved};
use serde_json::json;

fn scenario() -> Scenario {
    serde_json::from_value(
        json!({"source":"ac","automatic":true,"running":["app"],"focused":"app","rules":[
            {"id":"third","priority":10,"workload":"gaming","when":{"running":"app"}},
            {"id":"first","priority":30,"workload":"render","when":{"focused":"app"}},
            {"id":"second","priority":30,"workload":"compile","when":{"source":"ac"}}
        ]}),
    )
    .unwrap()
}

#[test]
fn deterministic_ties_and_no_implicit_merge() {
    let store = PolicyStore::default();
    let mut s = scenario();
    let result = s.simulate(&store).unwrap();
    assert_eq!(
        result
            .matches
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["first", "second", "third"]
    );
    assert_eq!(
        result.decision,
        Decision::Rule {
            rule: "first".into(),
            workload: "render".into()
        }
    );
    assert_eq!(
        result.snapshot.unwrap(),
        store
            .resolve_workload("render", &store.workloads["render"], PowerSource::Ac, true)
            .unwrap()
    );
    s.focused = None;
    assert_eq!(
        s.simulate(&store).unwrap().decision.workload(),
        Some("compile")
    );
    s.source = PowerSource::Battery;
    assert_eq!(
        s.simulate(&store).unwrap().decision.workload(),
        Some("gaming")
    );
    s.running = None;
    assert_eq!(
        s.simulate(&store).unwrap().decision.workload(),
        Some("silent")
    );
}

#[test]
fn override_expiry_and_protective_precedence() {
    let mut s = scenario();
    let store = PolicyStore::default();
    s.manual = Some(Manual {
        workload: "silent".into(),
        lifetime: Lifetime::UntilMs(20),
    });
    s.command = Some("compile".into());
    s.restrictions.exclusive = true;
    s.restrictions.recovery = true;
    s.now_ms = 10;
    let result = s.simulate(&store).unwrap();
    assert_eq!(result.decision, Decision::Recovery);
    assert!(result.snapshot.is_none());
    s.restrictions.recovery = false;
    assert_eq!(s.simulate(&store).unwrap().decision, Decision::Exclusive);
    s.restrictions.exclusive = false;
    s.now_ms = 19;
    assert_eq!(
        s.simulate(&store).unwrap().decision.workload(),
        Some("silent")
    );
    s.now_ms = 20;
    let expired = s.simulate(&store).unwrap();
    assert!(expired.manual_expired);
    assert_eq!(
        expired.decision,
        Decision::Command {
            workload: "compile".into()
        }
    );
    s.command = None;
    s.paused = true;
    s.now_ms = 21;
    assert_eq!(s.simulate(&store).unwrap().decision, Decision::Paused);
    s.paused = false;
    s.automatic = false;
    assert_eq!(s.simulate(&store).unwrap().decision, Decision::Disabled);
}

#[test]
fn pins_recompute_variants_and_source_scoped_requests_expire() {
    let mut store = PolicyStore::default();
    store.permissions.allow_undervolt = true;
    store.workloads.get_mut("gaming").unwrap().variants.insert(
        PowerSource::Battery,
        Layer {
            display_hz: Control::Set(60),
            cpu: CpuPolicy::Inline(CpuSettings {
                curve_optimizer_steps: -15,
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    let mut s = scenario();
    s.manual = Some(Manual {
        workload: "gaming".into(),
        lifetime: Lifetime::Pinned,
    });
    let ac = s.simulate(&store).unwrap().snapshot.unwrap();
    s.source = PowerSource::Battery;
    let battery = s.simulate(&store).unwrap().snapshot.unwrap();
    assert_eq!(ac.workload_id, battery.workload_id);
    assert_ne!(ac.display_hz, battery.display_hz);
    assert_eq!(battery.display_hz, Resolved::Set(60));
    assert!(matches!(battery.cpu,Resolved::Set(cpu) if cpu.curve_optimizer_steps==0));
    s.manual.as_mut().unwrap().lifetime = Lifetime::UntilSourceChange(PowerSource::Ac);
    let expired = s.simulate(&store).unwrap();
    assert!(expired.manual_expired);
    assert_eq!(expired.decision.workload(), Some("render"));
}

#[test]
fn unavailable_input_never_satisfies_a_condition() {
    let store = PolicyStore::default();
    let mut s = scenario();
    s.rules.truncate(1);
    s.rules[0].when.battery_above = Some(20);
    for (level, count) in [(None, 0), (Some(20), 0), (Some(21), 1)] {
        s.battery_percent = level;
        assert_eq!(s.simulate(&store).unwrap().matches.len(), count);
    }
    s.battery_percent = Some(101);
    assert!(s.simulate(&store).is_err());
    s.battery_percent = Some(30);
    s.rules[0].when = Conditions::default();
    assert!(s.simulate(&store).is_err());
}

#[test]
fn disabled_by_default_and_missing_defaults_do_not_select_a_workload() {
    let mut store = PolicyStore::default();
    let mut s: Scenario = serde_json::from_value(json!({"source":"usb_c"})).unwrap();
    assert_eq!(s.simulate(&store).unwrap().decision, Decision::Disabled);
    s.automatic = true;
    store.source_defaults.clear();
    assert_eq!(s.simulate(&store).unwrap().decision, Decision::NoDefault);
    s.command = Some("compile".into());
    s.paused = true;
    assert_eq!(
        s.simulate(&store).unwrap().decision.workload(),
        Some("compile")
    );
    s.command = None;
    assert_eq!(s.simulate(&store).unwrap().decision, Decision::Paused);
}

#[test]
fn invalid_inputs_fail_even_when_a_higher_priority_request_would_win() {
    let store = PolicyStore::default();
    let mut s = scenario();
    s.restrictions.recovery = true;
    s.rules[1].id = s.rules[0].id.clone();
    assert!(s.simulate(&store).is_err());
    s.rules.clear();
    s.running = Some(vec![]);
    assert!(s.simulate(&store).is_err());
    s.focused = None;
    s.command = Some("not-a-workload".into());
    assert!(s.simulate(&store).is_err());
    s.command = None;
    s.running = Some(vec!["x".into(); 129]);
    assert!(s.simulate(&store).is_err());
}

#[test]
fn session_drops_source_override_even_if_ac_returns_before_next_query() {
    let store = PolicyStore::default();
    let mut session = Session::default();
    for next in [Some(PowerSource::Battery), None] {
        session
            .update(
                &Action::Select {
                    workload: "gaming".into(),
                },
                &store,
                PowerSource::Ac,
                0,
            )
            .unwrap();
        session.observe(next, 1);
        session.observe(Some(PowerSource::Ac), 2);
        let report = session
            .explain(
                &store,
                PowerSource::Ac,
                2,
                None,
                Restrictions::default(),
                Evidence::default(),
            )
            .unwrap();
        assert_eq!(report.decision, Decision::Disabled);
        assert!(report.manual_lifetime.is_none());
    }
}

#[test]
fn session_expiry_includes_sleep_and_keeps_pause_separate() {
    let store = PolicyStore::default();
    let mut session = Session::default();
    let source = PowerSource::Ac;
    session
        .update(&Action::Pause {}, &store, source, 4)
        .unwrap();
    for minutes in [1, 0, 1441] {
        let result = session.update(
            &Action::Timed {
                workload: "render".into(),
                minutes,
            },
            &store,
            source,
            4,
        );
        assert_eq!(result.is_ok(), minutes == 1);
    }
    let at = |now_ms| {
        session
            .explain(
                &store,
                source,
                now_ms,
                None,
                Restrictions::default(),
                Evidence::default(),
            )
            .unwrap()
            .decision
    };
    assert_eq!(at(60_003).workload(), Some("render"));
    assert_eq!(at(60_004), Decision::Paused);
    session.observe(Some(source), 100_000);
    session
        .update(&Action::Resume {}, &store, source, 100_000)
        .unwrap();
    assert!(!session.paused());
}

#[test]
fn stored_rules_are_validated_even_if_disabled_and_import_cannot_enable_them() {
    let mut store = PolicyStore {
        rules: scenario().rules,
        ..PolicyStore::default()
    };
    store.permissions.automatic_switching = true;
    let imported = crate::policy::sanitize_import(store.clone()).unwrap().store;
    assert_eq!(imported.rules, store.rules);
    assert!(!imported.permissions.automatic_switching);
    store.rules[0].id = store.rules[1].id.clone();
    assert!(!store.valid());
    store.rules = imported.rules;
    store.workloads.remove("compile");
    assert!(!store.valid());
}

fn timeline(events: &serde_json::Value) -> Result<Vec<Step>, String> {
    let replay: Replay =
        serde_json::from_value(json!({"version":1,"automatic":true,"events":events})).unwrap();
    replay.resolve(PolicyStore::default())
}

#[test]
fn replay_releases_overrides_and_commands_against_current_supply() {
    let steps = timeline(&json!([
        {"source":"ac","at_ms":10,"change":{"action":"select","workload":"gaming"}},
        {"source":"battery","at_ms":20},
        {"source":"ac","at_ms":30,"command":{"start":"compile"}},
        {"source":"ac","at_ms":30,"change":{"action":"timed","workload":"gaming","minutes":1}},
        {"source":"battery","at_ms":60029},
        {"source":"battery","at_ms":60030},
        {"source":"battery","at_ms":60030,"command":"exited"}
    ]))
    .unwrap();
    assert_eq!(
        steps
            .iter()
            .filter_map(|s| s.result.decision.workload())
            .collect::<Vec<_>>(),
        [
            "gaming", "silent", "compile", "gaming", "gaming", "compile", "silent"
        ]
    );
    assert_eq!(
        steps[5].result.snapshot.as_ref().unwrap().source,
        PowerSource::Battery
    );
    assert!(steps[6].command.is_none());
}

#[test]
fn replay_never_accepts_partial_or_blocked_command_history() {
    let first = json!({"source":"ac","at_ms":1,"command":{"start":"compile"}});
    for events in [
        json!([]),
        json!(vec![first.clone(); 129]),
        json!([first, first]),
        json!([first,{"source":"ac","at_ms":0}]),
        json!([{"source":"ac","at_ms":1,"command":"failed"}]),
        json!([{"source":"ac","at_ms":1,"restrictions":{"recovery":true},"command":{"start":"compile"}}]),
        json!([{"source":"ac","at_ms":1,"change":{"action":"pin","workload":"gaming"}},first]),
        json!([{"source":"ac","at_ms":1,"change":{"action":"pause"},"command":{"start":"compile"}}]),
    ] {
        assert!(timeline(&events).is_err());
    }
}

#[test]
fn external_power_requires_fresh_confirmation_but_loss_is_immediate() {
    let steps = timeline(&json!([
        {"source":"battery","at_ms":0},
        {"source":"ac","at_ms":100},
        {"source":"battery","at_ms":200},
        {"source":"usb_c","at_ms":300},
        {"source":"ac","at_ms":4200},
        {"source":"ac","at_ms":8199},
        {"source":"ac","at_ms":8200},
        {"source":"usb_c","at_ms":8300,"restrictions":{"recovery":true}},
        {"source":"battery","at_ms":8400}
    ]))
    .unwrap();
    for i in [1, 3, 4, 5] {
        let result = &steps[i].result;
        assert_eq!(result.decision, Decision::ConfirmingSource);
        assert!(result.snapshot.is_none() && result.variant.is_none());
    }
    assert_eq!(steps[6].result.decision.workload(), Some("balanced"));
    assert_eq!(steps[7].result.decision, Decision::Recovery);
    for i in [0, 2, 8] {
        assert_eq!(steps[i].result.decision.workload(), Some("silent"));
    }
}

#[test]
fn manual_activation_never_skips_other_domains_or_the_ac_variant() {
    use crate::policy::{Domain, GpuPolicy};
    let before = serde_json::from_value(json!({"profile":"balanced",
        "cpu":{"enabled":false,"temp_c":vec![0;8],"pwm":vec![0;8]},
        "gpu":{"enabled":false,"temp_c":vec![0;8],"pwm":vec![0;8]}}))
    .unwrap();
    let mut store = PolicyStore {
        revision: 1,
        ..PolicyStore::default()
    };
    let mut s = scenario();
    s.manual = Some(Manual {
        workload: "gaming".into(),
        lifetime: Lifetime::UntilSourceChange(PowerSource::Ac),
    });
    assert!(s.simulate(&store).unwrap().activation(before).is_none());
    let w = store.workloads.get_mut("gaming").unwrap();
    w.base.cpu = CpuPolicy::Unmanaged;
    w.base.gpu = GpuPolicy::Unmanaged;
    w.base.display_hz = Control::Unmanaged;
    w.required = vec![Domain::Platform, Domain::Cooling];
    assert!(
        s.simulate(&store)
            .unwrap()
            .activation(before)
            .unwrap()
            .target
            .curves
            .is_some()
    );
    for variant in [
        json!({"gpu":{"mode":"stock"}}),
        json!({"cpu":{"mode":"preserve"}}),
        json!({"display_hz":{"mode":"set","value":165}}),
        json!({"dynamic_boost_trial":true}),
        json!({"platform":{"mode":"stock"}}),
        json!({"cooling":{"mode":"unmanaged"}}),
    ] {
        let mut candidate = store.clone();
        candidate
            .workloads
            .get_mut("gaming")
            .unwrap()
            .variants
            .insert(PowerSource::Ac, serde_json::from_value(variant).unwrap());
        assert!(s.simulate(&candidate).unwrap().activation(before).is_none());
    }
    store
        .workloads
        .get_mut("gaming")
        .unwrap()
        .required
        .push(Domain::Cpu);
    assert!(s.simulate(&store).unwrap().activation(before).is_none());
}

#[test]
fn wake_breaks_supply_continuity_not_pins_pause_or_deadlines() {
    let steps = timeline(&json!([
        {"source":"ac","at_ms":0,"change":{"action":"select","workload":"gaming"}},
        {"source":"ac","at_ms":50000,"wake":true},
        {"source":"ac","at_ms":53999},
        {"source":"ac","at_ms":54000},
        {"source":"ac","at_ms":54001,"change":{"action":"pin","workload":"gaming"}},
        {"source":"battery","at_ms":55000,"wake":true},
        {"source":"battery","at_ms":55001,"change":{"action":"timed","workload":"compile","minutes":1}},
        {"source":"ac","at_ms":115_000,"wake":true},
        {"source":"battery","at_ms":115_001,"wake":true},
        {"source":"ac","at_ms":115_002,"change":{"action":"pause"}},
        {"source":"ac","at_ms":120_000,"wake":true},
        {"source":"ac","at_ms":120_001,"wake":true,"restrictions":{"recovery":true}},
        {"source":"ac","at_ms":120_002,"change":{"action":"resume"}}
    ]))
    .unwrap();
    assert!(steps[1].result.manual_lifetime.is_none());
    for i in [1, 2, 12] {
        assert_eq!(steps[i].result.decision, Decision::ConfirmingSource);
    }
    assert_eq!(steps[3].result.decision.workload(), Some("balanced"));
    assert_eq!(steps[5].result.decision.workload(), Some("gaming"));
    assert_eq!(
        steps[5].result.snapshot.as_ref().unwrap().source,
        PowerSource::Battery
    );
    assert_eq!(steps[7].result.decision.workload(), Some("compile"));
    assert_eq!(steps[8].result.decision.workload(), Some("silent"));
    assert_eq!(steps[10].result.decision, Decision::Paused);
    assert_eq!(steps[11].result.decision, Decision::Recovery);
}
