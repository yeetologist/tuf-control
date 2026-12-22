use serde_json::Value;

const STALE: &str = "Control map stale · Refresh before reviewing ownership";
const HEADER: &str = "Control map · Backend roles, not proof of exclusive access";
const DOMAINS: [(&str, &str); 14] = [
    ("charge", "Charge limit"),
    ("platform", "Platform"),
    ("cooling", "Fan curves"),
    ("cpu_frequency", "CPU boost and EPP"),
    ("cpu_limits", "CPU limits"),
    ("curve_optimizer", "Curve Optimizer"),
    ("dynamic_boost", "Dynamic Boost"),
    ("gpu_switching", "GPU switching"),
    ("gpu_tuning", "GPU tuning"),
    ("display", "Panel mode"),
    ("brightness", "Keyboard brightness"),
    ("overdrive", "Panel overdrive"),
    ("rgb", "Keyboard RGB"),
    ("automation", "Automation"),
];

#[must_use]
pub fn lines(data: &Value) -> Vec<String> {
    lines_with_age(data, data["age_ms"].as_u64())
}

#[must_use]
pub fn lines_with_age(data: &Value, age_ms: Option<u64>) -> Vec<String> {
    let Some(map) = data["control_map"].as_object() else {
        return Vec::new();
    };
    if !matches!(age_ms, Some(0..15_000)) {
        return vec![STALE.into()];
    }
    let mut lines = vec![HEADER.into()];
    for (key, label) in DOMAINS {
        let Some(item) = map.get(key) else { continue };
        let field = |name: &str| {
            item[name]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("unknown")
        };
        lines.push(format!(
            "{label}: {} · {} · {}",
            field("state").replace('_', " "),
            field("backend"),
            field("verification")
        ));
    }
    lines
}

#[test]
fn older_and_stale_snapshots_never_imply_current_control() {
    use serde_json::json;
    assert_eq!(lines(&json!({"age_ms":0})), Vec::<String>::new());
    let mut data = json!({"control_map":{"charge":{"state":"shared","backend":"sysfs","verification":"threshold readback"}}});
    for age in [json!(null), json!(15000), json!("0")] {
        data["age_ms"] = age;
        let rows = lines(&data);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].contains("stale"));
    }
    data["age_ms"] = json!(14999);
    assert_eq!(
        lines(&data)[1],
        "Charge limit: shared · sysfs · threshold readback"
    );
    assert_eq!(lines_with_age(&data, Some(15_000)), vec![STALE]);
    assert_eq!(lines_with_age(&data, None), vec![STALE]);
}

#[test]
fn partial_older_and_blank_entries_stay_honest_without_synthesizing_domains() {
    use serde_json::json;
    let payload = json!({
        "age_ms": 10,
        "control_map": {
            "gpu_switching": {
                "state": "guarded_staging",
                "backend": "pinned supergfxd",
                "verification": "live gpu status required; post-reboot review"
            },
            "automation": {
                "state": "  ",
                "backend": null,
                "verification": 42
            },
            "future_domain": {
                "state": "managed",
                "backend": "unknown",
                "verification": "ignored"
            }
        }
    });
    let rows = lines(&payload);
    assert_eq!(
        rows,
        vec![
            HEADER,
            "GPU switching: guarded staging · pinned supergfxd · live gpu status required; post-reboot review",
            "Automation: unknown · unknown · unknown",
        ]
    );
}
