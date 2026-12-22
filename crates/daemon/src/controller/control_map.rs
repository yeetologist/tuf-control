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
        "pending"
    } else if !trial["start_blocker"].is_null() {
        "blocked"
    } else {
        "trial_only"
    }
}

fn switch_blocked(data: &Value) -> bool {
    let trial = &data["powerd"];
    let battery = &data["battery"];
    !trial["error"].is_null()
        || (trial["journal"].is_object() && trial["journal"]["stage"] != "restored")
        || data["cpu"]["can_reduce"] == true
        || battery["interrupted"] == true
        || battery["expired_session"] == true
        || !battery["full_once"].is_null()
        || battery["journal"]["stage"] == "drifted"
}

fn gpu_switching(data: &Value) -> Value {
    let gs = &data["graphics_switch"];
    if data["mode"] != "managed" {
        return if gs["configured"] == true {
            entry("unmanaged", "pinned supergfxd", "managed mode required")
        } else {
            entry("unmanaged", "supergfxd", "switching disabled")
        };
    }
    let Some(enabled) = gs["enabled"].as_bool() else {
        return entry("unknown", "supergfxd", "live gpu status required");
    };
    if !enabled {
        return entry("unmanaged", "supergfxd", "switching disabled");
    }
    if data["supported"] != true {
        return entry("unavailable", "pinned supergfxd", "unsupported hardware");
    }
    if !gs["error"].is_null() || gs["interrupted"].as_bool().is_none() {
        return entry(
            "unknown",
            "pinned supergfxd",
            "journal unreadable; live gpu status required",
        );
    }
    if gs["interrupted"] == true {
        return entry(
            "review",
            "pinned supergfxd",
            "unresolved attempt; post-reboot review required",
        );
    }
    if switch_blocked(data) {
        return entry(
            "blocked",
            "pinned supergfxd",
            "active or unresolved transaction; live gpu status required",
        );
    }
    entry(
        "guarded_staging",
        "pinned supergfxd",
        "live gpu status required; post-reboot review",
    )
}

fn automation(data: &Value) -> Value {
    let auto = &data["automation"];
    if !auto.is_object() || !auto["error"].is_null() {
        return entry(
            "unknown",
            "TUF Control",
            "preview and admission unavailable",
        );
    }
    if data["mode"] != "managed" || data["supported"] != true {
        return entry(
            "preview",
            "TUF Control",
            "preview only; no automatic activation",
        );
    }
    let cooling = &data["cooling"];
    if cooling["owner"] == "unmanaged" && cooling["error"].is_null() {
        return entry(
            "preview",
            "TUF Control",
            "preview only; no automatic activation",
        );
    }
    let backend = "TUF Control (platform/cooling)";
    if cooling["owner"].is_null() || cooling["owner"] == "unknown" {
        return entry(
            "unknown",
            backend,
            "cooling ownership unknown; no automatic activation",
        );
    }
    if auto["decision"]["reason"] == "recovery" || !auto["benchmark_blocker"].is_null() {
        return entry(
            "review",
            backend,
            "recovery blocks manual activation; no automatic activation",
        );
    }
    if auto["workload_restore"].is_object() {
        return entry(
            "session",
            backend,
            "verified thermal apply; one-use restore; no automatic activation",
        );
    }
    if auto["coverage"]["activation_available"] == true && auto["manual_activation"].is_object() {
        return entry(
            "manual",
            backend,
            "manual AC proposal eligible; thermal readback; no automatic activation",
        );
    }
    if auto["decision"]["reason"] == "exclusive"
        || auto["benchmark_active"] == true
        || !cooling["error"].is_null()
        || cooling["writable"] != true
        || data["battery"]["writable"] != true
        || !data["battery"]["full_once"].is_null()
        || !auto["coverage"]["activation_blocker"].is_null()
        || auto["source_confirmed"] != true
        || auto["persisted"] != true
    {
        return entry(
            "blocked",
            backend,
            "manual activation blocked; preview only; no automatic activation",
        );
    }
    entry(
        "preview",
        backend,
        "manual AC configured; no eligible selection; no automatic activation",
    )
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
        "gpu_switching":gpu_switching(data),
        "gpu_tuning":entry("unmanaged","LACT","no central tuning"),
        "display":entry(display,"Niri","session readback required"),
        "brightness":entry(accessory("brightness"),"LED","level readback"),
        "overdrive":entry(accessory("overdrive"),"ASUS Armoury","flag readback"),
        "rgb":entry(accessory("rgb"),"ASUS keyboard","acknowledgement only"),
        "automation":automation(data)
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
    assert_eq!(active["gpu_switching"]["state"], "unknown");
    assert_eq!(active["automation"]["state"], "unknown");
    data["powerd"]["journal"]["stage"] = json!("unverified");
    data["cpu"]["journal"]["stage"] = json!("reduced_with_snapshot");
    let failed = report(&data);
    assert_eq!(failed["dynamic_boost"]["state"], "review");
    assert_eq!(failed["cpu_frequency"]["state"], "review");
}

