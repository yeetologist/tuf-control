pub mod ab;
mod display;
pub use display::DisplayContext;
pub mod energy;
mod session;
pub mod window;

use crate::{
    cooling::State,
    cpu::{Frequency, Preview, Snapshot},
    graphics::Mode,
    policy::{
        CpuSettings, Epp, PlatformProfile, PolicyStore, PowerSource, Resolved, ResolvedCooling,
        ResolvedWorkload,
    },
    valid_id,
};
use serde::{Deserialize, Serialize};
pub use session::{Entry, Session, Side};

pub const BASELINE_BATCHES: u8 = 32;
pub const BASELINE_FIXTURE: &str = "pbkdf2-sha256-10k-ring-v1";
pub const MAX_BATCH_MS: u64 = 500;
pub const MAX_RUN_MS: u64 = 10_000;

#[doc=include_str!("../docs/benchmark.md")]
pub fn candidate(
    store: &PolicyStore,
    id: &str,
    revision: u64,
    cooling: State,
    frequency: &Frequency,
) -> Result<Snapshot, &'static str> {
    if revision == 0 || revision != store.revision || !store.valid() {
        return Err("expected the current saved policy revision");
    }
    let work = store.workloads.get(id).ok_or("unknown workload")?;
    let resolved = store
        .resolve_workload(id, work, PowerSource::Ac, false)
        .map_err(|_| "invalid AC workload")?;
    let preview = Preview::resolve(&resolved, cooling, frequency)
        .ok_or("incompatible CPU target, cooling or authorization")?;
    if preview.settings.curve_optimizer_steps != 0 || resolved.dynamic_boost_trial {
        return Err("benchmark candidates exclude CO tuning and Dynamic Boost trials");
    }
    let target = frequency
        .target(preview.settings)
        .ok_or("unsupported CPU settings")?;
    Ok(Snapshot {
        frequency: target,
        limits: preview.settings.into(),
    })
}

pub struct CandidateChanges {
    pub settings: Vec<&'static str>,
    pub epp_policies: Vec<usize>,
}

impl CandidateChanges {
    #[must_use]
    pub fn between(observed: &Snapshot, requested: &Snapshot) -> Option<Self> {
        let (before, after) = (&observed.frequency, &requested.frequency);
        if !before.compatible()
            || !after.compatible()
            || before.policies.len() != after.policies.len()
        {
            return None;
        }
        let mut epp_policies = Vec::new();
        for (id, (a, b)) in before.policies.iter().zip(&after.policies).enumerate() {
            if a.available != b.available {
                return None;
            }
            if a.epp != b.epp {
                epp_policies.push(id);
            }
        }
        let (a, b) = (observed.limits, requested.limits);
        let settings = [
            ("sustained_power_w", a.stapm_w != b.stapm_w),
            ("slow_ppt_w", a.slow_ppt_w != b.slow_ppt_w),
            ("fast_ppt_w", a.fast_ppt_w != b.fast_ppt_w),
            ("temperature_limit_c", a.tctl_c != b.tctl_c),
            ("boost", before.boost != after.boost),
            ("epp", !epp_policies.is_empty()),
        ]
        .into_iter()
        .filter_map(|(name, changed)| changed.then_some(name))
        .collect();
        Some(Self {
            settings,
            epp_policies,
        })
    }
}

