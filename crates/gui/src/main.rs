use gpui::{prelude::*, *};
use serde_json::Value;
use std::time::Duration;
use tuf_core::{Config, EPP, Fan, MODES, Profile};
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
    inspect: Value,
}
const MINT: u32 = 0x70e4be;
const DIM: u32 = 0x9baaba;
const BG: u32 = 0x101419;
const CARD: u32 = 0x191f27;
const GOLD: u32 = 0xffbd72;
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
fn cycle(s: &mut String, choices: Vec<String>) {
    let i = choices.iter().position(|x| x == s).map_or(0, |i| i + 1);
    *s = choices[i % choices.len()].clone()
}
impl Panel {
    fn select(&mut self, id: String) {
        self.id = id;
        self.draft = self.config.profiles[&self.id].clone();
        self.load_fan();
        self.msg = "Preview • Apply changes hardware; Save only stores a draft".into()
    }
    fn load_fan(&mut self) {
        self.fan = self
            .config
            .fans
            .get(&self.draft.fan)
            .cloned()
            .unwrap_or_else(|| Config::default().fans["turbo_rust"].clone())
    }
    fn new(cx: &mut Context<Self>) -> Self {
        let c = Config::default();
        let stats = system::stats();
        let charge = stats[5].trim_end_matches('%').parse().unwrap_or(80);
        let mut app = Self {
            draft: c.profiles["balanced"].clone(),
            fan: c.fans["turbo_rust"].clone(),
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
            inspect: Value::Null,
        };
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(if system::ac() { 3 } else { 9 }))
                    .await;
                let (s, f) = cx
                    .background_executor()
                    .spawn(async { (system::stats(), system::fans()) })
                    .await;
                if this
                    .update(cx, |app, cx| {
                        app.stats = s;
                        app.rpms = f;
                        cx.notify()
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
                    message.push_str(&e)
                }
                Ok((message, inspect.then_some(v)))
            },
            cx,
        )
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
                    s.active = if v["blocked"] == true {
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
                        s.select(id)
                    }
                }
                match result {
                    Ok((m, v)) => {
                        s.msg = m;
                        if let Some(i) = v {
                            s.inspect = i
                        }
                    }
                    Err(e) => s.msg = format!("Failed: {e}"),
                };
                cx.notify()
            });
        })
        .detach()
    }
    fn device(&mut self, a: Action, cx: &mut Context<Self>) {
        self.work(move || system::execute(a).map(|s| (s, None)), cx)
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        self.send(
            Request::Save {
                config: self.config.clone(),
            },
            cx,
        )
    }
    fn edit(&mut self, i: usize, v: i32) {
        let a = &mut self.draft.cpu.0;
        a[i] = v;
        match i {
            0 if !self.advanced => {
                a[1] = v;
                a[2] = v
            }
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
        self.msg = "Draft changed · Apply to send these settings.".into();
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
        let v = if i == 5 {
            self.charge
        } else {
            self.draft.cpu.0[i]
        };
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
                f(s, c)
            } else {
                s.confirm = Some(id.into());
                s.msg =
                    "Confirm only after saving work • changes hardware or shared settings".into()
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
                    s.send(Request::Inspect, c)
                }
            }))
        }
        let mut list = row().flex_wrap();
        for (k, v) in &self.config.profiles {
            let id = k.clone();
            list = list.child(button(
                format!("profile-{k}"),
                v.name.clone(),
                *k == self.id,
                cx,
                move |s, _| s.select(id.clone()),
            ))
        }
        let d = &self.draft;
        let mut content = card().flex_shrink_0();
        match self.page{
0=>{content=content.child(list).child(row().child(title("CPU   /   POWER")).child(button("adv",if self.advanced{"Advanced"}else{"Simple"},self.advanced,cx,|s,_|s.advanced= !s.advanced)).child(button("mode",format!("Platform: {}",d.mode),false,cx,|s,_|cycle(&mut s.draft.mode,MODES.map(String::from).to_vec()))).child(button("epp",d.epp.clone(),false,cx,|s,_|cycle(&mut s.draft.epp,EPP.map(String::from).to_vec()))).child(button("boost",if d.cpu.0[5]==1{"Boost on"}else{"Boost off"},d.cpu.0[5]==1,cx,|s,_|s.draft.cpu.0[5]^=1)));
 if !self.advanced && (d.cpu.0[0]!=d.cpu.0[1]||d.cpu.0[1]!=d.cpu.0[2]){content=content.child(format!("Mixed limits {:?} W • moving STAPM sets all three",&d.cpu.0[..3]))}
 for i in 0..5{if self.advanced||!matches!(i,1|2){content=content.child(self.meter(i,cx))}}
 content=content.child(row().child(button("fan",format!("Fans: {}",d.fan),false,cx,|s,_|{cycle(&mut s.draft.fan,["factory".into(),"unchanged".into()].into_iter().chain(s.config.fans.keys().cloned()).collect());s.load_fan()})).child(button("gpu",format!("LACT: {}",d.gpu.as_deref().unwrap_or("unchanged")),false,cx,|s,_|{let mut g=s.draft.gpu.clone().unwrap_or_default();cycle(&mut g,std::iter::once(String::new()).chain(s.inspect["gpu_profiles"].as_str().unwrap_or("").lines().map(String::from)).collect());s.draft.gpu=(!g.is_empty()).then_some(g);s.msg="Refresh Monitor to discover LACT profiles".into()})).child(button("hz",format!("Hz: {}",d.hz.map_or("unchanged".into(),|n|n.to_string())),false,cx,|s,_|s.draft.hz=match s.draft.hz{None=>Some(60),Some(60)=>Some(165),_=>None})))
.child(row().child(button("duplicate","Save copy",false,cx,|s,c|{let mut n=1;while s.config.profiles.contains_key(&format!("custom-{n}")){n+=1}s.id=format!("custom-{n}");s.draft.name=format!("Custom {n}");s.config.profiles.insert(s.id.clone(),s.draft.clone());s.save(c)})).child(button("save","Save",false,cx,|s,c|{s.config.profiles.insert(s.id.clone(),s.draft.clone());s.save(c)})).child(guarded("apply","Apply draft",self,cx,|s,c|s.send(Request::Apply{id:s.id.clone(),draft:Some(s.draft.clone()),pin:false},c))).child(button("reload","Reload",false,cx,|s,c|{s.select(s.id.clone());s.send(Request::Status,c)})).child(if self.config.allow_co{"CO experimental"}else{"CO locked at 0"}));},
1=>{content=content.child(title("EIGHT-POINT CURVE   /   PERCENT DUTY")).child(format!("{}  •  {}  •  Save changes the shared preset; reapply to activate",d.name,d.fan));for i in 0..8{let mut line=row();for (j,(label,v))in [("°C",self.fan.temp[i]),("CPU",self.fan.cpu[i]),("GPU",self.fan.gpu[i])].iter().enumerate(){line=line.child(div().w(px(90.)).child(format!("{label}  {v}")));for (sign,delta) in [("−",-1),("+",1)]{line=line.child(button(format!("pt{i}{j}{sign}"),sign,false,cx,move|s,_|{let p=match j{0=>&mut s.fan.temp,1=>&mut s.fan.cpu,_=>&mut s.fan.gpu};p[i]=p[i].saturating_add_signed(delta).min(100)}))}}content=content.child(line)}content=content.child(guarded("save-fan","Save shared preset",self,cx,|s,c|{if s.config.fans.contains_key(&s.draft.fan)&&s.fan.valid(){s.config.fans.insert(s.draft.fan.clone(),s.fan.clone());s.save(c)}else{s.msg="Select a named curve and check temperature and duty ordering".into()}}));},
2=>{content=content.child(title("AUTOMATION   /   NEXT POWER EVENT"));for (i,k)in["Battery","USB-C","Barrel"].iter().enumerate(){content=content.child(button(*k,format!("{k}  →  {}",self.config.mapping[i]),false,cx,move|s,_|cycle(&mut s.config.mapping[i],s.config.profiles.keys().cloned().collect())))}content=content.child(button("auto",if self.config.automatic{"Auto on"}else{"Auto off"},self.config.automatic,cx,|s,_|s.config.automatic= !s.config.automatic)).child(guarded("save-auto","Save automation",self,cx,|s,c|s.save(c))).child(title("UNDERVOLT   /   EXPERIMENTAL • FREEZES POSSIBLE")).child(guarded("co",if self.config.allow_co{"Lock CO at zero"}else{"Allow negative CO"},self,cx,|s,c|{s.config.allow_co= !s.config.allow_co;s.config.restore_co=false;s.save(c)}));if self.config.allow_co{content=content.child(guarded("co-auto",if self.config.restore_co{"Stop automatic CO"}else{"Restore negative CO automatically"},self,cx,|s,c|{s.config.restore_co= !s.config.restore_co;s.save(c)}))}},
3=>{content=content.child(self.meter(5,cx)).child(button("charge","Apply charge limit",false,cx,|s,c|s.device(Action::Charge(s.charge),c))).child(title("PANEL")).child(row().child(button("60","60 Hz",false,cx,|s,c|s.device(Action::Screen(false),c))).child(button("165","165 Hz",false,cx,|s,c|s.device(Action::Screen(true),c)))).child(title("GPU MODE   /   MAY REQUIRE LOGOUT OR REBOOT"));for mode in ["Hybrid","Integrated","AsusMuxDgpu"]{content=content.child(guarded(mode,mode,self,cx,move|s,c|s.device(Action::Graphics(mode),c)))}},
4=>{content=content.child(button("inspect","Refresh readbacks",false,cx,|s,c|s.send(Request::Inspect,c)));if let Some(map)=self.inspect.as_object(){for (k,v) in map{content=content.child(row().child(title("•")).child(format!("{k}   {v}")))}}},
_=>{content=content.child(title("RECOVERY   /   GPU TUNING UNCHANGED")).child("Disable automation, request CO 0, turn boost off and revert the current fan mode to firmware control.").child(guarded("safe","Safe mode",self,cx,|s,c|s.send(Request::Safe,c))).child(guarded("restore","Restore boot-session CPU snapshot",self,cx,|s,c|s.send(Request::Restore,c))).child("Benchmark from a terminal: tufctl benchmark baseline")}}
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
            .child(div().text_color(rgb(GOLD)).child(self.msg.clone()))
            .child(content)
    }
}
fn main() {
    gpui_platform::application().run(|cx| {
        cx.on_window_closed(|cx, _| {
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
        .detach_and_log_err(cx);
        cx.activate(true);
    })
}
