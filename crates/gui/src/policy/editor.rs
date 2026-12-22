use super::super::{DIM, GOLD, MINT, Panel, button, card, col, guarded, row, title};
use gpui::{Context, Div, div, prelude::*, rgb};
use tuf_core::policy::{
    Control, CoolingPolicy, CpuPolicy, CpuSettings, Domain, Epp, GpuPolicy, Layer, PlatformProfile,
    PowerSource,
};

fn source_label(source: PowerSource) -> &'static str {
    match source {
        PowerSource::Ac => "AC",
        PowerSource::UsbC => "USB-C",
        PowerSource::Battery => "Battery",
    }
}

fn platform_label(control: &Control<PlatformProfile>) -> String {
    match control {
        Control::Set(p) => format!("Set ({})", p.as_str()),
        Control::Inherit => "Inherit".to_owned(),
        Control::Stock => "Stock".to_owned(),
        Control::Preserve => "Preserve".to_owned(),
        Control::Unmanaged => "Unmanaged".to_owned(),
    }
}

fn cpu_label(policy: &CpuPolicy) -> String {
    match policy {
        CpuPolicy::Inline(_) => "Inline".to_owned(),
        CpuPolicy::Preset(id) => format!("Preset ({id})"),
        CpuPolicy::Stock => "Stock".to_owned(),
        CpuPolicy::Preserve => "Preserve".to_owned(),
        CpuPolicy::Unmanaged => "Unmanaged".to_owned(),
        CpuPolicy::Inherit => "Inherit".to_owned(),
    }
}

fn epp_label(epp: Epp) -> &'static str {
    match epp {
        Epp::Power => "power",
        Epp::BalancePower => "balance_power",
        Epp::BalancePerformance => "balance_performance",
        Epp::Performance => "performance",
        Epp::Platform => "platform",
    }
}

fn cooling_label(policy: &CoolingPolicy) -> String {
    match policy {
        CoolingPolicy::Factory => "Factory".to_owned(),
        CoolingPolicy::Preset(id) => format!("Preset ({id})"),
        CoolingPolicy::Inline(_) => "Inline curves".to_owned(),
        CoolingPolicy::Preserve => "Preserve".to_owned(),
        CoolingPolicy::Unmanaged => "Unmanaged".to_owned(),
        CoolingPolicy::Inherit => "Inherit".to_owned(),
    }
}

fn gpu_label(policy: &GpuPolicy) -> String {
    match policy {
        GpuPolicy::Preset(id) => format!("Preset ({id})"),
        GpuPolicy::Stock => "Stock".to_owned(),
        GpuPolicy::Preserve => "Preserve (leave LACT alone)".to_owned(),
        GpuPolicy::Unmanaged => "Unmanaged".to_owned(),
        GpuPolicy::Inherit => "Inherit".to_owned(),
    }
}

fn display_label(control: &Control<u16>) -> String {
    match control {
        Control::Set(hz) => format!("Set ({hz} Hz)"),
        Control::Inherit => "Inherit".to_owned(),
        Control::Stock => "Stock".to_owned(),
        Control::Preserve => "Preserve".to_owned(),
        Control::Unmanaged => "Unmanaged".to_owned(),
    }
}

fn cpu_inline_rows(cpu: CpuSettings, cx: &mut Context<Panel>) -> Div {
    let mut section = col()
        .child(title("CPU INLINE   /   NAMED BOUNDED FIELDS"))
        .child(
            row()
                .flex_wrap()
                .child(format!("Sustained: {} W", cpu.sustained_power_w))
                .child(button("pol-stapm-dec", "−", false, cx, |s, _| {
                    s.policy.edit_cpu_power(0, -1);
                }))
                .child(button("pol-stapm-inc", "+", false, cx, |s, _| {
                    s.policy.edit_cpu_power(0, 1);
                }))
                .child(format!("Slow PPT: {} W", cpu.slow_ppt_w))
                .child(button("pol-slow-dec", "−", false, cx, |s, _| {
                    s.policy.edit_cpu_power(1, -1);
                }))
                .child(button("pol-slow-inc", "+", false, cx, |s, _| {
                    s.policy.edit_cpu_power(1, 1);
                }))
                .child(format!("Fast PPT: {} W", cpu.fast_ppt_w))
                .child(button("pol-fast-dec", "−", false, cx, |s, _| {
                    s.policy.edit_cpu_power(2, -1);
                }))
                .child(button("pol-fast-inc", "+", false, cx, |s, _| {
                    s.policy.edit_cpu_power(2, 1);
                })),
        )
        .child(
            row()
                .flex_wrap()
                .child(format!("Tctl limit: {} °C", cpu.temperature_limit_c))
                .child(button("pol-temp-dec", "−", false, cx, |s, _| {
                    s.policy.edit_cpu_temp(-1);
                }))
                .child(button("pol-temp-inc", "+", false, cx, |s, _| {
                    s.policy.edit_cpu_temp(1);
                }))
                .child(format!("CO target: {}", cpu.curve_optimizer_steps))
                .child(button("pol-co-dec", "−5", false, cx, |s, _| {
                    s.policy.edit_cpu_co(-5);
                }))
                .child(button("pol-co-inc", "+5", false, cx, |s, _| {
                    s.policy.edit_cpu_co(5);
                }))
                .child(button(
                    "pol-boost",
                    if cpu.boost { "Boost: On" } else { "Boost: Off" },
                    cpu.boost,
                    cx,
                    |s, _| s.policy.toggle_cpu_boost(),
                ))
                .child(button(
                    "pol-epp",
                    format!("EPP: {}", epp_label(cpu.epp)),
                    false,
                    cx,
                    |s, _| s.policy.cycle_cpu_epp(),
                )),
        );
    if cpu.curve_optimizer_steps < 0 {
        section = section.child(div().text_color(rgb(GOLD)).child(
            "Negative CO is saved data only; clamped to 0 unless undervolt opt-in is enabled.",
        ));
    }
    section
}

