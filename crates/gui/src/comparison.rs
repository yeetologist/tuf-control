use super::{card, title};
use gpui::{Context, prelude::*};

struct Comparison {
    heading: &'static str,
    focus: gpui::FocusHandle,
    lines: Vec<String>,
}

impl Render for Comparison {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        use super::{BG, col};
        use gpui::{px, rgb};
        col()
            .id("offline-comparison")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    window.remove_window();
                } else if e.keystroke.modifiers.control && e.keystroke.key == "c" {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                        serde_json::json!(s.lines).to_string(),
                    ));
                }
            }))
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(BG))
            .text_color(rgb(0xe9_ee_f4))
            .text_size(px(14.))
            .p_5()
            .child(title(self.heading))
            .child(card().flex_shrink_0().children(self.lines.iter().cloned()))
    }
}

pub(super) fn show(heading: &'static str, subject: &'static str, lines: Vec<String>) {
    use gpui::{Application, TitlebarOptions, WindowOptions};
    Application::new().run(move |cx| {
        let options = WindowOptions {
            app_id: Some("tuf-control".into()),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("TUF Control · Offline {subject} comparison").into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        if let Err(e) = cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window);
                Comparison {
                    heading,
                    focus,
                    lines,
                }
            })
        }) {
            eprintln!("Cannot open {subject} comparison: {e}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}
