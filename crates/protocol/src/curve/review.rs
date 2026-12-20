use serde_json::{Value, json};
use tuf_core::vf::{
    draft::Draft,
    review::{Assessment, Exposure, Finding},
};

fn exposure(item: Exposure) -> &'static str {
    match item {
        Exposure::NoGpuConfig => "no GPU config",
        Exposure::OtherSettings => "other settings",
        Exposure::PowerCap => "power cap",
        Exposure::PowerMizer => "PowerMizer",
        Exposure::ClockLocks => "locked clocks",
        Exposure::CoreOffsets => "core offsets",
        Exposure::MemoryOffsets => "memory offsets",
        Exposure::VoltageBoost => "voltage boost",
        Exposure::Fans => "fan settings",
        Exposure::ThermalTarget => "thermal target",
        Exposure::AutomaticProfiles => "automatic profiles",
        Exposure::ProfileHooks => "profile hooks",
        Exposure::NvidiaPowerd => "NVIDIA powerd",
        Exposure::AsusServices => "ASUS services",
        Exposure::TrialService => "Dynamic Boost trial service",
    }
}

fn finding(item: Finding) -> &'static str {
    match item {
        Finding::MissingPoint => "missing reported point",
        Finding::UnsupportedIndex => "index unsupported by LACT",
        Finding::MissingBase => "base unavailable",
        Finding::MissingAnchor => "voltage unspecified",
        Finding::VoltageMismatch => "voltage differs",
        Finding::OffsetMismatch => "offset differs",
        Finding::UnconfiguredOffset => "nonzero offset without setting",
        Finding::OutsideP0 => "outside graphics P0",
        Finding::OutsideLactRange => "outside LACT range",
        Finding::WouldClamp => "LACT would clamp to 1 MHz",
        Finding::KhzOverflow => "kHz overflow",
        Finding::BaseDiscrepancy => "offset differs from frequency minus base",
    }
}

#[must_use]
pub fn summary(draft: &Draft) -> Vec<String> {
    let evidence = draft.evidence();
    let range = evidence.and_then(|e| e.graphics_p0).map_or_else(
        || "unknown".to_owned(),
        |limits| format!("{} to {} MHz", limits.min_mhz, limits.max_mhz),
    );
    let domains = evidence.map_or_else(
        || "unavailable".to_owned(),
        |e| {
            if e.exposures.is_empty() {
                return "none identified".into();
            }
            e.exposures
                .iter()
                .copied()
                .map(exposure)
                .collect::<Vec<_>>()
                .join(", ")
        },
    );
    vec![
        format!("Graphics P0 offset limits: {range} · Snapshot only, not a safety rating"),
        format!("Settings and services to check: {domains}"),
    ]
}

fn offset_label(offset: i32, voltage: Option<u16>) -> String {
    match voltage {
        Some(mv) => format!("{offset:+} MHz @ {mv} mV"),
        None => format!("{offset:+} MHz @ unspecified voltage"),
    }
}

fn line(row: &Assessment) -> String {
    let before = row.original_offset_mhz.map_or_else(
        || "unset".to_owned(),
        |n| offset_label(n, row.configured_voltage_mv),
    );
    let reported = row.reported_offset_mhz.map_or_else(
        || "unavailable".to_owned(),
        |n| offset_label(n, row.reported_voltage_mv),
    );
    let mut parts = vec![format!(
        "#{}   Reported {reported} · Config {before}",
        row.index
    )];
    if row.changed
        && let Some(n) = row.proposed_offset_mhz
    {
        parts.push(format!("Draft {n:+} MHz"));
    }
    for (label, issues) in [("Baseline", &row.baseline), ("Edit", &row.proposal)] {
        if !issues.is_empty() {
            parts.push(format!(
                "{label}: {}",
                issues
                    .iter()
                    .copied()
                    .map(finding)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    parts.join(" · ")
}

#[must_use]
pub fn lines(draft: &Draft) -> Vec<String> {
    let mut lines = summary(draft);
    lines.push("Writes blocked · Exclusive ownership and independent rollback unverified".into());
    lines.push("LACT may reset unrelated settings. Confirmation is shared across clients.".into());
    let rows = draft.review();
    lines.push(format!(
        "{} edited · {} baseline points flagged · {} edits flagged · {} descending steps",
        rows.iter().filter(|r| r.changed).count(),
        rows.iter().filter(|r| !r.baseline.is_empty()).count(),
        rows.iter().filter(|r| !r.proposal.is_empty()).count(),
        draft.descending_steps()
    ));
    for changed in [true, false] {
        lines.extend(
            rows.iter()
                .filter(|r| r.changed == changed && (changed || !r.baseline.is_empty()))
                .map(line),
        );
    }
    lines
}

#[must_use]
pub fn report(draft: &Draft) -> Value {
    json!({
        "writable":false,
        "offline":true,
        "exclusive_owner_verified":false,
        "rollback_verified":false,
        "blockers":["full_config_reapplied","shared_confirmation","exclusive_owner_unverified","independent_rollback_unverified"],
        "evidence":draft.evidence(),
        "graphics_p0_known":draft.evidence().and_then(|e|e.graphics_p0).is_some(),
        "descending_steps":draft.descending_steps(),
        "points":draft.review()
    })
}
