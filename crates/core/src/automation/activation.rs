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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkloadRestore {
    pub id: String,
    pub workload: String,
    pub revision: u64,
    pub current: State,
    pub restore: State,
}

impl Simulation {
    #[doc = include_str!("../../docs/activation.md")]
    pub fn activation(&self, before: State) -> Result<Activation, &'static str> {
        let workload = match &self.decision {
            Decision::Manual { workload } => workload,
            Decision::Pinned { .. } => {
                return Err("Pinned selections are preview only; choose Until source change");
            }
            _ => return Err("Select a workload manually until the power source changes"),
        };
        if self.source != PowerSource::Ac {
            return Err("Manual activation requires conventional AC power");
        }
        if matches!(self.manual_lifetime, Some(Lifetime::UntilMs(_))) {
            return Err("Timed selections are preview only; choose Until source change");
        }
        let work = self.snapshot.as_ref().ok_or("No resolved workload")?;
        if !matches!(
            self.manual_lifetime,
            Some(Lifetime::UntilSourceChange(PowerSource::Ac))
        ) || self.manual_expired
            || &work.workload_id != workload
            || work.source != self.source
            || work.store_revision == 0
        {
            return Err("Select the current saved AC workload again");
        }
        if work.dynamic_boost_trial {
            return Err("Dynamic Boost trials cannot run as part of a workload");
        }
        if !matches!(work.platform, Resolved::Set(_)) {
            return Err("The workload must set a platform profile");
        }
        if !matches!(work.cpu, Resolved::Unmanaged) {
            return Err("Manual activation requires unmanaged CPU settings");
        }
        if !matches!(work.gpu, Resolved::Unmanaged) {
            return Err("Manual activation requires unmanaged GPU settings");
        }
        if !matches!(work.display_hz, Resolved::Unmanaged) {
            return Err("Manual activation requires unmanaged display settings");
        }
        if work
            .required
            .iter()
            .any(|domain| !matches!(domain, Domain::Platform | Domain::Cooling))
        {
            return Err("Only platform and cooling may be required");
        }
        let target = Target::from_workload(work, before.profile)
            .ok_or("The workload must set factory or custom cooling")?;
        target.resolve(before).ok_or("Invalid cooling target")?;
        Ok(Activation {
            workload: workload.clone(),
            revision: work.store_revision,
            source: work.source,
            before,
            target,
        })
    }
}
