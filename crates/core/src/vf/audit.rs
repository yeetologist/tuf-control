use serde_json::{Value, json};

fn signed(value: &Value) -> Option<i32> {
    i32::try_from(value.as_i64()?).ok()
}

#[derive(Clone, Copy)]
struct Offset {
    current: i32,
    range: (i32, i32),
}

impl Offset {
    fn outside(self, value: i32) -> bool {
        !(self.range.0..=self.range.1).contains(&value)
    }

    fn parse(value: &Value) -> Option<Self> {
        let current = signed(&value["current"])?;
        let min = signed(&value["min"])?;
        let max = signed(&value["max"])?;
        (min <= max).then_some(Self {
            current,
            range: (min, max),
        })
    }
}

fn compare(expected: Option<i32>, actual: Option<i32>) -> &'static str {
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
        let observed = Offset::parse(nvml);
        let reported = Offset::parse(lact);
        let configured = signed(setting);
        let actual = observed.map(|sample| sample.current);
        let limits = match observed.zip(reported) {
            None => "unavailable",
            Some((a, b)) if a.range == b.range => "agrees",
            Some(_) => "differs",
        };
        states[&id] = json!({
            "configured":compare(configured,actual),
            "outside_range":{
                "nvml":observed.map(|sample| sample.outside(sample.current)),
                "lact":reported.map(|sample| sample.outside(sample.current)),
                "config_vs_nvml":observed.zip(configured).map(|(sample,value)| sample.outside(value)),
                "config_vs_lact":reported.zip(configured).map(|(sample,value)| sample.outside(value)),
            },
            "lact_report":reported.map_or("unavailable",|sample| compare(Some(sample.current),actual)),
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
        Some(fans)
            if fans.len() <= 16
                && fans
                    .iter()
                    .all(|policy| matches!(policy.as_u64(), Some(0 | 1))) =>
        {
            "policy_only"
        }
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
        json!({"configured":"differs","lact_report":"differs","ranges":"agrees","readback":"zero_ambiguous",
            "outside_range":{"nvml":false,"lact":false,"config_vs_nvml":false,"config_vs_lact":false}})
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

#[test]
fn incomplete_offset_samples_cannot_establish_agreement() {
    let config = json!({"gpu_clock_offsets":{"0":50},"mem_clock_offsets":{"0":50}});
    let complete = json!({"current":50,"min":-100,"max":100});
    let table = json!({"gpu_offsets":{"0":complete},"mem_offsets":{"0":complete}});
    for invalid in [
        json!({"current":50}),
        json!({"current":50,"min":100,"max":-100}),
        json!({"current":50,"min":-100,"max":u32::MAX}),
        json!({"current":u32::MAX,"min":-100,"max":100}),
        json!({"min":-100,"max":100}),
    ] {
        let direct = json!({"offsets":{"0":{"graphics":invalid,"memory":complete}}});
        let report = coverage(&config, &table, &direct);
        let graphics = &report["graphics_offsets"]["0"];
        for field in ["configured", "lact_report", "ranges", "readback"] {
            assert_eq!(graphics[field], "unavailable", "{invalid} {field}");
        }
        assert_eq!(report["memory_offsets"]["0"]["configured"], "agrees");
    }
}

#[test]
fn fan_policy_coverage_requires_a_complete_recognized_list() {
    for (fans, expected) in [
        (json!([]), "no_nvml_fans"),
        (json!([0, 1]), "policy_only"),
        (json!([0, 2]), "unavailable"),
        (json!([0, null]), "unavailable"),
        (json!(vec![0; 17]), "unavailable"),
    ] {
        let direct = json!({"fan_policies":fans});
        let report = coverage(&Value::Null, &Value::Null, &direct);
        assert_eq!(report["fan_policy"], expected, "{fans}");
    }
}

#[test]
fn matching_offsets_can_exceed_both_reported_ranges() {
    let sample = json!({"current":777,"min":-10,"max":65});
    let direct = json!({"offsets":{"0":{"graphics":sample}}});
    let table = json!({"gpu_offsets":{"0":sample}});
    let config = json!({"gpu_clock_offsets":{"0":777}});
    let report = coverage(&config, &table, &direct);
    let state = &report["graphics_offsets"]["0"];
    for field in ["configured", "lact_report", "ranges"] {
        assert_eq!(state[field], "agrees");
    }
    assert_eq!(
        state["outside_range"],
        json!({"nvml":true,"lact":true,"config_vs_nvml":true,"config_vs_lact":true})
    );
    assert!(!report.to_string().contains("777"));
}

#[test]
fn range_checks_use_each_sources_bounds_without_filling_missing_data() {
    let config = json!({"mem_clock_offsets":{"0":-10,"1":-11,"2":65}});
    let table = json!({"mem_offsets":{
        "0":{"current":-11,"min":-10,"max":65},
        "1":{"current":65,"min":-10,"max":65}
    }});
    let direct = json!({"offsets":{
        "0":{"memory":{"current":0,"min":0,"max":100}},
        "2":{"memory":{"current":-10,"min":-10,"max":65}}
    }});
    let report = coverage(&config, &table, &direct);
    let states = &report["memory_offsets"];
    assert_eq!(states["0"]["readback"], "zero_ambiguous");
    assert_eq!(states["0"]["ranges"], "differs");
    assert_eq!(
        states["0"]["outside_range"],
        json!({"nvml":false,"lact":true,"config_vs_nvml":true,"config_vs_lact":false})
    );
    assert_eq!(
        states["1"]["outside_range"],
        json!({"nvml":null,"lact":false,"config_vs_nvml":null,"config_vs_lact":true})
    );
    assert_eq!(
        states["2"]["outside_range"],
        json!({"nvml":false,"lact":null,"config_vs_nvml":false,"config_vs_lact":null})
    );
}
