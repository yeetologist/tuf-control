pub mod review;
mod unique;
use serde_json::{Value, json};
use std::{fs::File, io::Read, path::Path};
use tuf_core::vf::draft::{Change, Draft};
pub use unique::UniqueValue;

#[must_use]
pub fn export(draft: &Draft) -> Value {
    let mut value = json!({"format":"tuf-vf-draft-v1","writable":false,"points":draft.rows(),"changes":draft.changes()});
    if let Some(evidence) = draft.evidence() {
        value["format"] = json!("tuf-vf-draft-v2");
        value["evidence"] = json!(evidence);
    }
    value
}

#[must_use]
pub fn decode(value: &Value) -> Option<Draft> {
    let (points, changes) = if value.get("format").is_some() {
        let changes: Vec<Change> = serde_json::from_value(value.get("changes")?.clone()).ok()?;
        (value.get("points")?, changes)
    } else {
        let curve = value.get("vf_curve")?;
        if value["writable"] != false
            || curve["writable"] != false
            || curve["source"] != "LACT 0.10.1"
        {
            return None;
        }
        (curve.get("points")?, vec![])
    };
    if points.as_array()?.len() > 256 {
        return None;
    }
    let mut draft = Draft::new(serde_json::from_value(points.clone()).ok()?, &changes)?;
    let source = if value.get("format").is_some() {
        value
    } else {
        &value["vf_curve"]
    };
    if let Some(data) = source.get("evidence") {
        draft = draft.with_evidence(serde_json::from_value(data.clone()).ok()?)?;
    }
    if let Some(present) = source.get("config_present") {
        let present = present.as_bool()?;
        if draft
            .evidence()
            .is_some_and(|e| e.config_present() != present)
            || (!present && draft.rows().iter().any(|row| row.configured.is_some()))
        {
            return None;
        }
    }
    if value.get("format").is_some() {
        (export(&draft) == *value).then_some(draft)
    } else {
        (json!(draft.rows()) == *points).then_some(draft)
    }
}

