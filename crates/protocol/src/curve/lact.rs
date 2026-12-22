use super::{Draft, UniqueValue, Value};
use std::{collections::BTreeMap, path::Path};
use tuf_core::vf::Setting;

pub const INVALID: &str = "Expected a TUF GPU curve capture and readable LACT YAML for the FA507UI RTX 4070 with matching voltage anchors";

const TARGET: &str = "10DE:2860-1043:35A8-0000:01:00.0";

fn settings(yaml: &str) -> Option<BTreeMap<u8, Setting>> {
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! {
            max_documents: 1,
            max_depth: 32,
            max_events: 32768,
            max_anchors: 0,
            max_aliases: 0,
        },
        merge_keys: serde_saphyr::MergeKeyPolicy::Error,
        reject_unsupported_tags: true,
        strict_booleans: true,
        leading_zero_numbers_as_strings: true,
    };
    let UniqueValue(config) = serde_saphyr::from_str_with_options(yaml, options).ok()?;
    let profile = match &config["current_profile"] {
        Value::Null => &config,
        Value::String(name) => config["profiles"].get(name)?,
        _ => return None,
    };
    let points = profile["gpus"][TARGET]["nvidia_gpu_vf_curve"].as_object()?;
    if points.is_empty() || points.len() > 255 {
        return None;
    }
    points
        .iter()
        .map(|(key, point)| {
            let index = key.parse::<u8>().ok()?;
            if index.to_string() != *key || point.as_object()?.len() != 2 {
                return None;
            }
            let voltage_mv = u16::try_from(point["voltage"].as_u64()?).ok()?;
            let offset_mhz = i32::try_from(point["clockspeed_offset"].as_i64()?).ok()?;
            Some((
                index,
                Setting {
                    voltage_mv: Some(voltage_mv),
                    offset_mhz,
                },
            ))
        })
        .collect()
}

fn import(capture: &Value, yaml: &str) -> Option<Draft> {
    if capture.get("format").is_some()
        || capture["active_nvidia"] != tuf_core::benchmark::gpu::ADDRESS
    {
        return None;
    }
    let mut draft = super::decode(capture)?;
    draft.import_offsets(&settings(yaml)?)?;
    Some(draft)
}

#[must_use]
pub fn load(capture: &Path, config: &Path) -> Option<Draft> {
    let snapshot = crate::snapshot::load(capture)?;
    let bytes = crate::snapshot::bytes(config)?;
    import(&snapshot, std::str::from_utf8(&bytes).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn capture() -> Value {
        json!({"writable":false,"active_nvidia":"0000:01:00.0","vf_curve":{
            "source":"LACT 0.10.1","writable":false,"config_present":false,
            "points":[{"index":7,"reported":{"index":7,"voltage_mv":885,"frequency_mhz":1750,
            "base_voltage_mv":880,"base_frequency_mhz":1700,"offset_mhz":45},
            "configured":null,"comparison":"no_setting"}]}})
    }

    #[test]
    fn active_profile_is_an_edit_not_readback() {
        let base = format!(
            "gpus:\n  {TARGET}:\n    mem_clock_offsets: {{0: 777}}\n    nvidia_gpu_vf_curve:\n      7: {{voltage: 885, clockspeed_offset: 150}}\n"
        );
        let mut draft = import(&capture(), &base).unwrap();
        assert_eq!(draft.at(7).unwrap().frequency_mhz, 1855);
        let yaml = format!(
            "{base}current_profile: private\nprofiles:\n  private:\n    gpus:\n      {TARGET}:\n        nvidia_gpu_vf_curve:\n          '7': {{voltage: 885, clockspeed_offset: -635}}\n"
        );
        draft = import(&capture(), &yaml).unwrap();
        let saved = super::super::export(&draft);
        assert_eq!(saved["points"], capture()["vf_curve"]["points"]);
        assert_eq!(saved["changes"], json!([{"index":7,"delta_mhz":-680}]));
        assert!(!saved.to_string().contains("private") && !saved.to_string().contains("777"));
        assert!(draft.undo() && draft.changes().is_empty());
        assert!(draft.redo());
        assert_eq!(super::super::decode(&saved).unwrap().at(7), draft.at(7));
    }

    #[test]
    fn rejects_ambiguous_or_unanchored_files() {
        let base = format!(
            "gpus:\n  {TARGET}:\n    nvidia_gpu_vf_curve:\n      7: {{voltage: 885, clockspeed_offset: 150}}\n"
        );
        for invalid in [
            base.replace("35A8", "FFFF"),
            base.replace("885", "884"),
            base.replace("7:", "07:"),
            base.replace("voltage: 885, ", ""),
            base.replace("150", "150, clockspeed_offset: 1"),
            format!("{base}current_profile: missing\n"),
            format!("{base}---\n{base}"),
            format!("{base}      '7': {{voltage: 885, clockspeed_offset: 1}}\n"),
            format!("{base}      9: {{voltage: 895, clockspeed_offset: -635}}\n"),
        ] {
            assert!(import(&capture(), &invalid).is_none(), "{invalid}");
        }
        let mut wrong = capture();
        wrong["active_nvidia"] = json!("0000:02:00.0");
        assert!(import(&wrong, &base).is_none());
    }
}
