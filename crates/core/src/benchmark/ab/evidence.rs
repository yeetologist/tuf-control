use crate::{
    benchmark::{Experiment, Metric, Range, Session},
    policy::CpuSettings,
};
use serde::{Deserialize, Serialize};

pub const EVIDENCE_VERSION: u8 = 1;
const PACKAGE_DOMAIN: &str = "cpu_package_counter";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComparisonKind {
    Repeat,
    SingleSetting,
    WorkloadComparison,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SummarySnapshot {
    pub repetitions: usize,
    pub start_mc: Range,
    pub elapsed_ms: Metric,
    pub package_mj: Option<Metric>,
    pub peak_mc: [u32; 2],
    pub changed_cpu_settings: Vec<String>,
    pub comparison_kind: ComparisonKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbEvidence {
    pub version: u8,
    pub session: Session,
    pub summary: SummarySnapshot,
    pub co_readback: Option<i8>,
    pub energy_domain: Option<String>,
    pub restoration_verified: bool,
    pub hardware_verified: bool,
    pub stability_claim: bool,
}

#[must_use]
pub fn changed_cpu_settings(baseline: CpuSettings, candidate: CpuSettings) -> Vec<String> {
    [
        (
            "sustained_power_w",
            baseline.sustained_power_w != candidate.sustained_power_w,
        ),
        ("slow_ppt_w", baseline.slow_ppt_w != candidate.slow_ppt_w),
        ("fast_ppt_w", baseline.fast_ppt_w != candidate.fast_ppt_w),
        (
            "temperature_limit_c",
            baseline.temperature_limit_c != candidate.temperature_limit_c,
        ),
        (
            "curve_optimizer_steps",
            baseline.curve_optimizer_steps != candidate.curve_optimizer_steps,
        ),
        ("boost", baseline.boost != candidate.boost),
        ("epp", baseline.epp != candidate.epp),
    ]
    .into_iter()
    .filter(|&(_, changed)| changed)
    .map(|(name, _)| name.to_owned())
    .collect()
}

fn kind_for(changed: &[String]) -> ComparisonKind {
    match changed.len() {
        0 => ComparisonKind::Repeat,
        1 => ComparisonKind::SingleSetting,
        _ => ComparisonKind::WorkloadComparison,
    }
}

fn close_f64(left: f64, right: f64) -> bool {
    left.is_finite() && right.is_finite() && (left - right).abs() <= 1e-6
}

fn range_matches(left: &Range, right: &Range) -> bool {
    left.min == right.min && left.max == right.max && close_f64(left.median, right.median)
}

fn metric_matches(left: &Metric, right: &Metric) -> bool {
    range_matches(&left.baseline, &right.baseline)
        && range_matches(&left.candidate, &right.candidate)
        && left.ranges_overlap == right.ranges_overlap
        && close_f64(left.delta_percent, right.delta_percent)
}

impl AbEvidence {
    #[doc = include_str!("../../../docs/benchmark-ab.md")]
    pub fn from_verified_session(
        session: Session,
        hardware_verified: bool,
    ) -> Result<Self, &'static str> {
        if session.baseline.cpu.curve_optimizer_steps != 0
            || session.candidate.cpu.curve_optimizer_steps != 0
        {
            return Err("CPU A/B evidence excludes curve optimizer tuning");
        }
        let experiment = Experiment::try_from(session.clone())?;
        let comparison = experiment.compare()?;
        let changed = changed_cpu_settings(session.baseline.cpu, session.candidate.cpu);
        let comparison_kind = kind_for(&changed);
        let energy_domain = comparison
            .package_mj
            .as_ref()
            .map(|_| PACKAGE_DOMAIN.to_owned());
        let summary = SummarySnapshot {
            repetitions: comparison.repetitions,
            start_mc: comparison.start_mc,
            elapsed_ms: comparison.elapsed_ms,
            package_mj: comparison.package_mj,
            peak_mc: comparison.peak_mc,
            changed_cpu_settings: changed,
            comparison_kind,
        };
        Ok(Self {
            version: EVIDENCE_VERSION,
            session,
            summary,
            co_readback: None,
            energy_domain,
            restoration_verified: true,
            hardware_verified,
            stability_claim: false,
        })
    }

    #[doc = include_str!("../../../docs/benchmark-ab.md")]
    pub fn validate(&self) -> Result<Experiment, &'static str> {
        if self.version != EVIDENCE_VERSION
            || !self.restoration_verified
            || self.co_readback.is_some()
            || self.stability_claim
        {
            return Err("unverified, unsupported or invalid CPU A/B evidence contract");
        }
        let recomputed = Self::from_verified_session(self.session.clone(), self.hardware_verified)?;
        let energy_ok = match (&self.summary.package_mj, &recomputed.summary.package_mj) {
            (Some(a), Some(b)) => metric_matches(a, b),
            (None, None) => true,
            _ => false,
        };
        if self.energy_domain != recomputed.energy_domain
            || self.summary.repetitions != recomputed.summary.repetitions
            || !range_matches(&self.summary.start_mc, &recomputed.summary.start_mc)
            || !metric_matches(&self.summary.elapsed_ms, &recomputed.summary.elapsed_ms)
            || !energy_ok
            || self.summary.peak_mc != recomputed.summary.peak_mc
            || self.summary.changed_cpu_settings != recomputed.summary.changed_cpu_settings
            || self.summary.comparison_kind != recomputed.summary.comparison_kind
        {
            return Err("CPU A/B evidence summary does not match recorded session");
        }
        Experiment::try_from(self.session.clone())
    }
}
