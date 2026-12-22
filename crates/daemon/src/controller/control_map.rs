use serde_json::{Value, json};

fn charge(battery: &Value) -> &'static str {
    match battery["owner"].as_str() {
        Some("shared") => "shared",
        Some("unknown") | None => "unknown",
        _ if battery["interrupted"] == true || battery["expired_session"] == true => "review",
        _ if !battery["error"].is_null() => "unavailable",
        Some("unmanaged") => "unmanaged",
        Some("tuf-control") if battery["writable"] == true => "managed",
        _ => "unknown",
    }
}

fn manual(enabled: bool, available: bool) -> &'static str {
    if !enabled {
        "unmanaged"
    } else if available {
        "manual"
    } else {
        "unavailable"
    }
}

fn boost(trial: &Value) -> &'static str {
    if !trial["error"].is_null() || trial["journal"]["stage"] == "unverified" {
        "review"
    } else if trial["enabled"] != true {
        "unmanaged"
    } else if trial["journal"].is_object() && trial["journal"]["stage"] != "restored" {
        if trial["journal"]["session"] == true && trial["journal"]["stage"] == "running" {
            "session"
        } else {
            "pending"
        }
    } else if !trial["start_blocker"].is_null() {
        "blocked"
    } else if trial["session_enabled"] == true {
        "manual"
    } else {
        "trial_only"
    }
}

fn entry(state: &str, backend: &str, verification: &str) -> Value {
    json!({"state":state,"backend":backend,"verification":verification})
}

pub(super) fn report(data: &Value) -> Value {
    let managed = data["mode"] == "managed" && data["supported"] == true;
    let cpu = &data["cpu"];
    let cpu_state = if cpu["can_reduce"] == true {
        if cpu["restore"].is_object() && cpu["journal"]["stage"] == "applied" {
            "session"
        } else {
            "review"
        }
    } else {
        manual(
            managed && cpu["backend_enabled"] == true,
            cpu["error"].is_null() && cpu["previews"].is_object(),
        )
    };
    let cooling = &data["cooling"];
    let thermal = if cooling["owner"] == "unknown" {
        "unknown"
    } else if !cooling["error"].is_null() {
        "blocked"
    } else {
        manual(
            managed && cooling["owner"] == "tuf-control",
            cooling["writable"] == true,
        )
    };
    let accessories = &data["accessories"];
    let accessory = |id: &str| {
        manual(
            managed && accessories["enabled"] == true,
            accessories[id]["writable"] == true,
        )
    };
    let display = if managed && data["display_session"] == true {
        "session_required"
    } else {
        "unmanaged"
    };
    json!({
        "charge":entry(charge(&data["battery"]), "sysfs", "threshold readback"),
        "platform":entry(thermal,"ACPI","profile readback"),
        "cooling":entry(thermal,"hwmon","paired curve readback"),
        "cpu_frequency":entry(cpu_state,"cpufreq","boost and EPP readback"),
        "cpu_limits":entry(cpu_state,"RyzenAdj","active probe required"),
        "curve_optimizer":entry(if cpu["co_locked"] == true && cpu_state == "manual" {"locked"} else {cpu_state},"RyzenAdj","acknowledgement only"),
        "dynamic_boost":entry(boost(&data["powerd"]),"nvidia-powerd","service and ceiling checks"),
        "gpu_switching":entry("unmanaged","supergfxd","no central switching"),
        "gpu_tuning":entry("unmanaged","LACT","no central tuning"),
        "display":entry(display,"Niri","session readback required"),
        "brightness":entry(accessory("brightness"),"LED","level readback"),
        "overdrive":entry(accessory("overdrive"),"ASUS Armoury","flag readback"),
        "rgb":entry(accessory("rgb"),"ASUS keyboard","acknowledgement only"),
        "automation":entry("preview","TUF Control","no automatic activation")
    })
}

#[test]
fn control_map_separates_sessions_from_verification() {
    let mut data = json!({"mode":"managed","supported":true,"display_session":true,
        "battery":{"owner":"tuf-control","writable":true,"interrupted":true},
        "powerd":{"enabled":true,"journal":{"stage":"running"}},
        "cpu":{"backend_enabled":true,"can_reduce":true,"journal":{"stage":"applied"},"restore":{}},
        "cooling":{"owner":"unmanaged","error":"busy"}});
    let active = report(&data);
    assert_eq!(active["charge"]["state"], "review");
    assert_eq!(active["cpu_limits"]["state"], "session");
    assert_eq!(
        active["curve_optimizer"]["verification"],
        "acknowledgement only"
    );
    assert_eq!(active["cooling"]["state"], "blocked");
    assert_eq!(active["dynamic_boost"]["state"], "pending");
    assert_eq!(active["display"]["state"], "session_required");
    data["powerd"]["journal"]["stage"] = json!("unverified");
    data["cpu"]["journal"]["stage"] = json!("reduced_with_snapshot");
    let failed = report(&data);
    assert_eq!(failed["dynamic_boost"]["state"], "review");
    assert_eq!(failed["cpu_frequency"]["state"], "review");
}
