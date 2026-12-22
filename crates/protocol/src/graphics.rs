pub mod compare;
use serde_json::Value;
use tuf_core::graphics::ClockEvents;

fn text(v: &Value) -> &str {
    v.as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("Unavailable")
}
fn names(v: &Value) -> String {
    v.as_array().map_or_else(
        || "Unavailable".into(),
        |a| a.iter().map(text).collect::<Vec<_>>().join(", "),
    )
}
fn measure(v: &Value, divisor: f64, unit: &str) -> String {
    v.as_f64()
        .map_or_else(|| "—".into(), |n| format!("{:.2}{unit}", n / divisor))
}
fn nvidia(n: &Value) -> Vec<String> {
    let watts = |key: &str| measure(&n[key], 1000., " W");
    vec![
        format!(
            "{} · {} · {}",
            text(&n["name"]),
            text(&n["pstate"]),
            measure(&n["temperature_c"], 1., " °C")
        ),
        format!(
            "GPU busy {} · Memory busy {} · VRAM {} / {}",
            measure(&n["busy_percent"], 1., "%"),
            measure(&n["memory_busy_percent"], 1., "%"),
            measure(&n["used_bytes"], 1_048_576., " MiB"),
            measure(&n["total_bytes"], 1_048_576., " MiB")
        ),
        format!(
            "Graphics {} · Memory {}",
            measure(&n["graphics_mhz"], 1., " MHz"),
            measure(&n["memory_mhz"], 1., " MHz")
        ),
        format!(
            "1 s average draw {} · Driver limit {} · Enforced ceiling {}",
            watts("draw_mw"),
            watts("driver_limit_mw"),
            watts("enforced_limit_mw")
        ),
        format!(
            "Default {} · Reported range {} – {}",
            watts("default_limit_mw"),
            watts("min_limit_mw"),
            watts("max_limit_mw")
        ),
        format!("Clock limits: {}", ClockEvents::from_sample(n)),
    ]
}
fn transition_row(t: &Value) -> Option<String> {
    let target = t["target"].as_str().unwrap_or("target unavailable");
    let action = text(&t["action"]);
    let state = match t["progress"].as_str()? {
        "pending" => "Pending · No safe cancel API; do not resend or request the opposite mode",
        "action_pending" => {
            "Backend action pending · Target unavailable; do not resend or request the opposite mode"
        }
        "backend_unavailable" => "Backend unavailable · Outcome unknown",
        "observation_interrupted" => "Backend continuity lost · Outcome unknown",
        "conflicting_reports" => {
            "Reports disagree or an action remains · Recheck before proceeding"
        }
        "target_reported" => "Target reported · Physical routing unverified",
        "cleared_without_target" => {
            "Pending cleared without target · Cancellation and rollback unverified"
        }
        _ => "Outcome unknown",
    };
    Some(format!(
        "Last observed request: {target} ({action}) · {state}"
    ))
}

fn connector_rows(ports: &Value, label: &str, kind: &str) -> Vec<String> {
    let Some(nodes) = ports.as_array() else {
        return vec![format!("{label} · DRM evidence unavailable")];
    };
    if nodes.is_empty() {
        return vec![format!("{label} · No {kind} connector observed")];
    }
    nodes
        .iter()
        .map(|port| {
            let encoder = match port["enabled"].as_bool() {
                Some(true) => "enabled",
                Some(false) => "disabled",
                None => "unknown",
            };
            format!(
                "{} · {} · Encoder {encoder} (cached DRM)",
                text(&port["connector"]),
                text(&port["status"])
            )
        })
        .collect()
}

fn asus_row(asus: &Value) -> String {
    let mux = match asus["mux_optimus"].as_bool() {
        Some(true) => "Optimus",
        Some(false) => "Dedicated",
        None => "Unavailable",
    };
    let disabled = match asus["dgpu_disabled"].as_bool() {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "Unavailable",
    };
    format!("ASUS MUX · {mux} · dGPU disabled: {disabled} · Display routing unverified")
}

