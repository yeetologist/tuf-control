use super::{Row, draft::Draft};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub min_mhz: i32,
    pub max_mhz: i32,
}

impl Limits {
    #[must_use]
    pub fn valid(self) -> bool {
        self.min_mhz <= self.max_mhz
            && self.min_mhz.checked_mul(1000).is_some()
            && self.max_mhz.checked_mul(1000).is_some()
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Exposure {
    NoGpuConfig,
    OtherSettings,
    PowerCap,
    PowerMizer,
    ClockLocks,
    CoreOffsets,
    MemoryOffsets,
    VoltageBoost,
    Fans,
    ThermalTarget,
    AutomaticProfiles,
    ProfileHooks,
    NvidiaPowerd,
    AsusServices,
    TrialService,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub graphics_p0: Option<Limits>,
    pub exposures: BTreeSet<Exposure>,
}

impl Evidence {
    #[must_use]
    pub fn config_present(&self) -> bool {
        !self.exposures.contains(&Exposure::NoGpuConfig)
    }

    pub(super) fn consistent(&self, rows: &[Row]) -> bool {
        if self.graphics_p0.is_some_and(|range| !range.valid()) {
            return false;
        }
        self.config_present()
            || (rows.iter().all(|row| row.configured.is_none())
                && self.exposures.iter().all(|item| {
                    matches!(
                        item,
                        Exposure::NoGpuConfig
                            | Exposure::AutomaticProfiles
                            | Exposure::ProfileHooks
                            | Exposure::NvidiaPowerd
                            | Exposure::AsusServices
                            | Exposure::TrialService
                    )
                }))
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Finding {
    MissingPoint,
    UnsupportedIndex,
    MissingBase,
    MissingAnchor,
    VoltageMismatch,
    OffsetMismatch,
    UnconfiguredOffset,
    OutsideP0,
    OutsideLactRange,
    WouldClamp,
    KhzOverflow,
    BaseDiscrepancy,
}

#[derive(Debug, Serialize)]
pub struct Assessment {
    pub index: u8,
    pub configured_voltage_mv: Option<u16>,
    pub reported_voltage_mv: Option<u16>,
    pub reported_offset_mhz: Option<i32>,
    pub original_offset_mhz: Option<i32>,
    pub proposed_offset_mhz: Option<i32>,
    pub changed: bool,
    pub baseline: BTreeSet<Finding>,
    pub proposal: BTreeSet<Finding>,
}

fn offset_findings(offset: i32, limits: Option<Limits>) -> BTreeSet<Finding> {
    let mut issues = BTreeSet::new();
    if offset.checked_mul(1000).is_none() {
        issues.insert(Finding::KhzOverflow);
    }
    if let Some(range) = limits
        && !(range.min_mhz..=range.max_mhz).contains(&offset)
    {
        issues.insert(Finding::OutsideP0);
    }
    issues
}

fn check_offset(base: u16, offset: i32, limits: Option<Limits>) -> BTreeSet<Finding> {
    let mut issues = offset_findings(offset, limits);
    if base == 0 {
        issues.insert(Finding::MissingBase);
    } else if let Some(range) = limits {
        let base = i32::from(base);
        if !(range.min_mhz.min(-base)..=range.max_mhz).contains(&offset) {
            issues.insert(Finding::OutsideLactRange);
        } else if offset < 1 - base {
            issues.insert(Finding::WouldClamp);
        }
    }
    issues
}

fn baseline(row: &Row, limits: Option<Limits>) -> BTreeSet<Finding> {
    let mut findings = BTreeSet::new();
    let Some(p) = &row.reported else {
        findings.insert(Finding::MissingPoint);
        if let Some(c) = &row.configured {
            findings.extend(offset_findings(c.offset_mhz, limits));
            if c.voltage_mv.is_none() {
                findings.insert(Finding::MissingAnchor);
            }
        }
        return findings;
    };
    if p.base_frequency_mhz == 0 {
        findings.insert(Finding::MissingBase);
    } else if i32::from(p.frequency_mhz) - i32::from(p.base_frequency_mhz) != p.offset_mhz {
        findings.insert(Finding::BaseDiscrepancy);
    }
    if let Some(c) = &row.configured {
        findings.extend(check_offset(p.base_frequency_mhz, c.offset_mhz, limits));
        match c.voltage_mv {
            None => {
                findings.insert(Finding::MissingAnchor);
            }
            Some(mv) if mv != p.voltage_mv => {
                findings.insert(Finding::VoltageMismatch);
            }
            _ => (),
        }
        if c.offset_mhz != p.offset_mhz {
            findings.insert(Finding::OffsetMismatch);
        }
    } else if p.offset_mhz != 0 {
        findings.insert(Finding::UnconfiguredOffset);
    }
    findings
}

impl Draft {
    #[must_use]
    pub fn review(&self) -> Vec<Assessment> {
        let limits = self.evidence().and_then(|v| v.graphics_p0);
        self.rows()
            .iter()
            .map(|row| {
                let index = row.index;
                let original_offset_mhz = row.configured.as_ref().map(|c| c.offset_mhz);
                let mut baseline = baseline(row, limits);
                if index == u8::MAX {
                    baseline.insert(Finding::UnsupportedIndex);
                }
                let edit = row
                    .reported
                    .as_ref()
                    .zip(self.at(index))
                    .filter(|(p, d)| p.offset_mhz != d.offset_mhz);
                let mut proposal = BTreeSet::new();
                if let Some((p, d)) = edit {
                    proposal = check_offset(p.base_frequency_mhz, d.offset_mhz, limits);
                    if index == u8::MAX {
                        proposal.insert(Finding::UnsupportedIndex);
                    }
                    if baseline.contains(&Finding::BaseDiscrepancy) {
                        proposal.insert(Finding::BaseDiscrepancy);
                    }
                }
                Assessment {
                    index,
                    configured_voltage_mv: row.configured.as_ref().and_then(|c| c.voltage_mv),
                    reported_voltage_mv: row.reported.as_ref().map(|p| p.voltage_mv),
                    reported_offset_mhz: row.reported.as_ref().map(|p| p.offset_mhz),
                    original_offset_mhz,
                    proposed_offset_mhz: edit.map(|(_, d)| d.offset_mhz).or(original_offset_mhz),
                    changed: edit.is_some(),
                    baseline,
                    proposal,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
