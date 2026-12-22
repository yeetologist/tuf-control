use super::{
    GateBlocker, GateVerdict, MAX_EVIDENCE_AGE_MS, MAX_SENSOR_AGE_MS, MAX_STEP_W,
    MAX_TARGET_TEMP_C, MAX_TRIAL_DURATION_MS, MAX_TRIAL_STEPS, MIN_SENSOR_AGE_MS,
    MIN_STEP_INTERVAL_MS, MIN_STEP_W, MIN_TARGET_TEMP_C, MIN_TRIAL_DURATION_MS, ObservedContext,
    PrerequisiteStatus, TrialBounds, TrialControl, TrialSpec, VerifiedBaseline,
};
use crate::{
    benchmark::{Comparison, Experiment, Session},
    graphics::Mode,
    policy::{CpuSettings, PlatformProfile, PolicyStore, PowerSource, Resolved},
};
use serde::Deserialize;

pub enum EvidenceInput {
    Missing,
    UnorderedV1(Box<Experiment>),
    OrderedV2(Box<Session>),
}

pub struct EvidenceBundle<'a> {
    pub input: EvidenceInput,
    pub captured_at_ms: u64,
    pub baseline_policy: Option<&'a PolicyStore>,
    pub candidate_policy: Option<&'a PolicyStore>,
}

pub struct GateRequest<'a> {
    pub spec: &'a TrialSpec,
    pub evidence: EvidenceBundle<'a>,
    pub current_policy: &'a PolicyStore,
    pub observed: &'a ObservedContext,
    pub prerequisites: &'a PrerequisiteStatus,
    pub now_ms: u64,
}

#[derive(Deserialize)]
struct ExtractedConditions {
    machine: String,
    bios: String,
    kernel: String,
    gpu_driver: String,
    source: PowerSource,
    platform: PlatformProfile,
    gpu_mode: Mode,
    cooling: String,
    charging: bool,
}

#[derive(Deserialize)]
struct ExtractedConfig {
    workload: String,
    revision: u64,
    cpu: CpuSettings,
    conditions: ExtractedConditions,
}

#[derive(Deserialize)]
struct ExtractedComparison {
    baseline: ExtractedConfig,
    candidate: ExtractedConfig,
    repetitions: usize,
}

fn check_controls_and_prereqs(
    spec: &TrialSpec,
    prerequisites: &PrerequisiteStatus,
    blockers: &mut Vec<GateBlocker>,
) {
    if !spec.opt_in {
        blockers.push(GateBlocker::OptInRequired);
    }
    if spec.controls.is_empty() {
        blockers.push(GateBlocker::EmptyControlSet);
    }
    for &control in &spec.controls {
        if !control.supported_offline() {
            blockers.push(GateBlocker::UnsupportedControl(control));
        }
    }
    for missing in prerequisites.missing() {
        blockers.push(GateBlocker::UnprovenPrerequisite(missing));
    }
}

fn check_staleness(
    captured_at_ms: u64,
    now_ms: u64,
    max_evidence_age_ms: u64,
    blockers: &mut Vec<GateBlocker>,
) {
    if max_evidence_age_ms == 0 || max_evidence_age_ms > MAX_EVIDENCE_AGE_MS {
        blockers.push(GateBlocker::InvalidBounds(
            "max_evidence_age_ms outside 1..=7d".into(),
        ));
        return;
    }
    match now_ms.checked_sub(captured_at_ms) {
        Some(age) if age <= max_evidence_age_ms => {}
        _ => blockers.push(GateBlocker::StaleBaselineEvidence),
    }
}