pub const CUTOFF_MC: u32 = 92_000;
pub const START_SPAN_MC: u32 = 3000;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageMeter {
    CpuPackageCounter,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Conditions {
    pub machine: String,
    pub bios: String,
    pub kernel: String,
    pub gpu_driver: String,
    pub source: PowerSource,
    pub platform: PlatformProfile,
    pub gpu_mode: Mode,
    pub cooling: String,
    pub gpu_policy: String,
    pub display: String,
    pub fixture: String,
    pub charging: bool,
    pub meter: Option<PackageMeter>,
    pub threads: u8,
    pub batches: u16,
}

impl Conditions {
    #[must_use]
    pub fn valid(&self) -> bool {
        (1..=16).contains(&self.threads)
            && (1..=500).contains(&self.batches)
            && [
                &self.machine,
                &self.bios,
                &self.kernel,
                &self.gpu_driver,
                &self.cooling,
                &self.gpu_policy,
                &self.display,
                &self.fixture,
            ]
            .into_iter()
            .all(|id| {
                !id.is_empty()
                    && id.len() <= 96
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-+".contains(&c))
            })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    pub workload: String,
    pub revision: u64,
    pub cpu: CpuSettings,
    pub conditions: Conditions,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Correct,
    Incorrect,
    Interrupted,
    Cancelled,
    EnvironmentChanged,
    ThermalAbort,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub outcome: Outcome,
    pub elapsed_ms: u32,
    pub start_mc: u32,
    pub peak_mc: u32,
    pub package_mj: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Series {
    configuration: Configuration,
    runs: Vec<Run>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Experiment {
    version: u8,
    baseline: Series,
    candidate: Series,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub min: u32,
    pub median: f64,
    pub max: u32,
}

impl Range {
    fn measured(mut values: Vec<u32>) -> Option<Self> {
        values.sort_unstable();
        let (&min, &max) = (values.first()?, values.last()?);
        let mid = values.len() / 2;
        let median = if values.len().is_multiple_of(2) {
            f64::from(values[mid]).midpoint(f64::from(values[mid - 1]))
        } else {
            f64::from(values[mid])
        };
        Some(Self { min, median, max })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Metric {
    pub baseline: Range,
    pub candidate: Range,
    pub delta_percent: f64,
    pub ranges_overlap: bool,
}

impl Metric {
    fn new(baseline: Range, candidate: Range) -> Self {
        let ranges_overlap = baseline.max >= candidate.min && candidate.max >= baseline.min;
        let delta_percent = 100.0 * (candidate.median / baseline.median - 1.0);
        Self {
            baseline,
            candidate,
            delta_percent,
            ranges_overlap,
        }
    }
}

#[derive(Serialize)]
pub struct Comparison<'a> {
    pub start_mc: Range,
    baseline: &'a Configuration,
    candidate: &'a Configuration,
    pub repetitions: usize,
    pub elapsed_ms: Metric,
    pub package_mj: Option<Metric>,
    pub peak_mc: [u32; 2],
}

impl Run {
    fn validate(&self, meter: bool) -> Result<(), &'static str> {
        if self.outcome != Outcome::Correct {
            return Err("failed or interrupted run invalidates the experiment");
        }
        if self.elapsed_ms == 0
            || self.start_mc == 0
            || self.peak_mc < self.start_mc
            || self.peak_mc >= CUTOFF_MC
            || self.package_mj == Some(0)
            || (self.package_mj.is_some() && !meter)
        {
            return Err("invalid measurement, missing meter identity or thermal cutoff reached");
        }
        Ok(())
    }
}

impl Series {
    fn validate(&self) -> Result<(), &'static str> {
        let config = &self.configuration;
        if !config.conditions.valid()
            || !valid_id(&config.workload)
            || !config.cpu.valid()
            || config.cpu.epp == Epp::Platform
        {
            return Err("invalid benchmark configuration or unresolved CPU settings");
        }
        if !(3..=31).contains(&self.runs.len()) {
            return Err("expected 3–31 measured runs per configuration");
        }
        for run in &self.runs {
            run.validate(config.conditions.meter.is_some())?;
        }
        Ok(())
    }
    fn times(&self) -> Option<Range> {
        Range::measured(self.runs.iter().map(|r| r.elapsed_ms).collect())
    }
    fn energy(&self) -> Option<Range> {
        Range::measured(
            self.runs
                .iter()
                .map(|r| r.package_mj)
                .collect::<Option<_>>()?,
        )
    }
    fn peak(&self) -> u32 {
        self.runs
            .iter()
            .map(|r| r.peak_mc)
            .max()
            .unwrap_or_default()
    }
}

impl Configuration {
    fn resolve(&self, store: &PolicyStore) -> Result<ResolvedWorkload, &'static str> {
        if !store.valid() || self.revision != store.revision {
            return Err("invalid policy or mismatched revision");
        }
        let workload = store
            .workloads
            .get(&self.workload)
            .ok_or("missing reported workload")?;
        let work = store
            .resolve_workload(&self.workload, workload, self.conditions.source, false)
            .map_err(|_| "cannot resolve workload for reported supply")?;
        if work.cpu != Resolved::Set(self.cpu)
            || work.platform != Resolved::Set(self.conditions.platform)
            || !work.warnings.is_empty()
            || work.dynamic_boost_trial
        {
            return Err(
                "CPU settings or platform mismatch, clamped settings or Dynamic Boost trial",
            );
        }
        Ok(work)
    }
}

impl Comparison<'_> {
    #[doc=include_str!("../docs/benchmark.md")]
    pub fn check_policies(
        &self,
        baseline: &PolicyStore,
        candidate: &PolicyStore,
    ) -> Result<(), &'static str> {
        let a = self.baseline.resolve(baseline)?;
        let b = self.candidate.resolve(candidate)?;
        let cooling_matches = match (&a.cooling, &b.cooling) {
            (
                ResolvedCooling::Custom { curves: left, .. },
                ResolvedCooling::Custom { curves: right, .. },
            ) => left == right,
            _ => a.cooling == b.cooling,
        };
        if !cooling_matches || a.gpu != b.gpu || a.display_hz != b.display_hz {
            return Err("cooling, GPU or display policy differs between workloads");
        }
        Ok(())
    }
}

