use serde_json::{Value, json};

fn compare(expected: Option<i64>, actual: Option<i64>) -> &'static str {
    match (expected, actual) {
        (None, _) => "not_configured",
        (_, None) => "unavailable",
        (Some(a), Some(b)) if a == b => "agrees",
        _ => "differs",
    }
}

fn offsets(config: &Value, table: &Value, direct: &Value, memory: bool) -> Value {
    let (key, reported, kind) = if memory {
        ("mem_clock_offsets", "mem_offsets", "memory")
    } else {
        ("gpu_clock_offsets", "gpu_offsets", "graphics")
    };
    let mut states = json!({});
    for n in 0..16 {
        let id = n.to_string();
        let setting = &config[key][&id];
        let lact = &table[reported][&id];
        let nvml = &direct["offsets"][&id][kind];
        if setting.is_null() && lact.is_null() && direct["offsets"].get(&id).is_none() {
            continue;
        }
        let actual = nvml["current"].as_i64();
        let limits = match (
            nvml["min"].as_i64(),
            nvml["max"].as_i64(),
            lact["min"].as_i64(),
            lact["max"].as_i64(),
        ) {
            (Some(lo), Some(hi), Some(a), Some(b)) if lo <= hi && a <= b => {
                if (lo, hi) == (a, b) {
                    "agrees"
                } else {
                    "differs"
                }
            }
            _ => "unavailable",
        };
        states[&id] = json!({
            "configured":compare(setting.as_i64(),actual),
            "lact_report":lact["current"].as_i64().map_or("unavailable",|reported| compare(Some(reported),actual)),
            "ranges":limits,
            "readback":match actual {None=>"unavailable",Some(0)=>"zero_ambiguous",Some(_)=>"nonzero"},
        });
    }
    states
}

fn domain(config: &Value, key: &str, direct: Option<i64>) -> &'static str {
    if direct.is_none() {
        return "unavailable";
    }
    if config.get(key).is_none() {
        return "observed_without_setting";
    }
    match config[key].as_i64() {
        Some(n) => compare(Some(n), direct),
        None => "invalid_setting",
    }
}

#[must_use]
pub fn coverage(config: &Value, table: &Value, direct: &Value) -> Value {
    let power = direct["power_limit_mw"].as_u64().filter(|&n| n > 0);
    let power_limit = match (config.get("power_cap"), power) {
        (_, None) => "unavailable",
        (None, _) => "observed_without_setting",
        (Some(cap), Some(mw)) => match (cap.as_f64(), u32::try_from(mw)) {
            (Some(w), Ok(n)) if w > 0. && (w * 1000. - f64::from(n)).abs() < 0.000_001 => "agrees",
            (Some(w), Ok(_)) if w > 0. => "differs",
            _ => "invalid_setting",
        },
    };
    let mode = match (
        config.get("power_mizer_mode"),
        direct["power_mizer"].as_str(),
    ) {
        (_, None) => "unavailable",
        (None, _) => "observed_without_setting",
        (Some(a), Some(b)) if a == b => "agrees",
        _ => "differs",
    };
    let fan_policy = match direct["fan_policies"].as_array() {
        Some(fans) if fans.is_empty() => "no_nvml_fans",
        Some(fans) if fans.iter().all(Value::is_u64) => "policy_only",
        _ => "unavailable",
    };
    json!({
        "exclusive_owner_verified":false,"rollback_verified":false,"writable":false,
        "graphics_offsets":offsets(config,table,direct,false),"memory_offsets":offsets(config,table,direct,true),
        "power_limit":power_limit,"power_mizer":mode,"fan_policy":fan_policy,
        "thermal_target":domain(&config["nvidia_thermal_options"],"target_temperature",direct["acoustic_target_c"].as_i64()),
        "independent_readback_missing":["vf_curve","clock_locks","voltage_boost","fan_settings"],
    })
}

#[test]
fn cached_lact_offsets_and_missing_config_are_not_recovery_proof() {
    let config = json!({"mem_clock_offsets":{"0":500},"power_cap":55.0,"power_mizer_mode":"Adaptive","secret":"sensitive"});
    let table = json!({"mem_offsets":{"0":{"current":500,"min":-100,"max":500}}});
    let nvml = json!({"offsets":{"0":{"memory":{"current":0,"min":-100,"max":500}}},"power_limit_mw":55000,"power_mizer":"Adaptive","acoustic_target_c":85,"fan_policies":[0]});
    let result = coverage(&config, &table, &nvml);
    assert_eq!(
        result["memory_offsets"]["0"],
        json!({"configured":"differs","lact_report":"differs","ranges":"agrees","readback":"zero_ambiguous"})
    );
    assert_eq!(result["graphics_offsets"]["0"]["readback"], "unavailable");
    assert_eq!(result["power_mizer"], "agrees");
    assert_eq!(result["power_limit"], "agrees");
    assert_eq!(result["thermal_target"], "observed_without_setting");
    assert_eq!(result["fan_policy"], "policy_only");
    assert!(!result.to_string().contains("sensitive"));
    for field in ["exclusive_owner_verified", "rollback_verified", "writable"] {
        assert_eq!(result[field], false);
    }
    let absent = coverage(&Value::Null, &Value::Null, &Value::Null);
    for field in ["power_limit", "power_mizer", "thermal_target", "fan_policy"] {
        assert_eq!(absent[field], "unavailable");
    }
}