fn preset_impact_buttons(layer: &Layer, cx: &mut Context<Panel>) -> Div {
    let mut actions = row().flex_wrap();
    if let CpuPolicy::Preset(id) = &layer.cpu {
        let id = id.clone();
        actions = actions.child(button(
            "pol-users-cpu",
            format!("Who uses CPU preset '{id}'?"),
            false,
            cx,
            move |s, c| s.policy_preset_users(Domain::Cpu, id.clone(), c),
        ));
    }
    if let CoolingPolicy::Preset(id) = &layer.cooling {
        let id = id.clone();
        actions = actions.child(button(
            "pol-users-cooling",
            format!("Who uses cooling preset '{id}'?"),
            false,
            cx,
            move |s, c| s.policy_preset_users(Domain::Cooling, id.clone(), c),
        ));
    }
    if let GpuPolicy::Preset(id) = &layer.gpu {
        let id = id.clone();
        actions = actions.child(button(
            "pol-users-gpu",
            format!("Who uses GPU preset '{id}'?"),
            false,
            cx,
            move |s, c| s.policy_preset_users(Domain::Gpu, id.clone(), c),
        ));
    }
    actions
}

impl Panel {
    pub(super) fn policy_workload_card(&self, cx: &mut Context<Self>) -> Div {
        let Some(store) = &self.policy.draft else {
            return card()
                .flex_shrink_0()
                .child(title("WORKLOAD EDITOR   /   V2 POLICY"))
                .child("No policy loaded yet.");
        };
        let mut list = row().flex_wrap();
        for (id, workload) in &store.workloads {
            let key = id.clone();
            list = list.child(button(
                format!("pol-wl-{id}"),
                format!("{} ({id})", workload.name),
                *id == self.policy.selected,
                cx,
                move |s, _| {
                    s.policy.selected.clone_from(&key);
                    s.policy.layer = None;
                    s.policy.plan = None;
                },
            ));
        }
        let mut manage = row().flex_wrap().child(button(
            "pol-wl-dup",
            "Duplicate workload",
            false,
            cx,
            |s, _| match s.policy.duplicate_selected() {
                Ok(id) => s.policy.notice = format!("Created unsaved draft workload '{id}'"),
                Err(e) => s.policy.notice = e,
            },
        ));
        manage = manage.child(guarded(
            "pol-wl-del",
            "Delete workload",
            self,
            cx,
            |s, _| match s.policy.delete_selected() {
                Ok(()) => s.policy.set_notice("Removed workload from unsaved draft"),
                Err(e) => s.policy.notice = e,
            },
        ));
        let mut view = card()
            .flex_shrink_0()
            .child(title("WORKLOAD EDITOR   /   BASE & POWER-SOURCE VARIANTS"))
            .child(list)
            .child(manage);
        let Some(workload) = self.policy.active_workload() else {
            return view;
        };
        view = view.child(self.policy_layer_tabs(workload, cx));
        if let Some(layer) = self.policy.active_layer() {
            view = view.child(Self::policy_layer_controls(layer, cx));
        }
        if let Some(users) = &self.policy.preset_users {
            let names = if users.workloads.is_empty() {
                "none".to_owned()
            } else {
                users.workloads.join(", ")
            };
            view = view.child(
                div()
                    .text_color(rgb(MINT))
                    .child(format!("Shared preset '{}' users: {names}", users.id)),
            );
        }
        view
    }

