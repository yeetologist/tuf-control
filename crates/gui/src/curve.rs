mod chart;
use super::{BG, CARD, DIM, GOLD, MINT, col, row, title};
use gpui::{
    App, Bounds, ClipboardItem, Context, Div, FocusHandle, KeyDownEvent, ScrollHandle,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use tuf_core::vf::draft::{Change, Draft, Edit};
use tuf_protocol::curve;

const BLUE: u32 = 0x86_b8_ff;

pub(super) fn open(draft: Draft, cx: &mut App) -> bool {
    let options = WindowOptions {
        app_id: Some("tuf-control".into()),
        titlebar: Some(TitlebarOptions {
            title: Some("TUF Control · Offline V/F draft".into()),
            ..Default::default()
        }),
        window_min_size: Some(size(px(810.), px(600.))),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(980.), px(780.)),
            cx,
        ))),
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        cx.new(|cx| Editor::new(draft, window, cx))
    })
    .is_ok()
}

struct Editor {
    draft: Draft,
    original: Vec<Change>,
    anchor: u8,
    cursor: u8,
    focus: FocusHandle,
    scroll: ScrollHandle,
    review_scroll: ScrollHandle,
    notice: &'static str,
    closing: bool,
    reviewing: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Edit(Edit),
    Undo,
    Redo,
    All,
    Copy,
    Review,
    Move(bool, bool),
}

