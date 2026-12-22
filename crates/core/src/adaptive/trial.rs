use super::{HYSTERESIS_MC, THERMAL_CUTOFF_MC, VerifiedBaseline};
use crate::policy::{PlatformProfile, PowerSource};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuarantineKey {
    pub workload: String,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    StaleSensor,
    ThermalCutoff,
    FanFailure,
    EnvironmentOrWriterConflict,
    ApplyRejected,
    ReadbackMismatch,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    OperatorStop,
    Expired,
    StepBudgetReached,
    PowerSourceChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoolingHealth {
    Active,
    Inactive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriterStatus {
    Exclusive,
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuarantineRecord {
    pub key: QuarantineKey,
    pub fault: FaultKind,
    pub quarantined_at_ms: u64,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewRecord {
    pub key: QuarantineKey,
    pub reviewer: String,
    pub reviewed_at_ms: u64,
    pub restoration_verified: bool,
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuarantineStore {
    pub active: BTreeMap<QuarantineKey, QuarantineRecord>,
    pub reviews: Vec<ReviewRecord>,
}

impl QuarantineStore {
    #[must_use]
    pub fn is_quarantined(&self, key: &QuarantineKey) -> bool {
        self.active.contains_key(key)
    }

    pub fn quarantine(&mut self, record: QuarantineRecord) {
        self.active.insert(record.key.clone(), record);
    }

    #[doc = include_str!("../../docs/adaptive.md")]
    pub fn review_recovery(&mut self, review: ReviewRecord) -> Result<(), &'static str> {
        if !self.active.contains_key(&review.key) {
            return Err("workload revision is not quarantined");
        }
        if !review.restoration_verified
            || review.reviewer.trim().is_empty()
            || review.note.trim().is_empty()
        {
            return Err(
                "explicit reviewed recovery requires verified restoration, reviewer and note",
            );
        }
        self.active.remove(&review.key);
        self.reviews.push(review);
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SensorSample {
    pub at_ms: u64,
    pub sensor_observed_at_ms: u64,
    pub tctl_mc: i32,
    pub fan_rpm: [Option<u32>; 2],
    pub source: PowerSource,
    pub platform: PlatformProfile,
    pub cooling: CoolingHealth,
    pub writer: WriterStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrialEvent {
    Sample(SensorSample),
    StopRequested {
        at_ms: u64,
    },
    PowerSourceChanged {
        at_ms: u64,
        source: PowerSource,
    },
    Interrupted {
        at_ms: u64,
        detail: String,
    },
    FaultInjected {
        at_ms: u64,
        fault: FaultKind,
        detail: String,
    },
    RetryAttempt {
        at_ms: u64,
    },
    ReviewRecovery {
        at_ms: u64,
        reviewer: String,
        restoration_verified: bool,
        note: String,
    },
}

impl TrialEvent {
    #[must_use]
    pub const fn at_ms(&self) -> u64 {
        match self {
            Self::Sample(sample) => sample.at_ms,
            Self::StopRequested { at_ms }
            | Self::PowerSourceChanged { at_ms, .. }
            | Self::Interrupted { at_ms, .. }
            | Self::FaultInjected { at_ms, .. }
            | Self::RetryAttempt { at_ms }
            | Self::ReviewRecovery { at_ms, .. } => *at_ms,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TrialAction {
    Hold {
        power_w: u16,
    },
    SimulatedStep {
        from_w: u16,
        to_w: u16,
        step_index: u8,
    },
    RestoreBaseline {
        target_w: u16,
        reason: StopReason,
    },
    QuarantineAndRestore {
        target_w: u16,
        fault: FaultKind,
    },
    RefusedQuarantined {
        fault: FaultKind,
    },
    RefusedUnverifiedRecovery,
    RecoveryRecorded,
    NoOp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum TrialState {
    Active {
        started_at_ms: u64,
        expires_at_ms: u64,
        last_step_at_ms: u64,
        current_power_w: u16,
        steps_taken: u8,
        last_sensor_at_ms: u64,
    },
    Stopped {
        reason: StopReason,
        stopped_at_ms: u64,
        restored_to_w: u16,
    },
    Quarantined {
        record: QuarantineRecord,
        restored_to_w: u16,
    },
    Recovered {
        review: ReviewRecord,
        restored_to_w: u16,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialSession {
    baseline: VerifiedBaseline,
    last_event_at_ms: u64,
    state: TrialState,
}

impl TrialSession {
    #[doc = include_str!("../../docs/adaptive.md")]
    pub fn start(
        baseline: VerifiedBaseline,
        quarantine: &QuarantineStore,
        started_at_ms: u64,
    ) -> Result<Self, &'static str> {
        let key = QuarantineKey {
            workload: baseline.workload.clone(),
            revision: baseline.revision,
        };
        if quarantine.is_quarantined(&key) {
            return Err("workload revision is quarantined; explicit reviewed recovery required");
        }
        let expires_at_ms = started_at_ms
            .checked_add(baseline.bounds.max_duration_ms)
            .ok_or("trial deadline overflow")?;
        let initial_power_w = baseline.bounds.max_power_w;
        Ok(Self {
            baseline,
            last_event_at_ms: started_at_ms,
            state: TrialState::Active {
                started_at_ms,
                expires_at_ms,
                last_step_at_ms: started_at_ms,
                current_power_w: initial_power_w,
                steps_taken: 0,
                last_sensor_at_ms: started_at_ms,
            },
        })
    }

    #[must_use]
    pub const fn state(&self) -> &TrialState {
        &self.state
    }

    #[must_use]
    pub fn key(&self) -> QuarantineKey {
        QuarantineKey {
            workload: self.baseline.workload.clone(),
            revision: self.baseline.revision,
        }
    }

    fn baseline_power_w(&self) -> u16 {
        self.baseline.baseline_cpu.sustained_power_w
    }

    fn enter_stop(&mut self, reason: StopReason, at_ms: u64) -> TrialAction {
        let target_w = self.baseline_power_w();
        self.state = TrialState::Stopped {
            reason,
            stopped_at_ms: at_ms,
            restored_to_w: target_w,
        };
        TrialAction::RestoreBaseline { target_w, reason }
    }

    fn enter_quarantine(
        &mut self,
        fault: FaultKind,
        at_ms: u64,
        detail: String,
        quarantine: &mut QuarantineStore,
    ) -> TrialAction {
        let target_w = self.baseline_power_w();
        let record = QuarantineRecord {
            key: self.key(),
            fault,
            quarantined_at_ms: at_ms,
            detail,
        };
        quarantine.quarantine(record.clone());
        self.state = TrialState::Quarantined {
            record,
            restored_to_w: target_w,
        };
        TrialAction::QuarantineAndRestore { target_w, fault }
    }

    fn evaluate_sample(
        &mut self,
        sample: &SensorSample,
        quarantine: &mut QuarantineStore,
    ) -> TrialAction {
        let TrialState::Active {
            expires_at_ms,
            last_step_at_ms,
            current_power_w,
            steps_taken,
            ..
        } = self.state
        else {
            return TrialAction::NoOp;
        };
        if sample.at_ms >= expires_at_ms {
            return self.enter_stop(StopReason::Expired, sample.at_ms);
        }
        if sample.source != PowerSource::Ac {
            return self.enter_stop(StopReason::PowerSourceChanged, sample.at_ms);
        }
        let bounds = self.baseline.bounds;
        let fresh = sample
            .at_ms
            .checked_sub(sample.sensor_observed_at_ms)
            .is_some_and(|age| age <= bounds.sensor_max_age_ms);
        if !fresh {
            return self.enter_quarantine(
                FaultKind::StaleSensor,
                sample.at_ms,
                "sensor sample exceeded freshness limit".into(),
                quarantine,
            );
        }
        if sample.tctl_mc <= 0 || sample.tctl_mc >= THERMAL_CUTOFF_MC.cast_signed() {
            return self.enter_quarantine(
                FaultKind::ThermalCutoff,
                sample.at_ms,
                "CPU temperature reached 92 C cutoff or invalid reading".into(),
                quarantine,
            );
        }
        if !matches!(sample.fan_rpm, [Some(cpu), Some(gpu)] if cpu > 0 && gpu > 0) {
            return self.enter_quarantine(
                FaultKind::FanFailure,
                sample.at_ms,
                "both fans must report nonzero RPM".into(),
                quarantine,
            );
        }
        if sample.cooling != CoolingHealth::Active
            || sample.writer != WriterStatus::Exclusive
            || sample.platform != self.baseline.context.platform
        {
            return self.enter_quarantine(
                FaultKind::EnvironmentOrWriterConflict,
                sample.at_ms,
                "cooling inactive, writer conflict or platform drift".into(),
                quarantine,
            );
        }
        self.decide_step(
            sample.at_ms,
            sample.tctl_mc.unsigned_abs(),
            last_step_at_ms,
            current_power_w,
            steps_taken,
        )
    }

    fn decide_step(
        &mut self,
        at_ms: u64,
        tctl_mc: u32,
        last_step_at_ms: u64,
        current_power_w: u16,
        steps_taken: u8,
    ) -> TrialAction {
        let bounds = self.baseline.bounds;
        let target_mc = u32::from(bounds.target_temp_c) * 1_000;
        let cooled_down = at_ms.saturating_sub(last_step_at_ms) >= bounds.cooldown_between_steps_ms;
        let next_w = if !cooled_down {
            current_power_w
        } else if tctl_mc > target_mc && current_power_w > bounds.min_power_w {
            current_power_w
                .saturating_sub(bounds.step_w)
                .max(bounds.min_power_w)
        } else if tctl_mc.saturating_add(HYSTERESIS_MC) < target_mc
            && current_power_w < bounds.max_power_w
        {
            current_power_w
                .saturating_add(bounds.step_w)
                .min(bounds.max_power_w)
        } else {
            current_power_w
        };
        if next_w == current_power_w {
            if let TrialState::Active {
                last_sensor_at_ms, ..
            } = &mut self.state
            {
                *last_sensor_at_ms = at_ms;
            }
            return TrialAction::Hold {
                power_w: current_power_w,
            };
        }
        let next_steps = steps_taken.saturating_add(1);
        if next_steps > bounds.max_steps {
            return self.enter_stop(StopReason::StepBudgetReached, at_ms);
        }
        if let TrialState::Active {
            last_step_at_ms: step_ts,
            current_power_w: power,
            steps_taken: steps,
            last_sensor_at_ms,
            ..
        } = &mut self.state
        {
            *step_ts = at_ms;
            *power = next_w;
            *steps = next_steps;
            *last_sensor_at_ms = at_ms;
        }
        TrialAction::SimulatedStep {
            from_w: current_power_w,
            to_w: next_w,
            step_index: next_steps,
        }
    }

    #[doc = include_str!("../../docs/adaptive.md")]
    pub fn apply(
        &mut self,
        event: TrialEvent,
        quarantine: &mut QuarantineStore,
    ) -> Result<TrialAction, &'static str> {
        let at_ms = event.at_ms();
        if at_ms < self.last_event_at_ms {
            return Err("trial clock moved backwards");
        }
        self.last_event_at_ms = at_ms;

        match event {
            TrialEvent::RetryAttempt { .. } => Ok(match &self.state {
                TrialState::Quarantined { record, .. } => TrialAction::RefusedQuarantined {
                    fault: record.fault,
                },
                _ => TrialAction::NoOp,
            }),
            TrialEvent::ReviewRecovery {
                at_ms,
                reviewer,
                restoration_verified,
                note,
            } => {
                if !matches!(self.state, TrialState::Quarantined { .. }) {
                    return Ok(TrialAction::NoOp);
                }
                let review = ReviewRecord {
                    key: self.key(),
                    reviewer,
                    reviewed_at_ms: at_ms,
                    restoration_verified,
                    note,
                };
                if quarantine.review_recovery(review.clone()).is_err() {
                    return Ok(TrialAction::RefusedUnverifiedRecovery);
                }
                self.state = TrialState::Recovered {
                    review,
                    restored_to_w: self.baseline_power_w(),
                };
                Ok(TrialAction::RecoveryRecorded)
            }
            TrialEvent::StopRequested { at_ms } => Ok(match self.state {
                TrialState::Active { .. } => self.enter_stop(StopReason::OperatorStop, at_ms),
                _ => TrialAction::NoOp,
            }),
            TrialEvent::PowerSourceChanged { at_ms, source } => Ok(match self.state {
                TrialState::Active { .. } if source != PowerSource::Ac => {
                    self.enter_stop(StopReason::PowerSourceChanged, at_ms)
                }
                _ => TrialAction::NoOp,
            }),
            TrialEvent::Interrupted { at_ms, detail } => Ok(match self.state {
                TrialState::Active { .. } => {
                    self.enter_quarantine(FaultKind::Interrupted, at_ms, detail, quarantine)
                }
                _ => TrialAction::NoOp,
            }),
            TrialEvent::FaultInjected {
                at_ms,
                fault,
                detail,
            } => Ok(match self.state {
                TrialState::Active { .. } => {
                    self.enter_quarantine(fault, at_ms, detail, quarantine)
                }
                _ => TrialAction::NoOp,
            }),
            TrialEvent::Sample(sample) => Ok(self.evaluate_sample(&sample, quarantine)),
        }
    }
}