impl Experiment {
    #[doc=include_str!("../docs/benchmark.md")]
    pub fn compare(&self) -> Result<Comparison<'_>, &'static str> {
        if self.version != 1 {
            return Err("unsupported benchmark format");
        }
        let (a, b) = (&self.baseline, &self.candidate);
        a.validate()?;
        b.validate()?;
        if a.configuration.conditions != b.configuration.conditions || a.runs.len() != b.runs.len()
        {
            return Err("different benchmark conditions or repetition counts");
        }
        let starts = Range::measured(a.runs.iter().chain(&b.runs).map(|r| r.start_mc).collect())
            .ok_or("missing temperatures")?;
        if starts.max - starts.min > START_SPAN_MC {
            return Err("starting temperatures differ by more than 3 °C");
        }
        Ok(Comparison {
            start_mc: starts,
            baseline: &a.configuration,
            candidate: &b.configuration,
            repetitions: a.runs.len(),
            elapsed_ms: Metric::new(
                a.times().ok_or("missing baseline")?,
                b.times().ok_or("missing candidate")?,
            ),
            package_mj: a.energy().zip(b.energy()).map(|(a, b)| Metric::new(a, b)),
            peak_mc: [a.peak(), b.peak()],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn experiment() -> Experiment {
        let run = json!({"elapsed_ms":100,"start_mc":41000,"peak_mc":77000,"outcome":"correct","package_mj":2000});
        let series = json!({"configuration":{"workload":"compile","revision":1,"cpu":CpuSettings::default(),"conditions":{
            "machine":"synthetic","bios":"example","kernel":"kernel","gpu_driver":"test","source":"ac","platform":"balanced","gpu_mode":"Hybrid",
            "cooling":"factory","gpu_policy":"default","display":"internal","fixture":"example-v1","charging":false,"meter":"cpu_package_counter","threads":4,"batches":1
        }},"runs":[run,run,run]});
        serde_json::from_value(json!({"version":1,"baseline":series,"candidate":series})).unwrap()
    }

    fn ordered() -> serde_json::Value {
        let grouped = experiment();
        let sequence: Vec<_> = (0..8)
            .map(|i| {
                let side = if i % 2 == 0 { "baseline" } else { "candidate" };
                json!({"side":side,"warmup":i<2,"start_ms":i*1000,
                "run":{"elapsed_ms":if i<2 { 900 } else { 100 },"start_mc":41000,
                       "peak_mc":77000,"outcome":"correct","package_mj":2000}})
            })
            .collect();
        json!({"version":2,"baseline":grouped.baseline.configuration,
            "candidate":grouped.candidate.configuration,"repetitions":3,
            "sequence":sequence,"outcome":"completed","restoration":"verified"})
    }

    fn ordered_result(input: serde_json::Value) -> Result<Experiment, &'static str> {
        let session: Session = serde_json::from_value(input).unwrap();
        session.try_into()
    }

    #[test]
    fn reports_match_resolved_source_settings_not_just_revision_labels() {
        use crate::policy::{CpuPolicy, GpuPolicy, Layer};
        let e = experiment();
        let result = e.compare().unwrap();
        let mut store = PolicyStore {
            revision: 1,
            ..PolicyStore::default()
        };
        assert!(result.check_policies(&store, &store).is_err());
        let mut settings = CpuSettings {
            epp: Epp::Platform,
            ..CpuSettings::default()
        };
        store.presets.cpu.insert("build".into(), settings);
        store.workloads.get_mut("compile").unwrap().variants.insert(
            PowerSource::Ac,
            Layer {
                cpu: CpuPolicy::Preset("build".into()),
                ..Layer::default()
            },
        );
        assert!(result.check_policies(&store, &store).is_ok());
        let mut other = store.clone();
        other.revision += 1;
        assert!(result.check_policies(&other, &store).is_err());
        other = store.clone();
        other.workloads.get_mut("compile").unwrap().base.gpu = GpuPolicy::Stock;
        assert!(result.check_policies(&store, &other).is_err());
        settings.curve_optimizer_steps = -5;
        other = store.clone();
        other.presets.cpu.insert("build".into(), settings);
        assert!(result.check_policies(&store, &other).is_err());
    }

    #[test]
    fn candidate_differences_count_epp_once_and_preserve_policy_numbers() {
        let policy = json!({"boost":false,"driver":"amd-pstate-epp","governor":"powersave","epp":"power","available":["power","balance_power"]});
        let mut before = Snapshot {
            limits: CpuSettings::default().into(),
            frequency: serde_json::from_value(json!({"boost":false,"policies":vec![policy;16]}))
                .unwrap(),
        };
        let mut after = before.clone();
        let diff = CandidateChanges::between(&before, &after).unwrap();
        assert!(diff.settings.is_empty() && diff.epp_policies.is_empty());
        for id in [0, 3, 15] {
            after.frequency.policies[id].epp = "balance_power".into();
        }
        let diff = CandidateChanges::between(&before, &after).unwrap();
        assert_eq!(diff.settings, ["epp"]);
        assert_eq!(diff.epp_policies, [0, 3, 15]);
        before.frequency = before.frequency.with_boost(true);
        before.limits = crate::cpu::Limits {
            stapm_w: 65,
            slow_ppt_w: 70,
            fast_ppt_w: 80,
            tctl_c: 93,
        };
        assert_eq!(
            CandidateChanges::between(&before, &after).unwrap().settings,
            [
                "sustained_power_w",
                "slow_ppt_w",
                "fast_ppt_w",
                "temperature_limit_c",
                "boost",
                "epp"
            ]
        );
        before.frequency.policies[1]
            .available
            .push("performance".into());
        assert!(CandidateChanges::between(&before, &after).is_none());
        before.frequency.policies.pop();
        assert!(CandidateChanges::between(&before, &after).is_none());
    }

    #[test]
    fn candidate_never_substitutes_a_clamped_offset_or_changes_cooling() {
        use crate::policy::{CpuPolicy, Layer};
        let fan = json!({"enabled":false,"temp_c":vec![0;8],"pwm":vec![0;8]});
        let cooling =
            serde_json::from_value(json!({"profile":"balanced","cpu":fan,"gpu":fan})).unwrap();
        let frequency = serde_json::from_value(json!({"boost":false,"policies":[{
            "boost":false,"driver":"amd-pstate-epp","governor":"powersave","epp":"power","available":["power","balance_power"]
        }]})).unwrap();
        let mut store = PolicyStore {
            revision: 4,
            ..PolicyStore::default()
        };
        let target =
            |store: &PolicyStore, id, revision| candidate(store, id, revision, cooling, &frequency);
        let balanced = target(&store, "balanced", 4).unwrap();
        assert_eq!(balanced.limits.stapm_w, 20);
        assert_eq!(balanced.frequency.policies[0].epp, "balance_power");
        for (id, revision) in [
            ("balanced", 0),
            ("balanced", 3),
            ("missing", 4),
            ("gaming", 4),
        ] {
            assert!(target(&store, id, revision).is_err());
        }
        let mut ac = Layer {
            cpu: CpuPolicy::Inline(CpuSettings {
                curve_optimizer_steps: -5,
                ..CpuSettings::default()
            }),
            ..Layer::default()
        };
        store
            .workloads
            .get_mut("balanced")
            .unwrap()
            .variants
            .insert(PowerSource::Ac, ac.clone());
        assert!(target(&store, "balanced", 4).is_err());
        store.permissions.allow_undervolt = true;
        assert!(target(&store, "balanced", 4).is_err());
        ac.cpu = CpuPolicy::Inherit;
        ac.dynamic_boost_trial = Some(true);
        store
            .workloads
            .get_mut("balanced")
            .unwrap()
            .variants
            .insert(PowerSource::Ac, ac);
        assert!(target(&store, "balanced", 4).is_err());
    }

    #[test]
    fn warmups_are_checked_but_never_counted() {
        let mut input = ordered();
        input["sequence"][0]["run"]["package_mj"] = json!(null);
        input["sequence"][1]["run"]["start_mc"] = json!(44000);
        let session = ordered_result(input.clone()).unwrap();
        let comparison = session.compare().unwrap();
        assert_eq!(comparison.repetitions, 3);
        assert_eq!(comparison.elapsed_ms.baseline.max, 100);
        assert_eq!(comparison.start_mc.max, 41000);
        assert!(comparison.package_mj.is_some());
        input["sequence"][1]["run"]["start_mc"] = json!(44001);
        assert!(ordered_result(input).is_err());
    }

    #[test]
    fn session_rejects_partial_failed_or_misordered_reports() {
        for (path, change) in [
            ("/repetitions", json!(4)),
            ("/version", json!(1)),
            ("/outcome", json!("cancelled")),
            ("/restoration", json!("pending")),
            ("/sequence/0/run/outcome", json!("incorrect")),
            ("/sequence/1/run/peak_mc", json!(92000)),
            ("/sequence/3/run/outcome", json!("environment_changed")),
            ("/sequence/7/run/outcome", json!("interrupted")),
            ("/sequence/5/side", json!("baseline")),
            ("/sequence/2/warmup", json!(true)),
            ("/sequence/1/start_ms", json!(899)),
            ("/sequence/0/start_ms", json!(u64::MAX)),
            ("/sequence/7/start_ms", json!(126_101)),
        ] {
            let mut input = ordered();
            *input.pointer_mut(path).unwrap() = change;
            assert!(ordered_result(input).is_err(), "{path}");
        }
    }

    #[test]
    fn inclusive_cooldown_and_shared_configuration_checks() {
        let mut input = ordered();
        input["sequence"][7]["start_ms"] = json!(126_100);
        assert!(ordered_result(input.clone()).unwrap().compare().is_ok());
        input["candidate"]["conditions"]["charging"] = json!(true);
        assert!(ordered_result(input).unwrap().compare().is_err());
    }

    #[test]
    fn median_and_overlap_do_not_drop_missing_readings() {
        let mut e = experiment();
        e.candidate.runs[1].elapsed_ms = 20;
        e.candidate.runs[2].elapsed_ms = 80;
        e.candidate.runs[0].package_mj = None;
        let comparison = e.compare().unwrap();
        assert!(comparison.elapsed_ms.ranges_overlap);
        assert!((comparison.elapsed_ms.delta_percent + 20.0).abs() < 1e-6);
        assert!(comparison.package_mj.is_none());
        let even = Range::measured(vec![u32::MAX, 10, 11, 2]).unwrap();
        assert!((even.median - 10.5).abs() < f64::EPSILON);
    }

    #[test]
    fn invalid_results_are_not_averaged_away() {
        for outcome in [
            Outcome::Incorrect,
            Outcome::Interrupted,
            Outcome::Cancelled,
            Outcome::EnvironmentChanged,
            Outcome::ThermalAbort,
        ] {
            let mut e = experiment();
            e.baseline.runs[1].outcome = outcome;
            assert!(e.compare().is_err());
        }
        let mut e = experiment();
        e.candidate.runs[2].start_mc = 44_000;
        assert!(e.compare().is_ok());
        e.candidate.runs[2].start_mc += 1;
        assert!(e.compare().is_err());
        e.candidate.runs[2].start_mc = 41_000;
        e.candidate.runs[1].peak_mc = 92_000;
        assert!(e.compare().is_err());
    }

    #[test]
    fn fixed_work_and_environment_must_match() {
        let mut e = experiment();
        e.candidate.configuration.conditions.source = PowerSource::Battery;
        assert!(e.compare().is_err());
        e.baseline.configuration.conditions.source = PowerSource::Battery;
        assert!(e.compare().is_ok());
        e.baseline.configuration.conditions.gpu_mode = Mode::AsusMuxDgpu;
        assert!(e.compare().is_err());
        e.candidate.configuration.conditions.gpu_mode = Mode::AsusMuxDgpu;
        e.candidate.configuration.conditions.batches += 1;
        assert!(e.compare().is_err());
        e.candidate.configuration.conditions.batches -= 1;
        e.baseline.runs.pop();
        assert!(e.compare().is_err());
    }
}
