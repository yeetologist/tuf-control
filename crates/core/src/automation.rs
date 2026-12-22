use crate::{
    policy::{PolicyStore, PowerSource, ResolvedWorkload},
    valid_id,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Restrictions {
    pub recovery: bool,
    pub exclusive: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    #[serde(default)]
    pub now_ms: u64,
    pub source: PowerSource,
    #[serde(default)]
    pub automatic: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub restrictions: Restrictions,
    pub battery_percent: Option<u8>,
    pub running: Option<Vec<String>>,
    pub focused: Option<String>,
    pub manual: Option<Manual>,
    pub command: Option<String>,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manual {
    pub workload: String,
    pub lifetime: Lifetime,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Lifetime {
    Pinned,
    UntilSourceChange(PowerSource),
    UntilMs(u64),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub priority: u8,
    pub workload: String,
    pub when: Conditions,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Conditions {
    pub source: Option<PowerSource>,
    pub running: Option<String>,
    pub focused: Option<String>,
    pub battery_above: Option<u8>,
}

fn app_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

impl Conditions {
    fn valid(&self) -> bool {
        self != &Self::default()
            && self.running.as_deref().is_none_or(app_id)
            && self.focused.as_deref().is_none_or(app_id)
            && self.battery_above.is_none_or(|n| n < 100)
    }

    fn matches(&self, s: &Scenario) -> bool {
        self.source.is_none_or(|source| source == s.source)
            && self
                .running
                .as_ref()
                .is_none_or(|id| s.running.as_ref().is_some_and(|apps| apps.contains(id)))
            && self
                .focused
                .as_ref()
                .is_none_or(|id| s.focused.as_ref() == Some(id))
            && self
                .battery_above
                .is_none_or(|n| s.battery_percent.is_some_and(|level| level > n))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Decision {
    Recovery,
    Exclusive,
    Pinned { workload: String },
    Manual { workload: String },
    Command { workload: String },
    Paused,
    Disabled,
    ConfirmingSource,
    Rule { workload: String, rule: String },
    SourceDefault { workload: String },
    NoDefault,
}

impl Decision {
    #[must_use]
    pub fn workload(&self) -> Option<&str> {
        match self {
            Self::Pinned { workload }
            | Self::Manual { workload }
            | Self::Command { workload }
            | Self::Rule { workload, .. }
            | Self::SourceDefault { workload } => Some(workload),
            Self::Recovery
            | Self::Exclusive
            | Self::Paused
            | Self::Disabled
            | Self::ConfirmingSource
            | Self::NoDefault => None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Match {
    pub id: String,
    pub priority: u8,
    pub workload: String,
}

#[derive(Debug, Serialize)]
pub struct Simulation {
    pub now_ms: u64,
    pub manual_lifetime: Option<Lifetime>,
    pub variant: Option<bool>,
    pub source: PowerSource,
    pub decision: Decision,
    pub matches: Vec<Match>,
    pub manual_expired: bool,
    pub snapshot: Option<ResolvedWorkload>,
}

pub(crate) fn valid_rules(rules: &[Rule], store: &PolicyStore) -> bool {
    let mut ids = BTreeSet::new();
    rules.len() <= 64
        && rules.iter().all(|rule| {
            valid_id(&rule.id)
                && ids.insert(&rule.id)
                && store.workloads.contains_key(&rule.workload)
                && rule.when.valid()
        })
}

impl Manual {
    fn expired(&self, source: Option<PowerSource>, now_ms: u64) -> bool {
        match self.lifetime {
            Lifetime::Pinned => false,
            Lifetime::UntilSourceChange(start) => Some(start) != source,
            Lifetime::UntilMs(deadline) => now_ms >= deadline,
        }
    }
}

impl Scenario {
    fn valid(&self, store: &PolicyStore) -> bool {
        store.valid()
            && self.battery_percent.is_none_or(|n| n <= 100)
            && self
                .running
                .as_ref()
                .is_none_or(|apps| apps.len() <= 128 && apps.iter().all(|app| app_id(app)))
            && self.focused.as_ref().is_none_or(|app| {
                app_id(app) && self.running.as_ref().is_none_or(|apps| apps.contains(app))
            })
            && self
                .command
                .as_ref()
                .is_none_or(|id| store.workloads.contains_key(id))
            && self
                .manual
                .as_ref()
                .is_none_or(|m| store.workloads.contains_key(&m.workload))
            && valid_rules(&self.rules, store)
    }

    fn select(&self, store: &PolicyStore, expired: bool, best: Option<&Match>) -> Decision {
        if self.restrictions.recovery {
            return Decision::Recovery;
        }
        if self.restrictions.exclusive {
            return Decision::Exclusive;
        }
        if let Some(m) = &self.manual
            && !expired
        {
            let workload = m.workload.clone();
            return if matches!(m.lifetime, Lifetime::Pinned) {
                Decision::Pinned { workload }
            } else {
                Decision::Manual { workload }
            };
        }
        if let Some(workload) = &self.command {
            return Decision::Command {
                workload: workload.clone(),
            };
        }
        if self.paused {
            return Decision::Paused;
        }
        if !self.automatic {
            return Decision::Disabled;
        }
        if let Some(rule) = best {
            return Decision::Rule {
                workload: rule.workload.clone(),
                rule: rule.id.clone(),
            };
        }
        store
            .source_defaults
            .get(&self.source)
            .map_or(Decision::NoDefault, |id| Decision::SourceDefault {
                workload: id.clone(),
            })
    }

    #[doc=include_str!("../docs/automation.md")]
    pub fn simulate(&self, store: &PolicyStore) -> Result<Simulation, String> {
        if !self.valid(store) {
            return Err("invalid automation scenario or workload reference".into());
        }
        let mut matches: Vec<_> = self
            .rules
            .iter()
            .filter(|rule| rule.when.matches(self))
            .map(|r| Match {
                id: r.id.clone(),
                priority: r.priority,
                workload: r.workload.clone(),
            })
            .collect();
        matches.sort_by_key(|r| std::cmp::Reverse(r.priority));
        let manual_expired = self
            .manual
            .as_ref()
            .is_some_and(|m| m.expired(Some(self.source), self.now_ms));
        let decision = self.select(store, manual_expired, matches.first());
        let snapshot = decision
            .workload()
            .map(|id| {
                let workload = store
                    .workloads
                    .get(id)
                    .ok_or_else(|| "missing workload".to_owned())?;
                store.resolve_workload(id, workload, self.source, true)
            })
            .transpose()?;
        let variant = decision
            .workload()
            .and_then(|id| store.workloads.get(id))
            .map(|w| w.variants.contains_key(&self.source));
        Ok(Simulation {
            now_ms: self.now_ms,
            manual_lifetime: self.manual.as_ref().map(|m| m.lifetime),
            variant,
            source: self.source,
            decision,
            matches,
            manual_expired,
            snapshot,
        })
    }
}

mod activation;
pub use activation::{Activation, WorkloadRestore};
mod replay;
pub use replay::{Replay, Step};
mod lifecycle;
pub use lifecycle::{
    ActivationIntent, ActivationOrigin, ActiveState, AdmissionGates, BlockReason, ConflictState,
    ControllerMode, EvidenceTrust, ExecutionMode, FailureSeverity, GateStatus, JournalState,
    LifecycleConfig, LifecycleEngine, LifecycleInput, LifecycleIntent, MonitorPolicy, NoOpReason,
    OverrideSnapshot, OwnershipState, QuarantineEntry, RecoveryState, RestoreBlocked,
    RestoreIntent, RevisionMatch, SessionExclusivity, SnapshotInvalidation, SnapshotStatus,
    StepOutput, WriteAuthorization, WriteDenial,
};
mod session;
pub use session::{Action, Applications, Evidence, Session};
mod shadow;
pub use shadow::{ShadowEffect, ShadowHarness, ShadowStep};

#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod tests;
