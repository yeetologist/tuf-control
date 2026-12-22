use super::*;
use crate::{
    cooling::{FanState, State},
    policy::{PlatformProfile, PolicyStore, PowerSource},
};
use serde_json::json;

fn factory_state(profile: PlatformProfile) -> State {
    let fan = FanState {
        enabled: false,
        temp_c: [40, 50, 60, 65, 70, 75, 80, 90],
        pwm: [0, 30, 60, 90, 120, 160, 200, 255],
    };
    State {
        profile,
        cpu: fan,
        gpu: fan,
    }
}

fn unsafe_mixed_state() -> State {
    let mut state = factory_state(PlatformProfile::Balanced);
    state.cpu.enabled = true;
    state.gpu.enabled = false;
    state
}

fn test_store(automatic: bool) -> PolicyStore {
    let mut store = PolicyStore::default();
    store.revision = 5;
    store.permissions.automatic_switching = automatic;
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
            "variants": {
                "ac": {"platform": {"mode": "set", "value": "quiet"}},
                "battery": {"platform": {"mode": "set", "value": "balanced"}}
            }
        }))
        .unwrap(),
    );
    store.rules = serde_json::from_value(json!([
        {"id": "writer", "priority": 50, "workload": "desk", "when": {"focused": "writer"}},
        {"id": "editor", "priority": 40, "workload": "compile", "when": {"focused": "editor"}}
    ]))
    .unwrap();
    store
}

fn all_verified_gates() -> AdmissionGates {
    AdmissionGates {
        controller_mode: ControllerMode::Managed,
        ownership: GateStatus::Verified,
        journal_clean: GateStatus::Verified,
        coordinated_apply: GateStatus::Verified,
        recovery_verified: GateStatus::Verified,
        live_gate_reviewed: GateStatus::Verified,
        monitor_policy: MonitorPolicy::DisabledByDefault,
    }
}

