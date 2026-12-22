use super::{Point, Row, compare, review::Evidence};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const HISTORY: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Shift(i32),
    Flatten(u8),
    Restore,
    Configured,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub index: u8,
    pub delta_mhz: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preview {
    pub frequency_mhz: u16,
    pub offset_mhz: i32,
}

fn preview(point: &Point, delta: i32) -> Option<Preview> {
    let frequency_mhz = u16::try_from(i32::from(point.frequency_mhz).checked_add(delta)?).ok()?;
    let offset_mhz = point.offset_mhz.checked_add(delta)?;
    (frequency_mhz != 0).then_some(Preview {
        frequency_mhz,
        offset_mhz,
    })
}

fn configured_delta(point: &Point, setting: &super::Setting) -> Option<i32> {
    if point.index == u8::MAX || setting.voltage_mv != Some(point.voltage_mv) {
        return None;
    }
    setting.offset_mhz.checked_mul(1000)?;
    setting.offset_mhz.checked_sub(point.offset_mhz)
}

pub struct Draft {
    rows: Vec<Row>,
    evidence: Option<Evidence>,
    deltas: Vec<i32>,
    undo: VecDeque<Vec<i32>>,
    redo: Vec<Vec<i32>>,
}

impl Draft {
    #[must_use]
    pub fn new(rows: Vec<Row>, changes: &[Change]) -> Option<Self> {
        if rows.len() > 256 || changes.len() > rows.len() {
            return None;
        }
        let points = rows.iter().filter_map(|r| r.reported.clone()).collect();
        let settings = rows
            .iter()
            .filter_map(|r| Some((r.index, r.configured.clone()?)))
            .collect();
        if compare(points, settings)? != rows
            || changes
                .windows(2)
                .any(|pair| pair[0].index >= pair[1].index)
        {
            return None;
        }
        let mut deltas = vec![0; rows.len()];
        for change in changes {
            let i = rows.binary_search_by_key(&change.index, |r| r.index).ok()?;
            preview(rows[i].reported.as_ref()?, change.delta_mhz)?;
            if change.delta_mhz == 0 {
                return None;
            }
            deltas[i] = change.delta_mhz;
        }
        Some(Self {
            rows,
            evidence: None,
            deltas,
            undo: VecDeque::new(),
            redo: Vec::new(),
        })
    }

    #[must_use]
    pub fn with_evidence(mut self, evidence: Evidence) -> Option<Self> {
        if !evidence.consistent(&self.rows) {
            return None;
        }
        self.evidence = Some(evidence);
        Some(self)
    }

    #[must_use]
    pub fn evidence(&self) -> Option<&Evidence> {
        self.evidence.as_ref()
    }

    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    #[must_use]
    pub fn changes(&self) -> Vec<Change> {
        self.rows
            .iter()
            .zip(&self.deltas)
            .filter_map(|(row, &delta_mhz)| {
                (delta_mhz != 0).then_some(Change {
                    index: row.index,
                    delta_mhz,
                })
            })
            .collect()
    }

    fn position(&self, index: u8) -> Option<usize> {
        let pos = self.rows.binary_search_by_key(&index, |r| r.index).ok()?;
        self.rows[pos].reported.as_ref()?;
        Some(pos)
    }

    #[must_use]
    pub fn at(&self, index: u8) -> Option<Preview> {
        let pos = self.position(index)?;
        preview(self.rows[pos].reported.as_ref()?, self.deltas[pos])
    }

    #[must_use]
    pub fn descending_steps(&self) -> usize {
        let mut last = None;
        self.rows
            .iter()
            .filter_map(|r| self.at(r.index))
            .filter(|p| {
                last.replace(p.frequency_mhz)
                    .is_some_and(|prev| prev > p.frequency_mhz)
            })
            .count()
    }

    pub fn import_offsets(
        &mut self,
        settings: &std::collections::BTreeMap<u8, super::Setting>,
    ) -> Option<bool> {
        if settings.is_empty() {
            return None;
        }
        let mut next = self.deltas.clone();
        for (&index, setting) in settings {
            let pos = self.position(index)?;
            let point = self.rows[pos].reported.as_ref()?;
            next[pos] = configured_delta(point, setting)?;
            preview(point, next[pos])?;
        }
        Some(self.commit(next))
    }

    pub fn edit(&mut self, first: u8, last: u8, action: Edit) -> Option<bool> {
        let start = self.position(first)?;
        let end = self.position(last)?;
        if end < start {
            return None;
        }
        let mut next = self.deltas.clone();
        let mut imported = false;
        for (r, delta) in self.rows[start..=end].iter().zip(&mut next[start..=end]) {
            if action == Edit::Configured && r.configured.is_some() && r.reported.is_none() {
                return None;
            }
            let Some(p) = r.reported.as_ref() else {
                continue;
            };
            *delta = match action {
                Edit::Shift(by) => delta.checked_add(by)?,
                Edit::Restore => 0,
                Edit::Configured => {
                    let Some(setting) = &r.configured else {
                        continue;
                    };
                    imported = true;
                    configured_delta(p, setting)?
                }
                Edit::Flatten(anchor) if (first..=last).contains(&anchor) => {
                    i32::from(self.at(anchor)?.frequency_mhz) - i32::from(p.frequency_mhz)
                }
                Edit::Flatten(_) => return None,
            };
            preview(p, *delta)?;
        }
        if action == Edit::Configured && !imported {
            return None;
        }
        Some(self.commit(next))
    }

    fn commit(&mut self, next: Vec<i32>) -> bool {
        if next == self.deltas {
            return false;
        }
        if self.undo.len() == HISTORY {
            self.undo.pop_front();
        }
        self.undo
            .push_back(std::mem::replace(&mut self.deltas, next));
        self.redo.clear();
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop_back() else {
            return false;
        };
        self.redo
            .push(std::mem::replace(&mut self.deltas, previous));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo
            .push_back(std::mem::replace(&mut self.deltas, next));
        true
    }
}

#[cfg(test)]
mod tests;
