use super::{BLUE, Editor};
use crate::{CARD, DIM, GOLD, MINT, col, row};
use gpui::{
    Bounds, ClickEvent, Context, Div, Pixels, Point, canvas, div, fill, point, prelude::*, px, rgb,
    size,
};
use std::{cell::RefCell, rc::Rc};

struct Dot {
    index: u8,
    mv: u16,
    mhz: u16,
    color: u32,
}

fn square(center: Point<Pixels>, side: f32) -> Bounds<Pixels> {
    let half = px(side / 2.);
    Bounds::new(center - point(half, half), size(px(side), px(side)))
}

impl Editor {
    fn dots(&self) -> Vec<Dot> {
        let mut dots = Vec::new();
        for r in self.draft.rows() {
            let index = r.index;
            if let Some((p, d)) = r.reported.as_ref().zip(self.draft.at(index)) {
                dots.push(Dot {
                    index,
                    mv: p.base_voltage_mv,
                    mhz: p.base_frequency_mhz,
                    color: GOLD,
                });
                dots.push(Dot {
                    index,
                    mv: p.voltage_mv,
                    mhz: p.frequency_mhz,
                    color: MINT,
                });
                dots.push(Dot {
                    index,
                    mv: p.voltage_mv,
                    mhz: d.frequency_mhz,
                    color: BLUE,
                });
            }
        }
        dots.sort_by_key(|dot| dot.color == BLUE);
        dots
    }

    pub(super) fn chart(&self, cx: &mut Context<Self>) -> Div {
        let dots = self.dots();
        let (lo, hi, bottom, top) = axes(&dots);
        let (first, last) = self.range();
        let anchor = self.anchor;
        let positions = Rc::new(RefCell::new(Vec::new()));
        let targets = Rc::clone(&positions);
        let plot = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let mut hits = targets.borrow_mut();
                hits.clear();
                let origin = bounds.origin + point(px(8.), px(8.));
                let width = bounds.size.width - px(16.);
                let height = bounds.size.height - px(16.);
                for step in 0..=4_u8 {
                    let y = height * (f32::from(step) / 4.);
                    window.paint_quad(fill(
                        Bounds::new(origin + point(px(0.), y), size(width, px(1.))),
                        rgb(0x34_41_50),
                    ));
                }
                for dot in dots {
                    let x = width * (f32::from(dot.mv - lo) / f32::from(hi - lo));
                    let y = height * (f32::from(top - dot.mhz) / f32::from(top - bottom));
                    let center = origin + point(x, y);
                    let side = if dot.color == BLUE {
                        hits.push((center, dot.index));
                        if (first..=last).contains(&dot.index) {
                            let color = if dot.index == anchor {
                                0xff_ff_ff
                            } else {
                                BLUE
                            };
                            window.paint_quad(fill(square(center, 13.), rgb(color)));
                            window.paint_quad(fill(square(center, 10.), rgb(CARD)));
                        }
                        5.
                    } else if dot.color == MINT {
                        8.
                    } else {
                        10.
                    };
                    window.paint_quad(fill(square(center, side), rgb(dot.color)));
                }
            },
        )
        .w_full()
        .h(px(222.));
        col()
            .flex_shrink_0()
            .child(
                row()
                    .flex_wrap()
                    .child(div().text_color(rgb(BLUE)).child("Draft"))
                    .child(div().text_color(rgb(MINT)).child("Reported"))
                    .child(div().text_color(rgb(GOLD)).child("Base reference"))
                    .child(div().text_color(rgb(DIM)).child(format!(
                        "X  {lo}–{hi} mV    Y  {bottom}–{top} MHz · Base is not verified stock"
                    ))),
            )
            .child(
                div()
                    .id("draft-chart")
                    .bg(rgb(CARD))
                    .rounded_md()
                    .cursor_pointer()
                    .child(plot)
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        let distance = |p: Point<Pixels>| {
                            let diff = p - event.position();
                            f32::from(diff.x).hypot(f32::from(diff.y))
                        };
                        let hits = positions.borrow();
                        if let Some(&(center, index)) = hits
                            .iter()
                            .min_by(|a, b| distance(a.0).total_cmp(&distance(b.0)))
                            && distance(center) <= 16.
                        {
                            this.select(index, event.modifiers().shift);
                            cx.notify();
                        }
                    })),
            )
    }
}

fn axes(dots: &[Dot]) -> (u16, u16, u16, u16) {
    let lo = dots
        .iter()
        .map(|p| p.mv)
        .min()
        .unwrap_or_default()
        .saturating_sub(5);
    let hi = dots
        .iter()
        .map(|p| p.mv)
        .max()
        .unwrap_or_default()
        .saturating_add(5);
    let bottom = dots
        .iter()
        .map(|p| p.mhz)
        .min()
        .unwrap_or_default()
        .saturating_sub(60);
    let top = dots
        .iter()
        .map(|p| p.mhz)
        .max()
        .unwrap_or_default()
        .saturating_add(60);
    (lo, hi, bottom, top)
}
