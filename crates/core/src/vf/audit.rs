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

fn scalar<T: PartialEq>(
    setting: Option<&Value>,
    observed: Option<T>,
    parse: impl FnOnce(&Value) -> Option<T>,
) -> &'static str {
    let Some(actual) = observed else {
        return "unavailable";
    };
    let Some(value) = setting else {
        return "observed_without_setting";
    };
    match parse(value) {
        None => "invalid_setting",
        Some(expected) if expected == actual => "agrees",
        Some(_) => "differs",
    }
}

fn mode(value: &Value) -> Option<&'static str> {
    [
        "Adaptive",
        "Auto",
        "PreferMaximumPerformance",
        "PreferConsistentPerformance",
    ]
    .into_iter()
    .find(|name| value == *name)
}

fn unsigned(value: &Value) -> Option<u32> {
    u32::try_from(value.as_u64()?).ok()
}

fn power_limit(config: &Value, direct: &Value) -> &'static str {
    let Some(mw) = unsigned(&direct["power_limit_mw"]).filter(|&n| n > 0) else {
        return "unavailable";
    };
    let Some(cap) = config.get("power_cap") else {
        return "observed_without_setting";
    };
    let Some(expected) = cap
        .as_f64()
        .map(|w| w * 1000.)
        .filter(|n| (1.0..=f64::from(u32::MAX)).contains(n))
    else {
        return "invalid_setting";
    };
    if (expected - f64::from(mw)).abs() < 0.000_001 {
        "agrees"
    } else {
        "differs"
    }
}

#[must_use]
pub fn coverage(config: &Value, table: &Value, direct: &Value) -> Value {
    let power_mizer = scalar(
        config.get("power_mizer_mode"),
        mode(&direct["power_mizer"]),
        mode,
    );
    let target = unsigned(&direct["acoustic_target_c"]).filter(|n| (1..=150).contains(n));
    let thermal = scalar(config.get("nvidia_thermal_options"), target, |options| {
        unsigned(&options["target_temperature"])
    });
    let fan_policy = match direct["fan_policies"].as_array() {
        Some(fans) if fans.is_empty() => "no_nvml_fans",
        Some(fans) if fans.iter().all(Value::is_u64) => "policy_only",
        _ => "unavailable",
    };
    json!({
        "exclusive_owner_verified":false,"rollback_verified":false,"writable":false,
        "graphics_offsets":offsets(config,table,direct,false),"memory_offsets":offsets(config,table,direct,true),
        "power_limit":power_limit(config,direct),"power_mizer":power_mizer,"fan_policy":fan_policy,
        "thermal_target":thermal,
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

#[test]
fn malformed_settings_are_neither_missing_nor_valid_differences() {
    let nvml = json!({"power_mizer":"Adaptive","acoustic_target_c":85,"power_limit_mw":95000});
    let config =
        json!({"nvidia_thermal_options":null,"power_mizer_mode":"private-mode","power_cap":1e30});
    let result = coverage(&config, &Value::Null, &nvml);
    for key in ["thermal_target", "power_mizer", "power_limit"] {
        assert_eq!(result[key], "invalid_setting", "{key}");
    }
    assert!(!result.to_string().contains("private-mode"));
    for thermal in [
        json!([]),
        json!(85),
        json!({}),
        json!({"target_temperature":null}),
        json!({"target_temperature":-1}),
        json!({"target_temperature":u64::from(u32::MAX)+1}),
    ] {
        let bad = json!({"nvidia_thermal_options":thermal});
        assert_eq!(
            coverage(&bad, &Value::Null, &nvml)["thermal_target"],
            "invalid_setting",
            "{thermal}"
        );
    }
    let missing = coverage(&Value::Null, &Value::Null, &nvml);
    for key in ["thermal_target", "power_mizer", "power_limit"] {
        assert_eq!(missing[key], "observed_without_setting");
        assert_eq!(
            coverage(&config, &Value::Null, &Value::Null)[key],
            "unavailable"
        );
    }
}

#[test]
fn scalar_readbacks_require_valid_observations_and_compare_to_configuration() {
    let config = json!({"power_cap":95.125,"power_mizer_mode":"Adaptive","nvidia_thermal_options":{"target_temperature":85}});
    for (expected, direct) in [
        (
            "agrees",
            json!({"power_limit_mw":95125,"power_mizer":"Adaptive","acoustic_target_c":85}),
        ),
        (
            "differs",
            json!({"power_limit_mw":95126,"power_mizer":"Auto","acoustic_target_c":84}),
        ),
        (
            "unavailable",
            json!({"power_limit_mw":u64::from(u32::MAX)+1,"power_mizer":"unknown","acoustic_target_c":0}),
        ),
    ] {
        let result = coverage(&config, &Value::Null, &direct);
        for field in ["power_limit", "power_mizer", "thermal_target"] {
            assert_eq!(result[field], expected, "{field}");
        }
    }
}