fn transitions(v: &Value) -> Vec<String> {
    let s = &v["supergfxd"];
    if !s.is_object() {
        return vec![
            "supergfxd unavailable, changing or incompatible · No transition preview".into(),
        ];
    }
    let mut rows = vec![
        format!(
            "supergfxd · Reported {} · Configured {} · Advertised {}",
            text(&s["reported"]),
            text(&s["configured"]),
            names(&s["supported"])
        ),
        format!("supergfxd dGPU vendor · {}", text(&s["vendor"])),
        format!(
            "Configured dGPU hotplug · {}",
            match s["hotplug_type"].as_str() {
                Some("Std") => "PCI slot power",
                Some("Asus") => "ASUS firmware",
                Some("None") => "None",
                _ => "Unavailable",
            }
        ),
        format!(
            "Pending {} · Required {} · Graphical sessions {}",
            s["pending"].as_str().unwrap_or("none"),
            text(&s["required"]),
            v["graphical_sessions"]
                .as_u64()
                .map_or_else(|| "unknown".into(), |n| n.to_string())
        ),
    ];
    if let Some(sw) = v["switched"].as_object() {
        let readback = match sw.get("target_readback").and_then(Value::as_bool) {
            Some(true) => "Target readback observed",
            Some(false) => "Target readback deferred",
            None => "Target readback unknown",
        };
        rows.push(format!(
            "MUX write acknowledged · {} → {} · Reboot required · {readback} · Routing unverified until review",
            text(&sw["source"]),
            text(&sw["target"])
        ));
    } else if v["graphics_switch_enabled"] == true {
        rows.push(format!(
            "Controller switching · {}",
            if v["can_switch"] == true {
                "Available for unblocked Hybrid/Dedicated targets (reboot required)"
            } else {
                "Blocked or unresolved attempt pending"
            }
        ));
    }
    for p in v["previews"].as_array().into_iter().flatten() {
        rows.push(format!(
            "Preview only · {} → {}",
            text(&p["target"]),
            text(&p["action"])
        ));
        for (field, label) in [("blockers", "Blocked"), ("warnings", "Note")] {
            for reason in p[field].as_array().into_iter().flatten() {
                rows.push(format!("{label}: {}", text(reason)));
            }
        }
    }
    rows
}
fn audit_rows(v: &Value) -> Vec<String> {
    let audit = &v["vf_curve"]["audit"];
    if !audit.is_object() {
        return if v["private_lact"] == true && v["graphics_service_job_pending"] == true {
            vec!["Recovery audit unavailable · Graphics service job pending".into()]
        } else if v["can_audit"] == true {
            vec!["Private LACT + NVML · Recovery audit available · May affect GPU power".into()]
        } else if v["private_lact"] == true {
            vec!["Private LACT required · Recovery audit unavailable".into()]
        } else {
            vec![]
        };
    }
    let label = |field: &Value| text(field).replace('_', " ");
    let mut rows = vec![
        "Recovery audit · Private LACT connection · Exclusive ownership and rollback not verified"
            .to_owned(),
        format!(
            "NVML vs configuration · Driver cap: {} · PowerMizer: {} · Thermal target: {} · Fans: {}",
            label(&audit["power_limit"]),
            label(&audit["power_mizer"]),
            label(&audit["thermal_target"]),
            label(&audit["fan_policy"])
        ),
        "No independent V/F, clock-lock, voltage-boost or full fan readback · Writes blocked"
            .to_owned(),
    ];
    if audit["write_readiness"]["unresolved_session"] == true {
        rows.push("V/F tuning session · Unresolved session requires review".to_owned());
    }
    for (key, domain) in [
        ("graphics_offsets", "Graphics"),
        ("memory_offsets", "Memory"),
    ] {
        if let Some(states) = audit[key].as_object().filter(|v| !v.is_empty()) {
            for (id, state) in states {
                rows.push(format!(
                    "{domain} P{id} · NVML: {} · Config: {} · LACT: {} · Range: {}",
                    label(&state["readback"]),
                    label(&state["configured"]),
                    label(&state["lact_report"]),
                    label(&state["ranges"])
                ));
                for (source, current, configured) in [
                    ("NVML", "nvml", "config_vs_nvml"),
                    ("LACT", "lact", "config_vs_lact"),
                ] {
                    let outside = &state["outside_range"];
                    let values = match (outside[current] == true, outside[configured] == true) {
                        (true, true) => "Reported and configured offsets",
                        (true, false) => "Reported offset",
                        (false, true) => "Configured offset",
                        (false, false) => continue,
                    };
                    rows.push(format!("{domain} P{id} · {values} outside {source} range"));
                }
            }
        } else {
            rows.push(format!("{domain} offset readback unavailable"));
        }
    }
    rows
}

