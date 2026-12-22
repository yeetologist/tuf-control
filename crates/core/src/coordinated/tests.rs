use super::*;
use crate::{
    automation::{Lifetime, Manual, Restrictions, Rule, Scenario},
    cooling::FanState,
    policy::{
        Control, CoolingPolicy, CoolingPreset, CpuPolicy, Epp, GpuPolicy, Layer, PlatformProfile,
        Workload,
    },
};

fn base_store() -> PolicyStore {
    let mut store = PolicyStore {
        revision: 3,
        ..PolicyStore::default()
    };
    for workload in store.workloads.values_mut() {
        workload.base.gpu = GpuPolicy::Unmanaged;
        workload.base.display_hz = Control::Unmanaged;
        for variant in workload.variants.values_mut() {
            variant.gpu = GpuPolicy::Unmanaged;
            variant.display_hz = Control::Unmanaged;
        }
    }
    store
}

fn cooling_baseline() -> cooling::State {
    let fan = FanState {
        enabled: false,
        temp_c: [20, 56, 64, 70, 75, 80, 85, 88],
        pwm: [5, 33, 90, 120, 156, 181, 214, 255],
    };
    cooling::State {
        profile: PlatformProfile::Quiet,
        cpu: fan,
        gpu: fan,
    }
}

fn cpu_baseline(boost: bool, stapm: u16, slow: u16, fast: u16, tctl: u8) -> cpu::Snapshot {
    let policy = cpu::Policy {
        driver: "amd-pstate-epp".into(),
        governor: "powersave".into(),
        epp: "power".into(),
        available: vec![
            "power".into(),
            "balance_power".into(),
            "balance_performance".into(),
            "performance".into(),
        ],
        boost,
    };
    cpu::Snapshot {
        frequency: cpu::Frequency {
            boost,
            policies: vec![policy; 2],
        },
        limits: cpu::Limits {
            stapm_w: stapm,
            slow_ppt_w: slow,
            fast_ppt_w: fast,
            tctl_c: tctl,
        },
    }
}

fn manual_ac_scenario(workload: &str) -> Scenario {
    Scenario {
        now_ms: 1000,
        source: PowerSource::Ac,
        automatic: false,
        paused: false,
        restrictions: Restrictions::default(),
        battery_percent: Some(80),
        running: None,
        focused: None,
        manual: Some(Manual {
            workload: workload.into(),
            lifetime: Lifetime::UntilSourceChange(PowerSource::Ac),
        }),
        command: None,
        rules: Vec::new(),
    }
}

#[test]
fn saved_manual_ac_workload_resolves_and_keeps_legacy_activation_refused() {
    let store = base_store();
    let sim = manual_ac_scenario("compile").simulate(&store).unwrap();
    let cooling = cooling_baseline();
    let cpu = cpu_baseline(false, 15, 15, 20, 80);

    assert!(sim.activation(cooling).is_err());

    let proposal = Proposal::from_simulation(&sim, cooling, &cpu).unwrap();
    assert_eq!(proposal.workload, "compile");
    assert_eq!(proposal.revision, 3);
    assert_eq!(proposal.source, PowerSource::Ac);
    assert_eq!(proposal.cooling_desired.profile, PlatformProfile::Balanced);
    assert!(proposal.increases_cpu_demand);
    assert_eq!(proposal.cpu_settings.curve_optimizer_steps, 0);
    assert!(!proposal.stale(&store));

    let mut bumped = store;
    bumped.revision = 4;
    assert!(proposal.stale(&bumped));
}

