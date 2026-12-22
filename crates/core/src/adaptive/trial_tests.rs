use super::{
    GateVerdict, VerifiedBaseline,
    gate::{EvidenceBundle, EvidenceInput, GateRequest, evaluate_gate},
    gate_tests::{
        observed_context, ordered_session, policy_pair, synthetic_all_prereqs, valid_spec,
    },
    replay::AdaptiveReplay,
    trial::{
        CoolingHealth, FaultKind, QuarantineKey, QuarantineStore, SensorSample, StopReason,
        TrialAction, TrialEvent, TrialSession, TrialState, WriterStatus,
    },
};
use crate::policy::{PlatformProfile, PowerSource};

const REPLAY_FIXTURE: &str = include_str!("../../../../docs/examples/adaptive-trial-replay.json");

fn verified_baseline() -> VerifiedBaseline {
    let (base, cand) = policy_pair();
    let spec = valid_spec();
    let observed = observed_context();
    let prereqs = synthetic_all_prereqs();
    match evaluate_gate(GateRequest {
        spec: &spec,
        evidence: EvidenceBundle {
            input: EvidenceInput::OrderedV2(Box::new(ordered_session())),
            captured_at_ms: 1_000,
            baseline_policy: Some(&base),
            candidate_policy: Some(&cand),
        },
        current_policy: &base,
        observed: &observed,
        prerequisites: &prereqs,
        now_ms: 10_000,
    }) {
        GateVerdict::Eligible { baseline } => *baseline,
        GateVerdict::Unavailable { blockers } => panic!("unexpected blockers: {blockers:?}"),
    }
}

fn sample(at_ms: u64, tctl_mc: i32) -> SensorSample {
    SensorSample {
        at_ms,
        sensor_observed_at_ms: at_ms.saturating_sub(100),
        tctl_mc,
        fan_rpm: [Some(2800), Some(2900)],
        source: PowerSource::Ac,
        platform: PlatformProfile::Balanced,
        cooling: CoolingHealth::Active,
        writer: WriterStatus::Exclusive,
    }
}

#[test]
fn replays_concrete_fixture_with_stale_sensor_quarantine_and_reviewed_recovery() {
    let replay: AdaptiveReplay = serde_json::from_str(REPLAY_FIXTURE).unwrap();
    let baseline = verified_baseline();
    let key = QuarantineKey {
        workload: baseline.workload.clone(),
        revision: baseline.revision,
    };
    let mut quarantine = QuarantineStore::default();
    let outcome = replay.run(baseline, &mut quarantine).unwrap();

    assert_eq!(outcome.steps.len(), 7);
    assert_eq!(outcome.steps[0].action, TrialAction::Hold { power_w: 20 });
    assert_eq!(
        outcome.steps[1].action,
        TrialAction::SimulatedStep {
            from_w: 20,
            to_w: 18,
            step_index: 1,
        }
    );
    assert_eq!(
        outcome.steps[2].action,
        TrialAction::SimulatedStep {
            from_w: 18,
            to_w: 20,
            step_index: 2,
        }
    );
    assert_eq!(
        outcome.steps[3].action,
        TrialAction::QuarantineAndRestore {
            target_w: 20,
            fault: FaultKind::StaleSensor,
        }
    );
    assert_eq!(
        outcome.steps[4].action,
        TrialAction::RefusedQuarantined {
            fault: FaultKind::StaleSensor,
        }
    );
    assert_eq!(
        outcome.steps[5].action,
        TrialAction::RefusedUnverifiedRecovery
    );
    assert_eq!(outcome.steps[6].action, TrialAction::RecoveryRecorded);
    assert!(matches!(
        outcome.final_state,
        TrialState::Recovered {
            restored_to_w: 20,
            ..
        }
    ));
    assert!(!quarantine.is_quarantined(&key));
    assert_eq!(quarantine.reviews.len(), 1);
}

#[test]
fn enforces_bounded_operator_stop_expiry_and_power_source_change() {
    let mut quarantine = QuarantineStore::default();
    let mut stop_session = TrialSession::start(verified_baseline(), &quarantine, 1_000).unwrap();
    let stop_action = stop_session
        .apply(TrialEvent::StopRequested { at_ms: 5_000 }, &mut quarantine)
        .unwrap();
    assert_eq!(
        stop_action,
        TrialAction::RestoreBaseline {
            target_w: 20,
            reason: StopReason::OperatorStop,
        }
    );

    let mut expiry_session = TrialSession::start(verified_baseline(), &quarantine, 1_000).unwrap();
    let expiry_action = expiry_session
        .apply(TrialEvent::Sample(sample(121_000, 74_000)), &mut quarantine)
        .unwrap();
    assert_eq!(
        expiry_action,
        TrialAction::RestoreBaseline {
            target_w: 20,
            reason: StopReason::Expired,
        }
    );

    let mut power_session = TrialSession::start(verified_baseline(), &quarantine, 1_000).unwrap();
    let power_action = power_session
        .apply(
            TrialEvent::PowerSourceChanged {
                at_ms: 4_000,
                source: PowerSource::Battery,
            },
            &mut quarantine,
        )
        .unwrap();
    assert_eq!(
        power_action,
        TrialAction::RestoreBaseline {
            target_w: 20,
            reason: StopReason::PowerSourceChanged,
        }
    );
}

