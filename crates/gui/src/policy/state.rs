use serde_json::Value;
use tuf_core::{
    Config,
    policy::{
        Control, CoolingPolicy, CoolingPreset, CpuPolicy, CpuSettings, Domain, Epp, ExecutionPlan,
        GpuPolicy, Layer, MigrationReport, PlatformProfile, PolicyStore, PowerSource, StepStatus,
        Workload, sanitize_import,
    },
};
use tuf_protocol::Request;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HistoryItem {
    pub revision: u64,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlanPreview {
    pub from_draft: bool,
    pub plan: ExecutionPlan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PresetUsers {
    pub domain: Domain,
    pub id: String,
    pub workloads: Vec<String>,
}

#[derive(Clone, Debug)]
pub(super) struct ImportPreview {
    pub store: PolicyStore,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub(super) struct MigratePreview {
    pub legacy: Config,
    pub report: MigrationReport,
}

#[derive(Default)]
pub(crate) struct State {
    pub(super) loaded: Option<PolicyStore>,
    pub(super) persisted: bool,
    pub(super) writable: bool,
    pub(super) history_count: usize,
    pub(super) history: Vec<HistoryItem>,
    pub(super) draft: Option<PolicyStore>,
    pub(super) selected: String,
    pub(super) layer: Option<PowerSource>,
    pub(super) preview_source: Option<PowerSource>,
    pub(super) plan: Option<PlanPreview>,
    pub(super) preset_users: Option<PresetUsers>,
    pub(super) export_json: Option<(String, String)>,
    pub(super) import_candidate: Option<ImportPreview>,
    pub(super) migrate_candidate: Option<MigratePreview>,
    pub(super) stale_conflict: Option<String>,
    pub(super) notice: String,
}

impl State {
    pub(super) fn set_notice(&mut self, text: &str) {
        text.clone_into(&mut self.notice);
    }

    pub(crate) const fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    pub fn clear_transient(&mut self) {
        self.plan = None;
        self.preset_users = None;
        self.export_json = None;
        self.import_candidate = None;
        self.migrate_candidate = None;
        self.stale_conflict = None;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn apply_status(&mut self, value: &Value, preserve_draft: bool) -> Result<(), String> {
        let store: PolicyStore = serde_json::from_value(value["store"].clone())
            .map_err(|e| format!("Invalid policy status payload: {e}"))?;
        if !store.valid() {
            return Err("Controller returned an invalid policy store".to_owned());
        }
        self.persisted = value["persisted"] == true;
        self.writable = value["writable"] == true;
        self.history_count =
            usize::try_from(value["history_count"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX);
        self.loaded = Some(store.clone());
        self.stale_conflict = None;
        if !preserve_draft || self.draft.is_none() {
            self.draft = Some(store);
            self.plan = None;
        }
        self.ensure_selection();
        Ok(())
    }

    pub fn apply_history(&mut self, value: &Value) -> Result<(), String> {
        let entries = value["entries"]
            .as_array()
            .ok_or_else(|| "Invalid policy history payload".to_owned())?;
        let mut items = Vec::with_capacity(entries.len());
        for entry in entries {
            let revision = entry["revision"]
                .as_u64()
                .ok_or_else(|| "Missing revision in policy history".to_owned())?;
            let note = entry["note"].as_str().unwrap_or("").to_owned();
            items.push(HistoryItem { revision, note });
        }
        self.history_count = items.len();
        self.history = items;
        Ok(())
    }

    pub fn apply_plan(&mut self, value: &Value, from_draft: bool) -> Result<(), String> {
        let plan: ExecutionPlan = serde_json::from_value(value.clone())
            .map_err(|e| format!("Invalid policy plan payload: {e}"))?;
        self.plan = Some(PlanPreview { from_draft, plan });
        Ok(())
    }

    pub fn apply_export(&mut self, id: String, value: &Value) -> Result<(), String> {
        let pretty = serde_json::to_string_pretty(value)
            .map_err(|e| format!("Cannot format exported workload: {e}"))?;
        self.export_json = Some((id, pretty));
        Ok(())
    }

    pub fn apply_preset_users(&mut self, value: &Value) -> Result<(), String> {
        let domain: Domain = serde_json::from_value(value["domain"].clone())
            .map_err(|e| format!("Invalid preset domain: {e}"))?;
        let id = value["id"]
            .as_str()
            .ok_or_else(|| "Missing preset id".to_owned())?
            .to_owned();
        let workloads = value["workloads"]
            .as_array()
            .ok_or_else(|| "Missing preset workloads list".to_owned())?
            .iter()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect();
        self.preset_users = Some(PresetUsers {
            domain,
            id,
            workloads,
        });
        Ok(())
    }

    pub fn apply_migrate_dry_run(&mut self, legacy: Config, value: &Value) -> Result<(), String> {
        if value["dry_run"] != true || value["saved"] != false {
            return Err("Unexpected migration dry-run response".to_owned());
        }
        let report: MigrationReport = serde_json::from_value(value["report"].clone())
            .map_err(|e| format!("Invalid migration report: {e}"))?;
        self.migrate_candidate = Some(MigratePreview { legacy, report });
        Ok(())
    }

    pub fn stage_import_json(&mut self, raw: &str) -> Result<usize, String> {
        let incoming: PolicyStore =
            serde_json::from_str(raw).map_err(|e| format!("Malformed v2 policy JSON: {e}"))?;
        if !incoming.valid() {
            return Err("Imported v2 policy store failed validation".to_owned());
        }
        let report = sanitize_import(incoming.clone())?;
        let count = report.store.workloads.len();
        self.import_candidate = Some(ImportPreview {
            store: incoming,
            warnings: report.warnings,
        });
        Ok(count)
    }

    pub fn parse_legacy_json(raw: &str) -> Result<Config, String> {
        let legacy: Config =
            serde_json::from_str(raw).map_err(|e| format!("Malformed legacy v1 JSON: {e}"))?;
        if !legacy.valid() {
            return Err("Legacy v1 configuration failed validation".to_owned());
        }
        Ok(legacy)
    }

    pub fn is_dirty(&self) -> bool {
        self.draft.is_some() && self.draft != self.loaded
    }

    pub fn is_stale(&self, status_data: &Value) -> bool {
        if self.stale_conflict.is_some() {
            return true;
        }
        let Some(loaded) = &self.loaded else {
            return false;
        };
        status_data["automation"]["revision"]
            .as_u64()
            .is_some_and(|rev| rev != loaded.revision)
    }

    pub fn validation_error(&self) -> Option<String> {
        let store = self.draft.as_ref()?;
        if store.valid() {
            return None;
        }
        if !store.permissions.valid() {
            return Some(
                "Invalid permissions: automatic undervolt requires undervolt opt-in".to_owned(),
            );
        }
        if store
            .source_defaults
            .values()
            .any(|id| !store.workloads.contains_key(id))
        {
            return Some("Source defaults reference a missing workload".to_owned());
        }
        if let Some(id) = store
            .workloads
            .iter()
            .find(|(_, w)| !store.valid_workload(w))
            .map(|(id, _)| id)
        {
            return Some(format!("Workload '{id}' failed policy validation"));
        }
        Some("Draft policy store failed validation".to_owned())
    }

    pub fn plan_request(&self, use_draft: bool) -> Result<Request, String> {
        let store = if use_draft {
            self.draft.as_ref()
        } else {
            self.loaded.as_ref()
        }
        .ok_or_else(|| "Load policy first".to_owned())?;
        let workload = store
            .workloads
            .get(&self.selected)
            .ok_or_else(|| format!("Unknown workload '{}'", self.selected))?;
        if use_draft && !store.valid_workload(workload) {
            return Err(format!(
                "Draft workload '{}' is invalid and cannot be planned",
                self.selected
            ));
        }
        Ok(Request::PolicyPlan {
            id: self.selected.clone(),
            draft: use_draft.then(|| workload.clone()),
            source: self.preview_source,
        })
    }

    pub fn save_request(
        &self,
        writable: bool,
        status_data: &Value,
        note: Option<String>,
    ) -> Result<Request, String> {
        if !writable {
            return Err("Read-only mode: saving policy requires Managed mode".to_owned());
        }
        if self.is_stale(status_data) {
            return Err("Policy revision is stale; reload before saving".to_owned());
        }
        if let Some(err) = self.validation_error() {
            return Err(err);
        }
        let store = self
            .draft
            .as_ref()
            .ok_or_else(|| "Load policy first".to_owned())?;
        Ok(Request::PolicySave {
            store: store.clone(),
            note,
        })
    }

    pub fn restore_request(&self, writable: bool, revision: u64) -> Result<Request, String> {
        if !writable {
            return Err("Read-only mode: restoring revisions requires Managed mode".to_owned());
        }
        if !self.history.iter().any(|entry| entry.revision == revision) {
            return Err(format!("Revision {revision} is not in loaded history"));
        }
        Ok(Request::PolicyRestoreRevision { revision })
    }

    pub fn import_request(&self, writable: bool) -> Result<Request, String> {
        if !writable {
            return Err("Read-only mode: importing policy requires Managed mode".to_owned());
        }
        let candidate = self
            .import_candidate
            .as_ref()
            .ok_or_else(|| "Stage a valid v2 policy JSON first".to_owned())?;
        if !candidate.store.valid() {
            return Err("Staged import store failed validation".to_owned());
        }
        Ok(Request::PolicyImport {
            store: candidate.store.clone(),
        })
    }

    pub fn migrate_apply_request(&self, writable: bool) -> Result<Request, String> {
        if !writable {
            return Err("Read-only mode: applying migration requires Managed mode".to_owned());
        }
        let candidate = self
            .migrate_candidate
            .as_ref()
            .ok_or_else(|| "Run a dry-run legacy migration first".to_owned())?;
        if !candidate.legacy.valid() {
            return Err("Staged legacy configuration failed validation".to_owned());
        }
        Ok(Request::PolicyMigrate {
            legacy: candidate.legacy.clone(),
            apply: true,
        })
    }

    pub fn ensure_selection(&mut self) {
        let Some(store) = &self.draft else {
            self.selected.clear();
            self.layer = None;
            return;
        };
        if !store.workloads.contains_key(&self.selected) {
            self.selected = store
                .workloads
                .contains_key("balanced")
                .then(|| "balanced".to_owned())
                .or_else(|| store.workloads.keys().next().cloned())
                .unwrap_or_default();
            self.layer = None;
        }
        if let Some(src) = self.layer
            && store
                .workloads
                .get(&self.selected)
                .is_none_or(|w| !w.variants.contains_key(&src))
        {
            self.layer = None;
        }
    }

    pub fn active_workload(&self) -> Option<&Workload> {
        self.draft.as_ref()?.workloads.get(&self.selected)
    }

    pub fn active_layer(&self) -> Option<&Layer> {
        let workload = self.active_workload()?;
        match self.layer {
            None => Some(&workload.base),
            Some(src) => workload.variants.get(&src),
        }
    }

    fn active_layer_mut(&mut self) -> Option<&mut Layer> {
        let layer = self.layer;
        let workload = self.draft.as_mut()?.workloads.get_mut(&self.selected)?;
        match layer {
            None => Some(&mut workload.base),
            Some(src) => workload.variants.get_mut(&src),
        }
    }

    pub fn discard_draft(&mut self) {
        self.draft.clone_from(&self.loaded);
        self.plan = None;
        self.stale_conflict = None;
        self.ensure_selection();
    }

    pub fn toggle_variant(&mut self, source: PowerSource) {
        let Some(workload) = self
            .draft
            .as_mut()
            .and_then(|s| s.workloads.get_mut(&self.selected))
        else {
            return;
        };
        if workload.variants.remove(&source).is_some() {
            if self.layer == Some(source) {
                self.layer = None;
            }
        } else {
            workload.variants.insert(source, Layer::default());
            self.layer = Some(source);
        }
        self.plan = None;
    }

    pub fn duplicate_selected(&mut self) -> Result<String, String> {
        let store = self
            .draft
            .as_mut()
            .ok_or_else(|| "Load policy first".to_owned())?;
        let source = store
            .workloads
            .get(&self.selected)
            .cloned()
            .ok_or_else(|| "Select a workload first".to_owned())?;
        let mut n = 1usize;
        while store.workloads.contains_key(&format!("custom-{n}")) {
            n += 1;
        }
        let id = format!("custom-{n}");
        let mut copy = source;
        copy.name = format!("Custom {n}");
        store.workloads.insert(id.clone(), copy);
        self.selected.clone_from(&id);
        self.layer = None;
        self.plan = None;
        Ok(id)
    }

    pub fn delete_selected(&mut self) -> Result<(), String> {
        let store = self
            .draft
            .as_mut()
            .ok_or_else(|| "Load policy first".to_owned())?;
        if store.workloads.len() <= 1 {
            return Err("Cannot delete the last workload".to_owned());
        }
        if store
            .source_defaults
            .values()
            .any(|id| id == &self.selected)
        {
            return Err("Reassign source defaults before deleting this workload".to_owned());
        }
        if store
            .rules
            .iter()
            .any(|rule| rule.workload == self.selected)
        {
            return Err("Workload is referenced by an automation rule".to_owned());
        }
        store.workloads.remove(&self.selected);
        self.plan = None;
        self.ensure_selection();
        Ok(())
    }

    pub fn cycle_platform(&mut self) {
        let variant = self.layer.is_some();
        let Some(layer) = self.active_layer_mut() else {
            return;
        };
        layer.platform = match layer.platform {
            Control::Set(PlatformProfile::Quiet) => Control::Set(PlatformProfile::Balanced),
            Control::Set(PlatformProfile::Balanced) => Control::Set(PlatformProfile::Performance),
            Control::Set(PlatformProfile::Performance) => Control::Stock,
            Control::Stock => Control::Preserve,
            Control::Preserve => Control::Unmanaged,
            Control::Unmanaged => {
                if variant {
                    Control::Inherit
                } else {
                    Control::Set(PlatformProfile::Quiet)
                }
            }
            Control::Inherit => Control::Set(PlatformProfile::Quiet),
        };
        self.plan = None;
    }

    pub fn cycle_cpu_mode(&mut self) {
        let variant = self.layer.is_some();
        let presets: Vec<String> = self
            .draft
            .as_ref()
            .map(|s| s.presets.cpu.keys().cloned().collect())
            .unwrap_or_default();
        let Some(layer) = self.active_layer_mut() else {
            return;
        };
        layer.cpu = match &layer.cpu {
            CpuPolicy::Inline(_) => presets
                .first()
                .cloned()
                .map_or(CpuPolicy::Stock, CpuPolicy::Preset),
            CpuPolicy::Preset(current) => presets
                .iter()
                .position(|k| k == current)
                .and_then(|i| presets.get(i + 1))
                .cloned()
                .map_or(CpuPolicy::Stock, CpuPolicy::Preset),
            CpuPolicy::Stock => CpuPolicy::Preserve,
            CpuPolicy::Preserve => CpuPolicy::Unmanaged,
            CpuPolicy::Unmanaged => {
                if variant {
                    CpuPolicy::Inherit
                } else {
                    CpuPolicy::Inline(CpuSettings::default())
                }
            }
            CpuPolicy::Inherit => CpuPolicy::Inline(CpuSettings::default()),
        };
        self.plan = None;
    }

    pub fn edit_cpu_power(&mut self, field: usize, delta: i16) {
        let Some(Layer {
            cpu: CpuPolicy::Inline(cpu),
            ..
        }) = self.active_layer_mut()
        else {
            return;
        };
        match field {
            0 => {
                cpu.sustained_power_w = cpu
                    .sustained_power_w
                    .saturating_add_signed(delta)
                    .clamp(10, 45);
                cpu.slow_ppt_w = cpu.slow_ppt_w.max(cpu.sustained_power_w);
                cpu.fast_ppt_w = cpu.fast_ppt_w.max(cpu.slow_ppt_w);
            }
            1 => {
                cpu.slow_ppt_w = cpu.slow_ppt_w.saturating_add_signed(delta).clamp(10, 50);
                cpu.sustained_power_w = cpu.sustained_power_w.min(cpu.slow_ppt_w).min(45);
                cpu.fast_ppt_w = cpu.fast_ppt_w.max(cpu.slow_ppt_w);
            }
            2 => {
                cpu.fast_ppt_w = cpu.fast_ppt_w.saturating_add_signed(delta).clamp(10, 55);
                cpu.slow_ppt_w = cpu.slow_ppt_w.min(cpu.fast_ppt_w).min(50);
                cpu.sustained_power_w = cpu.sustained_power_w.min(cpu.slow_ppt_w).min(45);
            }
            _ => {}
        }
        self.plan = None;
    }

    pub fn edit_cpu_temp(&mut self, delta: i8) {
        if let Some(Layer {
            cpu: CpuPolicy::Inline(cpu),
            ..
        }) = self.active_layer_mut()
        {
            cpu.temperature_limit_c = cpu
                .temperature_limit_c
                .saturating_add_signed(delta)
                .clamp(70, 95);
            self.plan = None;
        }
    }

    pub fn edit_cpu_co(&mut self, delta: i8) {
        if let Some(Layer {
            cpu: CpuPolicy::Inline(cpu),
            ..
        }) = self.active_layer_mut()
        {
            let next = (cpu.curve_optimizer_steps + delta).clamp(-30, 0);
            cpu.curve_optimizer_steps = (next / 5) * 5;
            self.plan = None;
        }
    }

    pub fn toggle_cpu_boost(&mut self) {
        if let Some(Layer {
            cpu: CpuPolicy::Inline(cpu),
            ..
        }) = self.active_layer_mut()
        {
            cpu.boost = !cpu.boost;
            self.plan = None;
        }
    }

    pub fn cycle_cpu_epp(&mut self) {
        if let Some(Layer {
            cpu: CpuPolicy::Inline(cpu),
            ..
        }) = self.active_layer_mut()
        {
            cpu.epp = match cpu.epp {
                Epp::Power => Epp::BalancePower,
                Epp::BalancePower => Epp::BalancePerformance,
                Epp::BalancePerformance => Epp::Performance,
                Epp::Performance => Epp::Platform,
                Epp::Platform => Epp::Power,
            };
            self.plan = None;
        }
    }

    pub fn cycle_cooling(&mut self) {
        let variant = self.layer.is_some();
        let presets: Vec<String> = self
            .draft
            .as_ref()
            .map(|s| s.presets.cooling.keys().cloned().collect())
            .unwrap_or_default();
        let Some(layer) = self.active_layer_mut() else {
            return;
        };
        layer.cooling = match &layer.cooling {
            CoolingPolicy::Factory => presets.first().cloned().map_or_else(
                || CoolingPolicy::Inline(CoolingPreset::default()),
                CoolingPolicy::Preset,
            ),
            CoolingPolicy::Preset(current) => presets
                .iter()
                .position(|k| k == current)
                .and_then(|i| presets.get(i + 1))
                .cloned()
                .map_or_else(
                    || CoolingPolicy::Inline(CoolingPreset::default()),
                    CoolingPolicy::Preset,
                ),
            CoolingPolicy::Inline(_) => CoolingPolicy::Preserve,
            CoolingPolicy::Preserve => CoolingPolicy::Unmanaged,
            CoolingPolicy::Unmanaged => {
                if variant {
                    CoolingPolicy::Inherit
                } else {
                    CoolingPolicy::Factory
                }
            }
            CoolingPolicy::Inherit => CoolingPolicy::Factory,
        };
        self.plan = None;
    }

    pub fn cycle_gpu(&mut self) {
        let variant = self.layer.is_some();
        let presets: Vec<String> = self
            .draft
            .as_ref()
            .map(|s| s.presets.gpu.keys().cloned().collect())
            .unwrap_or_default();
        let Some(layer) = self.active_layer_mut() else {
            return;
        };
        layer.gpu = match &layer.gpu {
            GpuPolicy::Preserve => presets
                .first()
                .cloned()
                .map_or(GpuPolicy::Stock, GpuPolicy::Preset),
            GpuPolicy::Preset(current) => presets
                .iter()
                .position(|k| k == current)
                .and_then(|i| presets.get(i + 1))
                .cloned()
                .map_or(GpuPolicy::Stock, GpuPolicy::Preset),
            GpuPolicy::Stock => GpuPolicy::Unmanaged,
            GpuPolicy::Unmanaged => {
                if variant {
                    GpuPolicy::Inherit
                } else {
                    GpuPolicy::Preserve
                }
            }
            GpuPolicy::Inherit => GpuPolicy::Preserve,
        };
        self.plan = None;
    }

    pub fn cycle_display_hz(&mut self) {
        let variant = self.layer.is_some();
        let Some(layer) = self.active_layer_mut() else {
            return;
        };
        layer.display_hz = match layer.display_hz {
            Control::Preserve => Control::Set(60),
            Control::Set(60) => Control::Set(165),
            Control::Set(_) => Control::Stock,
            Control::Stock => Control::Unmanaged,
            Control::Unmanaged => {
                if variant {
                    Control::Inherit
                } else {
                    Control::Preserve
                }
            }
            Control::Inherit => Control::Preserve,
        };
        self.plan = None;
    }

    pub fn cycle_source_default(&mut self, source: PowerSource) {
        let Some(store) = self.draft.as_mut() else {
            return;
        };
        let keys: Vec<String> = store.workloads.keys().cloned().collect();
        if keys.is_empty() {
            return;
        }
        let next = store
            .source_defaults
            .get(&source)
            .and_then(|cur| keys.iter().position(|k| k == cur))
            .map_or(0, |i| (i + 1) % keys.len());
        if let Some(id) = keys.get(next) {
            store.source_defaults.insert(source, id.clone());
        }
    }

    pub fn toggle_allow_undervolt(&mut self) {
        if let Some(store) = self.draft.as_mut() {
            store.permissions.allow_undervolt = !store.permissions.allow_undervolt;
            if !store.permissions.allow_undervolt {
                store.permissions.allow_auto_undervolt = false;
            }
        }
    }

    pub fn toggle_allow_auto_undervolt(&mut self) {
        if let Some(store) = self.draft.as_mut()
            && store.permissions.allow_undervolt
        {
            store.permissions.allow_auto_undervolt = !store.permissions.allow_auto_undervolt;
        }
    }

    pub fn toggle_automatic_switching(&mut self) {
        if let Some(store) = self.draft.as_mut() {
            store.permissions.automatic_switching = !store.permissions.automatic_switching;
        }
    }
}

pub(super) fn format_plan(preview: &PlanPreview) -> Vec<String> {
    let plan = &preview.plan;
    let origin = if preview.from_draft {
        "unsaved draft"
    } else {
        "saved policy"
    };
    let mut lines = vec![format!(
        "Plan: {} ({}) · Executable: {} · Source: {origin}",
        plan.workload_id,
        plan.source.as_str(),
        if plan.executable { "yes" } else { "no" }
    )];
    for (idx, step) in plan.steps.iter().enumerate() {
        let state = match &step.status {
            StepStatus::Ready => "ready",
            StepStatus::Blocked(_) => "blocked",
            StepStatus::Unchanged => "unchanged",
            StepStatus::OptionalUnavailable(_) => "optional_unavailable",
        };
        lines.push(format!(
            "{}. [{state}] {}: {}",
            idx + 1,
            step.domain,
            step.action
        ));
    }
    for blocker in &plan.blockers {
        lines.push(format!("Blocker: {blocker}"));
    }
    for warning in &plan.snapshot.carryover_warnings {
        lines.push(format!("Carryover: {warning}"));
    }
    for warning in &plan.snapshot.warnings {
        lines.push(format!("Warning: {warning}"));
    }
    lines
}

pub(super) fn format_write_receipt(value: &Value) -> String {
    let rev = value["revision"].as_u64().unwrap_or(0);
    if let Some(from) = value["restored_from"].as_u64() {
        let clamped = if value["permissions_clamped"] == true {
            " · Revoked permissions remained locked"
        } else {
            ""
        };
        return format!(
            "Restored revision {from} as revision {rev} (saved only, hardware unchanged){clamped}"
        );
    }
    if value["backup_saved"] == true {
        let warns = value["warnings"].as_array().map_or(0, Vec::len);
        return format!(
            "Migrated v1 policy to revision {rev} (v1 backup saved, {warns} review warnings, hardware unchanged)"
        );
    }
    if value["warnings"].is_array() {
        let warns = value["warnings"].as_array().map_or(0, Vec::len);
        return format!(
            "Imported sanitized policy as revision {rev} ({warns} warnings, hardware unchanged)"
        );
    }
    format!("Saved policy revision {rev} (not applied to hardware)")
}
