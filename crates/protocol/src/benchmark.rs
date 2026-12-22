mod gpu;
pub use gpu::{GpuLease, send_gpu_permit};
mod baseline;
pub use baseline::run;
use serde_json::{Value, json};
use std::path::Path;
use tuf_core::benchmark::{Experiment, Metric, Session};

pub struct Report {
    pub data: Value,
    pub lines: Vec<String>,
}

fn metric(name: &str, units: &str, m: &Metric) -> String {
    let (a, b) = (&m.baseline, &m.candidate);
    let variation = if m.ranges_overlap {
        "ranges overlap · inconclusive"
    } else {
        "ranges separate"
    };
    format!(
        "{name} ({units}): {:.1} [{}–{}] → {:.1} [{}–{}] · {:+.2}% · {variation}",
        a.median, a.min, a.max, b.median, b.min, b.max, m.delta_percent
    )
}

fn policy(path: &Path) -> Result<tuf_core::policy::PolicyStore, &'static str> {
    let data =
        crate::snapshot::load(path).ok_or("expected a local policy file with unique keys")?;
    serde_json::from_value(data).map_err(|_| "expected a standalone v2 policy store")
}

#[doc=include_str!("../../core/docs/benchmark.md")]
pub fn load(path: &Path, policies: Option<(&Path, &Path)>) -> Result<Report, &'static str> {
    let input = crate::snapshot::load(path)
        .ok_or("expected a local experiment JSON file with unique keys")?;
    let ordered = input["version"] == 2;
    let experiment: Experiment = if ordered {
        let session: Session =
            serde_json::from_value(input).map_err(|_| "invalid ordered session format")?;
        session.try_into()?
    } else {
        serde_json::from_value(input).map_err(|_| "invalid fixed-work experiment format")?
    };
    let result = experiment.compare()?;
    if let Some((left, right)) = policies {
        result.check_policies(&policy(left)?, &policy(right)?)?;
    }
    let mut data = json!(result);
    let a = &data["baseline"];
    let b = &data["candidate"];
    let conditions = &a["conditions"];
    let mut lines = vec![
        format!(
            "Offline · {} runs per configuration · median [min–max]",
            result.repetitions
        ),
        format!(
            "{} revision {} → {} revision {}",
            a["workload"], a["revision"], b["workload"], b["revision"]
        ),
        format!(
            "{} · {} threads × {} batches · {} · {} · {}",
            conditions["fixture"],
            conditions["threads"],
            conditions["batches"],
            conditions["source"],
            conditions["platform"],
            conditions["gpu_mode"]
        ),
        metric("Duration", "ms", &result.elapsed_ms),
        result.package_mj.as_ref().map_or_else(
            || "CPU package energy unavailable · no efficiency comparison".to_owned(),
            |m| metric("CPU package energy", "mJ", m),
        ),
        format!(
            "Starts {}–{} m°C · sampled peaks {} → {} m°C",
            result.start_mc.min, result.start_mc.max, result.peak_mc[0], result.peak_mc[1]
        ),
    ];
    let mut changed = Vec::new();
    for (key, value) in a["cpu"].as_object().ok_or("missing CPU settings")? {
        let next = &b["cpu"][key];
        if value != next {
            changed.push(key.clone());
            lines.push(format!("{key}: {value} → {next}"));
        }
    }
    lines.push(
        match changed.len() {
            0 => "Repeat comparison · no CPU setting changed",
            1 => "Single CPU setting changed",
            _ => "Workload comparison · multiple CPU settings changed",
        }
        .to_owned(),
    );
    lines.push(
        "Reported results only · no stability, voltage or whole-system energy claim".to_owned(),
    );
    data["policy_files_checked"] = json!(policies.is_some());
    lines.push(if policies.is_some() {
        "Policy files match reported revisions, CPU and platform · Other policy targets agree · Not hardware readback"
    } else {
        "Workload labels and settings not checked against policy files"
    }.to_owned());
    data["changed_cpu_settings"] = json!(changed);
    data["offline"] = json!(true);
    if ordered {
        lines.push("Reported session · alternating A/B · 2 warm-ups excluded · restoration reported verified".to_owned());
    } else {
        lines.push("Grouped results · run order and restoration unknown".to_owned());
    }
    data["version"] = json!(if ordered { 2 } else { 1 });
    data["lines"] = json!(lines);
    data["writable"] = json!(false);
    Ok(Report { data, lines })
}

