use super::{Configuration, Experiment, Run, Series};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Baseline,
    Candidate,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub side: Side,
    pub warmup: bool,
    pub start_ms: u64,
    pub run: Run,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub version: u8,
    pub baseline: Configuration,
    pub candidate: Configuration,
    pub repetitions: u8,
    pub sequence: Vec<Entry>,
    pub outcome: String,
    pub restoration: String,
}

impl TryFrom<Session> for Experiment {
    type Error = &'static str;

    fn try_from(session: Session) -> Result<Self, Self::Error> {
        if session.version != 2
            || session.outcome != "completed"
            || session.restoration != "verified"
        {
            return Err("expected a completed version 2 session with verified restoration");
        }
        let count = usize::from(session.repetitions);
        if !(3..=31).contains(&count) || session.sequence.len() != 2 * (count + 1) {
            return Err("expected two warm-ups and all declared repetitions");
        }
        let mut baseline = Series {
            configuration: session.baseline,
            runs: Vec::with_capacity(count),
        };
        let mut candidate = Series {
            configuration: session.candidate,
            runs: Vec::with_capacity(count),
        };
        let mut end = None;
        let mut low = u32::MAX;
        let mut high = 0;
        for (i, entry) in session.sequence.into_iter().enumerate() {
            if (entry.side == Side::Baseline) != i.is_multiple_of(2) || entry.warmup != (i < 2) {
                return Err("expected alternating baseline and candidate, warm-up pair first");
            }
            if let Some(previous) = end
                && !matches!(entry.start_ms.checked_sub(previous), Some(0..=120_000))
            {
                return Err("overlapping runs or cooldown exceeded 120 seconds");
            }
            let run = entry.run;
            end = Some(
                entry
                    .start_ms
                    .checked_add(u64::from(run.elapsed_ms))
                    .ok_or("run clock overflow")?,
            );
            let series = match entry.side {
                Side::Baseline => &mut baseline,
                Side::Candidate => &mut candidate,
            };
            run.validate(series.configuration.conditions.meter.is_some())?;
            low = low.min(run.start_mc);
            high = high.max(run.start_mc);
            if high - low > super::START_SPAN_MC {
                return Err("session starting temperatures differ by more than 3 °C");
            }
            if !entry.warmup {
                series.runs.push(run);
            }
        }
        Ok(Self {
            version: 1,
            baseline,
            candidate,
        })
    }
}