    fn policy_layer_tabs(
        &self,
        workload: &tuf_core::policy::Workload,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut layers = row().flex_wrap().child(button(
            "pol-layer-base",
            "Base layer",
            self.policy.layer.is_none(),
            cx,
            |s, _| s.policy.layer = None,
        ));
        for src in [PowerSource::Ac, PowerSource::UsbC, PowerSource::Battery] {
            let exists = workload.variants.contains_key(&src);
            let label = if exists {
                format!("{} variant", source_label(src))
            } else {
                format!("+ {} variant", source_label(src))
            };
            layers = layers.child(button(
                format!("pol-layer-{}", src.as_str()),
                label,
                self.policy.layer == Some(src),
                cx,
                move |s, _| {
                    if exists {
                        s.policy.layer = Some(src);
                    } else {
                        s.policy.toggle_variant(src);
                    }
                },
            ));
        }
        if let Some(src) = self.policy.layer {
            layers = layers.child(button(
                "pol-layer-remove",
                format!("Remove {} variant", source_label(src)),
                false,
                cx,
                move |s, _| s.policy.toggle_variant(src),
            ));
        }
        layers
    }

    fn policy_layer_controls(layer: &Layer, cx: &mut Context<Self>) -> Div {
        let mut section = col().child(
            row()
                .flex_wrap()
                .child(button(
                    "pol-platform",
                    format!("Platform: {}", platform_label(&layer.platform)),
                    false,
                    cx,
                    |s, _| s.policy.cycle_platform(),
                ))
                .child(button(
                    "pol-cpu-mode",
                    format!("CPU: {}", cpu_label(&layer.cpu)),
                    false,
                    cx,
                    |s, _| s.policy.cycle_cpu_mode(),
                ))
                .child(button(
                    "pol-cooling",
                    format!("Cooling: {}", cooling_label(&layer.cooling)),
                    false,
                    cx,
                    |s, _| s.policy.cycle_cooling(),
                ))
                .child(button(
                    "pol-gpu",
                    format!("GPU: {}", gpu_label(&layer.gpu)),
                    false,
                    cx,
                    |s, _| s.policy.cycle_gpu(),
                ))
                .child(button(
                    "pol-hz",
                    format!("Display: {}", display_label(&layer.display_hz)),
                    false,
                    cx,
                    |s, _| s.policy.cycle_display_hz(),
                )),
        );
        if let CpuPolicy::Inline(cpu) = layer.cpu {
            section = section.child(cpu_inline_rows(cpu, cx));
        }
        section.child(preset_impact_buttons(layer, cx))
    }

    pub(super) fn policy_defaults_card(&self, writable: bool, cx: &mut Context<Self>) -> Div {
        let Some(store) = &self.policy.draft else {
            return col();
        };
        let mut defaults = row().flex_wrap();
        for src in [PowerSource::Battery, PowerSource::UsbC, PowerSource::Ac] {
            let target = store
                .source_defaults
                .get(&src)
                .map_or("unset", String::as_str);
            defaults = defaults.child(button(
                format!("pol-default-{}", src.as_str()),
                format!("{} → {target}", source_label(src)),
                false,
                cx,
                move |s, _| s.policy.cycle_source_default(src),
            ));
        }
        let perms = store.permissions;
        let mut perm_row = row()
            .flex_wrap()
            .child(div().text_color(rgb(DIM)).child(format!(
                "Permissions: undervolt={} · auto-undervolt={} · automatic-switching={}",
                if perms.allow_undervolt {
                    "opt-in"
                } else {
                    "locked"
                },
                if perms.allow_auto_undervolt {
                    "opt-in"
                } else {
                    "locked"
                },
                if perms.automatic_switching {
                    "opt-in"
                } else {
                    "locked"
                },
            )));
        if writable {
            perm_row = perm_row
                .child(guarded(
                    "pol-perm-auto",
                    if perms.automatic_switching {
                        "Disable automatic switching"
                    } else {
                        "Enable automatic switching"
                    },
                    self,
                    cx,
                    |s, _| s.policy.toggle_automatic_switching(),
                ))
                .child(guarded(
                    "pol-perm-uv",
                    if perms.allow_undervolt {
                        "Lock undervolt"
                    } else {
                        "Allow undervolt opt-in"
                    },
                    self,
                    cx,
                    |s, _| s.policy.toggle_allow_undervolt(),
                ));
            if perms.allow_undervolt {
                perm_row = perm_row.child(guarded(
                    "pol-perm-auto-uv",
                    if perms.allow_auto_undervolt {
                        "Lock auto-undervolt"
                    } else {
                        "Allow auto-undervolt"
                    },
                    self,
                    cx,
                    |s, _| s.policy.toggle_allow_auto_undervolt(),
                ));
            }
        }
        card()
            .flex_shrink_0()
            .child(title("SOURCE DEFAULTS & PERMISSIONS   /   DRAFT"))
            .child(defaults)
            .child(perm_row)
    }
}
