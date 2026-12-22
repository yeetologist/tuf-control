use serde_json::{Value, json};
use std::path::Path;
use tuf_core::{
    automation::{Decision, Lifetime, Replay, Scenario, Simulation, Step},
    policy::PolicyStore,
};

pub struct Simulator {
    pub scenario: Scenario,
    store: PolicyStore,
    custom: bool,
}

fn load_store(path: Option<&Path>) -> Option<PolicyStore> {
    match path {
        Some(path) => serde_json::from_value(crate::snapshot::load(path)?).ok(),
        None => Some(PolicyStore::default()),
    }
}

impl Simulator {
    #[must_use]
    pub fn load(path: &Path, policy: Option<&Path>) -> Option<Self> {
        let input = crate::snapshot::load(path)?;
        let use_stored_rules = input.get("rules").is_none();
        let mut scenario: Scenario = serde_json::from_value(input).ok()?;
        let store = load_store(policy)?;
        if use_stored_rules {
            scenario.rules.clone_from(&store.rules);
        }
        Some(Self {
            scenario,
            store,
            custom: policy.is_some(),
        })
    }

    #[must_use]
    pub fn report(&self) -> Option<Value> {
        let result = self.scenario.simulate(&self.store).ok()?;
        let mut report = json!(result);
        report["offline"] = json!(true);
        report["applied"] = json!(false);
        report["writable"] = json!(false);
        report["policy"] = json!(if self.custom { "file" } else { "templates" });
        report["lines"] = json!(lines(&result, self.custom));
        Some(report)
    }
}

fn reason(decision: &Decision) -> String {
    match decision {
        Decision::Recovery => "Recovery blocks workload changes".into(),
        Decision::Exclusive => "Exclusive session blocks workload changes".into(),
        Decision::Pinned { .. } => "Pinned selection".into(),
        Decision::Manual { .. } => "Manual override".into(),
        Decision::Command { .. } => "Command scope".into(),
        Decision::Paused => "Automation paused · no reset".into(),
        Decision::ConfirmingSource => {
            "Waiting for a confirming external power sample · No automatic selection".into()
        }
        Decision::Disabled => "Automation disabled".into(),
        Decision::Rule { rule, .. } => format!("Rule: {rule}"),
        Decision::SourceDefault { .. } => "Power-source default".into(),
        Decision::NoDefault => "No matching rule or power-source default".into(),
    }
}

fn lines(result: &Simulation, custom: bool) -> Vec<String> {
    let mut rows = vec![
        format!(
            "{} · {} · {} ms",
            if custom {
                "Policy file"
            } else {
                "Built-in templates"
            },
            result.source.as_str(),
            result.now_ms
        ),
        reason(&result.decision),
    ];
    rows.extend(details(result));
    rows
}

#[must_use]
pub fn central_lines(result: &Simulation, report: &Value) -> Vec<String> {
    let mut rows = vec![
        if report["application_sample"] == true {
            "Preview only · No workload applied · One window sample".into()
        } else {
            "Preview only · No workload applied · Applications not sampled".into()
        },
        format!(
            "{} · {} · revision {} · automatic {}{}",
            if report["persisted"] == true {
                "Saved policy"
            } else {
                "Templates"
            },
            result.source.as_str(),
            report["revision"],
            if report["automatic"] == true {
                "on"
            } else {
                "off"
            },
            if report["paused"] == true {
                " · paused"
            } else {
                ""
            }
        ),
        reason(&result.decision),
    ];
    if report["source_confirmed"] == false && !matches!(result.decision, Decision::ConfirmingSource)
    {
        rows.push("External power not confirmed · Manual activation unavailable".into());
    }
    if let Some(blocker) = report["session_blocker"].as_str() {
        rows.push(blocker.to_owned());
    }
    if report["benchmark_active"] == true {
        rows.push("CPU benchmark session · checking conditions or running baseline".into());
    }
    if let Some(blocker) = report["benchmark_blocker"].as_str() {
        rows.push(blocker.to_owned());
    }
    if let Some(id) = report["command_preview"].as_str() {
        rows.push(format!("Command preview: {id} · until wrapper disconnects"));
    }
    if let Some(Lifetime::UntilMs(end)) = result.manual_lifetime {
        rows.push(format!(
            "Time remaining: {} s",
            end.saturating_sub(result.now_ms).div_ceil(1000)
        ));
    }
    rows.extend(details(result));
    if let Some(restore) = workload_restore(report) {
        rows.push(format!(
            "Restore available for {} · {:?} → {:?} · Preview: tufctl workload restore {}",
            restore.workload, restore.current.profile, restore.restore.profile, restore.id,
        ));
    }
    if report["coverage"].is_object() {
        if let Some(expected) = manual_activation(report) {
            rows.push(format!(
                "Manual apply once · {:?} · {} · No automatic restore",
                expected.target.profile,
                if expected.target.curves.is_some() {
                    "custom fans"
                } else {
                    "factory fans"
                }
            ));
        } else if let Some(reason) = report["coverage"]["activation_blocker"].as_str() {
            rows.push(format!("Manual activation blocked: {reason}"));
        } else {
            rows.push("Cached checks only · Whole-workload activation unavailable".into());
        }
        for (key, label) in [
            ("blockers", "Blocked"),
            ("optional_unavailable", "Optional action unavailable"),
        ] {
            for message in report["coverage"][key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                rows.push(format!("{label}: {message}"));
            }
        }
    }
    rows
}