#[test]
fn gpu_switching_distinguishes_configuration_admission_and_evidence() {
    let base = json!({
        "mode": "managed",
        "supported": true,
        "battery": {"owner": "tuf-control", "writable": true, "interrupted": false},
        "graphics_switch": {"configured": true, "enabled": true, "interrupted": false}
    });
    let guarded = report(&base)["gpu_switching"].clone();
    assert_eq!(guarded["state"], "guarded_staging");
    assert_eq!(guarded["backend"], "pinned supergfxd");
    assert!(
        guarded["verification"]
            .as_str()
            .unwrap()
            .contains("live gpu status")
    );
    assert!(
        guarded["verification"]
            .as_str()
            .unwrap()
            .contains("post-reboot review")
    );

    let mut disabled = base.clone();
    disabled["graphics_switch"] = json!({"configured": false, "enabled": false});
    assert_eq!(report(&disabled)["gpu_switching"]["state"], "unmanaged");

    let mut observe = base.clone();
    observe["mode"] = json!("observe");
    assert_eq!(report(&observe)["gpu_switching"]["state"], "unmanaged");

    let mut unsupported = base.clone();
    unsupported["supported"] = json!(false);
    assert_eq!(
        report(&unsupported)["gpu_switching"]["state"],
        "unavailable"
    );

    let mut interrupted = base.clone();
    interrupted["graphics_switch"]["interrupted"] = json!(true);
    assert_eq!(report(&interrupted)["gpu_switching"]["state"], "review");

    let mut unreadable = base.clone();
    unreadable["graphics_switch"] = json!({"configured": true, "enabled": true, "error": "EACCES"});
    assert_eq!(report(&unreadable)["gpu_switching"]["state"], "unknown");

    let mut blocked = base;
    blocked["battery"]["full_once"] = json!({"remaining_seconds": 60});
    assert_eq!(report(&blocked)["gpu_switching"]["state"], "blocked");
}

#[test]
fn automation_distinguishes_preview_manual_eligibility_session_and_blockers() {
    let base = json!({
        "mode": "managed",
        "supported": true,
        "battery": {"owner": "tuf-control", "writable": true, "interrupted": false},
        "cooling": {"owner": "tuf-control", "writable": true},
        "automation": {
            "decision": {"reason": "disabled"},
            "source_confirmed": true,
            "persisted": true,
            "coverage": null
        }
    });
    let idle = report(&base)["automation"].clone();
    assert_eq!(idle["state"], "preview");
    assert_eq!(idle["backend"], "TUF Control (platform/cooling)");

    let mut eligible = base.clone();
    eligible["automation"]["coverage"] = json!({"activation_available": true});
    eligible["automation"]["manual_activation"] = json!({"workload": "desk"});
    assert_eq!(report(&eligible)["automation"]["state"], "manual");

    let mut active = base.clone();
    active["automation"]["workload_restore"] = json!({"id": "r1"});
    assert_eq!(report(&active)["automation"]["state"], "session");

    let mut blocked = base.clone();
    blocked["automation"]["coverage"] =
        json!({"activation_available": false, "activation_blocker": "Pinned"});
    assert_eq!(report(&blocked)["automation"]["state"], "blocked");

    let mut recovery = base.clone();
    recovery["automation"]["decision"]["reason"] = json!("recovery");
    assert_eq!(report(&recovery)["automation"]["state"], "review");

    let mut unknown = base.clone();
    unknown["automation"] = json!({"error": "unknown or multiple power sources"});
    assert_eq!(report(&unknown)["automation"]["state"], "unknown");

    let mut unmanaged_cooling = base;
    unmanaged_cooling["cooling"] = json!({"owner": "unmanaged", "writable": false});
    let preview_only = report(&unmanaged_cooling)["automation"].clone();
    assert_eq!(preview_only["state"], "preview");
    assert_eq!(preview_only["backend"], "TUF Control");
}