#[test]
fn non_manual_timed_pinned_and_non_ac_selections_are_refused() {
    let store = base_store();
    let cooling = cooling_baseline();
    let cpu = cpu_baseline(false, 20, 20, 25, 80);

    let mut pinned = manual_ac_scenario("compile");
    pinned.manual.as_mut().unwrap().lifetime = Lifetime::Pinned;
    assert_eq!(
        Proposal::from_simulation(&pinned.simulate(&store).unwrap(), cooling, &cpu),
        Err(Error::PinnedPreviewOnly)
    );

    let mut timed = manual_ac_scenario("compile");
    timed.manual.as_mut().unwrap().lifetime = Lifetime::UntilMs(5000);
    assert_eq!(
        Proposal::from_simulation(&timed.simulate(&store).unwrap(), cooling, &cpu),
        Err(Error::TimedPreviewOnly)
    );

    let mut auto_rule = manual_ac_scenario("compile");
    auto_rule.manual = None;
    auto_rule.automatic = true;
    auto_rule.rules.push(Rule {
        id: "r1".into(),
        priority: 10,
        workload: "compile".into(),
        when: crate::automation::Conditions {
            source: Some(PowerSource::Ac),
            ..Default::default()
        },
    });
    assert_eq!(
        Proposal::from_simulation(&auto_rule.simulate(&store).unwrap(), cooling, &cpu),
        Err(Error::NotManualSelection)
    );

    let mut on_battery = manual_ac_scenario("compile");
    on_battery.source = PowerSource::Battery;
    on_battery.manual.as_mut().unwrap().lifetime =
        Lifetime::UntilSourceChange(PowerSource::Battery);
    assert_eq!(
        Proposal::from_simulation(&on_battery.simulate(&store).unwrap(), cooling, &cpu),
        Err(Error::NonAcSource(PowerSource::Battery))
    );

    let mut unsaved = store;
    unsaved.revision = 0;
    assert_eq!(
        Proposal::from_simulation(
            &manual_ac_scenario("compile").simulate(&unsaved).unwrap(),
            cooling,
            &cpu
        ),
        Err(Error::StaleOrUnsavedSelection)
    );
}

#[test]
fn missing_cooling_and_negative_co_are_refused() {
    let cooling = cooling_baseline();
    let cpu = cpu_baseline(false, 20, 20, 25, 80);

    let mut no_cooling = base_store();
    no_cooling
        .workloads
        .get_mut("compile")
        .unwrap()
        .base
        .cooling = CoolingPolicy::Preserve;
    assert_eq!(
        Proposal::from_simulation(
            &manual_ac_scenario("compile").simulate(&no_cooling).unwrap(),
            cooling,
            &cpu
        ),
        Err(Error::MissingExplicitCooling)
    );

    let mut neg_co = base_store();
    neg_co.permissions.allow_undervolt = true;
    neg_co.permissions.allow_auto_undervolt = true;
    neg_co.workloads.get_mut("compile").unwrap().base.cpu = CpuPolicy::Inline(CpuSettings {
        curve_optimizer_steps: -5,
        ..CpuSettings::default()
    });
    assert_eq!(
        Proposal::from_simulation(
            &manual_ac_scenario("compile").simulate(&neg_co).unwrap(),
            cooling,
            &cpu
        ),
        Err(Error::NegativeCoForbidden)
    );

    let mut clamped_co = base_store();
    clamped_co.workloads.get_mut("compile").unwrap().base.cpu = CpuPolicy::Inline(CpuSettings {
        curve_optimizer_steps: -5,
        ..CpuSettings::default()
    });
    assert_eq!(
        Proposal::from_simulation(
            &manual_ac_scenario("compile").simulate(&clamped_co).unwrap(),
            cooling,
            &cpu
        ),
        Err(Error::WarningsPresent)
    );
}

#[test]
fn dynamic_boost_and_extra_domains_are_refused() {
    let cooling = cooling_baseline();
    let cpu = cpu_baseline(false, 20, 20, 25, 80);

    let mut boost_trial = base_store();
    boost_trial
        .workloads
        .get_mut("compile")
        .unwrap()
        .base
        .dynamic_boost_trial = Some(true);
    assert_eq!(
        Proposal::from_simulation(
            &manual_ac_scenario("compile")
                .simulate(&boost_trial)
                .unwrap(),
            cooling,
            &cpu
        ),
        Err(Error::DynamicBoostForbidden)
    );

    let mut gpu_managed = base_store();
    gpu_managed
        .presets
        .gpu
        .insert("lact_default".into(), "default".into());
    gpu_managed.workloads.get_mut("compile").unwrap().base.gpu =
        GpuPolicy::Preset("lact_default".into());
    assert_eq!(
        Proposal::from_simulation(
            &manual_ac_scenario("compile")
                .simulate(&gpu_managed)
                .unwrap(),
            cooling,
            &cpu
        ),
        Err(Error::GpuManagedForbidden)
    );

    let mut display_managed = base_store();
    display_managed
        .workloads
        .get_mut("compile")
        .unwrap()
        .base
        .display_hz = Control::Set(60);
    assert_eq!(
        Proposal::from_simulation(
            &manual_ac_scenario("compile")
                .simulate(&display_managed)
                .unwrap(),
            cooling,
            &cpu
        ),
        Err(Error::DisplayManagedForbidden)
    );
}

