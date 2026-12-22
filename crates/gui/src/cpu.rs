use super::{GOLD, Panel, Request, button, card, guarded, row, status::Snapshot, title};
use gpui::{Div, div, prelude::*, rgb};
use serde_json::Value;
use tuf_core::cpu::Preview;
use tuf_protocol::cpu_preview;

fn summary(p: &Preview) -> String {
    let t = p.settings;
    format!(
        "{} · AC · {:?} · STAPM / slow / fast: {} / {} / {} W · {} °C · Boost {} · EPP {:?} · CO {} steps",
        p.id,
        p.cooling.profile,
        t.sustained_power_w,
        t.slow_ppt_w,
        t.fast_ppt_w,
        t.temperature_limit_c,
        t.boost,
        t.epp,
        t.curve_optimizer_steps
    )
}
fn policies(info: &Value) -> String {
    let Some(policies) = info["frequency"]["policies"].as_array() else {
        return "Frequency policies unavailable".into();
    };
    let mut counts = std::collections::BTreeMap::new();
    for p in policies {
        let label = format!(
            "{} / {} / boost {}",
            p["governor"].as_str().unwrap_or("?"),
            p["epp"].as_str().unwrap_or("?"),
            p["boost"]
        );
        *counts.entry(label).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|(name, n)| format!("{n} × {name}"))
        .collect::<Vec<_>>()
        .join(" · ")
}
impl Panel {
    fn cpu_actions(&self, info: &Value, cx: &mut Context<Self>) -> Div {
        let mut actions = row()
            .flex_wrap()
            .child(button(
                "bench-sensors",
                "Check benchmark sensors",
                false,
                cx,
                |s, c| s.send(Request::BenchmarkSensors {}, c),
            ))
            .child(button(
                "bench-window",
                "Check CPU conditions · 1 s",
                false,
                cx,
                |s, c| s.send(Request::BenchmarkWindow {}, c),
            ));
        if info["can_probe"] == true {
            actions = actions.child(guarded(
                "cpu-probe",
                "Probe SMU limits",
                self,
                cx,
                |s, c| s.send(Request::CpuProbe, c),
            ));
        }
        if let Ok(restore) = tuf_protocol::cpu_restore(info) {
            if let Request::CpuRestore { expected } = &restore
                && info["can_retain_snapshot"] == true
            {
                let snapshot = expected.clone();
                actions = actions.child(guarded(
                    "cpu-reduce-keep",
                    "Boost off · CO 0 · Lock CO · Keep snapshot",
                    self,
                    cx,
                    move |s, c| {
                        s.send(
                            Request::CpuReduceKeep {
                                expected: snapshot.clone(),
                            },
                            c,
                        );
                    },
                ));
            }
            actions = actions.child(guarded(
                "cpu-restore",
                "Restore CPU snapshot · CO 0",
                self,
                cx,
                move |s, c| {
                    s.send(restore.clone(), c);
                },
            ));
        }
        if info["can_reduce"] == true {
            actions = actions.child(guarded(
                "cpu-reduce",
                "Boost off · CO 0 · Lock CO · Drop restore option",
                self,
                cx,
                |s, c| s.send(Request::CpuReduce, c),
            ));
        }
        if let Some(previews) = info["previews"].as_object() {
            for id in previews.keys() {
                if let Ok(p) = cpu_preview(info, id) {
                    actions = actions.child(button(
                        format!("cpu-{id}"),
                        format!("Preview {id}"),
                        false,
                        cx,
                        move |s, _| {
                            s.cpu_preview = Some(p.clone());
                        },
                    ));
                }
            }
        }
        actions
    }
    pub(super) fn cpu_card(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let info = &snapshot.data["cpu"];
        let mut view = card()
            .child(title("CPU   /   AMD P-STATE"))
            .child(policies(info))
            .when_some(info["error"].as_str(), |v, e| {
                v.child(div().text_color(rgb(GOLD)).child(e.to_owned()))
            })
            .when_some(info["journal"]["stage"].as_str(), |v, stage| {
                v.child(format!(
                    "Last CPU transaction: {stage} · CO has no voltage readback"
                ))
            });
        if !snapshot.fresh() || info["backend_enabled"] != true {
            return view;
        }
        view = view
            .child("CPU only • Requires matching AC profile and cooling • No automatic restore")
            .when(info["journal"]["stage"]=="reduced_with_snapshot",|v| {
                v.child("Demand reduced only · CO locked · Restore may raise limits and re-enable boost")
            })
            .when(info["restore"].is_object(), |v| {
                v.child(format!(
                    "Restore: {} · {}",
                    info["restore"]["limits"],
                    policies(&info["restore"])
                ))
            })
            .child(self.cpu_actions(info, cx));
        if let Some(p) = &self.cpu_preview
            && cpu_preview(info, &p.id).is_ok_and(|fresh| fresh == *p)
        {
            let preview = p.clone();
            let negative = p.settings.curve_optimizer_steps < 0;
            let confirm = button(
                "apply-cpu",
                "Confirm CPU settings",
                true,
                cx,
                move |s, c| {
                    if negative {
                        s.confirm = Some("cpu-negative".into());
                    } else {
                        s.cpu_preview = None;
                        s.send(
                            Request::CpuApply {
                                preview: preview.clone(),
                                confirm_co: false,
                            },
                            c,
                        );
                    }
                },
            );
            let cancel = button("discard-cpu", "Cancel", false, cx, |s, _| {
                s.cpu_preview = None;
            });
            view=view.child(summary(p))
                .child("Applies boost, EPP and limits; requests CO zero first. CO acknowledgement is not voltage verification.")
                .child(row().child(confirm).child(cancel));
            if negative && self.confirm.as_deref() == Some("cpu-negative") {
                let preview = p.clone();
                view = view.child(button(
                    "cpu-allow-negative",
                    "Confirm experimental undervolt • risk of instability",
                    false,
                    cx,
                    move |s, c| {
                        s.cpu_preview = None;
                        s.send(
                            Request::CpuApply {
                                preview: preview.clone(),
                                confirm_co: true,
                            },
                            c,
                        );
                    },
                ));
            }
        }
        view
    }
}

#[test]
fn cpu_observations_distinguish_missing_and_mixed_policies() {
    assert_eq!(policies(&Value::Null), "Frequency policies unavailable");
    let info = serde_json::json!({"frequency":{"policies":[{"governor":"powersave","epp":"power","boost":false},{"governor":"powersave","epp":"balance_power","boost":false}]}});
    let text = policies(&info);
    assert!(text.contains("powersave / power / boost false"));
    assert!(text.contains("powersave / balance_power / boost false"));
}
