#[derive(Clone, Copy)]
pub struct Sample {
    pub id: (u64, u64),
    pub range_uj: u64,
    pub value_uj: u64,
}

pub struct Total {
    previous: Sample,
    sum_uj: u64,
}

impl Total {
    #[must_use]
    pub fn new(first: Sample) -> Self {
        Self {
            previous: first,
            sum_uj: 0,
        }
    }

    #[must_use]
    pub fn next_sample(self, current: Sample) -> Option<Self> {
        let previous = self.previous;
        if current.id != previous.id
            || current.range_uj != previous.range_uj
            || current.value_uj >= current.range_uj
            || previous.value_uj >= previous.range_uj
        {
            return None;
        }
        let delta = current.value_uj.checked_sub(previous.value_uj)?;
        Some(Self {
            previous: current,
            sum_uj: self.sum_uj.checked_add(delta)?,
        })
    }

    #[must_use]
    pub fn millijoules(self) -> Option<u32> {
        u32::try_from(self.sum_uj / 1000).ok().filter(|mj| *mj > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(value_uj: u64) -> Sample {
        Sample {
            id: (7, 12),
            range_uj: 1_000_000,
            value_uj,
        }
    }
    #[test]
    fn convert_once_and_suppress_stalled_or_submillijoule_results() {
        let total = || Total::new(sample(100));
        assert_eq!(
            total().next_sample(sample(100)).unwrap().millijoules(),
            None
        );
        assert_eq!(
            total().next_sample(sample(1099)).unwrap().millijoules(),
            None
        );
        assert_eq!(
            total()
                .next_sample(sample(900))
                .unwrap()
                .next_sample(sample(2100))
                .unwrap()
                .millijoules(),
            Some(2)
        );
    }
    #[test]
    fn reject_counter_reset_wrap_range_change_and_replacement() {
        let total = || Total::new(sample(999_999));
        for invalid in [
            sample(0),
            sample(900_000),
            sample(1_000_000),
            Sample {
                id: (7, 13),
                ..sample(999_999)
            },
            Sample {
                range_uj: 2_000_000,
                ..sample(999_999)
            },
        ] {
            assert!(total().next_sample(invalid).is_none());
        }
    }
}
