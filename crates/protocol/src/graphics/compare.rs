use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};
use tuf_core::graphics::compare::{Comparison, Difference, compare};

#[must_use]
pub fn load(before: &Path, after: &Path) -> Option<Comparison> {
    compare(
        &crate::snapshot::load(before)?,
        &crate::snapshot::load(after)?,
    )
}

#[must_use]
pub fn report(comparison: &Comparison) -> Value {
    let mut report = json!(comparison);
    report["offline"] = json!(true);
    report["writable"] = json!(false);
    report["restoration_verified"] = json!(false);
    report
}

fn label(state: Difference) -> &'static str {
    match state {
        Difference::Same => "same",
        Difference::Different => "different",
        Difference::Incomplete => "incomplete",
    }
}

fn section(
    rows: &mut Vec<String>,
    name: &str,
    state: Difference,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) {
    rows.push(format!("{name}: {}", label(state)));
    for key in before
        .keys()
        .chain(after.keys().filter(|k| !before.contains_key(*k)))
    {
        let left = before.get(key).map_or("not observed", String::as_str);
        let right = after.get(key).map_or("not observed", String::as_str);
        if left != right {
            rows.push(format!("{key} · {left} → {right}"));
        } else if left == "connected, enabled" {
            rows.push(format!("{key} · {left} in both"));
        }
    }
}

#[must_use]
pub fn lines(c: &Comparison) -> Vec<String> {
    let (a, b) = (&c.before, &c.after);
    let mode = |v: Option<tuf_core::graphics::Mode>| {
        v.map_or_else(|| "unresolved".to_owned(), |m| format!("{m:?}"))
    };
    let mut rows = vec![
        "Offline comparison · Before → After · No changes applied".into(),
        "Saved observations only · Physical routing and restoration unverified".into(),
        format!(
            "Idle backend mode: {} · {} → {}",
            label(c.mode),
            mode(a.mode),
            mode(b.mode)
        ),
    ];
    section(
        &mut rows,
        "PCI adapters",
        c.adapters,
        &a.adapters,
        &b.adapters,
    );
    section(
        &mut rows,
        "Cached DRM connectors",
        c.connectors,
        &a.connectors,
        &b.connectors,
    );
    section(
        &mut rows,
        "Graphics service states",
        c.services,
        &a.services,
        &b.services,
    );
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        json!({
            "owner":"unmanaged", "writable":false, "graphics_service_job_pending":false,
            "lact":{"selected":"private-profile"},
            "supergfxd":{"reported":"Hybrid","configured":"Hybrid","pending":null,
                "required":"Nothing","supported":["Hybrid","Integrated"],
                "always_reboot":false,"no_logind":false,"hotplug_type":"None"},
            "services":{"supergfxd.service":"active","lactd.service":"inactive",
                "asusd.service":"not_loaded","asus-shutdown.service":"not_loaded",
                "nvidia-powerd.service":"active"},
            "devices":[
                {"address":"0000:01:00.0","vendor":"10de","device":"2860","driver":"nvidia",
                 "runtime":"active","edp":[],"external":[{"connector":"card1-DP-1","enabled":true,"status":"connected"}]},
                {"address":"0000:66:00.0","vendor":"1002","device":"1900","driver":"amdgpu",
                 "runtime":"active","edp":[{"connector":"card0-eDP-2","enabled":true,"status":"connected"}],"external":[]}
            ]
        })
    }

    #[test]
    fn distinguish_renumbering_from_moving_a_display_or_replacing_a_gpu() {
        let before = sample();
        let mut after = before.clone();
        after["devices"][0]["external"][0]["connector"] = json!("card7-DP-1");
        after["devices"].as_array_mut().unwrap().reverse();
        let c = compare(&before, &after).unwrap();
        for result in [c.connectors, c.adapters, c.mode, c.services] {
            assert_eq!(result, Difference::Same);
        }
        assert_eq!(report(&c)["restoration_verified"], false);
        assert!(!report(&c).to_string().contains("private-profile"));
        after["devices"][0]["external"] = after["devices"][1]["external"].take();
        after["devices"][1]["external"] = json!([]);
        after["services"]["nvidia-powerd.service"] = json!("inactive");
        let moved = compare(&before, &after).unwrap();
        assert_eq!(moved.connectors, Difference::Different);
        assert_eq!(moved.services, Difference::Different);
        let text = lines(&moved).join("\n");
        assert!(text.contains("0000:66:00.0 DP-1 · not observed → connected, enabled"));
        assert!(text.contains("nvidia-powerd · active → inactive"));
        after["devices"][0]["device"] = json!("15bf");
        let replaced = compare(&before, &after).unwrap();
        assert_eq!(replaced.adapters, Difference::Different);
        assert_eq!(replaced.connectors, Difference::Incomplete);
    }

    #[test]
    fn two_incomplete_reports_do_not_establish_a_match() {
        for (path, value) in [
            ("/supergfxd/required", json!("Reboot")),
            ("/supergfxd/pending", json!("Integrated")),
            ("/supergfxd/configured", json!("Integrated")),
            ("/supergfxd", Value::Null),
        ] {
            let mut data = sample();
            *data.pointer_mut(path).unwrap() = value;
            data["devices"][0]["external"] = Value::Null;
            data["graphics_service_job_pending"] = json!(true);
            let c = compare(&data, &data).unwrap();
            assert_eq!(c.mode, Difference::Incomplete);
            assert_eq!(c.connectors, Difference::Incomplete);
            assert_eq!(c.services, Difference::Incomplete);
        }
    }

    #[test]
    fn reject_duplicate_and_invalid_route_keys() {
        let mut data = sample();
        for name in ["card1-eDP-2", "card1-DP-1\ninvalid", "card1-DP-"] {
            data["devices"][0]["external"][0]["connector"] = json!(name);
            assert!(compare(&sample(), &data).is_none());
        }
        let mut data = sample();
        data["devices"][0]["external"]
            .as_array_mut()
            .unwrap()
            .push(json!({"connector":"card2-DP-1","status":"connected","enabled":true}));
        assert!(compare(&sample(), &data).is_none());
        let mut data = sample();
        data["devices"][1]["address"] = json!("0000:01:00.0");
        assert!(compare(&sample(), &data).is_none());
    }
}
