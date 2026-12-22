use super::{Decision, Lifetime, Simulation};
use crate::{
    cooling::{State, Target},
    policy::{Domain, PowerSource, Resolved},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activation {
    pub workload: String,
    pub revision: u64,
    pub source: PowerSource,
    pub before: State,
    pub target: Target,
}

impl Simulation {
    #[must_use]
    pub fn activation(&self, before: State) -> Option<Activation> {
        let Decision::Manual { workload } = &self.decision else {
            return None;
        };
        let work = self.snapshot.as_ref()?;
        if self.source != PowerSource::Ac
            || !matches!(
                self.manual_lifetime,
                Some(Lifetime::UntilSourceChange(PowerSource::Ac))
            )
            || self.manual_expired
            || &work.workload_id != workload
            || work.source != self.source
            || work.store_revision == 0
            || work.dynamic_boost_trial
            || !matches!(work.platform, Resolved::Set(_))
            || !matches!(work.cpu, Resolved::Unmanaged)
            || !matches!(work.gpu, Resolved::Unmanaged)
            || !matches!(work.display_hz, Resolved::Unmanaged)
            || work
                .required
                .iter()
                .any(|domain| !matches!(domain, Domain::Platform | Domain::Cooling))
        {
            return None;
        }
        let target = Target::from_workload(work, before.profile)?;
        target.resolve(before)?;
        Some(Activation {
            workload: workload.clone(),
            revision: work.store_revision,
            source: work.source,
            before,
            target,
        })
    }
}
