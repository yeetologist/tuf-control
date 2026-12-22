use super::super::{
    DIM, GOLD, MINT, Panel, button, card, col, guarded, row, status::Snapshot, title,
};
use super::state::format_plan;
use gpui::{ClipboardItem, Context, Div, div, prelude::*, rgb};
use tuf_core::policy::PowerSource;

fn source_buttons(selected: Option<PowerSource>, cx: &mut Context<Panel>) -> Div {
    let mut bar = row().flex_wrap();
    for (src, label) in [
        (None, "Detected source"),
        (Some(PowerSource::Ac), "AC"),
        (Some(PowerSource::UsbC), "USB-C"),
        (Some(PowerSource::Battery), "Battery"),
    ] {
        let id = src.map_or("detected", PowerSource::as_str);
        bar = bar.child(button(
            format!("pol-src-{id}"),
            label,
            selected == src,
            cx,
            move |s, _| {
                s.policy.preview_source = src;
                s.policy.plan = None;
            },
        ));
    }
    bar
}

impl Panel {
    pub(super) fn policy_plan_card(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let writable =
            snapshot.fresh() && snapshot.data["mode"] == "managed" && self.policy.writable;
        let stale = self.policy.is_stale(&snapshot.data);
        let validation = self.policy.validation_error();
        let dirty = self.policy.is_dirty();
        let mut actions = row()
            .flex_wrap()
            .child(button(
                "pol-plan-draft",
                "Preview draft plan",
                false,
                cx,
                |s, c| {
                    s.policy_plan(true, c);
                },
            ))
            .child(button(
                "pol-plan-saved",
                "Preview saved plan",
                false,
                cx,
                |s, c| {
                    s.policy_plan(false, c);
                },
            ));
        if dirty {
            actions = actions.child(button("pol-discard", "Discard draft", false, cx, |s, _| {
                s.policy.discard_draft();
                s.policy.set_notice("Draft reset to loaded policy revision");
            }));
        }
        if writable && !stale && validation.is_none() && self.policy.draft.is_some() {
            actions = actions.child(guarded(
                "pol-save",
                "Save policy draft",
                self,
                cx,
                Self::policy_save,
            ));
        }
        let mut view = card()
            .flex_shrink_0()
            .child(title("PLAN PREVIEW & PERSISTENCE   /   NO HARDWARE WRITES"))
            .child(source_buttons(self.policy.preview_source, cx))
            .child(actions);
        if let Some(err) = validation {
            view = view.child(
                div()
                    .text_color(rgb(GOLD))
                    .child(format!("Draft invalid: {err}")),
            );
        }
        if stale {
            view = view.child(div().text_color(rgb(GOLD)).child(
                "Stale revision detected: reload policy before saving to avoid overwriting newer changes.",
            ));
        }
        if !writable {
            view = view.child(div().text_color(rgb(DIM)).child(
                "Read-only mode: inspection and dry-run previews are available; persistence requires Managed mode.",
            ));
        }
        if let Some(preview) = &self.policy.plan {
            let mut plan_box = col();
            for (i, line) in format_plan(preview).into_iter().enumerate() {
                plan_box =
                    plan_box.child(div().when(i == 0, |v| v.text_color(rgb(MINT))).child(line));
            }
            view = view.child(plan_box);
        }
        view
    }

    pub(super) fn policy_history_card(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let writable =
            snapshot.fresh() && snapshot.data["mode"] == "managed" && self.policy.writable;
        let mut view = card()
            .flex_shrink_0()
            .child(title("REVISION HISTORY   /   GUARDED RESTORE"))
            .child(div().text_color(rgb(DIM)).child(
                "Restoring a revision saves a new revision without applying to hardware and never reactivates revoked permissions.",
            ));
        if self.policy.history.is_empty() {
            return view.child("No prior revisions recorded yet.");
        }
        for entry in self.policy.history.iter().rev() {
            let rev = entry.revision;
            let mut line = row().justify_between().child(format!(
                "Revision {rev} · {}",
                if entry.note.is_empty() {
                    "(no note)"
                } else {
                    entry.note.as_str()
                }
            ));
            if writable {
                let confirm_key = format!("pol-restore-{rev}");
                let armed = self.confirm.as_deref() == Some(confirm_key.as_str());
                line = line.child(button(
                    confirm_key.clone(),
                    if armed {
                        format!("Confirm restore rev {rev}?")
                    } else {
                        format!("Restore rev {rev}")
                    },
                    armed,
                    cx,
                    move |s, c| {
                        if armed {
                            s.policy_restore(rev, c);
                        } else {
                            s.confirm = Some(confirm_key.clone());
                            s.policy.notice = format!(
                                "Confirm restore of revision {rev}; revoked opt-ins stay locked"
                            );
                        }
                    },
                ));
            }
            view = view.child(line);
        }
        view
    }

    pub(super) fn policy_transfer_card(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let writable =
            snapshot.fresh() && snapshot.data["mode"] == "managed" && self.policy.writable;
        let mut export_row = row().flex_wrap().child(button(
            "pol-export",
            format!("Export '{}'", self.policy.selected),
            false,
            cx,
            Self::policy_export,
        ));
        if let Some((id, json)) = &self.policy.export_json {
            let payload = json.clone();
            let id = id.clone();
            export_row = export_row.child(button(
                "pol-export-copy",
                format!("Copy '{id}' JSON"),
                false,
                cx,
                move |s, c| {
                    c.write_to_clipboard(ClipboardItem::new_string(payload.clone()));
                    s.policy.notice = format!("Copied exported workload '{id}' JSON to clipboard");
                },
            ));
        }
        let mut import_row = row().flex_wrap().child(button(
            "pol-import-stage",
            "Preview v2 import from clipboard",
            false,
            cx,
            Self::policy_stage_import,
        ));
        if writable && self.policy.import_candidate.is_some() {
            import_row = import_row.child(guarded(
                "pol-import-apply",
                "Import sanitized v2 policy",
                self,
                cx,
                Self::policy_apply_import,
            ));
        }
        let mut migrate_row = row().flex_wrap().child(button(
            "pol-migrate-dry",
            "Dry-run v1 migrate from clipboard",
            false,
            cx,
            Self::policy_migrate_dry_run,
        ));
        if writable && self.policy.migrate_candidate.is_some() {
            migrate_row = migrate_row.child(guarded(
                "pol-migrate-apply",
                "Apply v1 migration (saves backup)",
                self,
                cx,
                Self::policy_migrate_apply,
            ));
        }
        let mut view = card()
            .flex_shrink_0()
            .child(title("EXPORT, IMPORT & V1 MIGRATION   /   SANITIZED"))
            .child(export_row)
            .child(import_row)
            .child(migrate_row);
        if let Some(cand) = &self.policy.import_candidate {
            view = view.child(div().text_color(rgb(MINT)).child(format!(
                "Staged v2 import: {} workloads · {} warnings (permissions will be locked)",
                cand.store.workloads.len(),
                cand.warnings.len()
            )));
            for w in &cand.warnings {
                view = view.child(div().text_color(rgb(GOLD)).child(format!("Import: {w}")));
            }
        }
        if let Some(cand) = &self.policy.migrate_candidate {
            view = view.child(div().text_color(rgb(MINT)).child(format!(
                "Dry-run v1 migration: {} workloads · {} review warnings (not saved yet)",
                cand.report.store.workloads.len(),
                cand.report.warnings.len()
            )));
            for w in &cand.report.warnings {
                view = view.child(div().text_color(rgb(GOLD)).child(format!("Migrate: {w}")));
            }
        }
        view
    }
}