#[test]
fn quarantines_faults_refuses_automatic_retry_and_scopes_to_workload_revision() {
    let baseline = verified_baseline();
    let mut quarantine = QuarantineStore::default();
    let mut session = TrialSession::start(baseline.clone(), &quarantine, 1_000).unwrap();

    let mut hot = sample(2_000, 92_000);
    let action = session
        .apply(TrialEvent::Sample(hot.clone()), &mut quarantine)
        .unwrap();
    assert_eq!(
        action,
        TrialAction::QuarantineAndRestore {
            target_w: 20,
            fault: FaultKind::ThermalCutoff,
        }
    );

    assert!(TrialSession::start(baseline.clone(), &quarantine, 3_000).is_err());

    let mut other_workload = baseline.clone();
    other_workload.workload = "balanced".into();
    assert!(TrialSession::start(other_workload, &quarantine, 3_000).is_ok());

    hot.tctl_mc = 70_000;
    hot.fan_rpm = [Some(2800), Some(0)];
    let mut fan_quarantine = QuarantineStore::default();
    let mut fan_session = TrialSession::start(baseline.clone(), &fan_quarantine, 1_000).unwrap();
    assert_eq!(
        fan_session
            .apply(TrialEvent::Sample(hot), &mut fan_quarantine)
            .unwrap(),
        TrialAction::QuarantineAndRestore {
            target_w: 20,
            fault: FaultKind::FanFailure,
        }
    );

    let mut conflict_quarantine = QuarantineStore::default();
    let mut conflict_session = TrialSession::start(baseline, &conflict_quarantine, 1_000).unwrap();
    let mut conflict_sample = sample(2_000, 72_000);
    conflict_sample.writer = WriterStatus::Conflict;
    assert_eq!(
        conflict_session
            .apply(
                TrialEvent::Sample(conflict_sample),
                &mut conflict_quarantine
            )
            .unwrap(),
        TrialAction::QuarantineAndRestore {
            target_w: 20,
            fault: FaultKind::EnvironmentOrWriterConflict,
        }
    );
    assert!(
        conflict_session
            .apply(
                TrialEvent::StopRequested { at_ms: 1_500 },
                &mut conflict_quarantine
            )
            .is_err()
    );
}

#[test]
fn enforces_step_budget_and_never_escalates_power_above_baseline() {
    let mut baseline = verified_baseline();
    baseline.bounds.max_steps = 1;
    let mut quarantine = QuarantineStore::default();
    let mut session = TrialSession::start(baseline, &quarantine, 0).unwrap();

    assert_eq!(
        session
            .apply(TrialEvent::Sample(sample(10_000, 80_000)), &mut quarantine)
            .unwrap(),
        TrialAction::SimulatedStep {
            from_w: 20,
            to_w: 18,
            step_index: 1,
        }
    );
    assert_eq!(
        session
            .apply(TrialEvent::Sample(sample(20_000, 80_000)), &mut quarantine)
            .unwrap(),
        TrialAction::RestoreBaseline {
            target_w: 20,
            reason: StopReason::StepBudgetReached,
        }
    );
}

#[test]
fn quarantines_interruption_and_injected_faults_and_rejects_blank_review() {
    let baseline = verified_baseline();
    let mut quarantine = QuarantineStore::default();
    let mut session = TrialSession::start(baseline, &quarantine, 1_000).unwrap();

    assert_eq!(
        session
            .apply(
                TrialEvent::Interrupted {
                    at_ms: 2_000,
                    detail: "controller restart during trial".into(),
                },
                &mut quarantine,
            )
            .unwrap(),
        TrialAction::QuarantineAndRestore {
            target_w: 20,
            fault: FaultKind::Interrupted,
        }
    );
    assert_eq!(
        session
            .apply(
                TrialEvent::ReviewRecovery {
                    at_ms: 3_000,
                    reviewer: " ".into(),
                    restoration_verified: true,
                    note: "ok".into(),
                },
                &mut quarantine,
            )
            .unwrap(),
        TrialAction::RefusedUnverifiedRecovery
    );
    assert_eq!(
        session
            .apply(
                TrialEvent::ReviewRecovery {
                    at_ms: 4_000,
                    reviewer: "operator".into(),
                    restoration_verified: true,
                    note: "verified baseline after restart".into(),
                },
                &mut quarantine,
            )
            .unwrap(),
        TrialAction::RecoveryRecorded
    );
}