fn check_bounds(bounds: TrialBounds, baseline: CpuSettings, blockers: &mut Vec<GateBlocker>) {
    if !(10..=45).contains(&bounds.min_power_w)
        || !(10..=45).contains(&bounds.max_power_w)
        || bounds.min_power_w > bounds.max_power_w
    {
        blockers.push(GateBlocker::InvalidBounds(
            "power bounds outside validated 10..=45 W range".into(),
        ));
    }
    if bounds.max_power_w > baseline.sustained_power_w
        || bounds.max_power_w > baseline.slow_ppt_w
        || bounds.max_power_w > baseline.fast_ppt_w
    {
        blockers.push(GateBlocker::DemandEscalationRefused(
            "adaptive max_power_w exceeds verified fixed-policy baseline".into(),
        ));
    }
    if !(MIN_STEP_W..=MAX_STEP_W).contains(&bounds.step_w) {
        blockers.push(GateBlocker::InvalidBounds("step_w outside 1..=5 W".into()));
    }
    if !(MIN_TARGET_TEMP_C..=MAX_TARGET_TEMP_C).contains(&bounds.target_temp_c)
        || !(70..92).contains(&bounds.max_temp_c)
        || bounds.target_temp_c >= bounds.max_temp_c
    {
        blockers.push(GateBlocker::InvalidBounds(
            "temperature target or ceiling outside safe bounds".into(),
        ));
    }
    if bounds.max_temp_c > baseline.temperature_limit_c {
        blockers.push(GateBlocker::DemandEscalationRefused(
            "adaptive max_temp_c exceeds fixed-policy baseline limit".into(),
        ));
    }
    if !(MIN_TRIAL_DURATION_MS..=MAX_TRIAL_DURATION_MS).contains(&bounds.max_duration_ms)
        || !(1..=MAX_TRIAL_STEPS).contains(&bounds.max_steps)
        || bounds.cooldown_between_steps_ms < MIN_STEP_INTERVAL_MS
        || !(MIN_SENSOR_AGE_MS..=MAX_SENSOR_AGE_MS).contains(&bounds.sensor_max_age_ms)
    {
        blockers.push(GateBlocker::InvalidBounds(
            "duration, step budget, cooldown or sensor freshness outside bounds".into(),
        ));
    }
}

fn check_context(
    conditions: &ExtractedConditions,
    observed: &ObservedContext,
    blockers: &mut Vec<GateBlocker>,
) {
    if observed.source != PowerSource::Ac || conditions.source != PowerSource::Ac {
        blockers.push(GateBlocker::UnsupportedPowerSource);
    }
    if conditions.machine != observed.machine
        || conditions.bios != observed.bios
        || conditions.kernel != observed.kernel
        || conditions.gpu_driver != observed.gpu_driver
    {
        blockers.push(GateBlocker::HardwareMismatch(
            "machine, BIOS, kernel or GPU driver differs from baseline evidence".into(),
        ));
    }
    if conditions.platform != observed.platform
        || conditions.gpu_mode != observed.gpu_mode
        || conditions.cooling != observed.cooling
        || conditions.charging != observed.charging
    {
        blockers.push(GateBlocker::EnvironmentMismatch(
            "platform, GPU mode, cooling or charging state differs from baseline evidence".into(),
        ));
    }
}

fn check_current_policy(
    spec: &TrialSpec,
    baseline: &ExtractedConfig,
    candidate: &ExtractedConfig,
    current_policy: &PolicyStore,
    blockers: &mut Vec<GateBlocker>,
) {
    if baseline.cpu.curve_optimizer_steps != 0 || candidate.cpu.curve_optimizer_steps != 0 {
        blockers.push(GateBlocker::UnsupportedControl(
            TrialControl::CurveOptimizer,
        ));
    }
    if baseline.workload != spec.workload || baseline.revision != spec.revision {
        blockers.push(GateBlocker::UnmatchedBaselinePolicy(
            "requested workload or revision does not match baseline evidence".into(),
        ));
    }
    if !current_policy.valid() || current_policy.revision != baseline.revision {
        blockers.push(GateBlocker::StaleBaselineRevision);
        return;
    }
    let Some(work) = current_policy.workloads.get(&spec.workload) else {
        blockers.push(GateBlocker::UnmatchedBaselinePolicy(
            "current policy store lacks requested workload".into(),
        ));
        return;
    };
    match current_policy.resolve_workload(&spec.workload, work, PowerSource::Ac, false) {
        Ok(resolved)
            if resolved.cpu == Resolved::Set(baseline.cpu)
                && resolved.platform == Resolved::Set(baseline.conditions.platform)
                && resolved.warnings.is_empty()
                && !resolved.dynamic_boost_trial => {}
        _ => blockers.push(GateBlocker::UnmatchedBaselinePolicy(
            "current saved policy resolves differently from baseline evidence".into(),
        )),
    }
}

