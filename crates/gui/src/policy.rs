mod admin;
mod editor;
mod state;
#[cfg(test)]
mod tests;

pub(super) use state::State;

use super::{
    Controller, DIM, GOLD, MINT, Panel, Request, button, card, col, row, status::Snapshot, title,
};
use gpui::{Context, Div, div, prelude::*, rgb};
use serde_json::Value;
use tuf_core::policy::Domain;

fn fetch_policy_bundle() -> Result<(Value, Value), String> {
    let status = tuf_protocol::call(Request::PolicyStatus).map_err(|e| e.to_string())?;
    let history = tuf_protocol::call(Request::PolicyHistory).map_err(|e| e.to_string())?;
    Ok((status, history))
}

fn write_and_reload(req: Request) -> Result<(Value, Value, Value), String> {
    let receipt = tuf_protocol::call(req).map_err(|e| e.to_string())?;
    let (status, history) = fetch_policy_bundle()?;
    Ok((receipt, status, history))
}

impl Panel {
    pub(super) fn load_policy(&mut self, preserve_draft: bool, cx: &mut Context<Self>) {
        if self.busy || !self.controller.permits(&Request::PolicyStatus) {
            return;
        }
        self.busy = true;
        self.policy.set_notice("Loading v2 policy…");
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { fetch_policy_bundle() })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok((status, history)) => {
                        if let Err(e) = panel.policy.apply_status(&status, preserve_draft) {
                            panel.policy.notice = e;
                        } else if let Err(e) = panel.policy.apply_history(&history) {
                            panel.policy.notice = e;
                        } else {
                            panel
                                .policy
                                .set_notice("Policy loaded · No hardware changes");
                        }
                    }
                    Err(e) => panel.policy.notice = format!("Policy unavailable: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn policy_plan(&mut self, use_draft: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let req = match self.policy.plan_request(use_draft) {
            Ok(req) => req,
            Err(e) => {
                self.policy.notice = e;
                return;
            }
        };
        if !self.controller.permits(&req) {
            self.policy
                .set_notice("Policy planning is unavailable in this controller state");
            return;
        }
        self.busy = true;
        self.policy.set_notice("Planning workload (read-only)…");
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { tuf_protocol::call(req).map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(value) => match panel.policy.apply_plan(&value, use_draft) {
                        Ok(()) => {
                            panel.policy.set_notice(
                                "Plan updated · Dry-run preview only, nothing saved or applied",
                            );
                        }
                        Err(e) => panel.policy.notice = e,
                    },
                    Err(e) => panel.policy.notice = format!("Plan failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn policy_write(&mut self, req: Request, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if !self.controller.permits(&req) {
            self.policy.set_notice(
                "Write refused: requires fresh Managed mode and a valid policy payload",
            );
            return;
        }
        self.busy = true;
        self.confirm = None;
        self.policy
            .set_notice("Saving policy (no hardware writes)…");
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { write_and_reload(req) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok((receipt, status, history)) => {
                        let msg = state::format_write_receipt(&receipt);
                        let _ = panel.policy.apply_status(&status, false);
                        let _ = panel.policy.apply_history(&history);
                        panel.policy.import_candidate = None;
                        panel.policy.migrate_candidate = None;
                        panel.policy.notice = msg;
                        panel.send(Request::Status, cx);
                    }
                    Err(e) => {
                        if e.contains("stale policy revision") {
                            panel.policy.stale_conflict = Some(e.clone());
                        }
                        panel.policy.notice = format!("Policy write refused: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn policy_save(&mut self, cx: &mut Context<Self>) {
        let Controller::Central(snapshot) = &self.controller else {
            return;
        };
        let writable =
            snapshot.fresh() && snapshot.data["mode"] == "managed" && self.policy.writable;
        match self.policy.save_request(
            writable,
            &snapshot.data,
            Some("Saved from TUF Control GUI".to_owned()),
        ) {
            Ok(req) => self.policy_write(req, cx),
            Err(e) => self.policy.notice = e,
        }
    }

    fn policy_restore(&mut self, revision: u64, cx: &mut Context<Self>) {
        let Controller::Central(snapshot) = &self.controller else {
            return;
        };
        let writable =
            snapshot.fresh() && snapshot.data["mode"] == "managed" && self.policy.writable;
        match self.policy.restore_request(writable, revision) {
            Ok(req) => self.policy_write(req, cx),
            Err(e) => self.policy.notice = e,
        }
    }

    fn policy_preset_users(&mut self, domain: Domain, id: String, cx: &mut Context<Self>) {
        let req = Request::PolicyPresetUsers { domain, id };
        if self.busy || !self.controller.permits(&req) {
            return;
        }
        self.busy = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { tuf_protocol::call(req).map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(v) => {
                        if let Err(e) = panel.policy.apply_preset_users(&v) {
                            panel.policy.notice = e;
                        }
                    }
                    Err(e) => panel.policy.notice = format!("Preset inspection failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn policy_export(&mut self, cx: &mut Context<Self>) {
        let id = self.policy.selected.clone();
        let req = Request::PolicyExport { id: id.clone() };
        if self.busy || id.is_empty() || !self.controller.permits(&req) {
            return;
        }
        self.busy = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { tuf_protocol::call(req).map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(v) => match panel.policy.apply_export(id.clone(), &v) {
                        Ok(()) => {
                            panel.policy.notice = format!(
                                "Exported workload '{id}' · Use Copy to place JSON on clipboard"
                            );
                        }
                        Err(e) => panel.policy.notice = e,
                    },
                    Err(e) => panel.policy.notice = format!("Export failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn policy_stage_import(&mut self, cx: &mut Context<Self>) {
        let Some(raw) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.policy
                .set_notice("Clipboard does not contain text JSON");
            return;
        };
        match self.policy.stage_import_json(&raw) {
            Ok(count) => {
                self.policy.notice = format!(
                    "Staged v2 policy ({count} workloads) · Review warnings before importing"
                );
            }
            Err(e) => self.policy.notice = e,
        }
    }

    fn policy_apply_import(&mut self, cx: &mut Context<Self>) {
        let Controller::Central(snapshot) = &self.controller else {
            return;
        };
        let writable =
            snapshot.fresh() && snapshot.data["mode"] == "managed" && self.policy.writable;
        match self.policy.import_request(writable) {
            Ok(req) => self.policy_write(req, cx),
            Err(e) => self.policy.notice = e,
        }
    }

    fn policy_migrate_dry_run(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(raw) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.policy
                .set_notice("Clipboard does not contain legacy v1 JSON");
            return;
        };
        let legacy = match State::parse_legacy_json(&raw) {
            Ok(cfg) => cfg,
            Err(e) => {
                self.policy.notice = e;
                return;
            }
        };
        let req = Request::PolicyMigrate {
            legacy: legacy.clone(),
            apply: false,
        };
        if !self.controller.permits(&req) {
            self.policy
                .set_notice("Dry-run migration is unavailable in this controller state");
            return;
        }
        self.busy = true;
        self.policy
            .set_notice("Running dry-run v1 migration (read-only)…");
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { tuf_protocol::call(req).map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(v) => match panel.policy.apply_migrate_dry_run(legacy, &v) {
                        Ok(()) => {
                            panel.policy.set_notice(
                                "Dry-run migration succeeded · Nothing saved or applied",
                            );
                        }
                        Err(e) => panel.policy.notice = e,
                    },
                    Err(e) => panel.policy.notice = format!("Dry-run migration failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn policy_migrate_apply(&mut self, cx: &mut Context<Self>) {
        let Controller::Central(snapshot) = &self.controller else {
            return;
        };
        let writable =
            snapshot.fresh() && snapshot.data["mode"] == "managed" && self.policy.writable;
        match self.policy.migrate_apply_request(writable) {
            Ok(req) => self.policy_write(req, cx),
            Err(e) => self.policy.notice = e,
        }
    }

    pub(super) fn policy_view(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let writable =
            snapshot.fresh() && snapshot.data["mode"] == "managed" && self.policy.writable;
        let summary = if let Some(store) = &self.policy.loaded {
            let persisted = if self.policy.persisted {
                "saved"
            } else {
                "templates (not saved yet)"
            };
            let access = if writable {
                "Managed (writable)"
            } else {
                "Read-only"
            };
            format!(
                "Policy v{} · Revision {} ({persisted}) · Workloads: {} · History: {} · {access}",
                store.version,
                store.revision,
                store.workloads.len(),
                self.policy.history_count
            )
        } else {
            "Policy not loaded yet · Click Load policy to inspect the v2 store.".to_owned()
        };
        let mut header_card = card()
            .flex_shrink_0()
            .child(title("CENTRAL POLICY ADMINISTRATION   /   V2"))
            .child(summary)
            .child(div().text_color(rgb(DIM)).child(
                "Saves policy intent only. Never writes hardware directly or alters activation rules.",
            ))
            .child(
                row()
                    .flex_wrap()
                    .child(button("pol-reload", "Reload policy", false, cx, |s, c| {
                        s.load_policy(false, c);
                    }))
                    .when(self.policy.is_dirty(), |r| {
                        r.child(div().text_color(rgb(MINT)).child("Unsaved draft changes"))
                    }),
            );
        if !self.policy.notice.is_empty() {
            header_card = header_card.child(
                div()
                    .text_color(rgb(GOLD))
                    .child(self.policy.notice.clone()),
            );
        }
        col()
            .gap_3()
            .flex_shrink_0()
            .child(header_card)
            .child(self.policy_workload_card(cx))
            .child(self.policy_defaults_card(writable, cx))
            .child(self.policy_plan_card(snapshot, cx))
            .child(self.policy_history_card(snapshot, cx))
            .child(self.policy_transfer_card(snapshot, cx))
    }
}
