use super::{Report, metric, policy};
use serde_json::{Value, json};
use std::path::Path;
use tuf_core::benchmark::ab::{AbAbort, AbEvidence, ComparisonKind, RestorationStatus};

fn comparison_label(kind: ComparisonKind) -> &'static str {
    match kind {
        ComparisonKind::Repeat => "Repeat comparison · no CPU setting changed",
        ComparisonKind::SingleSetting => "Single CPU setting changed",
        ComparisonKind::WorkloadComparison => "Workload comparison · multiple CPU settings changed",
    }
}

#[doc = include_str!("../../../core/docs/benchmark-ab.md")]
pub fn format_evidence(
    evidence: &AbEvidence,
    policy_files_checked: bool,
) -> Result<Report, &'static str> {
    evidence.validate()?;
    let a = &evidence.session.baseline;
    let b = &evidence.session.candidate;
    let conditions = &a.conditions;
    let origin = if evidence.hardware_verified {
        "Hardware-verified"
    } else {
        "Offline/synthetic · not hardware-verified"
    };
    let mut lines = vec![
        format!(
            "{origin} · {} runs per configuration · median [min–max]",
            evidence.summary.repetitions
        ),
        format!(
            "{} revision {} → {} revision {}",
            a.workload, a.revision, b.workload, b.revision
        ),
        format!(
            "{} · {} threads × {} batches · {:?} · {:?} · {:?}",
            conditions.fixture,
            conditions.threads,
            conditions.batches,
            conditions.source,
            conditions.platform,
            conditions.gpu_mode
        ),
        metric("Duration", "ms", &evidence.summary.elapsed_ms),
        evidence.summary.package_mj.as_ref().map_or_else(
            || "CPU package energy unavailable · no efficiency comparison".to_owned(),
            |m| metric("CPU package energy", "mJ", m),
        ),
        format!(
            "Starts {}–{} m°C · sampled peaks {} → {} m°C",
            evidence.summary.start_mc.min,
            evidence.summary.start_mc.max,
            evidence.summary.peak_mc[0],
            evidence.summary.peak_mc[1]
        ),
        comparison_label(evidence.summary.comparison_kind).to_owned(),
        "Restoration independently verified · CO readback unavailable · Not a stability guarantee"
            .to_owned(),
        if policy_files_checked {
            "Policy files match reported revisions, CPU and platform · Other policy targets agree · Not hardware readback"
        } else {
            "Workload labels and settings not checked against policy files"
        }
        .to_owned(),
    ];
    if !evidence.summary.changed_cpu_settings.is_empty() {
        lines.push(format!(
            "Changed CPU settings: {}",
            evidence.summary.changed_cpu_settings.join(", ")
        ));
    }
    let data = json!({
        "kind": "cpu_benchmark_ab_evidence",
        "version": evidence.version,
        "evidence": evidence,
        "policy_files_checked": policy_files_checked,
        "lines": lines,
        "writable": false
    });
    Ok(Report { data, lines })
}

#[must_use]
pub fn format_abort(abort: &AbAbort) -> Value {
    let restoration_line = match &abort.restoration {
        RestorationStatus::NotNeeded => "Restoration not needed · settings untouched".to_owned(),
        RestorationStatus::Verified => "Baseline restoration independently verified".to_owned(),
        RestorationStatus::Failed { reason } => {
            format!("Restoration unverified · manual recovery required · {reason}")
        }
    };
    let lines = vec![
        format!(
            "CPU A/B benchmark aborted · completed {} steps · no comparable result",
            abort.completed_steps
        ),
        format!("Failed phase: {:?}", abort.failed_phase),
        format!("Reason: {:?}", abort.reason),
        restoration_line,
    ];
    json!({
        "kind": "cpu_benchmark_ab_aborted",
        "comparable": false,
        "reason": abort.reason,
        "failed_phase": abort.failed_phase,
        "completed_steps": abort.completed_steps,
        "restoration": abort.restoration,
        "trace": abort.trace,
        "lines": lines,
        "writable": false
    })
}

