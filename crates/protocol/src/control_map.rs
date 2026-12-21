use serde_json::Value;

#[must_use]
pub fn lines(data: &Value) -> Vec<String> {
    let Some(map) = data["control_map"].as_object() else {
        return Vec::new();
    };
    if !matches!(data["age_ms"].as_u64(), Some(0..15_000)) {
        return vec!["Control map stale · Refresh before reviewing ownership".into()];
    }
    let mut lines = vec!["Control map · Backend roles, not proof of exclusive access".into()];
    for (key, label) in [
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
    ] {
        let Some(item) = map.get(key) else { continue };
        let field = |name: &str| item[name].as_str().unwrap_or("unknown");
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
}
