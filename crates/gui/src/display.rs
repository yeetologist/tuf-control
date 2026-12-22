use super::{Controller, GOLD, Panel, button, card, row, status::Snapshot, title};
use gpui::{Div, div, prelude::*, rgb};
use serde_json::Value;
use tuf_core::display::{Change, Desktop, Preview};
use tuf_protocol::session::{Request, preview};

fn describe(d: &Desktop) -> String {
    let Some(panel) = d.panel() else {
        return "No unique active built-in panel with a standard mode".into();
    };
    let Some(mode) = panel.current() else {
        return "Current display mode unavailable".into();
    };
    let vrr = match (panel.vrr_supported, panel.vrr_enabled) {
        (false, _) => "unsupported",
        (_, true) => "active",
        _ => "inactive",
    };
    format!(
        "{} · {} {} · {} × {} @ {} Hz · VRR {vrr}",
        panel.name,
        panel.make,
        panel.model,
        mode.width,
        mode.height,
        mode.hz()
    )
}
fn choices(info: &Value, desktop: &Desktop, cx: &mut Context<Panel>) -> Div {
    let mut actions = row().flex_wrap();
    let Some(panel) = desktop.panel() else {
        return actions;
    };
    let mut changes = panel
        .rates()
        .into_iter()
        .map(|rate| {
            (
                format!("{}.{:03} Hz", rate / 1000, rate % 1000),
                Change::Refresh(rate),
            )
        })
        .collect::<Vec<_>>();
    if panel.vrr_supported {
        changes.push((
            if panel.vrr_enabled {
                "Disable VRR"
            } else {
                "Enable VRR"
            }
            .into(),
            Change::Vrr(!panel.vrr_enabled),
        ));
    }
    if let Some(workloads) = info["policy"]["workloads"].as_object() {
        for id in workloads.keys() {
            changes.push((format!("Display: {id}"), Change::Workload(id.clone())));
        }
    }
    for (idx, (label, change)) in changes.into_iter().enumerate() {
        if let Ok(p) = preview(info, change)
            && p.target().is_some_and(|d| d != *desktop)
        {
            actions = actions.child(button(
                format!("display-{idx}"),
                label,
                false,
                cx,
                move |s, _| {
                    s.display_preview = Some(p.clone());
                },
            ));
        }
    }
    actions
}
fn eligible(info: &Value, p: &Preview) -> bool {
    preview(info, p.change.clone()).is_ok_and(|fresh| fresh == *p)
}
impl Panel {
    fn session(&mut self, req: Request, cx: &mut Context<Self>) {
        let Controller::Central(s) = &self.controller else {
            return;
        };
        let info = &s.data["display"];
        let permitted = match &req {
            Request::Apply { preview: p } => {
                s.fresh()
                    && s.data["mode"] == "managed"
                    && s.data["supported"] == true
                    && eligible(info, p)
            }
            Request::Keep { id } | Request::Revert { id } => {
                info["pending"]["id"].as_str() == Some(id.as_str())
            }
            Request::Status
            | Request::ExplainApps {}
            | Request::ExplainStableApps {}
            | Request::WatchApps {} => false,
        };
        if !self.busy && permitted {
            self.display_preview = None;
            self.work(
                Some(move || {
                    let v = tuf_protocol::session::call(&req).map_err(|e| e.to_string())?;
                    let message = if v["restored"] == true {
                        "Previous panel state verified"
                    } else if v["kept"] == true {
                        "Kept for this Niri session"
                    } else if v["changed"] == false {
                        "Panel already matches"
                    } else {
                        "Trial active · Keep or wait for rollback"
                    };
                    Ok((message.to_owned(), None))
                }),
                cx,
            );
        }
    }
    pub(super) fn display_card(&self, s: &Snapshot, cx: &mut Context<Self>) -> Div {
        let info = &s.data["display"];
        let mut view = card().child(title("DISPLAY   /   NIRI"));
        for key in ["error", "policy_error"] {
            if let Some(e) = info[key].as_str() {
                view = view.child(div().text_color(rgb(GOLD)).child(e.to_owned()));
            }
        }
        let Ok(desktop) = serde_json::from_value::<Desktop>(info["desktop"].clone()) else {
            return view;
        };
        view = view.child(describe(&desktop));
        for o in desktop
            .outputs
            .values()
            .filter(|o| Some(o.name.as_str()) != info["panel"].as_str())
        {
            let mode = o.current().map_or_else(
                || "inactive or unavailable".into(),
                |m| format!("{} × {} @ {} Hz", m.width, m.height, m.hz()),
            );
            view = view.child(format!("{} · {mode}", o.name));
        }
        if let Some(id) = info["pending"]["id"].as_str() {
            let keep = id.to_owned();
            let revert = keep.clone();
            let seconds = info["pending"]["remaining_ms"]
                .as_u64()
                .unwrap_or_default()
                .div_ceil(1000);
            let mut actions = row().child(format!("Rollback in ~{seconds}s"));
            if info["pending"]["matches"] == true
                && info["error"].is_null()
                && info["policy_error"].is_null()
            {
                actions = actions.child(button("display-keep", "Keep", true, cx, move |s, c| {
                    s.session(Request::Keep { id: keep.clone() }, c);
                }));
            }
            return view.child(actions.child(button(
                "display-revert",
                "Revert now",
                false,
                cx,
                move |s, c| s.session(Request::Revert { id: revert.clone() }, c),
            )));
        }
        if info["writable"] != true || !s.fresh() {
            return view;
        }
        view = view.child(choices(info, &desktop, cx));
        if let Some(p) = &self.display_preview
            && eligible(info, p)
            && let Some(target) = p.target()
        {
            let preview = Box::new(p.clone());
            view = view
                .child(format!("Preview · {}", describe(&target)))
                .child("Internal panel only · May flicker · VRR changes replace on-demand behavior")
                .child(
                    row()
                        .child(button(
                            "display-try",
                            "Try for 15 seconds",
                            true,
                            cx,
                            move |s, c| {
                                s.session(
                                    Request::Apply {
                                        preview: preview.clone(),
                                    },
                                    c,
                                );
                            },
                        ))
                        .child(button("display-cancel", "Cancel", false, cx, |s, _| {
                            s.display_preview = None;
                        })),
                );
        }
        view
    }
}
