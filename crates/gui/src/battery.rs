use super::monitor::{UNKNOWN, label, reading, text};
use super::status::Snapshot;
use super::{Controller, DIM, GOLD, MINT, Panel, Request, button, card, col, header, row, title};
use gpui::{Div, FontWeight, div, prelude::*, px, relative, rgb};
use serde_json::Value;
use tuf_core::charging::DEFAULT_MINUTES;

fn percent(value: &Value) -> Option<u8> {
    u8::try_from(value.as_u64()?).ok().filter(|n| *n <= 100)
}

fn percentage(value: &Value) -> String {
    percent(value).map_or_else(|| UNKNOWN.into(), |n| format!("{n}%"))
}

fn measurement(value: &Value, unit: &str) -> String {
    value
        .as_f64()
        .filter(|v| *v >= 0.)
        .map_or_else(|| UNKNOWN.into(), |v| format!("{v:.1}{unit}"))
}

fn state(value: &Value) -> &'static str {
    match value.as_bool() {
        Some(true) => "Enabled",
        Some(false) => "Disabled",
        None => UNKNOWN,
    }
}

fn platform(data: &Value) -> Div {
    let source = match text(&data["power"]["source"]) {
        "ac" => "AC adapter",
        "battery" => "Battery",
        "usb_c" => "USB-C",
        "multiple" => "Multiple sources",
        "unknown" => UNKNOWN,
        other => other,
    };
    card()
        .flex_1()
        .child(title("SYSTEM   /   OBSERVED"))
        .child(reading("Power source", source))
        .child(reading("Platform", label(text(&data["platform"]))))
        .child(reading("CPU boost", state(&data["boost"])))
        .child(reading(
            "CPU custom fan curve",
            state(&data["fans"]["cpu_enabled"]),
        ))
        .child(reading(
            "GPU custom fan curve",
            state(&data["fans"]["gpu_enabled"]),
        ))
}

fn battery_card(battery: &Value) -> Div {
    let telemetry = &battery["telemetry"];
    let capacity = &telemetry["capacity_percent"];
    card()
        .flex_1()
        .child(
            row()
                .justify_between()
                .child(title("BATTERY"))
                .child(text(&battery["name"]).to_owned()),
        )
        .child(
            row()
                .justify_between()
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(28.))
                        .child(percentage(capacity)),
                )
                .child(text(&telemetry["status"]).to_owned()),
        )
        .when_some(percent(capacity), |v, n| {
            v.child(
                div()
                    .w_full()
                    .h(px(7.))
                    .rounded_md()
                    .bg(rgb(0x39_43_4e))
                    .child(
                        div()
                            .h_full()
                            .w(relative(f32::from(n) / 100.))
                            .rounded_md()
                            .bg(rgb(MINT)),
                    ),
            )
        })
        .child(reading(
            "Battery power",
            measurement(&telemetry["power_w"], " W"),
        ))
        .child(reading(
            "Capacity retention",
            measurement(&telemetry["retention_percent"], "%"),
        ))
}

fn access(snapshot: &Snapshot) -> &'static str {
    let data = &snapshot.data;
    if !snapshot.fresh() {
        "Waiting for a fresh snapshot. Controls are paused."
    } else if data["supported"] != true {
        "Hardware support not confirmed. Read only."
    } else if data["mode"] != "managed" {
        "Read only. The controller does not manage charging in this mode."
    } else if data["battery"]["interrupted"] == true {
        if snapshot.restore_target().is_some() {
            "Charge change interrupted. Review and restore the previous limit before applying a new one."
        } else {
            "Charge change interrupted. No matching previous limit is available. Check the controller journal."
        }
    } else if data["battery"]["expired_session"] == true {
        "Prior full charge expired on another boot or device. Review and apply the normal limit manually."
    } else if data["battery"]["full_once"].is_object() {
        "Full charge ends on unplug, timeout or cancellation. The normal limit is preserved."
    } else if snapshot.writable() {
        "A lower limit stops further charging. It does not force the battery to discharge."
    } else {
        "Charge limit changes are unavailable."
    }
}

impl Panel {
    fn presets(&self, cx: &mut Context<Self>) -> Div {
        let mut presets = row();
        for (n, name) in [
            (60, "Desk"),
            (80, "Conservation"),
            (90, "Mobile"),
            (100, "Full"),
        ] {
            presets = presets.child(button(
                name,
                format!("{name}  {n}%"),
                self.charge == n,
                cx,
                move |s, _| s.charge = n,
            ));
        }
        presets
    }

    fn charge_controls(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let mut controls = row();
        let battery = &snapshot.data["battery"];
        if snapshot.adjustable() {
            if battery.get("normal_percent").is_some() {
                controls = controls.child(button(
                    "save-charge",
                    format!("Save {}% as normal", self.charge),
                    false,
                    cx,
                    |s, c| {
                        if let Ok(percent) = u8::try_from(s.charge) {
                            s.send(Request::SaveCharge { percent }, c);
                        }
                    },
                ));
            }
            controls = controls.child(button(
                "charge",
                format!("Apply {}% limit", self.charge),
                true,
                cx,
                Self::apply_charge,
            ));
        }
        if battery["full_once"].is_object()
            && let Some(n) = snapshot.restore_target()
        {
            return controls.child(button(
                "cancel-full",
                format!("Cancel and restore {n}%"),
                true,
                cx,
                move |s, c| {
                    if let Controller::Central(current) = &s.controller
                        && current.restore_target() == Some(n)
                    {
                        s.send(Request::CancelFull, c);
                    }
                },
            ));
        }
        if let Some(n) = snapshot.restore_target() {
            controls = controls.child(button(
                "restore-charge",
                format!("Restore previous • {n}%"),
                false,
                cx,
                move |s, c| {
                    if let Controller::Central(current) = &s.controller
                        && current.restore_target() == Some(n)
                    {
                        s.send(Request::RestoreCharge, c);
                    }
                },
            ));
        }
        controls
    }

