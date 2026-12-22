use super::{BG, DIM, MINT, button_view, card, col, row, title};
use gpui::{
    Application, ClipboardItem, Context, FocusHandle, KeyDownEvent, TitlebarOptions, Window,
    WindowOptions, div, prelude::*, px, rgb,
};
use std::ffi::OsString;
use tuf_core::policy::PowerSource;
use tuf_protocol::automation::{Simulator, text};

struct Preview {
    simulator: Simulator,
    focus: FocusHandle,
}

impl Preview {
    fn copy(&self, cx: &mut Context<Self>) {
        if let Some(report) = self.simulator.report() {
            cx.write_to_clipboard(ClipboardItem::new_string(report.to_string()));
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        match (key.modifiers.control, key.key.as_str()) {
            (true, "c") => self.copy(cx),
            (false, "escape") => window.remove_window(),
            (false, "p") => self.simulator.scenario.paused ^= true,
            _ => return,
        }
        cx.notify();
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scenario = &self.simulator.scenario;
        let mut controls = row().flex_wrap();
        for (source, label) in [
            (PowerSource::Ac, "AC"),
            (PowerSource::UsbC, "USB-C"),
            (PowerSource::Battery, "Battery"),
        ] {
            controls = controls.child(
                button_view(label, label, scenario.source == source).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.simulator.scenario.source = source;
                        cx.notify();
                    },
                )),
            );
        }
        let controls = controls
            .child(
                button_view("automatic", "Automatic", scenario.automatic).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.simulator.scenario.automatic ^= true;
                        cx.notify();
                    },
                )),
            )
            .child(
                button_view("pause", "Paused (P)", scenario.paused).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.simulator.scenario.paused ^= true;
                        cx.notify();
                    },
                )),
            )
            .child(
                button_view("copy", "Copy JSON", false)
                    .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
            );
        let report = self
            .simulator
            .report()
            .map_or_else(|| "Invalid scenario".into(), |v| text(&v));
        col()
            .id("automation")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(BG))
            .text_color(rgb(0xe9_ee_f4))
            .text_size(px(14.))
            .p_5()
            .gap_3()
            .child(title("AUTOMATION   /   OFFLINE SIMULATOR"))
            .child(
                div().text_color(rgb(DIM)).child(
                    "Compare independent scenarios. Changes here do not affect the controller.",
                ),
            )
            .child(controls)
            .child(
                card()
                    .flex_shrink_0()
                    .children(report.lines().enumerate().map(|(i, line)| {
                        div()
                            .when(i == 2, |v| v.text_color(rgb(MINT)).text_size(px(19.)))
                            .child(line.to_owned())
                    })),
            )
    }
}

fn inputs(args: &[OsString]) -> Option<(&std::path::Path, Option<&std::path::Path>)> {
    match args {
        [file] => Some((file.as_ref(), None)),
        [file, flag, store] if flag == "--policy" => Some((file.as_ref(), Some(store.as_ref()))),
        _ => None,
    }
}

pub(super) fn replay(args: &[OsString]) {
    let result = inputs(args)
        .ok_or_else(|| "expected --automation-replay FILE [--policy STORE]".to_owned())
        .and_then(|(file, store)| tuf_protocol::automation::Timeline::load(file, store));
    match result {
        Ok(report) => super::comparison::show(
            "AUTOMATION   /   OFFLINE REPLAY",
            "automation replay",
            report.lines,
        ),
        Err(e) => {
            eprintln!("Cannot replay: {e}");
            std::process::exit(2);
        }
    }
}

