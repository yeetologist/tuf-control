use super::{Action, EPP, MODES, Panel, Request, button, card, cycle, guarded, row, title};
use gpui::{Div, div, prelude::*, px};
impl Panel {
    fn peripherals(&self, cx: &mut Context<Self>) -> Div {
        let d = &self.draft;
        row()
            .child(button(
                "fan",
                format!("Fans: {}", d.fan),
                false,
                cx,
                |s, _| {
                    cycle(
                        &mut s.draft.fan,
                        &["factory".into(), "unchanged".into()]
                            .into_iter()
                            .chain(s.config.fans.keys().cloned())
                            .collect::<Vec<_>>(),
                    );
                    s.load_fan();
                },
            ))
            .child(button(
                "gpu",
                format!("LACT: {}", d.gpu.as_deref().unwrap_or("unchanged")),
                false,
                cx,
                |s, _| {
                    let mut g = s.draft.gpu.clone().unwrap_or_default();
                    cycle(
                        &mut g,
                        &std::iter::once(String::new())
                            .chain(
                                s.inspect["gpu_profiles"]
                                    .as_str()
                                    .unwrap_or("")
                                    .lines()
                                    .map(String::from),
                            )
                            .collect::<Vec<_>>(),
                    );
                    s.draft.gpu = (!g.is_empty()).then_some(g);
                    s.msg = "Refresh Monitor to discover LACT profiles".into();
                },
            ))
            .child(button(
                "hz",
                format!(
                    "Hz: {}",
                    d.hz.map_or_else(|| "unchanged".into(), |n| n.to_string())
                ),
                false,
                cx,
                |s, _| {
                    s.draft.hz = match s.draft.hz {
                        None => Some(60),
                        Some(60) => Some(165),
                        _ => None,
                    }
                },
            ))
    }
    fn actions(&self, cx: &mut Context<Self>) -> Div {
        row()
            .child(button("duplicate", "Save copy", false, cx, |s, c| {
                let mut n = 1;
                while s.config.profiles.contains_key(&format!("custom-{n}")) {
                    n += 1;
                }
                s.id = format!("custom-{n}");
                s.draft.name = format!("Custom {n}");
                s.config.profiles.insert(s.id.clone(), s.draft.clone());
                s.save(c);
            }))
            .child(button("save", "Save", false, cx, |s, c| {
                s.config.profiles.insert(s.id.clone(), s.draft.clone());
                s.save(c);
            }))
            .when(self.blocked, |view| {
                view.child(button(
                    "recover-first",
                    "Open Recovery",
                    false,
                    cx,
                    |s, _| s.page = 5,
                ))
            })
            .when(!self.blocked, |view| {
                view.child(guarded("apply", "Apply draft", self, cx, |s, c| {
                    s.send(
                        Request::Apply {
                            id: s.id.clone(),
                            draft: Some(s.draft.clone()),
                            pin: false,
                        },
                        c,
                    );
                }))
            })
            .child(button("reload", "Reload", false, cx, |s, c| {
                s.select(s.id.clone());
                s.send(Request::Status, c);
            }))
            .child(if self.config.allow_co {
                "CO experimental"
            } else {
                "CO locked at 0"
            })
    }
    pub(super) fn workload(&self, cx: &mut Context<Self>) -> Div {
        let mut list = row().flex_wrap();
        for (k, v) in &self.config.profiles {
            let id = k.clone();
            list = list.child(button(
                format!("profile-{k}"),
                v.name.clone(),
                *k == self.id,
                cx,
                move |s, _| s.select(id.clone()),
            ));
        }
        let d = &self.draft;
        let mut content = card().flex_shrink_0();
        content = content.child(list).child(
            row()
                .child(title("CPU   /   POWER"))
                .child(button(
                    "adv",
                    if self.advanced { "Advanced" } else { "Simple" },
                    self.advanced,
                    cx,
                    |s, _| s.advanced = !s.advanced,
                ))
                .child(button(
                    "mode",
                    format!("Platform: {}", d.mode),
                    false,
                    cx,
                    |s, _| cycle(&mut s.draft.mode, &MODES.map(String::from)),
                ))
                .child(button("epp", d.epp.clone(), false, cx, |s, _| {
                    cycle(&mut s.draft.epp, &EPP.map(String::from));
                }))
                .child(button(
                    "boost",
                    if d.cpu.0[5] == 1 {
                        "Boost on"
                    } else {
                        "Boost off"
                    },
                    d.cpu.0[5] == 1,
                    cx,
                    |s, _| s.draft.cpu.0[5] ^= 1,
                )),
        );
        if !self.advanced && (d.cpu.0[0] != d.cpu.0[1] || d.cpu.0[1] != d.cpu.0[2]) {
            content = content.child(format!(
                "Mixed limits {:?} W • moving STAPM sets all three",
                &d.cpu.0[..3]
            ));
        }
        for i in 0..5 {
            if self.advanced || !matches!(i, 1 | 2) {
                content = content.child(self.meter(i, cx));
            }
        }
        content = content.child(self.peripherals(cx)).child(self.actions(cx));
        content
    }
    pub(super) fn cooling(&self, cx: &mut Context<Self>) -> Div {
        let d = &self.draft;
        let mut content = card().flex_shrink_0();
        content = content
            .child(title("EIGHT-POINT CURVE   /   PERCENT DUTY"))
            .child(format!(
                "{}  •  {}  •  Save changes the shared preset; reapply to activate",
                d.name, d.fan
            ));
        for i in 0..8 {
            let mut line = row();
            for (j, (label, v)) in [
                ("°C", self.fan.temp[i]),
                ("CPU", self.fan.cpu[i]),
                ("GPU", self.fan.gpu[i]),
            ]
            .iter()
            .enumerate()
            {
                line = line.child(div().w(px(90.)).child(format!("{label}  {v}")));
                for (sign, delta) in [("−", -1), ("+", 1)] {
                    line = line.child(button(
                        format!("pt{i}{j}{sign}"),
                        sign,
                        false,
                        cx,
                        move |s, _| {
                            let p = match j {
                                0 => &mut s.fan.temp,
                                1 => &mut s.fan.cpu,
                                _ => &mut s.fan.gpu,
                            };
                            p[i] = p[i].saturating_add_signed(delta).min(100);
                        },
                    ));
                }
            }
            content = content.child(line);
        }
        content = content.child(guarded(
            "save-fan",
            "Save shared preset",
            self,
            cx,
            |s, c| {
                if s.config.fans.contains_key(&s.draft.fan) && s.fan.valid() {
                    s.config.fans.insert(s.draft.fan.clone(), s.fan.clone());
                    s.save(c);
                } else {
                    s.msg = "Select a named curve and check temperature and duty ordering".into();
                }
            },
        ));
        content
    }
    pub(super) fn automation(&self, cx: &mut Context<Self>) -> Div {
        let mut content = card().flex_shrink_0();
        content = content.child(title("AUTOMATION   /   NEXT POWER EVENT"));
        for (i, k) in ["Battery", "USB-C", "Barrel"].iter().enumerate() {
            content = content.child(button(
                *k,
                format!("{k}  →  {}", self.config.mapping[i]),
                false,
                cx,
                move |s, _| {
                    cycle(
                        &mut s.config.mapping[i],
                        &s.config.profiles.keys().cloned().collect::<Vec<_>>(),
                    );
                },
            ));
        }
        content = content
            .child(button(
                "auto",
                if self.config.automatic {
                    "Auto on"
                } else {
                    "Auto off"
                },
                self.config.automatic,
                cx,
                |s, _| s.config.automatic = !s.config.automatic,
            ))
            .child(guarded(
                "save-auto",
                "Save automation",
                self,
                cx,
                Self::save,
            ))
            .child(title("UNDERVOLT   /   EXPERIMENTAL • FREEZES POSSIBLE"))
            .child(guarded(
                "co",
                if self.config.allow_co {
                    "Lock CO at zero"
                } else {
                    "Allow negative CO"
                },
                self,
                cx,
                |s, c| {
                    s.config.allow_co = !s.config.allow_co;
                    s.config.restore_co = false;
                    s.save(c);
                },
            ));
        if self.config.allow_co {
            content = content.child(guarded(
                "co-auto",
                if self.config.restore_co {
                    "Stop automatic CO"
                } else {
                    "Restore negative CO automatically"
                },
                self,
                cx,
                |s, c| {
                    s.config.restore_co = !s.config.restore_co;
                    s.save(c);
                },
            ));
        }
        content
    }
    pub(super) fn devices(&self, cx: &mut Context<Self>) -> Div {
        let mut content = card().flex_shrink_0();
        content = content
            .child(self.meter(5, cx))
            .child(button("charge", "Apply charge limit", false, cx, |s, c| {
                s.device(Action::Charge(s.charge), c);
            }))
            .child(title("PANEL"))
            .child(
                row()
                    .child(button("60", "60 Hz", false, cx, |s, c| {
                        s.device(Action::Screen(false), c);
                    }))
                    .child(button("165", "165 Hz", false, cx, |s, c| {
                        s.device(Action::Screen(true), c);
                    })),
            )
            .child(title("GPU MODE   /   MAY REQUIRE LOGOUT OR REBOOT"));
        for mode in ["Hybrid", "Integrated", "AsusMuxDgpu"] {
            content = content.child(guarded(mode, mode, self, cx, move |s, c| {
                s.device(Action::Graphics(mode), c);
            }));
        }
        content
    }
    pub(super) fn recovery(&self, cx: &mut Context<Self>) -> Div {
        let description = concat!(
            "Disable automation, request CO 0, turn boost off and revert ",
            "the current fan mode to firmware control."
        );
        card()
            .flex_shrink_0()
            .child(title("RECOVERY   /   GPU TUNING UNCHANGED"))
            .child(description)
            .child(guarded("safe", "Safe mode", self, cx, |s, c| {
                s.send(Request::Safe, c);
            }))
            .child(guarded(
                "restore",
                "Restore boot-session CPU snapshot",
                self,
                cx,
                |s, c| {
                    s.send(Request::Restore, c);
                },
            ))
            .child("Benchmark from a terminal: tufctl benchmark baseline")
    }
}
