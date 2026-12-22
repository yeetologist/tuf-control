use super::{Panel, Request, button, card, status::Snapshot, title};
use gpui::{Context, Div, prelude::*};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tuf_core::{benchmark::gpu::Mode, powerd::Preview};
use tuf_protocol::BootInstant;

#[derive(Default)]
pub(super) struct Trial {
    pub preview: Option<(BootInstant, Preview)>,
    pub cancel: Option<Arc<AtomicBool>>,
    result: String,
    native: Option<Mode>,
    live: Arc<std::sync::Mutex<String>>,
    pub(super) confirm: Option<(BootInstant, Mode)>,
}
impl Drop for Trial {
    fn drop(&mut self) {
        if let Some(token) = &self.cancel {
            token.store(true, Ordering::Release);
        }
    }
}
impl Panel {
    fn preview_render(&mut self, cx: &mut Context<Self>) {
        self.powerd_preview = None;
        self.render = Trial::default();
        self.busy = true;
        self.render.result = "Checking renderer and AC prerequisites…".into();
        let requested = BootInstant::now();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { tuf_render::preview() })
                .await;
            let _ = this.update(cx, |p, cx| {
                p.busy = false;
                p.render.result.clear();
                match result {
                    Ok(preview) => p.render.preview = Some((requested, preview)),
                    Err(e) => p.render.result = format!("Unavailable: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn start_render(&mut self, expected: &Preview, cx: &mut Context<Self>) {
        let Some((time, p)) = self.render.preview.take() else {
            return;
        };
        if &p != expected
            || time.elapsed().as_secs() >= 15
            || !self
                .controller
                .permits(&Request::PowerdPreview { workload: None })
        {
            return;
        }
        let token = Arc::new(AtomicBool::new(false));
        self.render.cancel = Some(Arc::clone(&token));
        self.busy = true;
        cx.spawn(async move |this,cx|{
            let result=cx.background_executor().spawn(async move {tuf_render::run(p,&token)}).await;
            let _=this.update(cx, |panel,cx|{
                panel.busy=false;
                panel.render.cancel=None;
                panel.render.result=match result{
                    Ok(data)=>{
                        let report = &data["report"];
                        format!(
                            "{} frames in {} ms · {} FPS average · 55 W restored · Not a stability test",
                            report["frames"],report["duration_ms"],report["fps_avg"]
                        )
                    }
                    Err(e)=>format!("Stopped: {e}"),
                };
                panel.send(Request::Status,cx);
                cx.notify();
            });
        }).detach();
    }
    pub(super) fn running_render(&self, cx: &mut Context<Self>) -> Div {
        let stopping = self
            .render
            .cancel
            .as_ref()
            .is_some_and(|t| t.load(Ordering::Acquire));
        let native = self.render.native.is_some();
        card()
            .child(title(if native {
                "NATIVE GPU BENCHMARK"
            } else {
                "GPU VERIFICATION   /   DYNAMIC BOOST"
            }))
            .child(if let Some(mode) = self.render.native {
                let live = self
                    .render
                    .live
                    .lock()
                    .map(|v| v.clone())
                    .unwrap_or_default();
                format!("{} · Stay on AC · {live}", mode.label())
            } else {
                "Checking safety, rendering for 5 seconds and verifying restoration. Stay on AC."
                    .to_owned()
            })
            .child(
                gpui::div()
                    .id("render-cancel")
                    .cursor_pointer()
                    .p_3()
                    .bg(gpui::rgb(super::GOLD))
                    .text_color(gpui::rgb(super::BG))
                    .child(if stopping {
                        "Stopping · Waiting for controller"
                    } else if native {
                        "Cancel GPU benchmark"
                    } else {
                        "Cancel render and restore"
                    })
                    .on_click(cx.listener(|p, _, _, cx| {
                        if let Some(token) = &p.render.cancel {
                            token.store(true, Ordering::Release);
                        }
                        cx.notify();
                    })),
            )
    }
    pub(super) fn render_card(&self, s: &Snapshot, cx: &mut Context<Self>) -> Div {
        let mut view=card().flex_shrink_0().child(title("GPU VERIFICATION   /   EXPERIMENTAL"))
            .child("FurMark Vulkan · 800×600 · 5 s · NVIDIA Dynamic Boost · GPU stress, not a stability test")
            .child(self.render.result.clone());
        if !s.fresh()
            || !self
                .controller
                .permits(&Request::PowerdPreview { workload: None })
        {
            return view;
        }
        if let Some((time, preview)) = &self.render.preview
            && time.elapsed().as_secs() < 15
        {
            let expected = preview.clone();
            view = view
                .child(format!(
                    "{} · Starts powerd and saturates GPU. Save work, clear vents and supervise.",
                    preview.address
                ))
                .child(button(
                    "render-start",
                    "Confirm GPU stress + Dynamic Boost",
                    true,
                    cx,
                    move |p, c| p.start_render(&expected, c),
                ));
        } else {
            view = view.child(button(
                "render-preview",
                "Preview supervised render",
                false,
                cx,
                Self::preview_render,
            ));
        }
        view
    }
}

#[test]
fn closing_panel_revokes_render_permission() {
    let token = Arc::new(AtomicBool::new(false));
    let mut session = Trial::default();
    session.cancel = Some(Arc::clone(&token));
    drop(session);
    assert!(token.load(Ordering::Acquire));
}

impl Panel {
    pub(super) fn native_card(&self, s: &Snapshot, cx: &mut Context<Self>) -> Div {
        let view = card()
            .flex_shrink_0()
            .child(title("GPU BENCHMARK   /   NATIVE"))
            .child(tuf_render::native::SCOPE)
            .child(self.render.result.clone());
        if !s.fresh() || self.busy {
            return view;
        }
        if let Some((time, mode)) = self.render.confirm
            && time.elapsed().as_secs() < 15
            && tuf_render::native::available(&s.data, mode)
        {
            view.when(mode == Mode::BoostQuick, |v| v.child("Starts temporary NVIDIA Dynamic Boost; checks return to 55 W. If cancelled, check Dynamic Boost status."))
                .child("Save work, stay on AC, clear the vents and supervise. One run cannot prove stability.")
                .child(button("native-run",format!("Confirm GPU load: {}",mode.label()),true,cx,move |p,c|p.native_run(mode,c)))
                .child(button("native-back","Change test",false,cx,|p,_|p.render.confirm=None))
        } else {
            let mut choices = super::row().flex_wrap();
            for mode in Mode::ALL {
                if tuf_render::native::available(&s.data, mode) {
                    choices = choices.child(button(
                        mode.label(),
                        mode.label(),
                        false,
                        cx,
                        move |p, _| p.render.confirm = Some((BootInstant::now(), mode)),
                    ));
                }
            }
            view.child("Choose a test to review before starting")
                .child(choices)
        }
    }
    fn native_run(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.busy
            || self
                .render
                .confirm
                .take()
                .is_none_or(|(t, selected)| selected != mode || t.elapsed().as_secs() >= 15)
            || !self.controller.permits(&Request::BenchmarkGpu { mode })
        {
            return;
        }
        let token = Arc::new(AtomicBool::new(false));
        self.render.native = Some(mode);
        self.render.live = Arc::new(std::sync::Mutex::new(
            "Checking sensors and preparing Vulkan…".to_owned(),
        ));
        let live = Arc::clone(&self.render.live);
        self.render.cancel = Some(Arc::clone(&token));
        self.busy = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    tuf_render::native::run(mode, &token, |line| {
                        if let Ok(mut text) = live.lock() {
                            *text = line;
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.busy = false;
                let cancelled = panel
                    .render
                    .cancel
                    .take()
                    .is_some_and(|c| c.load(Ordering::Acquire));
                panel.render.native = None;
                panel.render.result = match result {
                    _ if cancelled => "GPU test cancelled".to_owned(),
                    Ok(data) => tuf_render::native::summary(&data),
                    Err(e) => format!("Stopped: {e}"),
                };
                panel.send(Request::Status, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