#[test]
fn one_decision_emits_one_intent_and_deduplicates_barrel_burst() {
    let store = test_store(true);
    let mut harness = ShadowHarness::new(
        LifecycleConfig::default(),
        1,
        PowerSource::Ac,
        factory_state(PlatformProfile::Quiet),
    );
    assert!(!harness.monitors_started());

    let first = harness
        .step(&store, 100, Some(90), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert!(
        matches!(first.output.intent, LifecycleIntent::Activate(ref a) if a.workload == "balanced")
    );
    assert_eq!(first.real_writes_attempted, 0);

    for t in [200, 300, 400] {
        harness.observe_power(Some(PowerSource::Ac), t);
        let dup = harness
            .step(&store, t, Some(90), None, EvidenceTrust::DaemonObserved)
            .unwrap();
        assert_eq!(
            dup.output.intent,
            LifecycleIntent::NoOp(NoOpReason::AlreadyActive)
        );
    }

    harness.observe_power(Some(PowerSource::Battery), 1000);
    let batt = harness
        .step(&store, 1000, Some(85), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert!(matches!(
        batt.output.intent,
        LifecycleIntent::Activate(ref a) if a.workload == "silent" && a.protective
    ));

    for t in [1100, 1200] {
        harness.observe_power(Some(PowerSource::Battery), t);
        let dup = harness
            .step(&store, t, Some(85), None, EvidenceTrust::DaemonObserved)
            .unwrap();
        assert_eq!(
            dup.output.intent,
            LifecycleIntent::NoOp(NoOpReason::AlreadyActive)
        );
    }

    for t in [2000, 3000, 5500] {
        harness.observe_power(Some(PowerSource::Ac), t);
        let pending = harness
            .step(&store, t, Some(85), None, EvidenceTrust::DaemonObserved)
            .unwrap();
        assert_eq!(
            pending.output.intent,
            LifecycleIntent::NoOp(NoOpReason::ConfirmingSource)
        );
    }

    harness.observe_power(Some(PowerSource::Ac), 6000);
    let confirmed = harness
        .step(&store, 6000, Some(85), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert!(matches!(
        confirmed.output.intent,
        LifecycleIntent::Activate(ref a) if a.workload == "balanced" && !a.protective
    ));
    assert_eq!(harness.real_writes_attempted(), 0);
}

#[test]
fn timed_override_expires_and_restores_pre_override_snapshot() {
    let store = test_store(false);
    let baseline = factory_state(PlatformProfile::Balanced);
    let mut harness = ShadowHarness::new(LifecycleConfig::default(), 1, PowerSource::Ac, baseline);

    harness
        .apply_action(
            &store,
            &Action::Timed {
                workload: "desk".into(),
                minutes: 1,
            },
            1_000,
        )
        .unwrap();
    let applied = harness
        .step(
            &store,
            1_000,
            Some(100),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert!(matches!(
        applied.effect,
        ShadowEffect::Activated { ref workload, .. } if workload == "desk"
    ));
    assert_eq!(harness.observed().profile, PlatformProfile::Quiet);

    let active_mid = harness
        .step(
            &store,
            30_000,
            Some(100),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        active_mid.output.intent,
        LifecycleIntent::NoOp(NoOpReason::AlreadyActive)
    );

    harness.observe_power(Some(PowerSource::Ac), 61_000);
    let restored = harness
        .step(
            &store,
            61_000,
            Some(100),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert!(matches!(
        restored.output.intent,
        LifecycleIntent::Restore(ref r) if r.before == baseline
    ));
    assert_eq!(harness.observed(), baseline);

    let after = harness
        .step(
            &store,
            62_000,
            Some(100),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        after.output.intent,
        LifecycleIntent::RestoreSkipped {
            reason: RestoreBlocked::AlreadyConsumed
        }
    );
}

#[test]
fn pinned_workload_reresolves_across_source_changes() {
    let store = test_store(false);
    let mut harness = ShadowHarness::new(
        LifecycleConfig::default(),
        1,
        PowerSource::Ac,
        factory_state(PlatformProfile::Balanced),
    );
    harness
        .apply_action(
            &store,
            &Action::Pin {
                workload: "desk".into(),
            },
            100,
        )
        .unwrap();

    let ac = harness
        .step(&store, 100, Some(100), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert!(matches!(
        ac.output.intent,
        LifecycleIntent::Activate(ref a)
            if a.workload == "desk"
                && a.origin == ActivationOrigin::Pinned
                && a.source == PowerSource::Ac
    ));
    assert_eq!(harness.observed().profile, PlatformProfile::Quiet);

    harness.observe_power(Some(PowerSource::Battery), 500);
    let batt = harness
        .step(&store, 500, Some(95), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert!(matches!(
        batt.output.intent,
        LifecycleIntent::Activate(ref a)
            if a.workload == "desk"
                && a.origin == ActivationOrigin::Pinned
                && a.source == PowerSource::Battery
                && a.protective
    ));
    assert_eq!(harness.observed().profile, PlatformProfile::Balanced);

    harness.observe_power(Some(PowerSource::Ac), 1_000);
    let unconfirmed = harness
        .step(&store, 1_000, Some(95), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert_eq!(
        unconfirmed.output.intent,
        LifecycleIntent::Blocked(BlockReason::SourceUnconfirmed)
    );

    harness.observe_power(Some(PowerSource::Ac), 5_000);
    let back_ac = harness
        .step(&store, 5_000, Some(95), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert!(matches!(
        back_ac.output.intent,
        LifecycleIntent::Activate(ref a) if a.workload == "desk" && a.source == PowerSource::Ac
    ));
    assert_eq!(harness.observed().profile, PlatformProfile::Quiet);
}

#[test]
fn command_exit_restores_eligible_snapshot() {
    let store = test_store(false);
    let baseline = factory_state(PlatformProfile::Balanced);
    let mut harness = ShadowHarness::new(LifecycleConfig::default(), 1, PowerSource::Ac, baseline);

    harness.start_command("desk").unwrap();
    let started = harness
        .step(&store, 100, Some(100), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert!(matches!(
        started.output.intent,
        LifecycleIntent::Activate(ref a) if a.origin == ActivationOrigin::Command
    ));
    assert_eq!(harness.observed().profile, PlatformProfile::Quiet);

    harness.exit_command().unwrap();
    let exited = harness
        .step(&store, 200, Some(100), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert!(matches!(exited.output.intent, LifecycleIntent::Restore(_)));
    assert_eq!(harness.observed(), baseline);
}

#[test]
fn focus_churn_stabilizes_and_battery_loss_bypasses_delay() {
    let store = test_store(true);
    let mut harness = ShadowHarness::new(
        LifecycleConfig::default(),
        1,
        PowerSource::Ac,
        factory_state(PlatformProfile::Balanced),
    );
    let writer = Applications {
        revision: store.revision,
        running: vec!["editor".into(), "writer".into()],
        focused: Some("writer".into()),
    };
    let editor = Applications {
        revision: store.revision,
        running: vec!["editor".into(), "writer".into()],
        focused: Some("editor".into()),
    };

    let s0 = harness
        .step(
            &store,
            0,
            Some(90),
            Some(&writer),
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        s0.output.intent,
        LifecycleIntent::NoOp(NoOpReason::Stabilizing { until_ms: 2_000 })
    );

    let s1 = harness
        .step(
            &store,
            1_000,
            Some(90),
            Some(&editor),
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        s1.output.intent,
        LifecycleIntent::NoOp(NoOpReason::Stabilizing { until_ms: 3_000 })
    );

    let s2 = harness
        .step(
            &store,
            1_500,
            Some(90),
            Some(&writer),
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        s2.output.intent,
        LifecycleIntent::NoOp(NoOpReason::Stabilizing { until_ms: 3_500 })
    );

    let s3 = harness
        .step(
            &store,
            3_500,
            Some(90),
            Some(&writer),
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert!(matches!(
        s3.output.intent,
        LifecycleIntent::Activate(ref a) if a.workload == "desk"
    ));

    let rel_wait = harness
        .step(&store, 4_000, Some(90), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert_eq!(
        rel_wait.output.intent,
        LifecycleIntent::NoOp(NoOpReason::ReleaseStabilizing { until_ms: 6_000 })
    );

    harness.observe_power(Some(PowerSource::Battery), 4_100);
    let batt = harness
        .step(&store, 4_100, Some(90), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert!(matches!(
        batt.output.intent,
        LifecycleIntent::Activate(ref a) if a.workload == "silent" && a.protective
    ));
}

#[test]
fn pause_suspends_automation_without_resetting_hardware() {
    let store = test_store(true);
    let mut harness = ShadowHarness::new(
        LifecycleConfig::default(),
        1,
        PowerSource::Ac,
        factory_state(PlatformProfile::Quiet),
    );
    let active = harness
        .step(&store, 100, Some(90), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert!(matches!(active.output.intent, LifecycleIntent::Activate(_)));
    let before_pause = harness.observed();

    harness
        .apply_action(&store, &Action::Pause {}, 200)
        .unwrap();
    let writer = Applications {
        revision: store.revision,
        running: vec!["writer".into()],
        focused: Some("writer".into()),
    };
    let paused = harness
        .step(
            &store,
            5_000,
            Some(90),
            Some(&writer),
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        paused.output.intent,
        LifecycleIntent::NoOp(NoOpReason::Paused)
    );
    assert_eq!(harness.observed(), before_pause);

    harness
        .apply_action(&store, &Action::Resume {}, 6_000)
        .unwrap();
    let resumed = harness
        .step(
            &store,
            6_000,
            Some(90),
            Some(&writer),
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert!(matches!(
        resumed.output.intent,
        LifecycleIntent::NoOp(NoOpReason::Stabilizing { .. })
    ));
}

#[test]
fn sleep_wake_invalidates_snapshot_and_reconciles_observed_state() {
    let store = test_store(false);
    let baseline = factory_state(PlatformProfile::Balanced);
    let mut harness = ShadowHarness::new(LifecycleConfig::default(), 1, PowerSource::Ac, baseline);

    harness
        .apply_action(
            &store,
            &Action::Select {
                workload: "desk".into(),
            },
            100,
        )
        .unwrap();
    let _ = harness
        .step(&store, 100, Some(100), None, EvidenceTrust::DaemonObserved)
        .unwrap();
    assert_eq!(harness.engine().wake_generation(), 0);

    harness.wake(5_000);
    assert_eq!(harness.engine().wake_generation(), 1);
    harness.observe_power(Some(PowerSource::Ac), 5_000);
    harness.observe_power(Some(PowerSource::Ac), 9_000);
    harness
        .apply_action(&store, &Action::Release {}, 9_000)
        .unwrap();
    let after_wake = harness
        .step(
            &store,
            9_000,
            Some(100),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        after_wake.output.intent,
        LifecycleIntent::RestoreSkipped {
            reason: RestoreBlocked::InvalidatedByWake
        }
    );

    let auto_store = test_store(true);
    let mut auto_harness = ShadowHarness::new(
        LifecycleConfig::default(),
        1,
        PowerSource::Ac,
        factory_state(PlatformProfile::Balanced),
    );
    let _ = auto_harness
        .step(
            &auto_store,
            100,
            Some(90),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    auto_harness.wake(2_000);
    auto_harness.observe_power(Some(PowerSource::Ac), 2_000);
    auto_harness.observe_power(Some(PowerSource::Ac), 6_000);
    let matched = auto_harness
        .step(
            &auto_store,
            6_000,
            Some(90),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        matched.output.intent,
        LifecycleIntent::NoOp(NoOpReason::ReconcileMatched)
    );

    auto_harness.wake(7_000);
    auto_harness.inject_drift(factory_state(PlatformProfile::Quiet));
    auto_harness.observe_power(Some(PowerSource::Ac), 7_000);
    auto_harness.observe_power(Some(PowerSource::Ac), 11_000);
    let drifted = auto_harness
        .step(
            &auto_store,
            11_000,
            Some(90),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert!(matches!(
        drifted.output.intent,
        LifecycleIntent::Activate(ref a) if a.workload == "balanced"
    ));
}

#[test]
fn conflict_admission_blocks_in_strict_precedence() {
    let store = test_store(true);
    let observed = Some(factory_state(PlatformProfile::Quiet));
    let cases = [
        (
            ConflictState {
                recovery: RecoveryState::Required,
                exclusivity: SessionExclusivity::Active,
                journal: JournalState::Pending,
                ownership: OwnershipState::Unverified,
                revision: RevisionMatch::Stale,
                cooling_observed: observed,
            },
            BlockReason::RecoveryRequired,
        ),
        (
            ConflictState {
                recovery: RecoveryState::Clear,
                exclusivity: SessionExclusivity::Active,
                journal: JournalState::Pending,
                ownership: OwnershipState::Verified,
                revision: RevisionMatch::Current,
                cooling_observed: observed,
            },
            BlockReason::ExclusiveSession,
        ),
        (
            ConflictState {
                recovery: RecoveryState::Clear,
                exclusivity: SessionExclusivity::Free,
                journal: JournalState::Pending,
                ownership: OwnershipState::Verified,
                revision: RevisionMatch::Current,
                cooling_observed: observed,
            },
            BlockReason::PendingJournal,
        ),
        (
            ConflictState {
                recovery: RecoveryState::Clear,
                exclusivity: SessionExclusivity::Free,
                journal: JournalState::Clean,
                ownership: OwnershipState::Unverified,
                revision: RevisionMatch::Current,
                cooling_observed: observed,
            },
            BlockReason::OwnershipUnverified,
        ),
        (
            ConflictState {
                recovery: RecoveryState::Clear,
                exclusivity: SessionExclusivity::Free,
                journal: JournalState::Clean,
                ownership: OwnershipState::Verified,
                revision: RevisionMatch::Stale,
                cooling_observed: observed,
            },
            BlockReason::StalePolicyRevision,
        ),
    ];

    for (conflict, expected) in cases {
        let mut harness = ShadowHarness::new(
            LifecycleConfig::default(),
            1,
            PowerSource::Ac,
            factory_state(PlatformProfile::Quiet),
        );
        harness.set_gates(all_verified_gates());
        harness.set_conflicts(conflict);
        let step = harness
            .step(&store, 100, Some(90), None, EvidenceTrust::DaemonObserved)
            .unwrap();
        assert_eq!(step.output.intent, LifecycleIntent::Blocked(expected));
        assert_eq!(
            step.output.integration_ready,
            Err(WriteDenial::IntentNotAdmitted)
        );
        assert_eq!(
            step.output.write_auth,
            WriteAuthorization::Denied {
                reason: WriteDenial::IntentNotAdmitted
            }
        );
    }
}

#[test]
fn restoration_rejects_lost_drifted_stale_rebooted_and_unsafe_snapshots() {
    let mut store = test_store(false);
    let baseline = factory_state(PlatformProfile::Balanced);

    let setup = |initial: State| {
        let mut h = ShadowHarness::new(LifecycleConfig::default(), 1, PowerSource::Ac, initial);
        h.start_command("desk").unwrap();
        h.step(&store, 100, Some(100), None, EvidenceTrust::DaemonObserved)
            .unwrap();
        h.exit_command().unwrap();
        h
    };

    let mut lost = setup(baseline);
    lost.drop_snapshot();
    assert_eq!(
        lost.step(&store, 200, Some(100), None, EvidenceTrust::DaemonObserved)
            .unwrap()
            .output
            .intent,
        LifecycleIntent::RestoreSkipped {
            reason: RestoreBlocked::SnapshotLost
        }
    );

    let mut drifted = setup(baseline);
    drifted.inject_drift(factory_state(PlatformProfile::Performance));
    assert_eq!(
        drifted
            .step(&store, 200, Some(100), None, EvidenceTrust::DaemonObserved)
            .unwrap()
            .output
            .intent,
        LifecycleIntent::RestoreSkipped {
            reason: RestoreBlocked::ObservedDrift
        }
    );

    let mut rebooted = setup(baseline);
    rebooted.reboot(2, baseline, 300);
    rebooted.observe_power(Some(PowerSource::Ac), 300);
    rebooted.observe_power(Some(PowerSource::Ac), 4_300);
    assert_eq!(
        rebooted
            .step(
                &store,
                4_300,
                Some(100),
                None,
                EvidenceTrust::DaemonObserved
            )
            .unwrap()
            .output
            .intent,
        LifecycleIntent::RestoreSkipped {
            reason: RestoreBlocked::BootChanged
        }
    );

    let mut source_changed = setup(baseline);
    source_changed.observe_power(Some(PowerSource::Battery), 200);
    assert_eq!(
        source_changed
            .step(&store, 200, Some(100), None, EvidenceTrust::DaemonObserved)
            .unwrap()
            .output
            .intent,
        LifecycleIntent::RestoreSkipped {
            reason: RestoreBlocked::SourceChanged
        }
    );

    let mut unsafe_snap = setup(unsafe_mixed_state());
    assert_eq!(
        unsafe_snap
            .step(&store, 200, Some(100), None, EvidenceTrust::DaemonObserved)
            .unwrap()
            .output
            .intent,
        LifecycleIntent::RestoreSkipped {
            reason: RestoreBlocked::UnsafeTarget
        }
    );

    let mut stale = setup(baseline);
    store.revision += 1;
    assert_eq!(
        stale
            .step(&store, 200, Some(100), None, EvidenceTrust::DaemonObserved)
            .unwrap()
            .output
            .intent,
        LifecycleIntent::RestoreSkipped {
            reason: RestoreBlocked::StaleRevision
        }
    );
}

#[test]
fn failure_quarantine_isolates_failing_rule() {
    let store = test_store(true);
    let config = LifecycleConfig {
        rule_activate_delay_ms: 0,
        rule_release_delay_ms: 0,
        quarantine_threshold: 3,
        retry_backoff_ms: 5_000,
        monitor_policy: MonitorPolicy::DisabledByDefault,
    };
    let mut harness = ShadowHarness::new(
        config,
        1,
        PowerSource::Ac,
        factory_state(PlatformProfile::Balanced),
    );
    let writer = Applications {
        revision: store.revision,
        running: vec!["writer".into()],
        focused: Some("writer".into()),
    };

    harness.inject_failure(FailureSeverity::Transient, "busy");
    let f1 = harness
        .step(
            &store,
            1_000,
            Some(90),
            Some(&writer),
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert!(matches!(f1.effect, ShadowEffect::Failed { .. }));

    let backoff = harness
        .step(
            &store,
            2_000,
            Some(90),
            Some(&writer),
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        backoff.output.intent,
        LifecycleIntent::Blocked(BlockReason::RetryBackoff {
            key: "rule:writer".into(),
            until_ms: 6_000,
        })
    );

    for t in [6_000, 11_000] {
        harness.inject_failure(FailureSeverity::Transient, "busy");
        let _ = harness
            .step(
                &store,
                t,
                Some(90),
                Some(&writer),
                EvidenceTrust::DaemonObserved,
            )
            .unwrap();
    }

    let quarantined = harness
        .step(
            &store,
            20_000,
            Some(90),
            Some(&writer),
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        quarantined.output.intent,
        LifecycleIntent::Blocked(BlockReason::Quarantined {
            key: "rule:writer".into(),
            attempts: 3,
        })
    );

    harness.observe_power(Some(PowerSource::Battery), 21_000);
    let unrelated = harness
        .step(
            &store,
            21_000,
            Some(90),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert!(matches!(
        unrelated.output.intent,
        LifecycleIntent::Activate(ref a) if a.workload == "silent"
    ));

    harness.clear_quarantine("rule:writer");
    assert!(harness.engine().quarantine_entry("rule:writer").is_none());
}

#[test]
fn safety_critical_failure_halts_lifecycle_until_cleared() {
    let store = test_store(true);
    let mut harness = ShadowHarness::new(
        LifecycleConfig::default(),
        1,
        PowerSource::Ac,
        factory_state(PlatformProfile::Quiet),
    );
    harness.inject_failure(FailureSeverity::SafetyCritical, "rollback failed");
    let _ = harness
        .step(
            &store,
            26_000,
            Some(90),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert!(harness.engine().safety_halted());
    let halted = harness
        .step(
            &store,
            27_000,
            Some(90),
            None,
            EvidenceTrust::DaemonObserved,
        )
        .unwrap();
    assert_eq!(
        halted.output.intent,
        LifecycleIntent::Blocked(BlockReason::SafetyCriticalHalted)
    );
    harness.clear_safety_halt();
    assert!(!harness.engine().safety_halted());
}

#[test]
fn untrusted_client_evidence_never_authorizes_automatic_actions() {
    let store = test_store(true);
    let mut harness = ShadowHarness::new(
        LifecycleConfig {
            rule_activate_delay_ms: 0,
            ..LifecycleConfig::default()
        },
        1,
        PowerSource::Ac,
        factory_state(PlatformProfile::Balanced),
    );
    harness.set_gates(all_verified_gates());
    let writer = Applications {
        revision: store.revision,
        running: vec!["writer".into()],
        focused: Some("writer".into()),
    };

    let blocked = harness
        .step(
            &store,
            1_000,
            Some(90),
            Some(&writer),
            EvidenceTrust::UntrustedClient,
        )
        .unwrap();
    assert_eq!(
        blocked.output.intent,
        LifecycleIntent::Blocked(BlockReason::UntrustedClientEvidence)
    );
    assert_eq!(
        blocked.output.integration_ready,
        Err(WriteDenial::IntentNotAdmitted)
    );
    assert_eq!(
        blocked.output.write_auth,
        WriteAuthorization::Denied {
            reason: WriteDenial::IntentNotAdmitted
        }
    );
    assert_eq!(harness.real_writes_attempted(), 0);
}

#[test]
fn real_writes_stay_opt_out_by_construction_and_gates_enforce_02_and_03() {
    let mut gates = AdmissionGates::shadow_default();
    assert_eq!(
        gates.check_integration_ready(false),
        Err(WriteDenial::IntentNotAdmitted)
    );
    assert_eq!(
        gates.check_integration_ready(true),
        Err(WriteDenial::NotManagedMode)
    );
    gates.controller_mode = ControllerMode::Managed;
    assert_eq!(
        gates.check_integration_ready(true),
        Err(WriteDenial::OwnershipUnverified)
    );
    gates.ownership = GateStatus::Verified;
    assert_eq!(
        gates.check_integration_ready(true),
        Err(WriteDenial::PendingJournal)
    );
    gates.journal_clean = GateStatus::Verified;
    assert_eq!(
        gates.check_integration_ready(true),
        Err(WriteDenial::CoordinatedApplyUnverified)
    );
    gates.coordinated_apply = GateStatus::Verified;
    assert_eq!(
        gates.check_integration_ready(true),
        Err(WriteDenial::RecoveryUnverified)
    );
    gates.recovery_verified = GateStatus::Verified;
    assert_eq!(
        gates.check_integration_ready(true),
        Err(WriteDenial::LiveGateUnreviewed)
    );
    gates.live_gate_reviewed = GateStatus::Verified;
    assert_eq!(gates.check_integration_ready(true), Ok(()));
    assert_eq!(
        gates.authorize_write(ExecutionMode::ShadowOnly, true),
        WriteAuthorization::Denied {
            reason: WriteDenial::ShadowModeOnly
        }
    );
}

#[test]
fn manual_activation_semantics_remain_unchanged() {
    let store = test_store(false);
    let mut session = Session::default();
    session.observe(Some(PowerSource::Ac), 0);
    session
        .update(
            &Action::Select {
                workload: "desk".into(),
            },
            &store,
            PowerSource::Ac,
            100,
        )
        .unwrap();
    let sim = session
        .explain(
            &store,
            PowerSource::Ac,
            100,
            Some(100),
            Restrictions::default(),
            Evidence::default(),
        )
        .unwrap();
    let proposal = sim
        .activation(factory_state(PlatformProfile::Balanced))
        .unwrap();
    assert_eq!(proposal.workload, "desk");
    assert_eq!(proposal.target.profile, PlatformProfile::Quiet);

    session
        .update(
            &Action::Pin {
                workload: "desk".into(),
            },
            &store,
            PowerSource::Ac,
            200,
        )
        .unwrap();
    let pinned = session
        .explain(
            &store,
            PowerSource::Ac,
            200,
            Some(100),
            Restrictions::default(),
            Evidence::default(),
        )
        .unwrap();
    assert!(
        pinned
            .activation(factory_state(PlatformProfile::Balanced))
            .is_err()
    );
}
