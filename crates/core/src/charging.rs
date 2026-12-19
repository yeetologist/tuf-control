use serde::{Deserialize, Serialize};

pub const DEFAULT_MINUTES: u16 = 240;

#[must_use]
pub fn valid_minutes(minutes: u16) -> bool {
    (1..=1440).contains(&minutes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    Unplugged,
    Expired,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FullCharge {
    pub started_seconds: u64,
    pub minutes: u16,
    pub end: Option<End>,
}

impl FullCharge {
    #[must_use]
    pub fn start(
        normal: Option<u8>,
        observed: u8,
        external: Option<bool>,
        now: u64,
        minutes: u16,
    ) -> Option<Self> {
        (normal == Some(observed)
            && (40..100).contains(&observed)
            && external == Some(true)
            && valid_minutes(minutes))
        .then_some(Self {
            started_seconds: now,
            minutes,
            end: None,
        })
    }

    #[must_use]
    pub fn remaining(self, now: u64) -> u64 {
        if self.end.is_some() || now < self.started_seconds {
            return 0;
        }
        (u64::from(self.minutes) * 60).saturating_sub(now - self.started_seconds)
    }

    #[must_use]
    pub fn due(self, now: u64, external: Option<bool>) -> Option<End> {
        self.end.or_else(|| {
            if self.remaining(now) == 0 {
                Some(End::Expired)
            } else if external == Some(false) {
                Some(End::Unplugged)
            } else {
                None
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_applied_preference_and_positive_external_power() {
        for (normal, observed, external, minutes) in [
            (None, 80, Some(true), 60),
            (Some(100), 100, Some(true), 60),
            (Some(80), 90, Some(true), 60),
            (Some(80), 80, None, 60),
            (Some(80), 80, Some(false), 60),
            (Some(80), 80, Some(true), 0),
            (Some(80), 80, Some(true), 1441),
        ] {
            assert!(FullCharge::start(normal, observed, external, 5, minutes).is_none());
        }
    }
    #[test]
    fn expiry_includes_elapsed_sleep_and_unplug_is_sticky() {
        let mut full = FullCharge::start(Some(40), 40, Some(true), 100, 1).unwrap();
        assert_eq!(full.remaining(159), 1);
        assert_eq!(full.due(159, None), None);
        assert_eq!(full.due(160, Some(true)), Some(End::Expired));
        assert_eq!(full.due(99, Some(true)), Some(End::Expired));
        full.end = full.due(110, Some(false));
        assert_eq!(full.due(200, Some(true)), Some(End::Unplugged));
    }
}