fn curve_summary(v: &Value) -> Option<String> {
    let Some(points) = v["vf_curve"]["points"].as_array() else {
        return (v["lact_curve_enabled"] == true).then(|| {
            if v["graphics_service_job_pending"] == true {
                "LACT V/F unavailable · Graphics service job pending"
            } else if v["can_read_curve"] == true {
                "LACT V/F · Explicit inspection available · May affect GPU power"
            } else {
                "LACT V/F · Requires trusted running LACT and active NVIDIA in a stable mode"
            }
            .to_owned()
        });
    };
    let count = |key: &str| points.iter().filter(|r| r[key].is_object()).count();
    let differences = points
        .iter()
        .filter(|r| {
            matches!(
                r["comparison"].as_str(),
                Some("missing_point" | "voltage_changed" | "offset_changed")
            )
        })
        .count();
    Some(format!(
        "LACT V/F · {} reported · {} configured · {differences} differences · Base is not stock verification",
        count("reported"),
        count("configured")
    ))
}

#[must_use]
pub fn curve_rows(v: &Value) -> Vec<String> {
    let number = |n: &Value| n.as_i64().map_or_else(|| "—".to_owned(), |x| x.to_string());
    v["vf_curve"]["points"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let p = &r["reported"];
            let c = &r["configured"];
            let label = match r["comparison"].as_str() {
                Some("matches") => "setting matches",
                Some("offset_only") => "offset matches, voltage unspecified",
                Some("no_setting") => "no point setting",
                Some("missing_point") => "missing reported point",
                Some("voltage_changed") => "voltage differs",
                Some("offset_changed") => "offset differs",
                _ => "unknown",
            };
            format!(
                "#{}  {} mV / {} MHz · Offset {} MHz · Config {} mV / {} MHz offset · {label}",
                number(&r["index"]),
                number(&p["voltage_mv"]),
                number(&p["frequency_mhz"]),
                number(&p["offset_mhz"]),
                number(&c["voltage_mv"]),
                number(&c["offset_mhz"])
            )
        })
        .collect()
}

fn audio_rows(audio: &Value) -> Vec<String> {
    let Some(devices) = audio.as_array() else {
        return vec!["NVIDIA audio · PCI evidence unavailable".into()];
    };
    if devices.is_empty() {
        return vec!["NVIDIA audio · No PCI function observed".into()];
    }
    devices.iter().map(|d| pci_row("NVIDIA audio", d)).collect()
}

fn pci_row(label: &str, d: &Value) -> String {
    format!(
        "{label} {}:{} · {} · {} · {}",
        text(&d["vendor"]),
        text(&d["device"]),
        text(&d["address"]),
        text(&d["driver"]),
        text(&d["runtime"])
    )
}

