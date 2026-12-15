mod limits;
mod system;
use gpui::{prelude::*, *};
use limits::{Limits, Policy};
use std::time::Duration;
use system::Action::{self, *};
const MINT: u32 = 0x70e4be;
const DIM: u32 = 0x9baaba;
const BG: u32 = 0x101419;
const CARD: u32 = 0x191f27;
const GOLD: u32 = 0xffbd72;
const PROFILES: [(&str, i32); 4] = [("Eco", 15), ("Daily", 20), ("Compile", 25), ("Render", 30)];
fn preset(i: usize) -> Limits {
    let n = PROFILES[i].1;
    Limits([n, n, n + 5, 93, -30, 0])
}
struct Panel {
    policy: Policy,
    active: Option<Policy>,
    selected: usize,
    saved: [Limits; 4],
    draft: Limits,
    stats: [String; 6],
    gpu: String,
    msg: String,
    busy: bool,
    confirm: Option<Action>,
    charge: i32,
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
        .border_color(rgb(0x29313b))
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
        .bg(rgb(if active { MINT } else { 0x2a333f }))
        .text_color(rgb(if active { BG } else { 0xe5ecf4 }))
        .hover(move |s| s.bg(rgb(if active { 0x9df6d8 } else { 0x394759 })))
        .child(label.into())
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.busy {
                this.confirm = None;
                f(this, cx);
                cx.notify()
            }
        }))
}
impl Panel {
    fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            let mut tick = 0;
            loop {
                let (s, g) = cx
                    .background_executor()
                    .spawn(async move { (system::stats(), (tick % 10 == 0).then(system::gpu)) })
                    .await;
                if this
                    .update(cx, |this, cx| {
                        this.stats = s;
                        if let Some(g) = g {
                            this.gpu = g
                        }
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
                tick += 1;
                Timer::after(Duration::from_secs(2)).await;
            }
        })
        .detach();
        let stats = system::stats();
        let charge = stats[5]
            .trim_end_matches('%')
            .parse::<i32>()
            .unwrap_or(80)
            .clamp(40, 100);
        let saved = load_profiles();
        let selected = std::fs::read_to_string(profile_path().with_extension("selected"))
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&i| i < 4)
            .unwrap_or(1);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { system::status() })
                .await;
            let _ = this.update(cx, |s, cx| {
                match result {
                    Ok(Some(p)) => {
                        s.policy = p;
                        s.active = Some(p)
                    }
                    Ok(None) => {}
                    Err(e) => s.msg = format!("Failed to read automation · rebuild with up: {e}"),
                }
                s.busy = false;
                cx.notify()
            });
        })
        .detach();
        Self {
            selected,
            active: None,
            policy: Policy {
                slots: [0, 1, 2],
                profiles: saved,
                ..Default::default()
            },
            saved,
            draft: saved[selected],
            stats,
            gpu: "Checking…".into(),
            msg: "Preview only. Choose a profile or edit the limits below.".into(),
            charge,
            busy: true,
            confirm: None,
        }
    }
    fn start(&mut self, a: Action, cx: &mut Context<Self>) {
        self.busy = true;
        self.msg = "Waiting for system response…".into();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { system::execute(a) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                if result.is_ok() {
                    match a {
                        Configure(p) => {
                            this.active = (p.mode != 0).then_some(p);
                            this.policy = p;
                        }
                        Safe | Restore => {
                            this.active = None;
                            this.policy.mode = 0;
                            this.policy.undervolt = false;
                        }
                        Apply(x) => {
                            if let Some(ref mut p) = this.active {
                                if p.mode == 1 {
                                    p.profiles[0] = x
                                }
                            }
                        }
                        _ => {}
                    }
                }
                this.msg = result.unwrap_or_else(|e| format!("Failed: {e}"));
                cx.notify()
            });
        })
        .detach();
    }
    fn edit(&mut self, i: usize, v: i32) {
        let a = &mut self.draft.0;
        a[i] = v;
        match i {
            0 => {
                a[1] = a[1].max(v);
                a[2] = a[2].max(v)
            }
            1 => {
                a[0] = a[0].min(v);
                a[2] = a[2].max(v)
            }
            2 => {
                a[1] = a[1].min(v);
                a[0] = a[0].min(v)
            }
            _ => {}
        }
        self.msg = "Draft changed · Apply CPU to send these settings.".into();
    }
    fn meter(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let (name, lo, hi, step, unit) = [
            ("Sustained · STAPM", 10, 45, 1, "W"),
            ("Slow PPT", 10, 50, 1, "W"),
            ("Fast PPT", 10, 55, 1, "W"),
            ("Thermal limit", 70, 93, 1, "°C"),
            ("Curve Optimizer", -30, 0, 5, ""),
            ("Charge limit", 40, 100, 5, "%"),
        ][i];
        let v = if i == 5 { self.charge } else { self.draft.0[i] };
        let n = (hi - lo) / step;
        let change = move |s: &mut Panel, v: i32| {
            if i == 5 { s.charge = v } else { s.edit(i, v) }
        };
        let mut bar = row().gap(px(1.)).flex_1().h(px(26.));
        for j in 0..=n {
            let x = lo + j * step;
            let color = if i == 4 {
                if x >= v && v < 0 { GOLD } else { 0x39434e }
            } else if x <= v {
                MINT
            } else {
                0x39434e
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
                    .hover(|s| s.bg(rgb(0x50616d)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !s.busy {
                            s.confirm = None;
                            change(s, x);
                            cx.notify()
                        }
                    })),
            )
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
                        change(s, (v - step).max(lo))
                    }))
                    .child(bar)
                    .child(button(format!("inc{i}"), "+", false, cx, move |s, _| {
                        change(s, (v + step).min(hi))
                    })),
            )
    }
}
impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut stats = row();
        for (label, val) in [
            "CPU · Tctl",
            "APU · PPT",
            "Radeon 780M",
            "Battery",
            "Live boost",
            "Charge cap",
        ]
        .into_iter()
        .zip(&self.stats)
        {
            stats = stats.child(
                col()
                    .gap_1()
                    .flex_1()
                    .bg(rgb(CARD))
                    .rounded_lg()
                    .p_3()
                    .child(div().text_color(rgb(DIM)).child(label))
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(val.clone()),
                    ),
            )
        }
        let mut profiles = row();
        for (i, (name, _)) in PROFILES.iter().enumerate() {
            profiles = profiles.child(
                button(
                    *name,
                    format!("{name}   {} W", self.saved[i].0[0]),
                    self.selected == i,
                    cx,
                    move |s, _| {
                        s.selected = i;
                        let file = profile_path().with_extension("selected");
                        if let Err(e) = std::fs::create_dir_all(file.parent().unwrap())
                            .and_then(|_| std::fs::write(file, i.to_string()))
                        {
                            s.msg = format!("Failed to remember selection: {e}");
                            s.draft = s.saved[i];
                            return;
                        }
                        s.draft = s.saved[i];
                        s.msg = "Saved preset staged · Check the draft before applying.".into()
                    },
                )
                .flex_1(),
            )
        }
        let on = self.draft.0[5] == 1;
        let mut cpu = card().flex_1().child(
            row()
                .justify_between()
                .child(title("CPU   /   DRAFT"))
                .child(
                    row()
                        .child(button("default", "Defaults", false, cx, |s, _| {
                            s.draft = preset(s.selected);
                            s.msg = "Default values staged only.".into()
                        }))
                        .child(button("save", "Save preset", false, cx, |s, _| {
                            let mut saved = s.saved;
                            saved[s.selected] = s.draft;
                            match save_profiles(saved) {
                                Ok(()) => {
                                    s.saved = saved;
                                    s.msg = "Preset saved locally. No hardware changes.".into()
                                }
                                Err(e) => s.msg = format!("Failed to save: {e}"),
                            }
                        })),
                ),
        );
        for i in 0..5 {
            cpu = cpu.child(self.meter(i, cx))
        }
        cpu = cpu
            .child(row().justify_between().child("CPU boost").child(button(
                "boost",
                if on { "Enabled" } else { "Disabled" },
                on,
                cx,
                move |s, _| s.edit(5, (!on) as i32),
            )))
            .child(
                div()
                    .text_color(rgb(if self.draft.0[4] < 0 { GOLD } else { DIM }))
                    .child("CO is experimental. A negative offset can freeze the system."),
            );
        let mut gpu = row();
        for (mode, l) in [
            ("Integrated", "iGPU"),
            ("Hybrid", "Hybrid"),
            ("AsusMuxDgpu", "dGPU"),
        ] {
            gpu = gpu.child(
                button(mode, l, self.gpu == mode, cx, move |s, _| {
                    s.confirm = Some(Graphics(mode))
                })
                .flex_1(),
            )
        }
        let right = col()
            .flex_1()
            .child(
                card()
                    .child(title("GRAPHICS   /   RTX 4070 + RADEON"))
                    .child(format!("Current mode: {}", self.gpu))
                    .child(gpu)
                    .child(
                        div()
                            .text_color(rgb(DIM))
                            .child("Changing GPU may require logout or reboot."),
                    ),
            )
            .child(
                card().child(title("DISPLAY   /   INTERNAL QHD")).child(
                    row()
                        .child(
                            button("low", "60 Hz", false, cx, |s, cx| {
                                s.start(Screen(false), cx)
                            })
                            .flex_1(),
                        )
                        .child(
                            button("high", "165 Hz", false, cx, |s, cx| {
                                s.start(Screen(true), cx)
                            })
                            .flex_1(),
                        ),
                ),
            )
            .child(
                card()
                    .child(title("BATTERY   /   CHARGING"))
                    .child(self.meter(5, cx))
                    .child(button("battery", "Set charge limit", false, cx, |s, cx| {
                        s.start(Charge(s.charge), cx)
                    })),
            );
        let mut auto = card()
            .flex_shrink_0()
            .child(title("CPU AUTOMATION   /   BOOT · RESUME · POWER CHANGE"));
        let mut modes = row();
        for (mode, label) in ["Off", "Last applied", "By power source"]
            .into_iter()
            .enumerate()
        {
            modes = modes.child(button(
                format!("mode{mode}"),
                label,
                self.policy.mode == mode,
                cx,
                move |s, _| s.policy.mode = mode,
            ));
        }
        if self.policy.mode != 0 {
            modes = modes.child(button(
                "auto-co",
                if self.policy.undervolt {
                    "Restore CO: on"
                } else {
                    "Restore CO: off"
                },
                self.policy.undervolt,
                cx,
                |s, _| s.policy.undervolt = !s.policy.undervolt,
            ));
        }
        auto = auto.child(modes);
        if self.policy.mode == 2 {
            let mut sources = row();
            for (i, label) in ["Battery", "USB-C", "Other AC"].into_iter().enumerate() {
                let slot = self.policy.slots[i];
                let x = Policy {
                    profiles: self.saved,
                    ..self.policy
                }
                .target(i)
                .unwrap();
                sources = sources.child(button(
                    format!("source{i}"),
                    format!(
                        "{label}: {} · {} W · CO {}",
                        PROFILES[slot].0, x.0[0], x.0[4]
                    ),
                    false,
                    cx,
                    move |s, _| s.policy.slots[i] = (slot + 1) % 4,
                ));
            }
            auto = auto.child(sources).child(
                "Click to cycle saved presets. Save automation again after editing presets.",
            );
        } else if self.policy.mode == 1 {
            auto=auto.child("Save applies this draft now, then remembers each successful Apply CPU. Restore CO affects future restores only.");
        }
        let status = match self.active {
            None => "Off",
            Some(p) if p.mode == 1 => "Last applied",
            _ => "By power source",
        };
        auto = auto.child(
            row()
                .justify_between()
                .child(format!(
                    "Saved: {status} · Auto CO: {}",
                    if self.active.is_some_and(|p| p.undervolt) {
                        "on"
                    } else {
                        "off"
                    }
                ))
                .child(button(
                    "save-auto",
                    if self.policy.mode == 1 {
                        "Apply & remember"
                    } else {
                        "Save automation"
                    },
                    true,
                    cx,
                    |s, cx| {
                        let mut p = s.policy;
                        p.profiles = s.saved;
                        if p.mode == 1 {
                            p.profiles[0] = s.draft;
                        }
                        if p.mode == 0 {
                            p.undervolt = false;
                        }
                        let a = Configure(p);
                        if p.mode != 0 && (p.undervolt || (p.mode == 1 && s.draft.0[4] < 0)) {
                            s.confirm = Some(a)
                        } else {
                            s.start(a, cx)
                        }
                    },
                )),
        );
        let footer = if let Some(a) = self.confirm {
            let text = match a {
                Configure(p) => format!(
                    "{} Negative CO can freeze the system and lose data.",
                    if p.undervolt {
                        "Enable automatic CO?"
                    } else {
                        "Apply negative CO now?"
                    }
                ),
                Graphics(mode) => format!(
                    "Switch to {mode}? Save work first. iGPU may disconnect external screens."
                ),
                Apply(x) => format!(
                    "Apply CO {}? Instability and data loss are possible. Save work first.",
                    x.0[4]
                ),
                _ => String::new(),
            };
            row()
                .child(div().flex_1().text_color(rgb(GOLD)).child(text))
                .child(button("cancel", "Cancel", false, cx, |_, _| {}))
                .child(button("confirm", "Confirm", true, cx, move |s, cx| {
                    s.start(a, cx)
                }))
        } else {
            row()
                .child(button("safe", "CO 0 + boost off", false, cx, |s, cx| {
                    s.start(Safe, cx)
                }))
                .child(button(
                    "restore",
                    "Restore originals",
                    false,
                    cx,
                    |s, cx| s.start(Restore, cx),
                ))
                .child(div().flex_1())
                .child(button(
                    "apply",
                    if self.busy { "Working…" } else { "Apply CPU" },
                    true,
                    cx,
                    |s, cx| {
                        let a = Apply(s.draft);
                        if !s.draft.valid() {
                            s.msg = "Invalid draft".into()
                        } else if s.draft.0[4] < 0 {
                            s.confirm = Some(a)
                        } else {
                            s.start(a, cx)
                        }
                    },
                ))
        };
        col()
            .id("panel")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(BG))
            .text_color(rgb(0xe9eef4))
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
            .child(stats)
            .child(profiles)
            .child(
                row()
                    .flex_shrink_0()
                    .items_start()
                    .gap_3()
                    .child(cpu)
                    .child(right),
            )
            .child(
                div()
                    .text_color(rgb(if self.msg.starts_with("Failed") {
                        GOLD
                    } else {
                        DIM
                    }))
                    .child(self.msg.clone()),
            )
            .child(footer)
            .child(auto)
    }
}
fn profile_path() -> std::path::PathBuf {
    let root = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join(".config")
        });
    root.join("tuf-control/profiles.json")
}
fn load_profiles() -> [Limits; 4] {
    std::fs::read(profile_path())
        .ok()
        .and_then(|s| serde_json::from_slice::<[Limits; 4]>(&s).ok())
        .filter(|list| list.iter().all(Limits::valid))
        .unwrap_or_else(|| std::array::from_fn(preset))
}
fn save_profiles(saved: [Limits; 4]) -> std::io::Result<()> {
    let p = profile_path();
    std::fs::create_dir_all(p.parent().unwrap())?;
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&saved)?)?;
    std::fs::rename(tmp, p)
}
fn main() {
    Application::new().run(|cx| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        cx.open_window(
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
        )
        .unwrap();
        cx.activate(true);
    })
}
