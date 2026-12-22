use super::{
    GateBlocker, GateVerdict, MAX_EVIDENCE_AGE_MS, ObservedContext, Prerequisite,
    PrerequisiteStatus, TrialBounds, TrialControl, TrialSpec,
    gate::{EvidenceBundle, EvidenceInput, GateRequest, evaluate_gate},
};
use crate::{
    benchmark::{Experiment, Session},
    graphics::Mode,
    policy::{CpuPolicy, CpuSettings, Epp, Layer, PlatformProfile, PolicyStore, PowerSource},
};
use std::collections::BTreeSet;

const ORDERED_FIXTURE: &str = include_str!("../../../../docs/examples/benchmark-session.json");
const GROUPED_FIXTURE: &str = include_str!("../../../../docs/examples/benchmark.json");

pub(super) fn policy_pair() -> (PolicyStore, PolicyStore) {
    let mut base = PolicyStore {
        revision: 1,
        ..PolicyStore::default()
    };
    let base_cpu = CpuSettings {
        sustained_power_w: 20,
        slow_ppt_w: 30,
        fast_ppt_w: 35,
        temperature_limit_c: 85,
        curve_optimizer_steps: 0,
        boost: true,
        epp: Epp::BalancePerformance,
    };
    base.presets.cpu.insert("compile_base".into(), base_cpu);
    base.workloads.get_mut("compile").unwrap().variants.insert(
        PowerSource::Ac,
        Layer {
            cpu: CpuPolicy::Preset("compile_base".into()),
            ..Layer::default()
        },
    );

    let mut cand = base.clone();
    cand.revision = 6;
    let cand_cpu = CpuSettings {
        sustained_power_w: 25,
        ..base_cpu
    };
    cand.presets.cpu.insert("compile_cand".into(), cand_cpu);
    cand.workloads.get_mut("compile").unwrap().variants.insert(
        PowerSource::Ac,
        Layer {
            cpu: CpuPolicy::Preset("compile_cand".into()),
            ..Layer::default()
        },
    );
    (base, cand)
}

pub(super) fn observed_context() -> ObservedContext {
    ObservedContext {
        machine: "FA507UI-8945H-synthetic".into(),
        bios: "fixture".into(),
        kernel: "test-1".into(),
        gpu_driver: "fixture".into(),
        source: PowerSource::Ac,
        platform: PlatformProfile::Balanced,
        gpu_mode: Mode::Hybrid,
        cooling: "factory".into(),
        charging: false,
    }
}

pub(super) fn valid_bounds() -> TrialBounds {
    TrialBounds {
        min_power_w: 15,
        max_power_w: 20,
        step_w: 2,
        target_temp_c: 76,
        max_temp_c: 85,
        max_duration_ms: 120_000,
        max_steps: 6,
        cooldown_between_steps_ms: 10_000,
        sensor_max_age_ms: 1_000,
    }
}

pub(super) fn valid_spec() -> TrialSpec {
    TrialSpec {
        opt_in: true,
        workload: "compile".into(),
        revision: 1,
        controls: vec![TrialControl::SustainedPowerLimit],
        bounds: valid_bounds(),
        max_evidence_age_ms: 3_600_000,
    }
}

pub(super) fn synthetic_all_prereqs() -> PrerequisiteStatus {
    PrerequisiteStatus {
        proven: BTreeSet::from(Prerequisite::ALL),
    }
}

pub(super) fn ordered_session() -> Session {
    serde_json::from_str(ORDERED_FIXTURE).unwrap()
}

#[test]
fn eligible_only_when_all_offline_gate_requirements_pass() {
    let (base, cand) = policy_pair();
    let spec = valid_spec();
    let observed = observed_context();
    let prereqs = synthetic_all_prereqs();
    let verdict = evaluate_gate(GateRequest {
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
        now_ms: 61_000,
    });
    assert!(verdict.is_eligible(), "{verdict:?}");
}

#[test]
fn current_fa507ui_prerequisites_always_return_unavailable() {
    let (base, cand) = policy_pair();
    let spec = valid_spec();
    let observed = observed_context();
    let prereqs = PrerequisiteStatus::current_fa507ui();
    let verdict = evaluate_gate(GateRequest {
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
        now_ms: 61_000,
    });
    match verdict {
        GateVerdict::Unavailable { blockers } => {
            for expected in [
                Prerequisite::FixedPolicyAbVerified,
                Prerequisite::CpuFaultRecoveryVerified,
                Prerequisite::CoolingSettlingVerified,
                Prerequisite::ExclusiveOwnershipVerified,
            ] {
                assert!(blockers.contains(&GateBlocker::UnprovenPrerequisite(expected)));
            }
        }
        GateVerdict::Eligible { .. } => panic!("must remain unavailable without physical proof"),
    }
}

