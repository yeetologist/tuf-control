use super::{Controller, Panel, Request, button, card, row, title};
use gpui::{Context, Div, prelude::*};
use serde_json::Value;
use std::time::Instant;

impl Panel {
    fn graphics_request(&mut self, request: Request, cx: &mut Context<Self>) {
        let Controller::Central(s) = &self.controller else {
            return;
        };
        let required = match request {
            Request::GpuStatus {} => None,
            Request::GpuProbe {} => Some("can_probe"),
            Request::GpuCurve {} => Some("can_read_curve"),
            Request::GpuAudit {} => Some("can_audit"),
            Request::GpuSwitch { .. } => Some("can_switch"),
            _ => return,
        };
        if self.busy
            || s.data["graphics_available"] != true
            || required.is_some_and(|key| {
                !s.fresh()
                    || s.data["mode"] != "managed"
                    || !self
                        .graphics
                        .as_ref()
                        .is_some_and(|(at, v)| at.elapsed().as_secs() < 15 && v[key] == true)
            })
        {
            return;
        }
        self.busy = true;
        self.graphics = None;
        self.msg = "Reading graphics…".into();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { tuf_protocol::call(request) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(v) => {
                        panel.graphics = Some((Instant::now(), v));
                        panel.msg.clear();
                    }
                    Err(e) => panel.msg = format!("Graphics unavailable: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn switch_buttons(mut actions: Div, data: &Value, cx: &mut Context<Self>) -> Div {
        if data["can_switch"] != true {
            return actions;
        }
        let Ok(source) = serde_json::from_value::<tuf_core::graphics::Mode>(
            data["supergfxd"]["reported"].clone(),
        ) else {
            return actions;
        };
        for entry in data["switchable_targets"].as_array().into_iter().flatten() {
            let Ok(target) = serde_json::from_value::<tuf_core::graphics::Mode>(entry.clone())
            else {
                continue;
            };
            let (id, label) = match target {
                tuf_core::graphics::Mode::Hybrid => {
                    ("gpu-switch-hybrid", "Stage Hybrid · reboot required")
                }
                tuf_core::graphics::Mode::AsusMuxDgpu => {
                    ("gpu-switch-dedicated", "Stage Dedicated · reboot required")
                }
                _ => continue,
            };
            actions = actions.child(button(id, label, false, cx, move |p, c| {
                p.graphics_request(
                    Request::GpuSwitch {
                        target,
                        expected_source: source,
                    },
                    c,
                );
            }));
        }
        actions
    }

    pub(super) fn graphics_card(&self, cx: &mut Context<Self>) -> Div {
        let mut actions = row()
            .flex_wrap()
            .child(title("GRAPHICS   /   ON DEMAND"))
            .child(button("gpu-status", "Read status", false, cx, |p, c| {
                p.graphics_request(Request::GpuStatus {}, c);
            }));
        let Some((at, data)) = &self.graphics else {
            return card().flex_shrink_0().child(actions).child(
                "PCI runtime state, active Radeon sensors and switch previews. No NVIDIA probe.",
            );
        };
        let age = at.elapsed().as_secs();
        let fresh = age < 15
            && matches!(&self.controller,Controller::Central(s) if s.fresh() && s.data["mode"]=="managed");
        if fresh && data["can_probe"] == true {
            actions = actions.child(button(
                "gpu-probe",
                "Probe NVIDIA · may affect power",
                false,
                cx,
                |p, c| p.graphics_request(Request::GpuProbe {}, c),
            ));
        }
        if fresh && data["can_read_curve"] == true {
            actions = actions.child(button(
                "gpu-curve",
                "Read LACT V/F · may affect power",
                false,
                cx,
                |p, c| p.graphics_request(Request::GpuCurve {}, c),
            ));
        }
        if fresh && data["can_audit"] == true {
            actions = actions.child(button(
                "gpu-audit",
                "Audit recovery · may affect power",
                false,
                cx,
                |p, c| p.graphics_request(Request::GpuAudit {}, c),
            ));
        }
        if fresh {
            actions = Self::switch_buttons(actions, data, cx);
        }
        if data["vf_curve"].is_object() {
            actions = actions.child(button(
                "gpu-draft",
                "Edit offline copy",
                true,
                cx,
                |p, c| {
                    let draft = p
                        .graphics
                        .as_ref()
                        .and_then(|(_, data)| tuf_protocol::curve::decode(data));
                    if !draft.is_some_and(|d| super::curve::open(d, c)) {
                        p.msg = "Cannot open offline V/F copy".into();
                    }
                },
            ));
        }
        card()
            .flex_shrink_0()
            .child(actions)
            .child(format!(
                "Last sample received {age} s ago · Not live · — unavailable"
            ))
            .children(tuf_protocol::graphics::rows(data))
            .when_some(plot(&data["vf_curve"]), gpui::ParentElement::child)
    }
}

pub(super) type Sample = Option<(Instant, Value)>;

fn plot(v: &Value) -> Option<Div> {
    use gpui::{Bounds, canvas, div, fill, point, px, rgb, size};
    let n = |v: &Value| u16::try_from(v.as_u64()?).ok();
    let mut dots = Vec::new();
    for r in v["vf_curve"]["points"].as_array()? {
        let p = &r["reported"];
        if p.is_object() {
            dots.push((
                n(&p["base_voltage_mv"])?,
                n(&p["base_frequency_mhz"])?,
                super::GOLD,
            ));
            dots.push((n(&p["voltage_mv"])?, n(&p["frequency_mhz"])?, super::MINT));
        }
    }
    let lo = dots.iter().map(|p| p.0).min()?;
    let hi = dots.iter().map(|p| p.0).max()?;
    let top = dots.iter().map(|p| p.1).max()?.max(1);
    let graph = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let width = bounds.size.width - px(6.);
            let height = bounds.size.height - px(6.);
            for (mv, mhz, color) in dots {
                let x = f32::from(mv - lo) / f32::from((hi - lo).max(1));
                let y = f32::from(top - mhz) / f32::from(top);
                let origin = bounds.origin + point(width * x, height * y);
                let side = if color == super::MINT { px(4.) } else { px(6.) };
                window.paint_quad(fill(Bounds::new(origin, size(side, side)), rgb(color)));
            }
        },
    )
    .w_full()
    .h(px(156.));
    Some(
        super::col()
            .child(title("NVIDIA   /   VOLTAGE–FREQUENCY"))
            .child(
                row()
                    .child(div().text_color(rgb(super::MINT)).child("Reported"))
                    .child(div().text_color(rgb(super::GOLD)).child("Base reference"))
                    .child(format!("Voltage {lo}–{hi} mV · Frequency 0–{top} MHz")),
            )
            .child(div().bg(rgb(super::BG)).p_2().child(graph))
            .child(
                div()
                    .id("vf-table")
                    .h(px(156.))
                    .overflow_y_scroll()
                    .children(
                        tuf_protocol::graphics::curve_rows(v)
                            .into_iter()
                            .map(|line| div().child(line)),
                    ),
            ),
    )
}

struct Comparison(Vec<String>);

impl Render for Comparison {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        use super::{BG, col};
        use gpui::{px, rgb};
        col()
            .id("graphics-comparison")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(BG))
            .text_color(rgb(0xe9_ee_f4))
            .text_size(px(14.))
            .p_5()
            .child(title("GRAPHICS   /   OFFLINE COMPARISON"))
            .child(card().flex_shrink_0().children(self.0.iter().cloned()))
    }
}

pub(super) fn show_comparison(lines: Vec<String>) {
    use gpui::{Application, TitlebarOptions, WindowOptions};
    Application::new().run(move |cx| {
        let options = WindowOptions {
            app_id: Some("tuf-control".into()),
            titlebar: Some(TitlebarOptions {
                title: Some("TUF Control · Offline graphics comparison".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        if let Err(e) = cx.open_window(options, |_, cx| cx.new(|_| Comparison(lines))) {
            eprintln!("Cannot open graphics comparison: {e}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}
