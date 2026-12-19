use super::{DIM, GOLD, Panel, Request, button, card, col, row, title};
use gpui::{Div, div, prelude::*, rgb};
use serde_json::Value;

pub(super) const UNKNOWN: &str = "Unavailable";

pub(super) fn text(value: &Value) -> &str {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "—")
        .unwrap_or(UNKNOWN)
}

pub(super) fn label(value: &str) -> &str {
    match value {
        "performance" => "Performance",
        "balanced" => "Balanced",
        "quiet" => "Quiet",
        "power" => "Power saving",
        "balance_power" => "Balanced power",
        "balance_performance" => "Balanced performance",
        "default" => "Default",
        other => other,
    }
}

fn fan(value: &Value) -> String {
    let Some(speed) = text(value)
        .strip_suffix(" rpm")
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|n| n.is_finite() && *n >= 0.)
    else {
        return UNKNOWN.into();
    };
    let mut digits = format!("{speed:.0}");
    let mut i = digits.len();
    while i > 3 {
        i -= 3;
        digits.insert(i, ',');
    }
    format!("{digits} RPM")
}

fn source(value: &Value) -> &'static str {
    match value.as_u64() {
        Some(0) => "Battery",
        Some(1) => "USB-C",
        Some(2) => "AC adapter",
        _ => UNKNOWN,
    }
}

pub(super) fn reading(name: &'static str, value: impl Into<String>) -> Div {
    row()
        .justify_between()
        .child(div().text_color(rgb(DIM)).child(name))
        .child(value.into())
}

fn cpu(data: &Value) -> Div {
    let mut section = card().child(title("CPU"));
    for (index, name) in [
        "Sustained power",
        "Slow PPT",
        "Fast PPT",
        "Temperature limit",
    ]
    .into_iter()
    .enumerate()
    {
        let unit = if index == 3 { "°C" } else { "W" };
        let value = data["limits"][index]
            .as_i64()
            .map_or_else(|| UNKNOWN.into(), |n| format!("{n} {unit}"));
        section = section.child(reading(name, value));
    }
    if let Some(error) = data["read_error"].as_str() {
        section = section.child(
            div()
                .text_color(rgb(GOLD))
                .child(format!("CPU limits: {error}")),
        );
    }
    let boost = match text(&data["boost"]) {
        "1" => "Enabled",
        "0" => "Disabled",
        _ => UNKNOWN,
    };
    let co = match text(&data["co"]) {
        "no readback" => "Readback unavailable",
        other => other,
    };
    let preferences = data["epp"].as_array().map_or_else(Vec::new, |items| {
        items.iter().map(|item| label(text(item))).collect()
    });
    section
        .child(reading("CPU boost", boost))
        .child(reading("Curve Optimizer", co))
        .child(reading(
            "Energy preference",
            if preferences.is_empty() {
                UNKNOWN.into()
            } else {
                preferences.join(", ")
            },
        ))
}

impl Panel {
    pub(super) fn monitor(&self, cx: &mut Context<Self>) -> Div {
        let data = &self.inspect;
        let content = col().flex_shrink_0().child(button(
            "inspect",
            "Refresh readbacks",
            false,
            cx,
            |s, c| {
                s.send(Request::Inspect, c);
            },
        ));
        if !data.is_object() {
            return content.child(if self.busy {
                "Reading hardware…"
            } else {
                "No snapshot available"
            });
        }
        let system = card()
            .child(title("SYSTEM"))
            .child(reading("ASUS profile", label(text(&data["platform"]))))
            .child(reading("Power source", source(&data["source"])));
        let mut gpu = card()
            .child(title("GPU"))
            .child(reading("Active LACT profile", text(&data["lact"])))
            .child(div().text_color(rgb(DIM)).child("Available LACT profiles"));
        for profile in text(&data["gpu_profiles"])
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            gpu = gpu.child(profile.to_owned());
        }
        let cooling = card()
            .child(title("COOLING"))
            .child(reading("CPU fan", fan(&data["fans"][0])))
            .child(reading("GPU fan", fan(&data["fans"][1])));
        content.child(
            row()
                .items_start()
                .child(col().flex_1().child(cpu(data)).child(cooling))
                .child(col().flex_1().child(system).child(gpu)),
        )
    }
}

#[test]
fn snapshot_labels() {
    use serde_json::json;
    assert_eq!(source(&json!(2)), "AC adapter");
    assert_eq!(source(&Value::Null), UNKNOWN);
    assert_eq!(fan(&json!("1900.0 rpm")), "1,900 RPM");
    assert_eq!(fan(&json!("0.0 rpm")), "0 RPM");
    assert_eq!(fan(&json!("—")), UNKNOWN);
    assert_eq!(label("balance_performance"), "Balanced performance");
    assert_eq!(text(&json!("Default")), "Default");
}