impl Editor {
    fn new(draft: Draft, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        let editor = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            editor
                .update(cx, |this, cx| {
                    if this.draft.changes() == this.original || this.closing {
                        return true;
                    }
                    this.closing = true;
                    cx.notify();
                    false
                })
                .unwrap_or(true)
        });
        let cursor = draft
            .rows()
            .iter()
            .find(|r| r.reported.is_some())
            .map_or(0, |r| r.index);
        Self {
            original: draft.changes(),
            draft,
            cursor,
            anchor: cursor,
            focus,
            scroll: ScrollHandle::new(),
            review_scroll: ScrollHandle::new(),
            notice: "",
            closing: false,
            reviewing: false,
        }
    }

    fn select(&mut self, index: u8, extend: bool) {
        if self.draft.at(index).is_none() {
            return;
        }
        if !extend {
            self.anchor = index;
        }
        self.cursor = index;
        self.closing = false;
        self.notice = "";
        if let Ok(i) = self.draft.rows().binary_search_by_key(&index, |r| r.index) {
            self.scroll.scroll_to_item(i);
        }
    }

    fn range(&self) -> (u8, u8) {
        (self.anchor.min(self.cursor), self.anchor.max(self.cursor))
    }

    fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        let (first, last) = self.range();
        self.closing = false;
        self.notice = match action {
            Action::Edit(edit) => match self.draft.edit(first, last, edit) {
                None if edit == Edit::Configured => {
                    "Check LACT points, matching voltages and offset arithmetic"
                }
                None => "Edit rejected · Frequency or offset outside numeric range",
                Some(false) => "No change",
                Some(true) => "",
            },
            Action::Undo => {
                if self.draft.undo() {
                    "Undone"
                } else {
                    "Nothing to undo"
                }
            }
            Action::Redo => {
                if self.draft.redo() {
                    "Redone"
                } else {
                    "Nothing to redo"
                }
            }
            Action::Review => {
                self.reviewing = !self.reviewing;
                ""
            }
            Action::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    curve::export(&self.draft).to_string(),
                ));
                "Draft JSON copied · Paste into a file before closing"
            }
            Action::All => {
                let mut indices = self
                    .draft
                    .rows()
                    .iter()
                    .filter(|r| r.reported.is_some())
                    .map(|r| r.index);
                self.anchor = indices.next().unwrap_or(self.cursor);
                self.cursor = indices.next_back().unwrap_or(self.anchor);
                ""
            }
            Action::Move(right, extend) => {
                let mut indices = self
                    .draft
                    .rows()
                    .iter()
                    .filter(|r| r.reported.is_some())
                    .map(|r| r.index);
                let next = if right {
                    indices.find(|&i| i > self.cursor)
                } else {
                    indices.rfind(|&i| i < self.cursor)
                };
                if let Some(index) = next {
                    self.select(index, extend);
                }
                ""
            }
        };
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mods = event.keystroke.modifiers;
        if mods.alt || mods.platform {
            return;
        }
        let shift = mods.shift;
        let step = if shift { 15 } else { 1 };
        let action = match (mods.control, event.keystroke.key.as_str()) {
            (true, key @ ("up" | "down")) if self.reviewing => {
                self.closing = false;
                let mut offset = self.review_scroll.offset();
                offset.y += if key == "up" { px(110.) } else { px(-110.) };
                self.review_scroll.set_offset(offset);
                cx.notify();
                return;
            }
            (true, "z") if shift => Action::Redo,
            (true, "z") => Action::Undo,
            (true, "a") => Action::All,
            (true, "c") => Action::Copy,
            (false, "right") => Action::Move(true, shift),
            (false, "left") => Action::Move(false, shift),
            (false, "up") => Action::Edit(Edit::Shift(step)),
            (false, "down") => Action::Edit(Edit::Shift(-step)),
            (false, "v") => Action::Review,
            (false, "f") => Action::Edit(Edit::Flatten(self.anchor)),
            (false, "r") => Action::Edit(Edit::Restore),
            (false, "l") => Action::Edit(Edit::Configured),
            (false, "escape") => {
                if self.closing {
                    self.closing = false;
                } else {
                    self.select(self.cursor, false);
                }
                cx.notify();
                return;
            }
            _ => return,
        };
        self.act(action, cx);
    }

    fn tools(&self, cx: &mut Context<Self>) -> Div {
        row().flex_wrap().children(
            [
                ("All", Action::All),
                ("−15", Action::Edit(Edit::Shift(-15))),
                ("−1", Action::Edit(Edit::Shift(-1))),
                ("+1", Action::Edit(Edit::Shift(1))),
                ("+15 MHz", Action::Edit(Edit::Shift(15))),
                (
                    "Flatten to anchor",
                    Action::Edit(Edit::Flatten(self.anchor)),
                ),
                ("Restore selection", Action::Edit(Edit::Restore)),
                ("Use LACT offsets", Action::Edit(Edit::Configured)),
                ("Undo", Action::Undo),
                ("Redo", Action::Redo),
                ("Copy JSON", Action::Copy),
                (
                    if self.reviewing { "Table" } else { "Review" },
                    Action::Review,
                ),
            ]
            .into_iter()
            .map(|(label, action)| {
                div()
                    .id(label)
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(rgb(0x2a_33_3f))
                    .hover(|s| s.bg(rgb(0x39_47_59)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.act(action, cx)))
            }),
        )
    }

    fn review(&self) -> Div {
        col()
            .flex_shrink_0()
            .child(title(
                "LACT   /   OFFLINE REVIEW       ·       Ctrl+↑ ↓ scroll",
            ))
            .child(
                div()
                    .id("curve-review")
                    .track_scroll(&self.review_scroll)
                    .overflow_y_scroll()
                    .h(px(235.))
                    .flex_shrink_0()
                    .children(curve::review::lines(&self.draft).into_iter().map(|line| {
                        let color = if line.starts_with("Writes blocked") {
                            GOLD
                        } else if line.starts_with('#') {
                            BLUE
                        } else {
                            0xe9_ee_f4
                        };
                        div().py_0p5().text_color(rgb(color)).child(line)
                    })),
            )
    }

    fn table(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (first, last) = self.range();
        div()
            .id("draft-points")
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .h(px(180.))
            .flex_shrink_0()
            .children(self.draft.rows().iter().map(|r| {
                let index = r.index;
                let config = r.configured.as_ref().map_or_else(
                    || "—".to_owned(),
                    |c| {
                        format!(
                            "{:+} MHz @ {}",
                            c.offset_mhz,
                            c.voltage_mv
                                .map_or_else(|| "unspecified".to_owned(), |v| format!("{v} mV"))
                        )
                    },
                );
                let Some((p, d)) = r.reported.as_ref().zip(self.draft.at(index)) else {
                    return div()
                        .text_color(rgb(GOLD))
                        .p_1()
                        .child(format!(
                            "#{index}   Missing reported point · Config {config} · Not editable"
                        ))
                        .into_any_element();
                };
                let selected = (first..=last).contains(&index);
                let label = if self.anchor == index {
                    "Anchor"
                } else if self.cursor == index {
                    "End"
                } else {
                    ""
                };
                let change = i32::from(d.frequency_mhz) - i32::from(p.frequency_mhz);
                row()
                    .id(("vf-row", usize::from(index)))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(rgb(if selected { 0x24_3e_42 } else { CARD }))
                    .hover(|s| s.bg(rgb(0x35_47_58)))
                    .child(
                        div()
                            .w(px(92.))
                            .text_color(rgb(MINT))
                            .child(format!("#{index}  {label}")),
                    )
                    .child(div().w(px(72.)).child(format!("{} mV", p.voltage_mv)))
                    .child(
                        div()
                            .w(px(148.))
                            .child(format!("{} MHz ({:+})", p.frequency_mhz, p.offset_mhz)),
                    )
                    .child(
                        div()
                            .w(px(148.))
                            .text_color(rgb(BLUE))
                            .child(format!("{} MHz ({:+})", d.frequency_mhz, d.offset_mhz)),
                    )
                    .child(div().w(px(78.)).child(format!("{change:+} MHz")))
                    .child(config)
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        this.select(index, event.modifiers().shift);
                        cx.notify();
                    }))
                    .into_any_element()
            }))
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (first, last) = self.range();
        let changed = self.draft.changes();
        let desc = self.draft.descending_steps();
        let notice = if self.closing {
            "Unsaved draft · Close again to discard or Esc to keep editing"
        } else {
            self.notice
        };
        let state = if changed == self.original {
            "Snapshot"
        } else {
            "Unsaved edits"
        };
        let heading = row()
            .flex_wrap()
            .child(title("NVIDIA   /   OFFLINE V/F DRAFT"))
            .child(state)
            .child(
                div()
                    .text_color(rgb(GOLD))
                    .child("Preview only · No hardware writes or stability validation"),
            );
        let selection = row()
            .flex_wrap()
            .child(format!(
                "#{first}–#{last} · Anchor #{} · {} changed",
                self.anchor,
                changed.len()
            ))
            .when(desc > 0, |v| {
                v.child(
                    div()
                        .text_color(rgb(GOLD))
                        .child(format!("{desc} descending steps")),
                )
            })
            .child(div().text_color(rgb(GOLD)).child(notice));
        let hint = |text: &'static str| div().text_color(rgb(DIM)).child(text);
        let columns = "INDEX   /   VOLTAGE   /   REPORTED (OFFSET)   /   DRAFT (OFFSET)   /   CHANGE   /   CONFIGURED OFFSET";
        col().id("draft").size_full().overflow_y_scroll().track_focus(&self.focus).on_key_down(cx.listener(Self::key))
            .bg(rgb(BG)).text_color(rgb(0xe9_ee_f4)).text_size(px(14.)).p_5().gap_3()
            .child(heading)
            .child(self.chart(cx))
            .child(selection)
            .child(self.tools(cx))
            .child(hint("Click or ← → select · Shift extends · ↑ ↓ shift 1 MHz (Shift: 15) · Ctrl+A all · F flatten · R restore · L use LACT"))
            .child(hint("Ctrl+Z undo · Ctrl+Shift+Z redo · Ctrl+C copy JSON · V review · Esc cancel close or collapse selection"))
            .when_else(self.reviewing, |v| v.child(self.review()), |v| v.child(title(columns)).child(self.table(cx)))
    }
}