    fn charge_card(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let b = &snapshot.data["battery"];
        let adjustable = snapshot.adjustable();
        card()
            .gap_3()
            .child(
                row()
                    .justify_between()
                    .child(title("CHARGING   /   END THRESHOLD"))
                    .child(format!("Owner  •  {}", text(&b["owner"]))),
            )
            .child(reading(
                "Observed charge limit",
                percentage(&b["threshold_percent"]),
            ))
            .when(b.get("normal_percent").is_some(), |v| {
                let saved = percent(&b["normal_percent"])
                    .map_or_else(|| "Not saved".to_owned(), |n| format!("{n}%"));
                v.child(reading("Saved normal limit", saved))
            })
            .when_some(b["full_once"]["remaining_seconds"].as_u64(), |v, secs| {
                let remaining = if secs == 0 {
                    "Restoration pending".into()
                } else {
                    format!("{} min remaining", secs.div_ceil(60))
                };
                v.child(reading("Full charge once", remaining))
            })
            .when(snapshot.can_start(), |v| {
                v.child(row().child(button(
                    "full-once",
                    "Charge to 100% once • up to 4 h",
                    false,
                    cx,
                    |s, c| {
                        s.send(
                            Request::FullOnce {
                                minutes: DEFAULT_MINUTES,
                            },
                            c,
                        );
                    },
                )))
            })
            .when_some(b["ownership_conflict"].as_str(), |v, e| {
                v.child(div().text_color(rgb(GOLD)).child(e.to_owned()))
            })
            .when_some(b["error"].as_str(), |v, e| {
                v.child(div().text_color(rgb(GOLD)).child(format!("Battery: {e}")))
            })
            .child(
                div()
                    .text_color(rgb(if adjustable { DIM } else { GOLD }))
                    .child(access(snapshot)),
            )
            .when(adjustable, |v| {
                v.child(self.presets(cx)).child(self.meter(5, cx))
            })
            .when(adjustable || snapshot.restore_target().is_some(), |v| {
                v.child(
                    self.charge_controls(snapshot, cx)
                        .when(self.busy, |controls| controls.opacity(0.55)),
                )
            })
    }

    pub(super) fn battery(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let data = &snapshot.data;
        let mode = match data["mode"].as_str() {
            Some("managed") => "MANAGED",
            Some("baseline") => "BASELINE",
            _ => "OBSERVE",
        };
        let age = snapshot.age().map_or_else(
            || "Age unavailable".into(),
            |d| format!("Snapshot • {} s ago", d.as_secs()),
        );
        let badge = row()
            .child(title(mode))
            .when(!snapshot.fresh(), |v| {
                v.child(div().text_color(rgb(GOLD)).child("Stale"))
            })
            .child(div().text_color(rgb(DIM)).child(age))
            .child(button(
                "refresh",
                if self.busy { "Busy…" } else { "Refresh" },
                false,
                cx,
                |s, c| s.send(Request::Status, c),
            ));
        let tabs = row()
            .child(button(
                "central-tab-dashboard",
                "Dashboard",
                self.central_page == 0,
                cx,
                |s, _| s.central_page = 0,
            ))
            .child(button(
                "central-tab-policy",
                "Policy Editor (v2)",
                self.central_page == 1,
                cx,
                |s, c| {
                    s.central_page = 1;
                    if !s.policy.is_loaded() {
                        s.load_policy(false, c);
                    }
                },
            ));
        if self.central_page == 1 {
            return col()
                .gap_3()
                .flex_shrink_0()
                .child(header("Central policy (v2)", badge))
                .child(tabs)
                .child(self.policy_view(snapshot, cx));
        }
        col()
            .gap_3()
            .flex_shrink_0()
            .child(header("Battery & status", badge))
            .child(tabs)
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(battery_card(&data["battery"]))
                    .child(platform(data)),
            )
            .child(self.charge_card(snapshot, cx))
            .child(self.thermal_card(snapshot, cx))
            .child(self.cpu_card(snapshot, cx))
            .when(data["graphics_available"] == true, |v| {
                v.child(self.graphics_card(cx))
            })
            .when(data["powerd"]["enabled"] == true, |v| {
                v.child(self.powerd_card(snapshot, cx))
            })
            .when(data["powerd"]["render_enabled"] == true, |v| {
                v.child(self.render_card(snapshot, cx))
            })
            .when(data["display_session"] == true, |v| {
                v.child(self.display_card(snapshot, cx))
            })
            .when(data["accessories"].is_object(), |v| {
                v.child(self.accessory_card(snapshot, cx))
            })
            .when(data["automation"].is_object(), |v| {
                v.child(self.automation_card(snapshot, cx))
            })
            .when(snapshot.fresh() && data["control_map"].is_object(), |v| {
                v.child(
                    card()
                        .flex_shrink_0()
                        .children(tuf_protocol::control_map::lines(data)),
                )
            })
            .when(!self.msg.is_empty(), |v| {
                v.child(div().text_color(rgb(GOLD)).child(self.msg.clone()))
            })
    }
}

#[test]
fn missing_readings_are_not_zero() {
    use serde_json::json;
    assert_eq!(percentage(&Value::Null), UNKNOWN);
    assert_eq!(percentage(&json!(0)), "0%");
    assert_eq!(measurement(&Value::Null, " W"), UNKNOWN);
    assert_eq!(measurement(&json!(0), " W"), "0.0 W");
    assert_eq!(state(&Value::Null), UNKNOWN);
}