#[must_use]
pub fn rows(v: &Value) -> Vec<String> {
    let mut rows = vec!["Read-only · GPU settings unmanaged · No TUF cap requested".into()];
    if v["devices"].as_array().is_some_and(Vec::is_empty) {
        rows.push("No PCI display devices observed".into());
    }
    for d in v["devices"].as_array().into_iter().flatten() {
        let vendor = match d["vendor"].as_str() {
            Some("10de") => "NVIDIA",
            Some("1002") => "AMD",
            _ => "Display",
        };
        rows.push(pci_row(vendor, d));
        rows.extend(connector_rows(&d["edp"], "Internal panel", "eDP"));
        rows.extend(connector_rows(
            &d["external"],
            "External displays",
            "DP or HDMI-A",
        ));
        let a = &d["amd"];
        if a.is_object() {
            rows.push(format!(
                "Busy {} · Edge {} · Average {} (may include APU)",
                measure(&a["busy_percent"], 1., "%"),
                measure(&a["edge_millicelsius"], 1000., " °C"),
                measure(&a["average_microwatts"], 1e6, " W")
            ));
            rows.push(format!(
                "Graphics {} · Memory {}",
                measure(&a["graphics_hz"], 1e6, " MHz"),
                measure(&a["memory_hz"], 1e6, " MHz")
            ));
        }
    }
    rows.extend(audio_rows(&v["nvidia_audio"]));
    if v["nvml"].is_object() {
        rows.extend(nvidia(&v["nvml"]));
    } else {
        rows.push(
            match (v["nvml_enabled"].as_bool(), v["can_probe"].as_bool()) {
                (Some(true), Some(true)) => {
                    "NVML ready · Explicit probe only; may affect runtime power"
                }
                (Some(true), _) => {
                    "NVML unavailable · Requires an active supported GPU and stable graphics mode"
                }
                _ => "NVML inspection disabled",
            }
            .into(),
        );
    }
    let units = &v["services"];
    rows.push(format!(
        "nvidia-powerd: {} · Dynamic Boost allocation unknown",
        text(&units["nvidia-powerd.service"])
    ));
    rows.push(format!(
        "LACT: {} · supergfxd: {} · asusd: {} · asus-shutdown: {}",
        text(&units["lactd.service"]),
        text(&units["supergfxd.service"]),
        text(&units["asusd.service"]),
        text(&units["asus-shutdown.service"])
    ));
    if let Some(lact) = v.get("lact") {
        if lact.is_object() {
            rows.push(format!(
                "LACT selected: {} · Automatic: {} · Selection is not tuning readback",
                lact["selected"]
                    .as_str()
                    .unwrap_or("default (not necessarily stock)"),
                lact["auto_switch"]
            ));
            rows.push(format!(
                "Profiles: [{}] · With hooks: [{}]",
                names(&lact["names"]),
                names(&lact["with_hooks"])
            ));
        } else {
            rows.push("LACT profile metadata unavailable".into());
        }
    }
    rows.extend(audit_rows(v));
    rows.extend(curve_summary(v));
    if let Some(draft) = crate::curve::decode(v) {
        rows.extend(crate::curve::review::summary(&draft));
    }
    rows.extend(v.get("asus_graphics").map(asus_row));
    rows.extend(transition_row(&v["last_transition"]));
    rows.extend(transitions(v));
    rows
}

#[test]
fn never_conflate_limits_draw_and_service_state() {
    let v = serde_json::json!({"devices":[{"vendor":"10de","runtime":"active"}],"nvml":{"draw_mw":12340,"driver_limit_mw":95000,"default_limit_mw":55000,"max_limit_mw":140_000},"services":{"nvidia-powerd.service":"active"}});
    let s = rows(&v).join("\n");
    for label in [
        "average draw 12.34 W",
        "Driver limit 95.00 W",
        "Enforced ceiling —",
        "Default 55.00 W",
        "range — – 140.00 W",
        "Dynamic Boost allocation unknown",
        "No transition preview",
    ] {
        assert!(s.contains(label), "{s}");
    }
}

