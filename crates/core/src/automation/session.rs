use super::{
    Decision, Lifetime, Manual, PolicyStore, PowerSource, Restrictions, Scenario, Simulation,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Pause {},
    Resume {},
    Release {},
    Select { workload: String },
    Pin { workload: String },
    Timed { workload: String, minutes: u16 },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Applications {
    pub revision: u64,
    pub running: Vec<String>,
    pub focused: Option<String>,
}

impl Applications {
    #[must_use]
    pub fn configured(store: &PolicyStore) -> std::collections::BTreeSet<&str> {
        store
            .rules
            .iter()
            .flat_map(|r| [r.when.running.as_deref(), r.when.focused.as_deref()])
            .flatten()
            .collect()
    }

    fn valid(&self, store: &PolicyStore) -> bool {
        let ids = Self::configured(store);
        self.revision == store.revision
            && !ids.is_empty()
            && self.running.len() <= ids.len()
            && self.running.iter().all(|id| ids.contains(id.as_str()))
            && self.running.windows(2).all(|w| w[0] < w[1])
    }
}

#[derive(Default, Clone, Copy)]
pub struct Evidence<'a> {
    pub applications: Option<&'a Applications>,
    pub command: Option<&'a str>,
}

#[derive(Default, Clone, Copy)]
enum Supply {
    #[default]
    Initial,
    Unknown,
    Confirming(PowerSource, u64),
    Established(PowerSource),
}

impl Supply {
    fn observe(self, source: Option<PowerSource>, now_ms: u64) -> Self {
        let Some(source) = source else {
            return Self::Unknown;
        };
        if source == PowerSource::Battery {
            return Self::Established(source);
        }
        match self {
            Self::Initial => Self::Established(source),
            Self::Established(previous) if previous == source => self,
            Self::Confirming(previous, start) if previous == source && now_ms >= start => {
                if now_ms - start >= 4000 {
                    Self::Established(source)
                } else {
                    self
                }
            }
            _ => Self::Confirming(source, now_ms),
        }
    }
}

#[derive(Default, Clone)]
pub struct Session {
    supply: Supply,
    paused: bool,
    manual: Option<(u64, Manual)>,
}

impl Session {
    #[must_use]
    pub const fn paused(&self) -> bool {
        self.paused
    }

    pub fn wake(&mut self, now_ms: u64) {
        self.observe(None, now_ms);
    }

    #[must_use]
    pub fn confirmed(&self, source: PowerSource) -> bool {
        matches!(self.supply, Supply::Established(current) if current == source)
    }

    pub fn observe(&mut self, source: Option<PowerSource>, now_ms: u64) {
        self.supply = self.supply.observe(source, now_ms);
        if self
            .manual
            .as_ref()
            .is_some_and(|(_, m)| m.expired(source, now_ms))
        {
            self.manual = None;
        }
    }

    #[doc = include_str!("../../docs/session.md")]
    pub fn update(
        &mut self,
        action: &Action,
        store: &PolicyStore,
        source: PowerSource,
        now_ms: u64,
    ) -> Result<(), String> {
        let (workload, lifetime) = match action {
            Action::Pause {} => {
                self.paused = true;
                return Ok(());
            }
            Action::Resume {} => {
                self.paused = false;
                return Ok(());
            }
            Action::Release {} => {
                self.manual = None;
                return Ok(());
            }
            Action::Select { workload } => (workload, Lifetime::UntilSourceChange(source)),
            Action::Pin { workload } => (workload, Lifetime::Pinned),
            Action::Timed { workload, minutes } => {
                if !(1..=1440).contains(minutes) {
                    return Err("override requires 1..=1440 minutes".into());
                }
                let until = now_ms
                    .checked_add(u64::from(*minutes) * 60_000)
                    .ok_or("invalid deadline")?;
                (workload, Lifetime::UntilMs(until))
            }
        };
        if !store.workloads.contains_key(workload) {
            return Err("unknown workload".into());
        }
        self.manual = Some((
            store.revision,
            Manual {
                workload: workload.clone(),
                lifetime,
            },
        ));
        Ok(())
    }

    #[doc = include_str!("../../docs/automation.md")]
    pub fn explain(
        &self,
        store: &PolicyStore,
        source: PowerSource,
        now_ms: u64,
        battery_percent: Option<u8>,
        restrictions: Restrictions,
        evidence: Evidence<'_>,
    ) -> Result<Simulation, String> {
        let Evidence {
            applications,
            command,
        } = evidence;
        if applications.is_some_and(|apps| !apps.valid(store)) {
            return Err("invalid application evidence or stale policy revision".into());
        }
        let manual = self
            .manual
            .as_ref()
            .filter(|(revision, _)| *revision == store.revision)
            .map(|(_, m)| m.clone());
        let mut report = Scenario {
            source,
            now_ms,
            battery_percent,
            restrictions,
            manual,
            automatic: store.permissions.automatic_switching,
            paused: self.paused,
            rules: store.rules.clone(),
            focused: applications.and_then(|a| a.focused.clone()),
            running: applications.map(|a| a.running.clone()),
            command: command.map(str::to_owned),
        }
        .simulate(store)?;
        if matches!(
            report.decision,
            Decision::Rule { .. } | Decision::SourceDefault { .. }
        ) && matches!(self.supply, Supply::Confirming(..) | Supply::Unknown)
        {
            report.decision = Decision::ConfirmingSource;
            report.variant = None;
            report.snapshot = None;
        }
        Ok(report)
    }
}
