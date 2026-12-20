use super::{GOLD, Panel, Request, button, card, col, row, status::Snapshot, title};
use gpui::{Div, div, prelude::*, px, rgb};
use serde_json::Value;
use tuf_core::accessory::{Change, Device, Lighting, Speed};
use tuf_protocol::accessory_request;

pub(super) struct Draft {
    color: [u8; 3],
    speed: Speed,
    pub preview: Option<Request>,
}
impl Default for Draft {
    fn default() -> Self {
        Self {
            color: [0x70, 0xe4, 0xbe],
            speed: Speed::Medium,
            preview: None,
        }
    }
}
fn color_text([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}
fn describe(l: Lighting) -> String {
    match l {
        Lighting::Static { rgb } => format!("Static {}", color_text(rgb)),
        Lighting::Breathe { rgb, speed } => format!("Breathe {} · {speed:?}", color_text(rgb)),
        Lighting::Pulse { rgb, speed } => format!("Pulse {} · {speed:?}", color_text(rgb)),
        Lighting::RainbowCycle { speed } => format!("Rainbow cycle · {speed:?}"),
        Lighting::RainbowWave { speed } => format!("Rainbow wave · {speed:?}"),
    }
}
fn setting(device: Device, value: u8) -> String {
    match (device, value) {
        (Device::Brightness, 0) => "Off".into(),
        (Device::Brightness, 1) => "Low".into(),
        (Device::Brightness, 2) => "Medium".into(),
        (Device::Brightness, 3) => "High".into(),
        (Device::Overdrive, 0) => "Disabled".into(),
        (Device::Overdrive, 1) => "Enabled".into(),
        _ => "Unavailable".into(),
    }
}
fn summary(change: &Change) -> String {
    match change {
        Change::Set { device, value } | Change::Restore { device, value } => {
            format!("{} → {}", device.name(), setting(*device, *value))
        }
        Change::Manual { lighting, .. } => describe(*lighting),
        Change::Preset { id, lighting, .. } => format!("{id} · {}", describe(*lighting)),
    }
}
pub(super) fn receipt(v: &Value) -> String {
    let Ok(change) = serde_json::from_value::<Change>(v["requested"].clone()) else {
        return "No ASUS receipt · check status".into();
    };
    let state = match change {
        Change::Set { value, .. } | Change::Restore { value, .. }
            if v["verified"] == true && v["observed"] == value =>
        {
            "Driver readback verified"
        }
        Change::Manual { .. } | Change::Preset { .. } if v["command_accepted"] == true => {
            "Command accepted · check the keyboard visually"
        }
        _ => "Unverified · check status",
    };
    format!("{} · {state}", summary(&change))
}
fn choice(
    view: Div,
    info: &Value,
    id: String,
    label: String,
    change: Change,
    cx: &mut Context<Panel>,
) -> Div {
    let Ok(req) = accessory_request(info, change) else {
        return view;
    };
    view.child(button(id, label, false, cx, move |s, _| {
        s.accessories.preview = Some(req.clone());
        s.msg.clear();
    }))
}
fn numeric(
    info: &Value,
    device: Device,
    label: &str,
    editable: bool,
    cx: &mut Context<Panel>,
) -> Div {
    let item = &info[device.name()];
    let current = serde_json::from_value::<u8>(item["observed"]["value"].clone()).ok();
    let observed = current.map_or_else(|| "Unavailable".into(), |n| setting(device, n));
    let mut line = row().flex_wrap().child(format!("{label} · {observed}"));
    if !editable || item["writable"] != true {
        return line;
    }
    for value in 0..=3 {
        if device.accepts(value) && Some(value) != current {
            line = choice(
                line,
                info,
                format!("asus-{device:?}-{value}"),
                setting(device, value),
                Change::Set { device, value },
                cx,
            );
        }
    }
    if let Ok(value) = serde_json::from_value(item["previous"].clone()) {
        line = choice(
            line,
            info,
            format!("asus-{device:?}-restore"),
            format!("Restore {}", setting(device, value)),
            Change::Restore { device, value },
            cx,
        );
    }
    line
}
impl Draft {
    fn editor(&self, cx: &mut Context<Panel>) -> Div {
        let [r, g, b] = self.color;
        let mut channels = row()
            .flex_wrap()
            .child(
                div()
                    .w(px(22.))
                    .h(px(22.))
                    .rounded_md()
                    .bg(rgb(u32::from_be_bytes([0, r, g, b]))),
            )
            .child(color_text(self.color));
        for (i, name) in ["R", "G", "B"].into_iter().enumerate() {
            channels = channels.child(format!("{name} {}", self.color[i]));
            for delta in [-16_i8, -1, 1, 16] {
                channels = channels.child(button(
                    format!("channel-{i}-{delta}"),
                    format!("{delta:+}"),
                    false,
                    cx,
                    move |s, _| {
                        let d = &mut s.accessories;
                        d.color[i] = d.color[i].saturating_add_signed(delta);
                        d.preview = None;
                    },
                ));
            }
        }
        let mut speeds = row().child("Speed · animated effects only");
        for speed in [Speed::Slow, Speed::Medium, Speed::Fast] {
            speeds = speeds.child(button(
                format!("speed-{speed:?}"),
                format!("{speed:?}"),
                self.speed == speed,
                cx,
                move |s, _| {
                    s.accessories.speed = speed;
                    s.accessories.preview = None;
                },
            ));
        }
        col().child(channels).child(speeds)
    }
    fn lighting(&self, info: &Value, revision: u64, cx: &mut Context<Panel>) -> Div {
        let rgb = self.color;
        let speed = self.speed;
        let mut list = row().flex_wrap();
        for (name, lighting) in [
            ("Static", Lighting::Static { rgb }),
            ("Breathe", Lighting::Breathe { rgb, speed }),
            ("Pulse", Lighting::Pulse { rgb, speed }),
            ("Rainbow cycle", Lighting::RainbowCycle { speed }),
            ("Rainbow wave", Lighting::RainbowWave { speed }),
        ] {
            list = choice(
                list,
                info,
                format!("effect-{name}"),
                name.into(),
                Change::Manual { lighting, revision },
                cx,
            );
        }
        if let Some(presets) = info["presets"].as_object() {
            for (id, l) in presets {
                if let Ok(lighting) = serde_json::from_value(l.clone()) {
                    list = choice(
                        list,
                        info,
                        format!("preset-{id}"),
                        format!("Preset: {id}"),
                        Change::Preset {
                            id: id.clone(),
                            lighting,
                            revision,
                        },
                        cx,
                    );
                }
            }
        }
        col()
            .child("Draft color · Static, Breathe and Pulse only")
            .child(self.editor(cx))
            .child(list)
    }
}
impl Panel {
    pub(super) fn accessory_card(&self, s: &Snapshot, cx: &mut Context<Self>) -> Div {
        let info = &s.data["accessories"];
        let editable = s.fresh()
            && s.data["mode"] == "managed"
            && s.data["supported"] == true
            && info["enabled"] == true;
        let mut view = card()
            .child(title("KEYBOARD & PANEL   /   ASUS"))
            .child(numeric(
                info,
                Device::Brightness,
                "Keyboard brightness",
                editable,
                cx,
            ))
            .child(numeric(
                info,
                Device::Overdrive,
                "Panel overdrive",
                editable,
                cx,
            ));
        for device in [Device::Brightness, Device::Overdrive, Device::Rgb] {
            if let Some(err) = info[device.name()]["error"].as_str() {
                view = view.child(
                    div()
                        .text_color(rgb(GOLD))
                        .child(format!("{}: {err}", device.name())),
                );
            }
        }
        if !editable {
            return view.child("Read only · requires fresh Managed accessory status");
        }
        if let Ok(last) =
            serde_json::from_value::<Change>(info["rgb"]["journal"]["requested"].clone())
        {
            view = view.child(format!(
                "Last RGB request (not observed): {}",
                summary(&last)
            ));
        }
        if info["rgb"]["writable"] == true
            && let Some(revision) = info["revision"].as_u64()
        {
            view = view
                .child("Temporary RGB · no color readback or automatic restoration")
                .child(self.accessories.lighting(info, revision, cx));
        }
        if let Some(req @ Request::AccessoryApply { change, .. }) = &self.accessories.preview
            && self.controller.permits(req)
        {
            let label = if change.device() == Device::Rgb {
                "Send temporary RGB"
            } else {
                "Apply setting"
            };
            view = view.child(
                row()
                    .flex_wrap()
                    .child(format!("Preview · {}", summary(change)))
                    .child(button("asus-apply", label, true, cx, |s, c| {
                        if let Some(req) = s.accessories.preview.take() {
                            s.send(req, c);
                        }
                    }))
                    .child(button("asus-cancel", "Cancel", false, cx, |s, _| {
                        s.accessories.preview = None;
                    })),
            );
        }
        view
    }
}

#[test]
fn rgb_receipt_is_not_an_observation() {
    use serde_json::json;
    let change = Change::Manual {
        revision: 1,
        lighting: Lighting::Static { rgb: [255, 0, 123] },
    };
    let msg = receipt(
        &json!({"requested":change,"command_accepted":true,"verified":false,"observed":null}),
    );
    assert!(msg.contains("#FF007B") && msg.contains("visually") && !msg.contains("verified"));
    let change = Change::Set {
        device: Device::Brightness,
        value: 1,
    };
    assert!(
        receipt(&json!({"requested":change,"verified":true,"observed":0})).contains("Unverified")
    );
    assert!(
        receipt(&json!({"requested":change,"verified":true,"observed":1}))
            .contains("readback verified")
    );
}