fn details(result: &Simulation) -> Vec<String> {
    let mut rows = Vec::new();
    if let Some(lifetime) = result.manual_lifetime {
        let expiry = match lifetime {
            Lifetime::Pinned => "until released".into(),
            Lifetime::UntilMs(ms) => format!("until {ms} ms"),
            Lifetime::UntilSourceChange(source) => format!("until leaving {}", source.as_str()),
        };
        rows.push(format!(
            "Override: {expiry}{}",
            if result.manual_expired {
                " (expired)"
            } else {
                ""
            }
        ));
    }
    if let Some(snapshot) = &result.snapshot {
        rows.push(format!(
            "Selected: {} · {} · revision {}",
            snapshot.workload_id,
            if result.variant == Some(true) {
                "source variant"
            } else {
                "base settings"
            },
            snapshot.store_revision
        ));
        rows.extend(
            snapshot
                .warnings
                .iter()
                .chain(&snapshot.carryover_warnings)
                .cloned(),
        );
    }
    rows.push(format!(
        "Matching rules: {} · priority, then list order",
        result.matches.len()
    ));
    rows.extend(
        result
            .matches
            .iter()
            .map(|m| format!("{}   {} → {}", m.priority, m.id, m.workload)),
    );
    rows
}

#[must_use]
pub fn text(report: &Value) -> String {
    let mut rows = vec!["Offline simulation · No hardware writes or command execution"];
    rows.extend(
        report["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str),
    );
    rows.join("\n")
}

pub struct Timeline {
    pub data: Value,
    pub lines: Vec<String>,
}

impl Timeline {
    #[doc = include_str!("../../core/docs/replay.md")]
    pub fn load(path: &Path, policy: Option<&Path>) -> Result<Self, String> {
        let input =
            crate::snapshot::load(path).ok_or("expected a local replay with unique keys")?;
        let replay: Replay = serde_json::from_value(input).map_err(|_| "invalid replay format")?;
        let store = load_store(policy).ok_or("invalid policy store")?;
        let steps = replay.resolve(store)?;
        let source = if policy.is_some() {
            "Policy file"
        } else {
            "Templates"
        };
        let mut lines = vec![format!(
            "{source} · {} events · No hardware writes or command execution",
            steps.len()
        )];
        for (index, step) in steps.iter().enumerate() {
            Self::append(&mut lines, index + 1, step);
        }
        let data = json!({"version":1,"offline":true,"writable":false,"applied":false,
            "policy":source,"steps":steps,"lines":lines});
        Ok(Self { data, lines })
    }

    fn append(lines: &mut Vec<String>, index: usize, step: &Step) {
        let result = &step.result;
        if step.wake {
            lines.push("System wake · Rechecking power and source-scoped selection".into());
        }
        lines.push(format!(
            "{index}. {} ms · {} · {}{}",
            result.now_ms,
            result.source.as_str(),
            reason(&result.decision),
            if step.paused { " · pause active" } else { "" }
        ));
        if let Some(id) = &step.command {
            lines.push(format!("Command preview: {id}"));
        } else if let Some(end) = step.command_event {
            lines.push(format!("Command preview {end}"));
        }
        lines.extend(details(result));
    }
}

fn session_blocker(report: &Value) -> Option<&str> {
    report["benchmark_blocker"]
        .as_str()
        .or_else(|| report["session_blocker"].as_str())
        .or_else(|| (report["benchmark_active"] == true).then_some("CPU benchmark session active"))
}

#[must_use]
pub fn manual_activation(report: &Value) -> Option<tuf_core::automation::Activation> {
    let expected: tuf_core::automation::Activation =
        serde_json::from_value(report.get("manual_activation")?.clone()).ok()?;
    (session_blocker(report).is_none()
        && report["coverage"]["activation_blocker"].is_null()
        && report["mode"] == "managed"
        && report["preview_only"] == true
        && report["persisted"] == true
        && report["revision"] == expected.revision
        && report["source"] == "ac"
        && expected.source == tuf_core::policy::PowerSource::Ac
        && report["decision"]["reason"] == "manual"
        && report["decision"]["workload"] == expected.workload
        && matches!(report["age_ms"].as_u64(), Some(0..15_000)))
    .then_some(expected)
}

#[doc = include_str!("../docs/activation.md")]
pub fn selected_activation(
    report: &Value,
    workload: &str,
    revision: u64,
) -> Result<tuf_core::automation::Activation, String> {
    if report["revision"] != revision {
        return Err("policy revision changed; check tufctl explain".into());
    }
    if let Some(reason) = session_blocker(report) {
        return Err(format!("{reason}; check tufctl explain"));
    }
    if report["decision"]["workload"] != workload {
        return Err("requested workload is not selected; check tufctl explain".into());
    }
    manual_activation(report).ok_or_else(|| {
        let reason = report["coverage"]["activation_blocker"]
            .as_str()
            .unwrap_or("no current manual AC platform and cooling proposal");
        format!("{reason}; check tufctl explain")
    })
}

#[must_use]
pub fn workload_restore(report: &Value) -> Option<tuf_core::automation::WorkloadRestore> {
    let offer: tuf_core::automation::WorkloadRestore =
        serde_json::from_value(report.get("workload_restore")?.clone()).ok()?;
    (report["mode"] == "managed"
        && report["preview_only"] == true
        && report["applied"] == false
        && report["source_confirmed"] == true
        && report["source"] == "ac"
        && report["revision"] == offer.revision
        && report["persisted"] == true
        && report["application_sample"] == false
        && report["command_preview"].is_null()
        && session_blocker(report).is_none()
        && matches!(report["age_ms"].as_u64(), Some(0..15_000))
        && !offer.id.is_empty()
        && offer.restore != offer.current
        && offer.restore.restore_target().is_some())
    .then_some(offer)
}