pub(super) fn open(args: &[OsString]) {
    let simulator = inputs(args).and_then(|(file, store)| Simulator::load(file, store));
    let Some(simulator) = simulator.filter(|s| s.report().is_some()) else {
        eprintln!(
            "Expected --automation-simulate FILE [--policy STORE] with a valid automation scenario"
        );
        std::process::exit(2);
    };
    Application::new().run(move |cx| {
        let options = WindowOptions {
            app_id: Some("tuf-control".into()),
            titlebar: Some(TitlebarOptions {
                title: Some("TUF Control · Offline automation".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        if let Err(e) = cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window);
                Preview { simulator, focus }
            })
        }) {
            eprintln!("Cannot open automation simulator: {e}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}

use super::{Panel, Request, button, status::Snapshot};
use gpui::Div;
use tuf_core::automation::Action;

fn change_button(
    label: &'static str,
    change: Action,
    cx: &mut Context<Panel>,
) -> impl IntoElement + use<> {
    button(format!("preview-{label}"), label, false, cx, move |s, c| {
        s.send(
            Request::AutomationPreview {
                change: change.clone(),
            },
            c,
        );
    })
}

impl Panel {
    fn sample_apps(&mut self, stable: bool, cx: &mut Context<Self>) {
        self.application_sample = None;
        self.application_check = Some(cx.spawn(async move |this, cx| {
            if stable {
                gpui::Timer::after(std::time::Duration::from_secs(3)).await;
            }
            let result =
                blocking::unblock(move || tuf_protocol::session::explain_apps(stable)).await;
            let _ = this.update(cx, |s, cx| {
                s.application_check = None;
                s.application_sample = Some(result.map_err(|e| e.to_string()));
                cx.notify();
            });
        }));
    }

    fn watch_apps(&mut self, cx: &mut Context<Self>) {
        self.application_sample = None;
        self.application_check = Some(cx.spawn(async move |this, cx| {
            let mut session = blocking::unblock(tuf_protocol::session::AppWatch::open).await;
            loop {
                let (next, result) = blocking::unblock(move || {
                    let mut watch = session;
                    let report = match &mut watch {
                        Ok(stream) => stream.sample().map_err(|e| e.to_string()),
                        Err(e) => Err(e.to_string()),
                    };
                    (watch, report)
                })
                .await;
                session = next;
                let stopped = result.is_err();
                let updated = this.update(cx, |panel, cx| {
                    panel.application_sample = Some(result);
                    if stopped {
                        panel.application_check = None;
                    }
                    cx.notify();
                });
                if stopped || updated.is_err() {
                    break;
                }
            }
        }));
    }

    fn manual_restore(&self, info: &serde_json::Value, cx: &mut Context<Self>) -> Div {
        let Some(expected) = tuf_protocol::automation::workload_restore(info) else {
            return col();
        };
        let id = format!("restore-{}", expected.id);
        let armed = self.confirm.as_ref() == Some(&id);
        let mut view = col().child(format!(
            "Before {} · Restore {:?} profile",
            expected.workload, expected.restore.profile
        ));
        if expected.restore.cpu.enabled {
            for (name, fan) in [("CPU", expected.restore.cpu), ("GPU", expected.restore.gpu)] {
                view = view.child(format!(
                    "{name} °C {:?} · raw PWM {:?}",
                    fan.temp_c, fan.pwm
                ));
            }
        } else {
            view = view.child("Factory cooling · Both custom curves disabled");
        }
        view.child(button(
            "restore-workload",
            if armed {
                "Confirm hardware restore"
            } else {
                "Restore previous profile and fans"
            },
            armed,
            cx,
            move |panel, cx| {
                if armed {
                    panel.send(
                        Request::WorkloadRestore {
                            expected: expected.clone(),
                        },
                        cx,
                    );
                } else {
                    panel.confirm = Some(id.clone());
                    panel.msg = "Save work first · Platform and both fans only".into();
                }
            },
        ))
    }

    fn manual_activation(&self, info: &serde_json::Value, cx: &mut Context<Self>) -> Div {
        let mut view = col();
        let Some(expected) = tuf_protocol::automation::manual_activation(info) else {
            return view;
        };
        if expected.workload != self.preview_workload {
            return view;
        }
        let id = format!("apply-once-{expected:?}");
        let armed = self.confirm.as_ref() == Some(&id);
        if let Some(curves) = expected.target.curves {
            for (name, fan) in [("CPU", curves.cpu), ("GPU", curves.gpu)] {
                view = view.child(format!(
                    "{name} °C {:?} · duty % {:?}",
                    fan.temp_c, fan.duty_percent
                ));
            }
        }
        let label = if armed {
            "Confirm hardware change"
        } else {
            "Apply selection once"
        };
        view.child("Platform and fans only · Settings remain after preview ends")
            .child(button(
                "manual-activation",
                label,
                armed,
                cx,
                move |s, c| {
                    if armed {
                        s.send(
                            Request::WorkloadActivate {
                                expected: expected.clone(),
                            },
                            c,
                        );
                    } else {
                        s.confirm = Some(id.clone());
                        s.msg = "Save work first · No automatic restore".into();
                    }
                },
            ))
    }

    fn window_controls(&self, cx: &mut Context<Self>) -> Div {
        let mut view = if self.application_check.is_some() {
            col().child(button(
                "cancel-apps",
                "Stop window check",
                false,
                cx,
                |s, _| {
                    s.application_check = None;
                    s.application_sample = None;
                },
            ))
        } else {
            col()
                .child(button(
                    "sample-apps",
                    "Check Niri windows once",
                    false,
                    cx,
                    |s, c| s.sample_apps(false, c),
                ))
                .child(button(
                    "sample-stable-apps",
                    "Check twice after 3 s · Switch focus now",
                    false,
                    cx,
                    |s, c| s.sample_apps(true, c),
                ))
                .child(button(
                    "watch-apps",
                    "Watch Niri windows · Preview only",
                    false,
                    cx,
                    Self::watch_apps,
                ))
        };
        if self.application_check.is_some() && self.application_sample.is_none() {
            return view.child("Checking configured windows…");
        }
        if let Some(Err(error)) = &self.application_sample {
            return view.child(format!("Application preview unavailable: {error}"));
        }
        if let Some(Ok(sample)) = &self.application_sample {
            if sample["application_watch"] != true {
                view = view.child(title("LAST WINDOW SAMPLE   /   NOT LIVE"));
            }
            for line in sample["lines"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
            {
                view = view.child(line.to_owned());
            }
        }
        view
    }

    pub(super) fn automation_card(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let info = &snapshot.data["automation"];
        let mut view = card().child(title("QUICK SETTINGS   /   AUTOMATION PREVIEW"));
        if !snapshot.fresh() {
            return view.child("Waiting for a fresh sample");
        }
        if let Some(error) = info["error"].as_str() {
            return view.child(error.to_owned());
        }
        if info["preview_only"] != true {
            return view.child("Preview unavailable");
        }
        for line in info["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
        {
            view = view.child(line.to_owned());
        }
        if info["application_rules"] == true {
            view = view.child(self.window_controls(cx));
        }
        if snapshot.data["mode"] != "managed" {
            return view;
        }
        let mut controls = row().flex_wrap();
        for id in info["workloads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
        {
            let workload = id.to_owned();
            controls = controls.child(button(
                format!("preview-workload-{id}"),
                workload.clone(),
                self.preview_workload == id,
                cx,
                move |s, _| s.preview_workload.clone_from(&workload),
            ));
        }
        let mut actions = row().flex_wrap().child(if info["paused"] == true {
            change_button("Resume rules", Action::Resume {}, cx)
        } else {
            change_button("Pause rules", Action::Pause {}, cx)
        });
        if !info["manual_lifetime"].is_null() {
            actions = actions.child(change_button("Release override", Action::Release {}, cx));
        }
        if info["workloads"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|id| id == &self.preview_workload))
        {
            let workload = self.preview_workload.clone();
            actions = actions
                .child(change_button(
                    "Until source change",
                    Action::Select {
                        workload: workload.clone(),
                    },
                    cx,
                ))
                .child(change_button(
                    "30 minutes",
                    Action::Timed {
                        workload: workload.clone(),
                        minutes: 30,
                    },
                    cx,
                ))
                .child(change_button("Pin", Action::Pin { workload }, cx));
        }
        view.child(self.manual_restore(info, cx))
            .child(self.manual_activation(info, cx))
            .child("Choose a workload and duration. Preview is shared until controller restart.")
            .child(controls)
            .child(actions)
    }
}
