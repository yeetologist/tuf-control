pub mod audit;
pub mod draft;
pub mod review;
pub mod session;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Point {
    pub index: u8,
    pub voltage_mv: u16,
    pub frequency_mhz: u16,
    pub base_voltage_mv: u16,
    pub base_frequency_mhz: u16,
    pub offset_mhz: i32,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Setting {
    pub voltage_mv: Option<u16>,
    pub offset_mhz: i32,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    NoSetting,
    MissingPoint,
    VoltageChanged,
    OffsetChanged,
    OffsetOnly,
    Matches,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Row {
    pub index: u8,
    pub reported: Option<Point>,
    pub configured: Option<Setting>,
    pub comparison: Comparison,
}

#[must_use]
pub fn compare(points: Vec<Point>, settings: BTreeMap<u8, Setting>) -> Option<Vec<Row>> {
    if points.is_empty()
        || points.len() > 256
        || points.windows(2).any(|p| p[0].index >= p[1].index)
    {
        return None;
    }
    let mut rows = BTreeMap::new();
    for p in points {
        if p.voltage_mv == 0 || p.base_voltage_mv == 0 || p.frequency_mhz == 0 {
            return None;
        }
        rows.insert(
            p.index,
            Row {
                index: p.index,
                reported: Some(p),
                configured: None,
                comparison: Comparison::NoSetting,
            },
        );
    }
    for (index, setting) in settings {
        let row = rows.entry(index).or_insert(Row {
            index,
            reported: None,
            configured: None,
            comparison: Comparison::MissingPoint,
        });
        if let Some(p) = &row.reported {
            row.comparison = if setting.voltage_mv.is_some_and(|mv| mv != p.voltage_mv) {
                Comparison::VoltageChanged
            } else if setting.offset_mhz != p.offset_mhz {
                Comparison::OffsetChanged
            } else if setting.voltage_mv.is_none() {
                Comparison::OffsetOnly
            } else {
                Comparison::Matches
            };
        }
        row.configured = Some(setting);
    }
    Some(rows.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn point(index: u8) -> Point {
        Point {
            index,
            voltage_mv: 875,
            frequency_mhz: 2010,
            base_voltage_mv: 870,
            base_frequency_mhz: 1890,
            offset_mhz: 135,
        }
    }
    #[test]
    fn compares_reported_offsets_not_calculated_deltas() {
        let setting = |voltage_mv, offset_mhz| Setting {
            voltage_mv,
            offset_mhz,
        };
        let settings = BTreeMap::from([
            (1, setting(Some(875), 135)),
            (2, setting(None, 135)),
            (4, setting(Some(874), 135)),
            (5, setting(None, -600)),
            (255, setting(Some(875), 135)),
        ]);
        let rows = compare(
            vec![point(0), point(1), point(2), point(4), point(5)],
            settings,
        )
        .unwrap();
        assert_eq!(
            rows.iter().map(|r| r.index).collect::<Vec<_>>(),
            [0, 1, 2, 4, 5, 255]
        );
        assert!(rows[5].reported.is_none() && rows[0].configured.is_none());
        assert_eq!(
            rows.into_iter().map(|r| r.comparison).collect::<Vec<_>>(),
            [
                Comparison::NoSetting,
                Comparison::Matches,
                Comparison::OffsetOnly,
                Comparison::VoltageChanged,
                Comparison::OffsetChanged,
                Comparison::MissingPoint
            ]
        );
    }
    #[test]
    fn empty_repeated_or_reordered_points_never_imply_stock() {
        for points in [
            vec![],
            vec![point(3), point(3)],
            vec![point(5), point(1)],
            vec![Point {
                voltage_mv: 0,
                ..point(2)
            }],
        ] {
            assert!(compare(points, BTreeMap::new()).is_none());
        }
    }
}
