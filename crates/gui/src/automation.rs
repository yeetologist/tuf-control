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

pub(super) fn open(args: &[OsString]) {
    let simulator = match args {
        [file] => Simulator::load(file.as_ref(), None),
        [file, flag, store] if flag == "--policy" => {
            Simulator::load(file.as_ref(), Some(store.as_ref()))
        }
        _ => None,
    };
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
