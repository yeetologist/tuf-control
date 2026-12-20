use super::{DIM, GOLD, Panel, Request, button, card, row, status::Snapshot, title};
use gpui::{Div, div, prelude::*, px, rgb};
use serde_json::Value;
use tuf_core::{
    cooling::Target,
    policy::{CoolingPreset, PlatformProfile},
};
use tuf_protocol::cooling_request;

fn rpm(value: &Value) -> String {
    value
        .as_u64()
        .map_or_else(|| "unavailable".into(), |n| format!("{n} rpm"))
}
fn points(fan: &Value) -> String {
    if fan.is_null() {
        return "unavailable".into();
    }
    format!("{} °C   •   {} PWM", fan["temp_c"], fan["pwm"])
}
fn preview_button(
    id: String,
    label: String,
    req: Request,
    cx: &mut Context<Panel>,
) -> impl IntoElement + use<> {
    button(id, label, false, cx, move |s, _| {
        s.thermal_preview = Some(req.clone());
        s.msg.clear();
    })
}

fn edit(request: &mut Request, i: usize, column: usize, delta: i8) {
    if let Request::CoolingApply {
        target: Target {
            curves: Some(curves),
            ..
        },
        workload,
        ..
    } = request
    {
        let points = match column {
            0 => &mut curves.cpu.temp_c,
            1 => &mut curves.cpu.duty_percent,
            2 => &mut curves.gpu.temp_c,
            _ => &mut curves.gpu.duty_percent,
        };
        points[i] = points[i].saturating_add_signed(delta).min(100);
        *workload = None;
    }
}