#[must_use]
pub fn load(path: &Path) -> Option<Draft> {
    let prior = path.symlink_metadata().ok()?;
    if !prior.is_file() || prior.len() == 0 || prior.len() > super::MAX {
        return None;
    }
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > super::MAX {
        return None;
    }
    let mut data = Vec::new();
    file.take(super::MAX + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 > super::MAX {
        return None;
    }
    let UniqueValue(value) = serde_json::from_slice(&data).ok()?;
    decode(&value)
}

#[test]
fn offline_round_trip_is_redacted_and_rejects_inconsistent_evidence() {
    use tuf_core::vf::draft::Edit;
    let point = json!({"index":8,"voltage_mv":890,"frequency_mhz":1980,"base_voltage_mv":885,"base_frequency_mhz":1930,"offset_mhz":65});
    let sample = json!({"lact":{"names":["private"]},"writable":false,"vf_curve":{"source":"LACT 0.10.1","writable":false,"points":[{"index":8,"reported":point,"configured":null,"comparison":"no_setting"}]}});
    let mut d = decode(&sample).unwrap();
    let review = review::lines(&d).join("\n");
    assert!(review.contains("Reported +65 MHz · Config unset"));
    assert!(review.contains("offset differs from frequency minus base"));
    assert_eq!(d.edit(8, 8, Edit::Shift(-50)), Some(true));
    let saved = export(&d);
    assert!(!saved.to_string().contains("private"));
    assert_eq!(decode(&saved).unwrap().at(8).unwrap().offset_mhz, 15);
    for (pointer, replacement) in [
        ("/format", json!("v2")),
        ("/writable", json!(true)),
        ("/points/0/comparison", json!("matches")),
        ("/points/0/index", json!(7)),
        ("/changes/0/index", json!(6)),
        ("/changes/0/delta_mhz", json!(-1980)),
    ] {
        let mut bad = saved.clone();
        *bad.pointer_mut(pointer).unwrap() = replacement;
        assert!(decode(&bad).is_none(), "{pointer}");
    }
}

#[test]
fn v1_and_v2_exports_are_stable_and_reject_unknown_formats() {
    let point = json!({"index":8,"voltage_mv":890,"frequency_mhz":1980,"base_voltage_mv":885,"base_frequency_mhz":1930,"offset_mhz":65});
    let v1 = json!({"format":"tuf-vf-draft-v1","writable":false,"points":[{"index":8,"reported":point,"configured":null,"comparison":"no_setting"}],"changes":[]});
    let draft = decode(&v1).expect("valid v1 fixture");
    assert_eq!(export(&draft), v1);
    let mut v2 = export(&draft);
    v2["format"] = json!("tuf-vf-draft-v2");
    v2["evidence"] = json!({"graphics_p0":null,"exposures":[]});
    assert_eq!(decode(&v2).map(|d| export(&d)), Some(v2.clone()));
    for format in ["tuf-vf-draft-v0", "tuf-vf-draft-v3", "v2"] {
        let mut invalid = v2.clone();
        invalid["format"] = json!(format);
        assert!(decode(&invalid).is_none(), "{format}");
    }
    let mut invalid = v2;
    invalid["writable"] = json!(true);
    assert!(decode(&invalid).is_none());
}

#[test]
fn limits_survive_draft_edits_but_never_grant_ownership() {
    use tuf_core::vf::draft::Edit;
    let point = json!({"index":8,"voltage_mv":890,"frequency_mhz":1980,"base_voltage_mv":885,"base_frequency_mhz":1930,"offset_mhz":65});
    let sample = json!({"writable":false,"vf_curve":{"source":"LACT 0.10.1","writable":false,"points":[{"index":8,"reported":point,"configured":null,"comparison":"no_setting"}],"evidence":{"graphics_p0":{"min_mhz":-50,"max_mhz":70},"exposures":["memory_offsets"]}}});
    let mut draft = decode(&sample).unwrap();
    assert_eq!(draft.edit(8, 8, Edit::Shift(15)), Some(true));
    let mut saved = export(&draft);
    assert_eq!(saved["format"], "tuf-vf-draft-v2");
    let again = decode(&saved).unwrap();
    let report = review::report(&again);
    assert_eq!(report["writable"], false);
    assert_eq!(report["rollback_verified"], false);
    assert_eq!(report["exclusive_owner_verified"], false);
    assert_eq!(report["points"][0]["proposed_offset_mhz"], 80);
    let text = review::lines(&again).join("\n");
    for expected in [
        "outside graphics P0",
        "memory offsets",
        "Writes blocked",
        "-50 to 70 MHz",
    ] {
        assert!(text.contains(expected));
    }
    saved["evidence"]["graphics_p0"]["max_mhz"] = json!(-100);
    assert!(decode(&saved).is_none());
    saved["evidence"]["graphics_p0"] = Value::Null;
    saved["evidence"]["secret"] = json!("private");
    assert!(decode(&saved).is_none());
}

#[test]
fn absent_config_allows_service_evidence_but_not_configured_settings() {
    let point = json!({"index":8,"voltage_mv":890,"frequency_mhz":1980,"base_voltage_mv":885,"base_frequency_mhz":1930,"offset_mhz":65});
    let mut sample = json!({"writable":false,"vf_curve":{
        "source":"LACT 0.10.1","writable":false,"config_present":false,
        "points":[{"index":8,"reported":point,"configured":null,"comparison":"no_setting"}],
        "evidence":{"graphics_p0":null,"exposures":["no_gpu_config","profile_hooks"]}
    }});
    let mut saved = export(&decode(&sample).unwrap());
    assert!(decode(&saved).is_some());
    for presence in [json!(true), json!("false"), Value::Null] {
        sample["vf_curve"]["config_present"] = presence;
        assert!(decode(&sample).is_none());
    }
    sample["vf_curve"]["config_present"] = json!(false);
    for source in ["LACT 0.10.0", "LACT 0.10.2", "LACT 0.10.1-dev"] {
        sample["vf_curve"]["source"] = json!(source);
        assert!(decode(&sample).is_none());
    }
    saved["evidence"]["exposures"] = json!(["no_gpu_config", "power_cap"]);
    assert!(decode(&saved).is_none());
    saved["evidence"]["exposures"] = json!(["no_gpu_config"]);
    saved["points"][0]["configured"] = json!({"voltage_mv":890,"offset_mhz":65});
    saved["points"][0]["comparison"] = json!("matches");
    assert!(decode(&saved).is_none());
    saved["evidence"]["exposures"] = json!([]);
    assert!(decode(&saved).is_some());
}
