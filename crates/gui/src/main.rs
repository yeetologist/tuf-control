mod accessories;
mod automation;
mod battery;
mod comparison;
mod cpu;
mod curve;
mod display;
mod graphics;
mod monitor;
mod powerd;
mod render;
mod status;
mod thermal;
mod views;
use gpui::{
    AppContext, Application, Bounds, Div, FontWeight, SharedString, Stateful, TitlebarOptions,
    Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use serde_json::Value;
use status::Controller;
use tuf_core::{Config, EPP, Fan, Limits, MODES, Profile};
use tuf_hardware::Action;
use tuf_protocol::Request;
struct Panel {
    config: Config,
    id: String,
    draft: Profile,
    fan: Fan,
    controller: Controller,
    msg: String,
    busy: bool,
    refresh: Option<gpui::Task<()>>,
    confirm: Option<String>,
    accessories: accessories::Draft,
    thermal_preview: Option<Request>,
    display_preview: Option<tuf_core::display::Preview>,
    cpu_preview: Option<tuf_core::cpu::Preview>,
    application_sample: Option<Result<Value, String>>,
    application_check: Option<gpui::Task<()>>,
    preview_workload: String,
    charge: i32,
    advanced: bool,
    page: usize,
    active: String,
    failure: Option<String>,
    blocked: bool,
    graphics: graphics::Sample,
    render: render::Trial,
    baseline: cpu::Baseline,
    powerd_preview: Option<(tuf_protocol::BootInstant, tuf_core::powerd::Preview, bool)>,
    inspect: Value,
}
const MINT: u32 = 0x70_e4_be;
const DIM: u32 = 0x9b_aa_ba;
const BG: u32 = 0x10_14_19;
const CARD: u32 = 0x19_1f_27;
const GOLD: u32 = 0xff_bd_72;
fn failure_notice(status: &Value) -> Option<String> {
    if let Some(blocker) = status["benchmark_blocker"].as_str() {
        return Some(format!(
            "{blocker} • Safe mode does not clear benchmark state."
        ));
    }
    let reason = status["failure"].as_str();
    if status["blocked"] == true {
        let message = reason.unwrap_or(
            "Previous transaction did not finish. Check the daemon journal for details.",
        );
        Some(format!(
            "{message} • Open Recovery → Safe mode before applying a draft."
        ))
    } else {
        reason.map(|message| {
            format!("{message} • Automatic restore paused. Review settings before applying again.")
        })
    }
}

#[test]
fn failure_notices() {
    use serde_json::json;
    assert!(failure_notice(&json!({"blocked": false})).is_none());
    assert!(failure_notice(&json!({"blocked": true})).is_some_and(|s| s.contains("Safe mode")));
    let interrupted = json!({"blocked":true,"benchmark_blocker":"legacy benchmark interrupted"});
    assert!(failure_notice(&interrupted).is_some_and(|s| s.contains("does not clear")));
    let status = json!({"blocked":false,"failure":"STAPM mismatch"});
    assert!(
        failure_notice(&status)
            .is_some_and(|s| s.contains("STAPM mismatch") && s.contains("paused"))
    );
}

fn row() -> Div {
    div().flex().items_center().gap_2()
}
fn col() -> Div {
    div().flex().flex_col().gap_2()
}
fn title(t: &'static str) -> Div {
    div()
        .font_weight(FontWeight::BOLD)
        .text_size(px(12.))
        .text_color(rgb(MINT))
        .child(t)
}
fn card() -> Div {
    col()
        .p_4()
        .rounded_xl()
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(0x29_31_3b))
}
fn button_view(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .px_3()
        .py_2()
        .rounded_md()
        .cursor_pointer()
        .flex()
        .justify_center()
        .items_center()
        .font_weight(FontWeight::SEMIBOLD)
        .bg(rgb(if active { MINT } else { 0x2a_33_3f }))
        .text_color(rgb(if active { BG } else { 0xe5_ec_f4 }))
        .hover(move |s| s.bg(rgb(if active { 0x9d_f6_d8 } else { 0x39_47_59 })))
        .child(label.into())
}
fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    cx: &mut Context<Panel>,
    f: impl Fn(&mut Panel, &mut Context<Panel>) + 'static,
) -> Stateful<Div> {
    button_view(id, label, active).on_click(cx.listener(move |this, _, _, cx| {
        if !this.busy {
            this.confirm = None;
            f(this, cx);
            cx.notify();
        }
    }))
}
fn cycle(s: &mut String, choices: &[String]) {
    let i = choices.iter().position(|x| x == s).map_or(0, |i| i + 1);
    if let Some(next) = choices.get(i).or_else(|| choices.first()) {
        s.clone_from(next);
    }
}
impl Panel {
    fn select(&mut self, id: String) {
        let Some(profile) = self.config.profiles.get(&id) else {
            self.msg = "Profile no longer available".into();
            return;
        };
        self.id = id;
        self.draft.clone_from(profile);
        self.load_fan();
        self.msg = "Preview • Apply changes hardware; Save only stores a draft".into();
    }
    fn load_fan(&mut self) {
        self.fan = self
            .config
            .fans
            .get(&self.draft.fan)
            .cloned()
            .unwrap_or_default();
    }
    fn new(cx: &mut Context<Self>) -> Self {
        let mut app = Self {
            draft: Profile::default(),
            fan: Fan::default(),
            config: Config::default(),
            id: "balanced".into(),
            controller: Controller::Connecting,
            msg: String::new(),
            application_sample: None,
            application_check: None,
            preview_workload: String::new(),
            charge: 80,
            busy: false,
            refresh: None,
            confirm: None,
            accessories: accessories::Draft::default(),
            thermal_preview: None,
            display_preview: None,
            cpu_preview: None,
            advanced: false,
            page: 0,
            active: "—".into(),
            failure: None,
            blocked: false,
            graphics: None,
            render: render::Trial::default(),
            baseline: cpu::Baseline::default(),
            powerd_preview: None,
            inspect: Value::Null,
        };
        app.send(Request::Status, cx);
        Self::poll(cx);
        app
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        self.send(
            Request::Save {
                config: self.config.clone(),
            },
            cx,
        );
    }
    fn edit(&mut self, i: usize, v: i32) {
        let a = &mut self.draft.cpu.0;
        a[i] = v;
        match i {
            0 if !self.advanced => {
                a[1] = v;
                a[2] = v;
            }
            0 => {
                a[1] = a[1].max(v);
                a[2] = a[2].max(v);
            }
            1 => {
                a[0] = a[0].min(v);
                a[2] = a[2].max(v);
            }
            2 => {
                a[1] = a[1].min(v);
                a[0] = a[0].min(v);
            }
            _ => {}
        }
        self.msg = "Draft changed · Apply to send these settings.".into();
    }
    fn meter(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let charge_step = if matches!(self.controller, Controller::Legacy(_)) {
            5
        } else {
            1
        };
        let (name, lo, hi, step, unit) = [
            ("Sustained · STAPM", 10, 45, 1, "W"),
            ("Slow PPT", 10, 50, 1, "W"),
            ("Fast PPT", 10, 55, 1, "W"),
            (
                "Thermal limit",
                Limits::MIN_TEMP_C,
                Limits::MAX_TEMP_C,
                1,
                "°C",
            ),
            ("Curve Optimizer target", -30, 0, 5, ""),
            ("Target limit", 40, 100, charge_step, "%"),
        ][i];
        let v = if i == 5 {
            self.charge
        } else {
            self.draft.cpu.0[i]
        };
        let n = (hi - lo) / step;
        let change = move |s: &mut Self, v: i32| {
            if i == 5 { s.charge = v } else { s.edit(i, v) }
        };
        let mut bar = row().gap(px(1.)).flex_1().h(px(26.));
        for j in 0..=n {
            let x = lo + j * step;
            let color = if i == 4 {
                if x >= v && v < 0 { GOLD } else { 0x39_43_4e }
            } else if x <= v {
                MINT
            } else {
                0x39_43_4e
            };
            bar = bar.child(
                div()
                    .id(SharedString::from(format!("track{i}-{j}")))
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child(div().h(px(7.)).w_full().rounded_sm().bg(rgb(color)))
                    .hover(|s| s.bg(rgb(0x50_61_6d)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !s.busy {
                            s.confirm = None;
                            change(s, x);
                            cx.notify();
                        }
                    })),
            );
        }
        col()
            .gap_0()
            .child(
                row().justify_between().child(name).child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if i == 4 && v < 0 { GOLD } else { MINT }))
                        .child(format!("{v} {unit}")),
                ),
            )
            .child(
                row()
                    .child(button(format!("dec{i}"), "−", false, cx, move |s, _| {
                        change(s, (v - step).max(lo));
                    }))
                    .child(bar)
                    .child(button(format!("inc{i}"), "+", false, cx, move |s, _| {
                        change(s, (v + step).min(hi));
                    })),
            )
    }
}
fn guarded(
    id: &'static str,
    label: &'static str,
    s: &Panel,
    cx: &mut Context<Panel>,
    f: impl Fn(&mut Panel, &mut Context<Panel>) + 'static,
) -> Stateful<Div> {
    let armed = s.confirm.as_deref() == Some(id);
    button(
        id,
        if armed { "Confirm?" } else { label },
        armed,
        cx,
        move |s, c| {
            if armed {
                f(s, c);
            } else {
                s.confirm = Some(id.into());
                s.msg =
                    "Confirm only after saving work • changes hardware or shared settings".into();
            }
        },
    )
}
fn header(subtitle: &'static str, badge: impl IntoElement) -> Div {
    row()
        .justify_between()
        .child(
            row()
                .child(div().w(px(5.)).h(px(29.)).bg(rgb(MINT)).rounded_md())
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(24.))
                        .child("TUF Control"),
                )
                .child(div().text_color(rgb(DIM)).child(subtitle)),
        )
        .child(badge)
}
impl Panel {
    fn legacy(&self, readings: &status::Readings, cx: &mut Context<Self>) -> Div {
        let mut tabs = row();
        for (i, t) in [
            "Workload",
            "Cooling",
            "Automation",
            "Devices",
            "Monitor",
            "Recovery",
        ]
        .iter()
        .enumerate()
        {
            tabs = tabs.child(button(*t, *t, self.page == i, cx, move |s, c| {
                s.page = i;
                if i == 4 {
                    s.send(Request::Inspect, c);
                }
            }));
        }
        let content = match self.page {
            0 => self.workload(cx),
            1 => self.cooling(cx),
            2 => self.automation(cx),
            3 => self.devices(cx),
            4 => self.monitor(cx),
            _ => self.recovery(cx),
        };
        col()
            .gap_3()
            .flex_shrink_0()
            .child(header(
                "A15  /  Ryzen 9 8945H",
                title(if readings.ac {
                    "●   AC POWER"
                } else {
                    "●   BATTERY"
                }),
            ))
            .child(
                row()
                    .justify_between()
                    .child(self.active.clone())
                    .child(format!(
                        "CPU {}   •   APU {}   •   Boost {}   •   Battery {}",
                        readings.stats[0], readings.stats[1], readings.stats[4], readings.stats[3]
                    ))
                    .child(readings.rpms.join(" / ")),
            )
            .child(tabs)
            .when_some(self.failure.clone(), |view, message| {
                view.child(card().text_color(rgb(GOLD)).child(message))
            })
            .child(div().text_color(rgb(GOLD)).child(self.msg.clone()))
            .child(content)
    }
}
impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.controller {
            _ if self.baseline.running() => self.running_baseline(cx),
            _ if self.render.cancel.is_some() => self.running_render(cx),
            Controller::Legacy(readings) => self.legacy(readings, cx),
            Controller::Central(snapshot) => self.battery(snapshot, cx),
            Controller::Connecting => card()
                .child(title("TUF CONTROL"))
                .child("Connecting to controller…"),
            Controller::Offline(error) => card()
                .child(title("TUF CONTROL"))
                .child(
                    div()
                        .text_color(rgb(GOLD))
                        .child(format!("Offline • Status unavailable: {error}")),
                )
                .child(
                    "Retrying automatically. Check the controller service and socket permissions.",
                )
                .when(!self.msg.is_empty(), |v| v.child(self.msg.clone()))
                .child(button("retry", "Retry now", false, cx, |s, c| {
                    s.send(Request::Status, c);
                })),
        };
        col()
            .id("panel")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(BG))
            .text_color(rgb(0xe9_ee_f4))
            .text_size(px(14.))
            .p_5()
            .gap_3()
            .child(content)
    }
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    let offline = match args.next() {
        None => None,
        Some(flag) if flag == "--automation-replay" => {
            return automation::replay(&args.collect::<Vec<_>>());
        }
        Some(flag) if flag == "--automation-simulate" => {
            return automation::open(&args.collect::<Vec<_>>());
        }
        Some(flag) if flag == "--bench-compare" => {
            let args = args.collect::<Vec<_>>();
            let report = match args.as_slice() {
                [path] => tuf_protocol::benchmark::load(path.as_ref(), None),
                [path, flag, a, b] if flag == "--policies" => {
                    tuf_protocol::benchmark::load(path.as_ref(), Some((a.as_ref(), b.as_ref())))
                }
                _ => Err("expected --bench-compare FILE [--policies BASELINE CANDIDATE]"),
            };
            match report {
                Ok(report) => comparison::show(
                    "BENCHMARKS   /   OFFLINE COMPARISON",
                    "benchmark comparison",
                    report.lines,
                ),
                Err(e) => {
                    eprintln!("Cannot compare: {e}");
                    std::process::exit(2);
                }
            }
            return;
        }
        Some(flag) if flag == "--gpu-compare" => {
            let comparison = args
                .next()
                .zip(args.next())
                .filter(|_| args.next().is_none())
                .and_then(|(a, b)| tuf_protocol::graphics::compare::load(a.as_ref(), b.as_ref()));
            let Some(comparison) = comparison else {
                eprintln!(
                    "Expected --gpu-compare BEFORE AFTER with two saved GPU status JSON files"
                );
                std::process::exit(2);
            };
            comparison::show(
                "GRAPHICS   /   OFFLINE COMPARISON",
                "graphics comparison",
                tuf_protocol::graphics::compare::lines(&comparison),
            );
            return;
        }
        Some(flag) if flag == "--vf-import-lact" => {
            let draft = args
                .next()
                .zip(args.next())
                .filter(|_| args.next().is_none())
                .and_then(|(capture, config)| {
                    tuf_protocol::curve::lact::load(capture.as_ref(), config.as_ref())
                });
            if draft.is_none() {
                eprintln!("{}", tuf_protocol::curve::lact::INVALID);
                std::process::exit(2);
            }
            draft
        }
        Some(flag) if flag == "--vf-draft" => {
            let Some(draft) = args
                .next()
                .filter(|_| args.next().is_none())
                .and_then(|path| tuf_protocol::curve::load(path.as_ref()))
            else {
                eprintln!("Expected --vf-draft FILE with a GPU curve or offline draft JSON");
                std::process::exit(2);
            };
            Some(draft)
        }
        Some(_) => {
            eprintln!(
                "Usage: tuf-control [--bench-compare FILE [--policies BASELINE CANDIDATE] | --automation-simulate FILE [--policy STORE] | --automation-replay FILE [--policy STORE] | --vf-draft FILE | --vf-import-lact CAPTURE.json CONFIG.yaml | --gpu-compare BEFORE AFTER]"
            );
            std::process::exit(2);
        }
    };
    launch(offline);
}

fn launch(offline: Option<tuf_core::vf::draft::Draft>) {
    Application::new().run(move |cx| {
        if let Some(draft) = offline {
            if curve::open(draft, cx) {
                cx.activate(true);
            } else {
                eprintln!("Cannot open V/F editor");
                cx.quit();
            }
            return;
        }
        if let Err(error) = cx.open_window(
            WindowOptions {
                app_id: Some("tuf-control".into()),
                titlebar: Some(TitlebarOptions {
                    title: Some("TUF Control".into()),
                    ..Default::default()
                }),
                window_min_size: Some(size(px(810.), px(560.))),
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(940.), px(800.)),
                    cx,
                ))),
                ..Default::default()
            },
            |_, cx| cx.new(Panel::new),
        ) {
            eprintln!("Cannot open TUF Control: {error}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}
