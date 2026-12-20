use super::*;
use crate::vf::Setting;
use std::collections::BTreeMap;

fn rows() -> Vec<Row> {
    let point = |index, frequency_mhz, offset_mhz| Point {
        index,
        frequency_mhz,
        offset_mhz,
        voltage_mv: 850,
        base_voltage_mv: 840,
        base_frequency_mhz: 1700,
    };
    compare(
        vec![
            point(3, 1760, 45),
            point(7, 1810, 80),
            point(255, 2000, 260),
        ],
        BTreeMap::from([(
            5,
            Setting {
                voltage_mv: None,
                offset_mhz: 12,
            },
        )]),
    )
    .unwrap()
}

#[test]
fn sparse_edits_keep_actual_offsets_and_config_only_rows() {
    let mut d = Draft::new(rows(), &[]).unwrap();
    assert_eq!(d.edit(3, 7, Edit::Shift(-15)), Some(true));
    assert_eq!(
        d.at(3),
        Some(Preview {
            frequency_mhz: 1745,
            offset_mhz: 30
        })
    );
    assert_eq!(d.at(5), None);
    assert_eq!(d.changes().len(), 2);
    assert_eq!(d.edit(3, 255, Edit::Flatten(7)), Some(true));
    assert_eq!(
        d.at(255),
        Some(Preview {
            frequency_mhz: 1795,
            offset_mhz: 55
        })
    );
    assert_eq!(d.edit(3, 255, Edit::Restore), Some(true));
    assert_eq!(d.changes(), []);
    assert!(d.undo() && d.undo());
    assert_eq!(d.at(255).unwrap().frequency_mhz, 2000);
    assert!(d.redo());
    assert_eq!(d.edit(3, 3, Edit::Shift(1)), Some(true));
    assert!(!d.redo());
    assert_eq!(d.descending_steps(), 1);
    assert_eq!(d.rows(), rows());
}

#[test]
fn invalid_range_or_overflow_never_commits_a_partial_edit() {
    let mut data = rows();
    data[3].reported.as_mut().unwrap().offset_mhz = i32::MAX;
    let mut d = Draft::new(data, &[]).unwrap();
    for (a, b, action) in [
        (3, 255, Edit::Shift(1)),
        (255, 3, Edit::Restore),
        (3, 255, Edit::Shift(-1760)),
        (3, 3, Edit::Shift(i32::MAX)),
        (3, 7, Edit::Flatten(255)),
        (3, 7, Edit::Flatten(5)),
        (3, 5, Edit::Restore),
    ] {
        assert_eq!(d.edit(a, b, action), None);
        assert!(d.changes().is_empty() && !d.undo());
    }
}

#[test]
fn history_is_bounded_and_noops_do_not_truncate_redo() {
    let mut d = Draft::new(rows(), &[]).unwrap();
    for _ in 0..=HISTORY {
        assert_eq!(d.edit(3, 3, Edit::Shift(1)), Some(true));
    }
    for _ in 0..HISTORY {
        assert!(d.undo());
    }
    assert!(!d.undo());
    assert_eq!(d.at(3).unwrap().offset_mhz, 46);
    assert_eq!(d.edit(3, 3, Edit::Shift(0)), Some(false));
    assert!(d.redo());
}
