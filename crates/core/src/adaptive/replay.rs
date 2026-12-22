use super::{
    VerifiedBaseline,
    trial::{QuarantineStore, TrialAction, TrialEvent, TrialSession, TrialState},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdaptiveReplay {
    pub version: u8,
    pub started_at_ms: u64,
    pub events: Vec<TrialEvent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReplayStep {
    pub at_ms: u64,
    pub action: TrialAction,
    pub state: TrialState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReplayOutcome {
    pub steps: Vec<ReplayStep>,
    pub final_state: TrialState,
}

impl AdaptiveReplay {
    #[doc = include_str!("../../docs/adaptive.md")]
    pub fn run(
        self,
        baseline: VerifiedBaseline,
        quarantine: &mut QuarantineStore,
    ) -> Result<ReplayOutcome, String> {
        if self.version != 1 || !(1..=128).contains(&self.events.len()) {
            return Err("expected version 1 adaptive replay with 1..=128 events".into());
        }
        let mut session =
            TrialSession::start(baseline, quarantine, self.started_at_ms).map_err(String::from)?;
        let mut steps = Vec::with_capacity(self.events.len());
        for (idx, event) in self.events.into_iter().enumerate() {
            let at_ms = event.at_ms();
            let action = session
                .apply(event, quarantine)
                .map_err(|err| format!("event {}: {err}", idx + 1))?;
            steps.push(ReplayStep {
                at_ms,
                action,
                state: session.state().clone(),
            });
        }
        let final_state = session.state().clone();
        Ok(ReplayOutcome { steps, final_state })
    }
}