#[test]
fn rejects_missing_unordered_v1_and_unverifiable_policies() {
    let (base, cand) = policy_pair();
    let spec = valid_spec();
    let observed = observed_context();
    let prereqs = synthetic_all_prereqs();

    let missing = evaluate_gate(GateRequest {
        spec: &spec,
        evidence: EvidenceBundle {
            input: EvidenceInput::Missing,
            captured_at_ms: 1_000,
            baseline_policy: Some(&base),
            candidate_policy: Some(&cand),
        },
        current_policy: &base,
        observed: &observed,
        prerequisites: &prereqs,
        now_ms: 2_000,
    });
    assert!(matches!(
        missing,
        GateVerdict::Unavailable { ref blockers }
            if blockers.contains(&GateBlocker::MissingBaselineEvidence)
    ));

    let grouped: Experiment = serde_json::from_str(GROUPED_FIXTURE).unwrap();
    let v1 = evaluate_gate(GateRequest {
        spec: &spec,
        evidence: EvidenceBundle {
            input: EvidenceInput::UnorderedV1(Box::new(grouped)),
            captured_at_ms: 1_000,
            baseline_policy: Some(&base),
            candidate_policy: Some(&cand),
        },
        current_policy: &base,
        observed: &observed,
        prerequisites: &prereqs,
        now_ms: 2_000,
    });
    assert!(matches!(
        v1,
        GateVerdict::Unavailable { ref blockers }
            if blockers.contains(&GateBlocker::UnverifiableRunOrderOrRestoration)
    ));

    let no_policies = evaluate_gate(GateRequest {
        spec: &spec,
        evidence: EvidenceBundle {
            input: EvidenceInput::OrderedV2(Box::new(ordered_session())),
            captured_at_ms: 1_000,
            baseline_policy: None,
            candidate_policy: Some(&cand),
        },
        current_policy: &base,
        observed: &observed,
        prerequisites: &prereqs,
        now_ms: 2_000,
    });
    assert!(matches!(
        no_policies,
        GateVerdict::Unavailable { ref blockers }
            if blockers.contains(&GateBlocker::UnverifiablePolicies)
    ));
}

#[test]
fn rejects_stale_evidence_stale_revision_and_wrong_hardware_or_source() {
    let (base, cand) = policy_pair();
    let spec = valid_spec();
    let observed = observed_context();
    let prereqs = synthetic_all_prereqs();

    let stale = evaluate_gate(GateRequest {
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
        now_ms: 1_000 + spec.max_evidence_age_ms + 1,
    });
    assert!(matches!(
        stale,
        GateVerdict::Unavailable { ref blockers }
            if blockers.contains(&GateBlocker::StaleBaselineEvidence)
    ));

    let mut newer_store = base.clone();
    newer_store.revision = 2;
    let stale_rev = evaluate_gate(GateRequest {
        spec: &spec,
        evidence: EvidenceBundle {
            input: EvidenceInput::OrderedV2(Box::new(ordered_session())),
            captured_at_ms: 1_000,
            baseline_policy: Some(&base),
            candidate_policy: Some(&cand),
        },
        current_policy: &newer_store,
        observed: &observed,
        prerequisites: &prereqs,
        now_ms: 2_000,
    });
    assert!(matches!(
        stale_rev,
        GateVerdict::Unavailable { ref blockers }
            if blockers.contains(&GateBlocker::StaleBaselineRevision)
    ));

    let mut wrong_hw = observed;
    wrong_hw.machine = "OTHER-LAPTOP".into();
    wrong_hw.source = PowerSource::Battery;
    let mismatch = evaluate_gate(GateRequest {
        spec: &spec,
        evidence: EvidenceBundle {
            input: EvidenceInput::OrderedV2(Box::new(ordered_session())),
            captured_at_ms: 1_000,
            baseline_policy: Some(&base),
            candidate_policy: Some(&cand),
        },
        current_policy: &base,
        observed: &wrong_hw,
        prerequisites: &prereqs,
        now_ms: 2_000,
    });
    assert!(matches!(
        mismatch,
        GateVerdict::Unavailable { ref blockers }
            if blockers.contains(&GateBlocker::UnsupportedPowerSource)
                && blockers
                    .iter()
                    .any(|b| matches!(b, GateBlocker::HardwareMismatch(_)))
    ));
}

#[test]
fn rejects_demand_escalation_invalid_bounds_and_unsupported_controls() {
    let (base, cand) = policy_pair();
    let observed = observed_context();
    let prereqs = synthetic_all_prereqs();

    let mut spec = valid_spec();
    spec.opt_in = false;
    spec.bounds.max_power_w = 25;
    spec.bounds.max_temp_c = 88;
    spec.bounds.step_w = 0;
    spec.max_evidence_age_ms = MAX_EVIDENCE_AGE_MS + 1;
    spec.controls = vec![
        TrialControl::CurveOptimizer,
        TrialControl::CpuBoost,
        TrialControl::DynamicBoost,
        TrialControl::MuxSwitch,
    ];

    let verdict = evaluate_gate(GateRequest {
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
        now_ms: 2_000,
    });
    match verdict {
        GateVerdict::Unavailable { blockers } => {
            assert!(blockers.contains(&GateBlocker::OptInRequired));
            assert!(blockers.contains(&GateBlocker::UnsupportedControl(
                TrialControl::CurveOptimizer
            )));
            assert!(blockers.contains(&GateBlocker::UnsupportedControl(TrialControl::CpuBoost)));
            assert!(
                blockers.contains(&GateBlocker::UnsupportedControl(TrialControl::DynamicBoost))
            );
            assert!(blockers.contains(&GateBlocker::UnsupportedControl(TrialControl::MuxSwitch)));
            assert!(
                blockers
                    .iter()
                    .any(|b| matches!(b, GateBlocker::DemandEscalationRefused(_)))
            );
            assert!(
                blockers
                    .iter()
                    .any(|b| matches!(b, GateBlocker::InvalidBounds(_)))
            );
        }
        GateVerdict::Eligible { .. } => panic!("invalid spec must be rejected"),
    }
}