fn history_summary(data: &Value) -> String {
    let mut lines = vec!["CPU baseline history · AC · Controller observations only · Client correctness not recorded".to_owned()];
    let Some(entries) = data["entries"].as_array() else {
        return "CPU baseline history unavailable".into();
    };
    if entries.is_empty() {
        lines.push("No attempts recorded".into());
    }
    for entry in entries {
        let state = &entry["supervision"];
        let result = match state["state"].as_str() {
            Some("rechecked") => {
                let energy = state["package_mj"]
                    .as_u64()
                    .map_or_else(|| "unavailable".into(), |n| format!("{n} mJ"));
                format!(
                    "Conditions rechecked · {} ms · peak {} m°C · package {energy}",
                    state["elapsed_ms"], state["peak_mc"]
                )
            }
            Some("stopped") => format!(
                "Stopped · {}",
                state["reason"]
                    .as_str()
                    .unwrap_or("unknown")
                    .replace('_', " ")
            ),
            _ => "Unfinished · no result · review before retrying".to_owned(),
        };
        lines.push(format!(
            "#{} · {} · {result}",
            entry["sequence"],
            entry["platform"].as_str().unwrap_or("unknown")
        ));
    }
    lines.join("\n")
}

fn cpu_state(data: &Value) -> String {
    let limits = &data["limits"];
    let frequency = &data["frequency"];
    let mut epps = std::collections::BTreeSet::new();
    for policy in frequency["policies"].as_array().into_iter().flatten() {
        epps.insert(policy["epp"].as_str().unwrap_or("?"));
    }
    format!(
        "{}/{}/{} W, {} °C, boost {}, EPP {}",
        limits["stapm_w"],
        limits["slow_ppt_w"],
        limits["fast_ppt_w"],
        limits["tctl_c"],
        frequency["boost"],
        epps.into_iter().collect::<Vec<_>>().join("/")
    )
}

fn candidate_changes(data: &Value) -> String {
    let Some(changes) = data["changed_cpu_settings"].as_array() else {
        return "CPU differences unavailable".into();
    };
    let label = match changes.len() {
        0 => return "No difference in readable CPU settings".into(),
        1 => "Single CPU setting",
        _ => "Workload comparison · multiple CPU settings",
    };
    let names = changes
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let mut text = format!("{label}: {names}");
    if let Some(ids) = data["changed_epp_policies"]
        .as_array()
        .filter(|ids| !ids.is_empty())
    {
        let numbers = ids
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        text.push_str(" · EPP policies: ");
        text.push_str(&numbers);
    }
    text
}

#[must_use]
pub fn sensor_summary(data: &Value) -> String {
    if data["kind"] == "cpu_benchmark_candidate" {
        return format!(
            "CPU only · {} revision {} · Observed {} → requested {} · {} · CO unknown · No run, apply or verified restore",
            data["workload"],
            data["revision"],
            cpu_state(&data["observed"]),
            cpu_state(&data["requested"]),
            candidate_changes(data)
        );
    }
    if data["kind"] == "cpu_benchmark_history" {
        return history_summary(data);
    }
    let number = |v: &Value| {
        v.as_i64()
            .map_or_else(|| "unavailable".to_owned(), |n| n.to_string())
    };
    let meter = if data["package_meter_available"] == true {
        "readable"
    } else {
        "unavailable"
    };
    let boost = match data["boost"].as_bool() {
        Some(true) => "on",
        Some(false) => "off",
        None => "unknown",
    };
    let routing = match data["graphics"]["routing"].as_str() {
        Some("AsusMuxDgpu") => "Dedicated",
        Some("Hybrid") => "Hybrid",
        _ => "unconfirmed",
    };
    if data["kind"] == "cpu_benchmark_baseline" {
        let energy = data["package_mj"]
            .as_u64()
            .map_or_else(|| "unavailable".to_owned(), |n| format!("{n} mJ"));
        return format!(
            "CPU baseline · {} correct batches · AC · {} · GPU routing {routing} · {} µs work / {} ms supervised · sampled peak {} m°C · CPU package energy {energy} · Settings unchanged by test · Not a stability test",
            number(&data["batches"]),
            data["platform"].as_str().unwrap_or("unknown"),
            number(&data["work_us"]),
            number(&data["elapsed_ms"]),
            number(&data["peak_mc"])
        );
    }
    if data["kind"] == "cpu_benchmark_window" {
        return format!(
            "{} samples / {} ms · AC · {} · GPU routing {routing} · {} · boost {boost} · Tctl {}–{} m°C · minimum fans {} / {} RPM · CPU package meter {meter} · No benchmark started",
            number(&data["samples"]),
            number(&data["elapsed_ms"]),
            data["platform"].as_str().unwrap_or("unknown"),
            data["battery_status"].as_str().unwrap_or("unknown"),
            number(&data["min_mc"]),
            number(&data["peak_mc"]),
            number(&data["min_rpm"][0]),
            number(&data["min_rpm"][1]),
        );
    }
    format!(
        "Sensor snapshot · {} · {} · boost {boost} · Tctl {} m°C · fans {} / {} RPM · CPU package meter {meter} · No benchmark started",
        data["source"].as_str().unwrap_or("unknown"),
        data["platform"].as_str().unwrap_or("unknown"),
        number(&data["tctl_mc"]),
        number(&data["fan_rpm"][0]),
        number(&data["fan_rpm"][1])
    )
}