fn editor(curves: CoolingPreset, cx: &mut Context<Panel>) -> Div {
    let mut view = super::col().child(title("UNSAVED DRAFT   /   TEMPERATURE AND DUTY"));
    for i in 0..8 {
        let mut line = row();
        for (column, (label, value)) in [
            ("CPU °C", curves.cpu.temp_c[i]),
            ("CPU %", curves.cpu.duty_percent[i]),
            ("GPU °C", curves.gpu.temp_c[i]),
            ("GPU %", curves.gpu.duty_percent[i]),
        ]
        .into_iter()
        .enumerate()
        {
            line = line.child(div().w(px(85.)).child(format!("{label} {value}")));
            for (sign, delta) in [("−", -1), ("+", 1)] {
                line = line.child(button(
                    format!("curve{i}-{column}-{sign}"),
                    sign,
                    false,
                    cx,
                    move |s, _| {
                        if let Some(req) = &mut s.thermal_preview {
                            edit(req, i, column, delta);
                        }
                    },
                ));
            }
        }
        view = view.child(line);
    }
    view
}
impl Panel {
    fn thermal_actions(info: &Value, cx: &mut Context<Self>) -> Div {
        let mut actions = row().flex_wrap();
        for profile in [
            PlatformProfile::Quiet,
            PlatformProfile::Balanced,
            PlatformProfile::Performance,
        ] {
            if let Ok(req) = cooling_request(
                info,
                Target {
                    profile,
                    curves: Some(CoolingPreset::default()),
                },
                None,
            ) {
                actions = actions.child(preview_button(
                    format!("custom-{profile:?}"),
                    format!("{profile:?} · Custom"),
                    req,
                    cx,
                ));
            }
            if let Ok(req) = cooling_request(
                info,
                Target {
                    profile,
                    curves: None,
                },
                None,
            ) {
                actions = actions.child(preview_button(
                    format!("factory-{profile:?}"),
                    format!("{profile:?} · Factory"),
                    req,
                    cx,
                ));
            }
        }
        if let Some(workloads) = info["workloads"].as_object() {
            for (name, target) in workloads {
                if let Ok(target) = serde_json::from_value(target.clone())
                    && let Ok(req) = cooling_request(info, target, Some(name))
                {
                    actions = actions.child(preview_button(
                        format!("thermal-{name}"),
                        format!("From {name}"),
                        req,
                        cx,
                    ));
                }
            }
        }
        actions
    }
    pub(super) fn thermal_card(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let info = &snapshot.data["cooling"];
        let mut view = card()
            .child(title("PLATFORM & COOLING   /   DRIVER READBACK"))
            .child(format!(
                "CPU {}   •   GPU {}   •   Owner: {}",
                rpm(&info["cpu_rpm"]),
                rpm(&info["gpu_rpm"]),
                info["owner"].as_str().unwrap_or("unknown")
            ))
            .child(format!("CPU   {}", points(&info["cpu"])))
            .child(format!("GPU   {}", points(&info["gpu"])))
            .when_some(info["journal"]["stage"].as_str(), |v, stage| {
                v.child(format!("Last transaction: {stage}"))
            })
            .when_some(info["error"].as_str(), |v, e| {
                v.child(div().text_color(rgb(GOLD)).child(e.to_owned()))
            });
        if snapshot.fresh()
            && let Ok(expected) = serde_json::from_value(info["factory_review"].clone())
        {
            return view.child("Legacy mount identity changed. Check other writers and compare the original factory tables before confirming.")
                .child(super::guarded("thermal-review","Revalidate factory state • no hardware writes",self,cx,move |s,c|s.send(Request::CoolingRevalidate{expected},c)));
        }
        if !snapshot.fresh() || info["writable"] != true {
            return view;
        }
        view = view
            .child(
                div()
                    .text_color(rgb(DIM))
                    .child("Preview profile and cooling only • No CPU, GPU or display tuning"),
            )
            .child(Self::thermal_actions(info, cx));
        if let Some(Request::CoolingApply {
            target,
            expected,
            source,
            workload,
        }) = &self.thermal_preview
        {
            view = view.child(format!(
                "Preview: {:?} on {}   •   {}",
                target.profile,
                source.as_str(),
                workload
                    .as_ref()
                    .map_or("manual draft", |(id, _)| id.as_str())
            ));
            if let Some(curves) = target.curves {
                view = view.child(editor(curves, cx));
            } else {
                view = view.child("Release both custom curves to firmware");
            }
            let valid = target.resolve(*expected).is_some();
            let buttons = row()
                .when(valid, |r| {
                    r.child(button(
                        "thermal-apply",
                        "Confirm & apply",
                        true,
                        cx,
                        |s, c| {
                            if let Some(req) = s.thermal_preview.take() {
                                s.send(req, c);
                            }
                        },
                    ))
                })
                .child(button("thermal-cancel", "Cancel", false, cx, |s, _| {
                    s.thermal_preview = None;
                }));
            view=view.when(!valid,|v|v.child(div().text_color(rgb(GOLD)).child("Increase temperatures strictly (20–90 °C); nondecreasing duty 1–100%, ≥50% from 75 °C, end at 100%."))).child(buttons);
        }
        view
    }
}

#[test]
fn edits_detach_shared_presets_and_keep_fans_independent() {
    use tuf_core::{
        cooling::{FanState, State},
        policy::PowerSource,
    };
    let fan = FanState {
        enabled: false,
        temp_c: [0; 8],
        pwm: [0; 8],
    };
    let profile = PlatformProfile::Balanced;
    let mut draft = Request::CoolingApply {
        target: Target {
            profile,
            curves: Some(CoolingPreset::default()),
        },
        expected: State {
            profile,
            cpu: fan,
            gpu: fan,
        },
        source: PowerSource::Ac,
        workload: Some(("gaming".into(), 1)),
    };
    edit(&mut draft, 1, 2, 1);
    edit(&mut draft, 1, 1, 1);
    let Request::CoolingApply {
        target, workload, ..
    } = draft
    else {
        panic!("wrong request");
    };
    let curves = target.curves.unwrap();
    assert!(workload.is_none());
    assert_eq!(curves.cpu.temp_c[1], 56);
    assert_eq!(curves.gpu.temp_c[1], 57);
    assert_eq!(curves.cpu.duty_percent[1], 14);
    assert_eq!(curves.gpu.duty_percent[1], 13);
}
