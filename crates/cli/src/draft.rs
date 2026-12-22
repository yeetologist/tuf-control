use serde_json::Value;
use std::io::{Error, Result};
use tuf_core::vf::draft::Edit;
use tuf_protocol::curve;

fn parse(args: &[&str]) -> Option<(u8, u8, Edit)> {
    let [first, last, action @ ..] = args else {
        return None;
    };
    let edit = match action {
        ["shift", by] => Edit::Shift(by.parse().ok()?),
        ["flatten", anchor] => Edit::Flatten(anchor.parse().ok()?),
        ["restore"] => Edit::Restore,
        ["configured"] => Edit::Configured,
        _ => return None,
    };
    Some((first.parse().ok()?, last.parse().ok()?, edit))
}

pub(super) fn import_lact(args: &[&str]) -> Result<Value> {
    let [capture, config] = args else {
        return Err(Error::other(
            "expected gpu import-lact CAPTURE.json CONFIG.yaml",
        ));
    };
    let draft = curve::lact::load(capture.as_ref(), config.as_ref())
        .ok_or_else(|| Error::other(curve::lact::INVALID))?;
    Ok(curve::export(&draft))
}

pub(super) fn run(args: &[&str]) -> Result<Value> {
    let usage = || {
        Error::other(
            "gpu draft FILE [FIRST LAST shift MHZ|flatten ANCHOR|restore|configured] · offline only",
        )
    };
    let [file, rest @ ..] = args else {
        return Err(usage());
    };
    let mut draft = curve::load(file.as_ref())
        .ok_or_else(|| Error::other("expected a bounded gpu curve JSON file or V/F draft"))?;
    if !rest.is_empty() {
        let (first, last, edit) = parse(rest).ok_or_else(usage)?;
        draft
            .edit(first, last, edit)
            .ok_or_else(|| Error::other("invalid V/F range, anchor or arithmetic; configured offsets need matching reported points and voltages"))?;
    }
    Ok(curve::export(&draft))
}

#[test]
fn no_apply_or_device_argument() {
    assert_eq!(
        parse(&["0", "255", "shift", "-30"]),
        Some((0, 255, Edit::Shift(-30)))
    );
    assert!(parse(&["1", "1", "restore", "--apply"]).is_none());
    assert!(parse(&["0", "256", "flatten", "0"]).is_none());
    assert!(parse(&["--id", "0", "restore"]).is_none());
}
