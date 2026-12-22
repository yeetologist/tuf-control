use super::{Panel, Request, button, button_view, card, row, status::Snapshot, title};
use gpui::{Context, Div, prelude::*};
use tuf_core::powerd::Preview;
use tuf_protocol::BootInstant;

fn revert_button(
    id: &str,
    seconds: &serde_json::Value,
    cx: &mut Context<Panel>,
) -> gpui::Stateful<Div> {
    let id = id.to_owned();
    let label = format!("Revert now · {seconds} s remaining at last sample");
    button_view("powerd-revert", label, true).on_click(cx.listener(move |p, _, _, c| {
        p.send(Request::PowerdRevert { id: id.clone() }, c);
        c.notify();
    }))
}

impl Panel {
    fn trial_preview(&mut self, req: Request, cx: &mut Context<Self>) {
        let session = matches!(req, Request::PowerdSessionPreview {});
        if self.busy || !self.controller.permits(&req) {
            return;
        }
        self.render.preview = None;
        self.powerd_preview = None;
        self.busy = true;
        self.msg = "Checking Dynamic Boost prerequisites…".into();
        let requested = BootInstant::now();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let data = tuf_protocol::call(req)?;
                    serde_json::from_value::<Preview>(data["preview"].clone())
                        .map_err(std::io::Error::other)
                })
                .await;
            let _ = this.update(cx, |p, cx| {
                p.busy = false;
                match result {
                    Ok(preview) => {
                        p.powerd_preview = Some((requested, preview, session));
                        p.msg.clear();
                    }
                    Err(e) => p.msg = format!("Dynamic Boost unavailable: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn powerd_card(&self, s: &Snapshot, cx: &mut Context<Self>) -> Div {
        let info = &s.data["powerd"];
        let j = &info["journal"];
        let mut view=card().flex_shrink_0().child(title("DYNAMIC BOOST   /   EXPERIMENTAL"))
            .child("NVIDIA service only · AC · Balanced · Factory fans · Dedicated graphics · Trial buttons below do not launch workloads");
        if let Some(e) = info["error"].as_str() {
            return view.child(e.to_owned());
        }
        if let Some(stage) = j["stage"].as_str() {
            let watts = |phase: &str| {
                j[phase]["enforced_limit_mw"]
                    .as_f64()
                    .map_or_else(|| "—".into(), |n| format!("{:.2} W", n / 1000.))
            };
            view = view
                .child(format!(
                    "{}: {stage} · Ceiling before {} / sampled {} / after {}",
                    if j["session"] == true {
                        "Boost session"
                    } else {
                        "Last trial"
                    },
                    watts("before"),
                    watts("observed"),
                    watts("after")
                ))
                .when_some(j["reason"].as_str(), |v, why| v.child(why.to_owned()));
            if stage == "running"
                && let Some(id) = j["id"].as_str()
            {
                return view.child(revert_button(id, &j["remaining_seconds"], cx));
            }
            if stage != "restored" {
                return view.child("Restoration not verified · Further trials blocked");
            }
        }
        if let Some(reason) = info["start_blocker"].as_str() {
            return view.child(format!("New trials blocked: {reason}"));
        }
        if info["manual_only"] == true {
            view = view.child("Supervised session · One manual trial only");
        }
        if !s.fresh() {
            return view;
        }
        let mut actions = row().flex_wrap().child(button(
            "powerd-preview",
            "Preview trial",
            false,
            cx,
            |p, c| p.trial_preview(Request::PowerdPreview { workload: None }, c),
        ));
        if info["session_enabled"] == true {
            actions = actions.child(button(
                "powerd-session",
                "Preview 1 h session",
                false,
                cx,
                |p, c| p.trial_preview(Request::PowerdSessionPreview {}, c),
            ));
        }
        for id in info["workloads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
        {
            let name = id.to_owned();
            actions = actions.child(button(
                format!("powerd-work-{id}"),
                format!("Preview {id}"),
                false,
                cx,
                move |p, c| {
                    p.trial_preview(
                        Request::PowerdPreview {
                            workload: Some(name.clone()),
                        },
                        c,
                    );
                },
            ));
        }
        view = view.child(actions);
        self.confirm_boost(view, cx)
    }
    fn confirm_boost(&self, mut view: Div, cx: &mut Context<Self>) -> Div {
        if let Some((at, preview, session)) = &self.powerd_preview
            && at.elapsed().as_secs() < 15
        {
            let label = preview
                .workload
                .as_ref()
                .map_or("Manual", |(id, _)| id.as_str());
            view=view.child(format!("{label} · {} · Starts powerd and probes NVML · May raise GPU power · Automatic revert",preview.address));
            let expected = preview.clone();
            let session = *session;
            if session {
                view = view.child("Stays active after closing this window. Stop with Revert now. Ends on AC loss, sleep or failure.");
            }
            view = view.child(button(
                "powerd-start",
                if session {
                    "Confirm up to 1 h of Dynamic Boost"
                } else {
                    "Confirm 15 s trial"
                },
                true,
                cx,
                move |p, c| {
                    if p.powerd_preview.take().is_some_and(|(time, v, selected)| {
                        time.elapsed().as_secs() < 15 && v == expected && selected == session
                    }) {
                        let expected = Box::new(expected.clone());
                        p.send(
                            if session {
                                Request::PowerdSessionStart { expected }
                            } else {
                                Request::PowerdStart { expected }
                            },
                            c,
                        );
                    }
                },
            ));
        }
        view
    }
}