#[test]
fn custom_zero_duty_and_unrestorable_baseline_are_refused() {
    let mut store = base_store();
    let mut zero_preset = CoolingPreset::default();
    zero_preset.cpu.duty_percent[0] = 0;
    store.presets.cooling.insert("zero".into(), zero_preset);
    store.workloads.insert(
        "zero_work".into(),
        Workload {
            name: "Zero".into(),
            description: String::new(),
            required: vec![Domain::Platform, Domain::Cooling, Domain::Cpu],
            base: Layer {
                platform: Control::Set(PlatformProfile::Balanced),
                cooling: CoolingPolicy::Preset("zero".into()),
                cpu: CpuPolicy::Inline(CpuSettings {
                    epp: Epp::BalancePower,
                    ..CpuSettings::default()
                }),
                gpu: GpuPolicy::Unmanaged,
                dynamic_boost_trial: None,
                display_hz: Control::Unmanaged,
            },
            variants: std::collections::BTreeMap::new(),
        },
    );
    let sim = manual_ac_scenario("zero_work").simulate(&store).unwrap();
    let cooling = cooling_baseline();
    let cpu = cpu_baseline(false, 20, 20, 25, 80);
    assert_eq!(
        Proposal::from_simulation(&sim, cooling, &cpu),
        Err(Error::InvalidCoolingTarget)
    );

    let valid_sim = manual_ac_scenario("compile")
        .simulate(&base_store())
        .unwrap();
    let bad_limits = cpu_baseline(false, 65, 70, 80, 96);
    assert_eq!(
        Proposal::from_simulation(&valid_sim, cooling, &bad_limits),
        Err(Error::UnrestorableCpuLimits)
    );
}

#[test]
fn receipt_invariants_and_json_round_trip() {
    let cooling = cooling_baseline();
    let cpu = cpu_baseline(false, 20, 20, 25, 80);
    let receipt = Receipt {
        contract_version: CONTRACT_VERSION,
        execution_mode: ExecutionMode::Simulated,
        workload: "compile".into(),
        revision: 3,
        source: PowerSource::Ac,
        outcome: Outcome::HaltedAfterWrite,
        workload_applied: false,
        mutations: Mutations {
            writes_issued: true,
            cooling_mutated: true,
            cpu_mutated: false,
        },
        verification: Verification {
            cooling_verified_before_cpu: false,
            increases_cpu_demand: true,
            recovery_required: true,
        },
        co_acknowledged: None,
        co_readback: None,
        before_cooling: cooling,
        target_cooling: cooling,
        observed_cooling: Some(cooling),
        before_cpu: cpu.clone(),
        target_cpu: cpu.clone(),
        observed_cpu: Some(cpu),
        failed_stage: Some(Stage::CoolingGate),
        failure_reason: Some("paired fan verification failed".into()),
        stages: vec![
            StageRecord {
                stage: Stage::Preflight,
                status: StageStatus::Passed,
                writes_issued: false,
                recheck_passed: true,
                detail: None,
            },
            StageRecord {
                stage: Stage::CoolingGate,
                status: StageStatus::Failed,
                writes_issued: false,
                recheck_passed: false,
                detail: Some("paired fan verification failed".into()),
            },
        ],
    };
    assert!(receipt.invariants_hold());
    let json = serde_json::to_string(&receipt).unwrap();
    let parsed: Receipt = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, receipt);

    let mut false_partial = receipt.clone();
    false_partial.workload_applied = true;
    assert!(!false_partial.invariants_hold());

    let mut unverified_cpu = receipt;
    unverified_cpu.mutations.cpu_mutated = true;
    assert!(!unverified_cpu.invariants_hold());
}