#[doc = include_str!("../../../core/docs/benchmark-ab.md")]
pub fn load_evidence(
    path: &Path,
    policies: Option<(&Path, &Path)>,
) -> Result<Report, &'static str> {
    let input = crate::snapshot::load(path)
        .ok_or("expected a local CPU A/B evidence JSON file with unique keys")?;
    let evidence: AbEvidence =
        serde_json::from_value(input).map_err(|_| "invalid CPU A/B evidence format")?;
    let experiment = evidence.validate()?;
    let comparison = experiment.compare()?;
    if let Some((left, right)) = policies {
        comparison.check_policies(&policy(left)?, &policy(right)?)?;
    }
    format_evidence(&evidence, policies.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tuf_core::{
        benchmark::{
            Conditions, Configuration, Entry, Outcome, PackageMeter, Run, Session, Side,
            ab::{AbFailureReason, AbPhase},
        },
        graphics::Mode,
        policy::{CpuSettings, Epp, PlatformProfile, PowerSource},
    };

    fn sample_session() -> Session {
        let conditions = Conditions {
            machine: "FA507UI-8945H-synthetic".to_owned(),
            bios: "fixture".to_owned(),
            kernel: "test-1".to_owned(),
            gpu_driver: "fixture".to_owned(),
            source: PowerSource::Ac,
            platform: PlatformProfile::Balanced,
            gpu_mode: Mode::Hybrid,
            cooling: "factory".to_owned(),
            gpu_policy: "default".to_owned(),
            display: "internal-60".to_owned(),
            fixture: "pbkdf2-sha256-10k-ring-v1".to_owned(),
            charging: false,
            meter: Some(PackageMeter::CpuPackageCounter),
            threads: 1,
            batches: 32,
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
        let mut cand_cpu = base_cpu;
        cand_cpu.sustained_power_w = 25;
        let mut sequence = Vec::new();
        for step in 0..8_u64 {
            let side = if step.is_multiple_of(2) {
                Side::Baseline
            } else {
                Side::Candidate
            };
            sequence.push(Entry {
                side,
                warmup: step < 2,
                start_ms: step * 2_000,
                run: Run {
                    outcome: Outcome::Correct,
                    elapsed_ms: if side == Side::Baseline { 100 } else { 80 },
                    start_mc: 45_000,
                    peak_mc: 60_000,
                    package_mj: Some(if side == Side::Baseline { 200 } else { 220 }),
                },
            });
        }
        Session {
            version: 2,
            baseline: Configuration {
                workload: "compile".to_owned(),
                revision: 1,
                cpu: base_cpu,
                conditions: conditions.clone(),
            },
            candidate: Configuration {
                workload: "compile".to_owned(),
                revision: 2,
                cpu: cand_cpu,
                conditions,
            },
            repetitions: 3,
            sequence,
            outcome: "completed".to_owned(),
            restoration: "verified".to_owned(),
        }
    }

    #[test]
    fn evidence_round_trips_and_rejects_tampering() {
        let evidence = AbEvidence::from_verified_session(sample_session(), false).unwrap();
        let report = format_evidence(&evidence, false).unwrap();
        assert_eq!(report.data["kind"], "cpu_benchmark_ab_evidence");
        assert!(
            report
                .lines
                .iter()
                .any(|l| l.contains("not hardware-verified"))
        );
        assert!(
            report
                .lines
                .iter()
                .any(|l| l.contains("Restoration independently verified"))
        );

        let dir = std::env::temp_dir().join(format!("ab-proto-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("evidence.json");
        fs::write(&file, serde_json::to_vec(&evidence).unwrap()).unwrap();
        let loaded = load_evidence(&file, None).unwrap();
        assert_eq!(loaded.data["version"], 1);

        let mut bad = evidence;
        bad.restoration_verified = false;
        fs::write(&file, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(load_evidence(&file, None).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn abort_formatting_marks_incomparable_and_shows_restoration() {
        let abort = AbAbort {
            reason: AbFailureReason::Cancelled,
            failed_phase: AbPhase::Running {
                side: Side::Candidate,
                warmup: false,
                step: 3,
            },
            completed_steps: 3,
            restoration: RestorationStatus::Verified,
            trace: vec![AbPhase::Validating, AbPhase::Restoring, AbPhase::Aborted],
        };
        let value = format_abort(&abort);
        assert_eq!(value["kind"], "cpu_benchmark_ab_aborted");
        assert_eq!(value["comparable"], false);
        assert!(
            value["lines"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| l.as_str().unwrap().contains("independently verified"))
        );
    }
}