#[test]
fn switching_evidence_does_not_claim_verified_routing_or_cancellation() {
    let mut v = serde_json::json!({"devices":[{"edp":[{"connector":"card7-eDP-1","status":"connected","enabled":false}]}],"last_transition":{"target":"Integrated","action":"Logout","progress":"cleared_without_target"}});
    let output = rows(&v).join("\n");
    assert!(output.contains("card7-eDP-1 · connected · Encoder disabled"));
    assert!(output.contains("Cancellation and rollback unverified"));
    v["last_transition"]["progress"] = serde_json::json!("target_reported");
    assert!(rows(&v).join("\n").contains("Physical routing unverified"));
    v["last_transition"] = serde_json::json!({
        "target": null,
        "action": "Reboot",
        "progress": "action_pending"
    });
    let output = rows(&v).join("\n");
    assert!(output.contains("target unavailable (Reboot)"), "{output}");
    assert!(output.contains("Target unavailable"), "{output}");
    v["switched"] = serde_json::json!({
        "source": "Hybrid",
        "target": "AsusMuxDgpu",
        "target_readback": false,
    });
    v["supergfxd"] = serde_json::json!({});
    assert!(rows(&v).join("\n").contains("Target readback deferred"));
    v["switched"]["target_readback"] = serde_json::json!(true);
    assert!(rows(&v).join("\n").contains("Target readback observed"));
}

#[test]
fn private_transport_does_not_imply_restoration() {
    let sample = serde_json::json!({"vf_curve":{"audit":{"memory_offsets":{"0":{"readback":"zero_ambiguous","configured":"differs","lact_report":"differs","ranges":"agrees"}}}}});
    let report = rows(&sample).join("\n");
    for label in [
        "rollback not verified",
        "Writes blocked",
        "Memory P0 · NVML: zero ambiguous",
        "Graphics offset readback unavailable",
    ] {
        assert!(report.contains(label));
    }
}

#[test]
fn probe_distinguishes_clock_event_failures_from_slowdown() {
    use serde_json::json;
    let mut sample = json!({"nvml":{
        "hardware_or_thermal_slowdown":false,"throttle_reasons":"ThrottleReasons(GPU_IDLE)",
        "throttle_query_error":null,"unrecognized_throttle_mask":null
    }});
    let output = |v: &Value| rows(v).join("\n");
    assert!(output(&sample).contains("Clock limits: ThrottleReasons(GPU_IDLE)"));
    sample["nvml"]["unrecognized_throttle_mask"] = json!(1_u64 << 40);
    let unknown = output(&sample);
    assert!(
        unknown.contains("unrecognized NVML clock event mask 0x10000000000"),
        "{unknown}"
    );
    assert!(!unknown.contains("GPU_IDLE"));
    sample["nvml"]["unrecognized_throttle_mask"] = Value::Null;
    sample["nvml"]["throttle_query_error"] = json!("Not Supported");
    assert!(output(&sample).contains("NVML clock events unavailable: Not Supported"));
    sample["nvml"]["hardware_or_thermal_slowdown"] = json!(true);
    sample["nvml"]["throttle_reasons"] = json!("ThrottleReasons(HW_SLOWDOWN)");
    assert!(
        output(&sample)
            .contains("hardware throttling or thermal slowdown: ThrottleReasons(HW_SLOWDOWN)")
    );
    sample["nvml"] = json!({"hardware_or_thermal_slowdown":false,"throttle_reasons":"GPU_IDLE"});
    assert!(output(&sample).contains("NVML clock events unavailable"));
    assert!(!output(&json!({})).contains("Clock limits:"));
}

#[test]
fn audit_shows_only_confirmed_offset_range_warnings() {
    let sample = serde_json::json!({"vf_curve":{"audit":{"memory_offsets":{
        "0":{"outside_range":{"nvml":true,"lact":false,"config_vs_nvml":true,"config_vs_lact":true}},
        "1":{"outside_range":{"nvml":null,"lact":true}},
        "2":{"readback":"zero_ambiguous"}
    }}}});
    let warnings: Vec<_> = rows(&sample)
        .into_iter()
        .filter(|row| row.contains("outside"))
        .collect();
    assert_eq!(
        warnings,
        [
            "Memory P0 · Reported and configured offsets outside NVML range",
            "Memory P0 · Configured offset outside LACT range",
            "Memory P1 · Reported offset outside LACT range",
        ]
    );
}
