use super::*;
use crate::vf::{Point, Setting, compare, draft::Edit};
use std::collections::BTreeMap;

const P0: Limits = Limits {
    min_mhz: -100,
    max_mhz: 1000,
};

#[test]
fn matches_lact_bounds_but_flags_its_clamp_and_widened_minimum() {
    assert_eq!(
        check_offset(270, -270, Some(P0)),
        BTreeSet::from([Finding::OutsideP0, Finding::WouldClamp])
    );
    assert_eq!(
        check_offset(270, -269, Some(P0)),
        BTreeSet::from([Finding::OutsideP0])
    );
    for offset in [-271, 1500] {
        assert_eq!(
            check_offset(270, offset, Some(P0)),
            BTreeSet::from([Finding::OutsideP0, Finding::OutsideLactRange])
        );
    }
    for offset in [-100, 1000] {
        assert_eq!(check_offset(270, offset, Some(P0)), BTreeSet::new());
    }
    assert_eq!(
        check_offset(
            270,
            -500,
            Some(Limits {
                min_mhz: -1000,
                max_mhz: 1000
            })
        ),
        BTreeSet::from([Finding::WouldClamp])
    );
    assert_eq!(
        check_offset(0, i32::MAX, None),
        BTreeSet::from([Finding::MissingBase, Finding::KhzOverflow])
    );
}

#[test]
fn preserve_unedited_settings_and_review_rollback_independently() {
    let point = |index| Point {
        index,
        frequency_mhz: 320,
        offset_mhz: 45,
        base_frequency_mhz: 270,
        base_voltage_mv: 450,
        voltage_mv: 450,
    };
    let setting = |mv, offset_mhz| Setting {
        voltage_mv: mv,
        offset_mhz,
    };
    let rows = compare(
        vec![point(0), point(2), point(3), point(255)],
        BTreeMap::from([
            (0, setting(Some(500), 1500)),
            (1, setting(None, -40)),
            (2, setting(None, 45)),
        ]),
    )
    .unwrap();
    let mut draft = Draft::new(rows, &[])
        .unwrap()
        .with_evidence(Evidence {
            graphics_p0: Some(P0),
            exposures: BTreeSet::new(),
        })
        .unwrap();
    assert_eq!(draft.edit(0, 0, Edit::Shift(-315)), Some(true));
    let review = draft.review();
    assert_eq!(review[0].original_offset_mhz, Some(1500));
    assert_eq!(review[0].proposed_offset_mhz, Some(-270));
    assert!(review[0].baseline.contains(&Finding::VoltageMismatch));
    assert!(review[0].baseline.contains(&Finding::OffsetMismatch));
    assert!(review[0].baseline.contains(&Finding::OutsideLactRange));
    assert!(review[0].proposal.contains(&Finding::WouldClamp));
    assert!(review[0].proposal.contains(&Finding::BaseDiscrepancy));
    assert!(review[1].baseline.contains(&Finding::MissingPoint));
    assert!(review[2].baseline.contains(&Finding::MissingAnchor));
    assert!(review[3].baseline.contains(&Finding::UnconfiguredOffset));
    assert!(review[4].baseline.contains(&Finding::UnsupportedIndex));
    assert!(
        review[1..]
            .iter()
            .all(|r| !r.changed && r.original_offset_mhz == r.proposed_offset_mhz)
    );
}

#[test]
fn baseline_checks_unedited_points_without_manufacturing_offsets() {
    let point = |index, base_frequency_mhz, offset_mhz| Point {
        index,
        frequency_mhz: 1480,
        offset_mhz,
        base_frequency_mhz,
        base_voltage_mv: 678,
        voltage_mv: 680,
    };
    let rows = compare(
        vec![point(0, 1425, 60), point(1, 0, 0), point(2, 1425, 55)],
        BTreeMap::from([(
            0,
            Setting {
                voltage_mv: Some(680),
                offset_mhz: 60,
            },
        )]),
    )
    .unwrap();
    let mut draft = Draft::new(rows, &[]).unwrap();
    let review = draft.review();
    assert_eq!(
        review[0].baseline,
        BTreeSet::from([Finding::BaseDiscrepancy])
    );
    assert_eq!(review[1].baseline, BTreeSet::from([Finding::MissingBase]));
    assert_eq!(
        review[2].baseline,
        BTreeSet::from([Finding::UnconfiguredOffset])
    );
    assert!(
        review
            .iter()
            .all(|row| !row.changed && row.proposal.is_empty())
    );
    assert_eq!(draft.edit(0, 1, Edit::Shift(15)), Some(true));
    let edited = draft.review();
    assert_eq!(edited[0].baseline, review[0].baseline);
    assert_eq!(edited[0].proposal, review[0].baseline);
    assert_eq!(edited[1].proposal, review[1].baseline);
    assert_eq!(edited[0].proposed_offset_mhz, Some(75));
    assert!(draft.undo());
    assert_eq!(draft.review()[0].baseline, review[0].baseline);
}

#[test]
fn configured_only_rows_keep_findings_that_do_not_require_readback() {
    let row = |voltage_mv, offset_mhz| Row {
        index: 9,
        reported: None,
        configured: Some(Setting {
            voltage_mv,
            offset_mhz,
        }),
        comparison: crate::vf::Comparison::MissingPoint,
    };
    let sparse = row(None, -101);
    assert_eq!(
        baseline(&sparse, Some(P0)),
        BTreeSet::from([
            Finding::MissingPoint,
            Finding::MissingAnchor,
            Finding::OutsideP0,
        ])
    );
    assert_eq!(
        baseline(&sparse, None),
        BTreeSet::from([Finding::MissingPoint, Finding::MissingAnchor,])
    );
    for offset in [i32::MIN, i32::MAX] {
        assert_eq!(
            baseline(&row(Some(865), offset), None),
            BTreeSet::from([Finding::MissingPoint, Finding::KhzOverflow,])
        );
    }
    assert_eq!(
        baseline(&row(Some(865), 0), Some(P0)),
        BTreeSet::from([Finding::MissingPoint])
    );
}