#[test]
fn candidate_summary_separates_observed_and_requested_limits() {
    let observed = json!({"limits":{"stapm_w":65,"slow_ppt_w":70,"fast_ppt_w":80,"tctl_c":93},
        "frequency":{"boost":false,"policies":[{"epp":"power"},{"epp":"balance_power"}]}});
    let mut requested = observed.clone();
    requested["limits"]["stapm_w"] = json!(20);
    let text = sensor_summary(
        &json!({"kind":"cpu_benchmark_candidate","workload":"balanced","revision":2,
        "observed":observed,"requested":requested}),
    );
    assert!(text.contains("Observed 65/70/80 W") && text.contains("requested 20/70/80 W"));
    assert!(text.contains("balance_power/power") && text.contains("CO unknown"));
}

#[test]
fn candidate_summary_flags_multiple_changes_and_mixed_epp() {
    let text = sensor_summary(&json!({"kind":"cpu_benchmark_candidate",
        "changed_cpu_settings":["sustained_power_w","epp"],"changed_epp_policies":[0,3,15]}));
    assert!(
        text.contains("Workload comparison") && text.contains("sustained_power_w"),
        "{text}"
    );
    assert!(text.contains("EPP policies: 0, 3, 15"), "{text}");
    assert_eq!(
        candidate_changes(&json!({"changed_cpu_settings":[]})),
        "No difference in readable CPU settings"
    );
    assert_eq!(
        candidate_changes(&json!({"changed_cpu_settings":["boost"]})),
        "Single CPU setting: boost"
    );
    assert_eq!(
        candidate_changes(&Value::Null),
        "CPU differences unavailable"
    );
}

#[test]
fn missing_sensor_readings_are_not_zero() {
    let data = json!({"fan_rpm":[0,null],"tctl_mc":null,"boost":false});
    let message = sensor_summary(&data);
    assert!(message.contains("Tctl unavailable"));
    assert!(message.contains("fans 0 / unavailable RPM"));
    assert!(message.contains("CPU package meter unavailable"));
}

#[test]
fn routing_is_not_inferred_from_a_missing_or_unverified_mode() {
    for kind in ["cpu_benchmark_baseline", "cpu_benchmark_window"] {
        for (mode, label) in [
            (Value::Null, "unconfirmed"),
            (json!("Integrated"), "unconfirmed"),
            (json!("Hybrid"), "Hybrid"),
            (json!("AsusMuxDgpu"), "Dedicated"),
        ] {
            let data = json!({"kind":kind,"graphics":{"routing":mode}});
            assert!(sensor_summary(&data).contains(&format!("GPU routing {label}")));
        }
    }
}

#[test]
fn history_never_claims_a_correct_client_result() {
    let data = json!({"kind":"cpu_benchmark_history","entries":[
        {"sequence":3,"platform":"balanced","supervision":{"state":"unfinished"}},
        {"sequence":2,"platform":"quiet","supervision":{"state":"stopped","reason":"deadline"}},
        {"sequence":1,"platform":"balanced","supervision":{"state":"rechecked","elapsed_ms":204,"peak_mc":52300,"package_mj":null}}
    ]});
    let text = sensor_summary(&data);
    for phrase in [
        "Client correctness not recorded",
        "Unfinished",
        "Stopped · deadline",
        "Conditions rechecked · 204 ms",
        "package unavailable",
    ] {
        assert!(text.contains(phrase), "{text}");
    }
    assert!(!text.contains("correct batches"));
}