fn extract_comparison(comparison: &Comparison<'_>) -> Result<ExtractedComparison, GateBlocker> {
    let value = serde_json::to_value(comparison).map_err(|_| {
        GateBlocker::InvalidBenchmarkEvidence("comparison serialization failed".into())
    })?;
    serde_json::from_value(value)
        .map_err(|_| GateBlocker::InvalidBenchmarkEvidence("comparison structure mismatch".into()))
}

#[doc = include_str!("../../docs/adaptive.md")]
#[must_use]
pub fn evaluate_gate(request: GateRequest<'_>) -> GateVerdict {
    let mut blockers = Vec::new();
    check_controls_and_prereqs(request.spec, request.prerequisites, &mut blockers);
    check_staleness(
        request.evidence.captured_at_ms,
        request.now_ms,
        request.spec.max_evidence_age_ms,
        &mut blockers,
    );

    let experiment = match request.evidence.input {
        EvidenceInput::Missing => {
            blockers.push(GateBlocker::MissingBaselineEvidence);
            return GateVerdict::Unavailable { blockers };
        }
        EvidenceInput::UnorderedV1(_) => {
            blockers.push(GateBlocker::UnverifiableRunOrderOrRestoration);
            return GateVerdict::Unavailable { blockers };
        }
        EvidenceInput::OrderedV2(session) => match Experiment::try_from(*session) {
            Ok(experiment) => experiment,
            Err(err) => {
                blockers.push(GateBlocker::InvalidBenchmarkEvidence(err.into()));
                return GateVerdict::Unavailable { blockers };
            }
        },
    };

    let comparison = match experiment.compare() {
        Ok(comparison) => comparison,
        Err(err) => {
            blockers.push(GateBlocker::InvalidBenchmarkEvidence(err.into()));
            return GateVerdict::Unavailable { blockers };
        }
    };

    match (
        request.evidence.baseline_policy,
        request.evidence.candidate_policy,
    ) {
        (Some(base), Some(cand)) => {
            if let Err(err) = comparison.check_policies(base, cand) {
                blockers.push(GateBlocker::PolicyCrossCheckFailed(err.into()));
            }
        }
        _ => blockers.push(GateBlocker::UnverifiablePolicies),
    }

    let extracted = match extract_comparison(&comparison) {
        Ok(extracted) => extracted,
        Err(blocker) => {
            blockers.push(blocker);
            return GateVerdict::Unavailable { blockers };
        }
    };

    check_context(
        &extracted.baseline.conditions,
        request.observed,
        &mut blockers,
    );
    check_current_policy(
        request.spec,
        &extracted.baseline,
        &extracted.candidate,
        request.current_policy,
        &mut blockers,
    );
    check_bounds(request.spec.bounds, extracted.baseline.cpu, &mut blockers);

    if !blockers.is_empty() {
        return GateVerdict::Unavailable { blockers };
    }

    GateVerdict::Eligible {
        baseline: Box::new(VerifiedBaseline {
            workload: extracted.baseline.workload,
            revision: extracted.baseline.revision,
            baseline_cpu: extracted.baseline.cpu,
            candidate_cpu: extracted.candidate.cpu,
            context: request.observed.clone(),
            captured_at_ms: request.evidence.captured_at_ms,
            repetitions: extracted.repetitions,
            bounds: request.spec.bounds,
        }),
    }
}
