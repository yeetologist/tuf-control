mod monitor;
mod views;
use gpui::{
    AppContext, Application, Bounds, Div, FontWeight, Result, SharedString, Stateful, Timer,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use serde_json::Value;
use std::time::Duration;
use tuf_core::{Config, EPP, Fan, Limits, MODES, Profile};
use tuf_hardware::{self as system, Action};
use tuf_protocol::{Request, call};
struct Panel {
    config: Config,
    id: String,
    draft: Profile,
    fan: Fan,
    stats: [String; 6],
    rpms: [String; 2],
    msg: String,
    busy: bool,
    confirm: Option<String>,
    charge: i32,
    advanced: bool,
    page: usize,
    active: String,
    failure: Option<String>,
    blocked: bool,
    inspect: Value,
}
const MINT: u32 = 0x70_e4_be;
const DIM: u32 = 0x9b_aa_ba;
const BG: u32 = 0x10_14_19;
const CARD: u32 = 0x19_1f_27;
const GOLD: u32 = 0xff_bd_72;
fn failure_notice(status: &Value) -> Option<String> {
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
fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    cx: &mut Context<Panel>,
    f: impl Fn(&mut Panel, &mut Context<Panel>) + 'static,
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
        .on_click(cx.listener(move |this, _, _, cx| {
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
        let c = Config::default();
        let stats = system::stats();
        let charge = stats[5].trim_end_matches('%').parse().unwrap_or(80);
        let mut app = Self {
            draft: Profile::default(),
            fan: Fan::default(),
            config: c,
            id: "balanced".into(),
            stats,
            rpms: system::fans(),
            msg: "Loading".into(),
            charge,
            busy: false,
            confirm: None,
            advanced: false,
            page: 0,
            active: "—".into(),
            failure: None,
            blocked: false,
            inspect: Value::Null,
        };
        cx.spawn(async move |this, cx| {
            loop {
                Timer::after(Duration::from_secs(if system::ac() { 3 } else { 9 })).await;
                let (s, f) = cx
                    .background_executor()
                    .spawn(async { (system::stats(), system::fans()) })
                    .await;
                if this
                    .update(cx, |app, cx| {
                        app.stats = s;
                        app.rpms = f;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        app.send(Request::Status, cx);
        app
    }
    fn send(&mut self, req: Request, cx: &mut Context<Self>) {
        let refresh = matches!(req, Request::Status);
        let inspect = matches!(req, Request::Inspect);
        self.work(
            move || {
                let v = call(req).map_err(|e| e.to_string())?;
                let mut message = if refresh {
                    "Loaded • CO values are requests, not voltage readbacks".into()
                } else if inspect {
                    "Live hardware snapshot".into()
                } else if let Some(name) = v["id"].as_str() {
                    format!("Applied {name} • {}", v["warnings"])
                } else {
                    v.to_string()
                };
                if let Some(hz) = v["profile"]["hz"].as_u64()
                    && let Err(e) = system::execute(Action::Screen(hz == 165))
                {
                    message.push_str(&e);
                }
                Ok((message, inspect.then_some(v)))
            },
            cx,
        );
    }
    fn work(
        &mut self,
        f: impl FnOnce() -> Result<(String, Option<Value>), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.msg = "Working…".into();
        cx.spawn(async move |this, cx| {
            let (result, status) = cx
                .background_executor()
                .spawn(async move { (f(), call(Request::Status)) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                if let Ok(v) = status
                    && let Ok(c) = serde_json::from_value::<Config>(v["config"].clone())
                {
                    s.blocked = v["blocked"] == true;
                    s.failure = failure_notice(&v);
                    s.active = if s.blocked {
                        "Recovery required".into()
                    } else {
                        format!(
                            "{} / {}",
                            v["active"]["id"].as_str().unwrap_or("Manual"),
                            v["platform"].as_str().unwrap_or("—")
                        )
                    };
                    let reload = s.config.revision != c.revision || !c.profiles.contains_key(&s.id);
                    s.config = c;
                    if reload {
                        let id = if s.config.profiles.contains_key(&s.id) {
                            s.id.clone()
                        } else {
                            s.config.mapping[2].clone()
                        };
                        s.select(id);
                    }
                }
                match result {
                    Ok((m, v)) => {
                        s.msg = m;
                        if let Some(i) = v {
                            s.inspect = i;
                        }
                    }
                    Err(e) => s.msg = format!("Failed: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn device(&mut self, a: Action, cx: &mut Context<Self>) {
        self.work(move || system::execute(a).map(|s| (s, None)), cx);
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
            ("Charge limit", 40, 100, 5, "%"),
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
impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .id("panel")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(BG))
            .text_color(rgb(0xe9_ee_f4))
            .text_size(px(14.))
            .p_5()
            .gap_3()
            .child(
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
                            .child(div().text_color(rgb(DIM)).child("A15  /  Ryzen 9 8945H")),
                    )
                    .child(title(if system::ac() {
                        "●   AC POWER"
                    } else {
                        "●   BATTERY"
                    })),
            )
            .child(
                row()
                    .justify_between()
                    .child(self.active.clone())
                    .child(format!(
                        "CPU {}   •   APU {}   •   Boost {}   •   Battery {}",
                        self.stats[0], self.stats[1], self.stats[4], self.stats[3]
                    ))
                    .child(self.rpms.join(" / ")),
            )
            .child(tabs)
            .when_some(self.failure.clone(), |view, message| {
                view.child(card().text_color(rgb(GOLD)).child(message))
            })
            .child(div().text_color(rgb(GOLD)).child(self.msg.clone()))
            .child(content)
    }
}
fn main() {
    Application::new().run(|cx| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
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
