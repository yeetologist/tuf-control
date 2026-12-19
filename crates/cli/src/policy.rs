use serde_json::Value;
use std::fmt::Write as _;
use std::{
    fs,
    io::{Error, Result},
};
use tuf_core::{
    Config,
    policy::{Domain, PolicyStore, PowerSource, Workload},
};
use tuf_protocol::Request;

const POLICY_HELP: &str = "tufctl policy COMMAND [--json]
policy status
policy plan WORKLOAD [ac|usb-c|battery] [--draft FILE]
policy save FILE [--note TEXT]
policy history
policy restore REVISION
policy migrate LEGACY_FILE [--apply]
policy import FILE
policy export WORKLOAD
policy preset-users cpu|cooling|gpu PRESET_ID";

fn parse_domain(value: &str) -> Result<Domain> {
    match value {
        "cpu" => Ok(Domain::Cpu),
        "cooling" => Ok(Domain::Cooling),
        "gpu" => Ok(Domain::Gpu),
        _ => Err(Error::other("Preset domain must be cpu, cooling or gpu")),
    }
}

fn parse_plan(rest: &[&str]) -> Result<Request> {
    let Some((&id, tail)) = rest.split_first() else {
        return Err(Error::other(POLICY_HELP));
    };
    let mut source = None;
    let mut draft = None;
    let mut index = 0;
    while index < tail.len() {
        if tail[index] == "--draft" {
            let path = tail
                .get(index + 1)
                .ok_or_else(|| Error::other("--draft requires a workload JSON file"))?;
            let parsed: Workload = serde_json::from_slice(&fs::read(path)?)?;
            draft = Some(parsed);
            index += 2;
        } else if source.is_none() {
            source = Some(
                PowerSource::parse(tail[index])
                    .ok_or_else(|| Error::other("Power source must be ac, usb-c or battery"))?,
            );
            index += 1;
        } else {
            return Err(Error::other(POLICY_HELP));
        }
    }
    Ok(Request::PolicyPlan {
        id: id.to_owned(),
        draft,
        source,
    })
}

pub(crate) fn request(args: &[&str]) -> Result<Option<Request>> {
    let Some((&"policy", rest)) = args.split_first() else {
        return Ok(None);
    };
    let req = match rest {
        ["status"] => Request::PolicyStatus,
        ["history"] => Request::PolicyHistory,
        ["export", id] => Request::PolicyExport {
            id: (*id).to_owned(),
        },
        ["preset-users", domain, id] => Request::PolicyPresetUsers {
            domain: parse_domain(domain)?,
            id: (*id).to_owned(),
        },
        ["restore", rev] => Request::PolicyRestoreRevision {
            revision: rev
                .parse()
                .map_err(|_| Error::other("Revision must be a non-negative integer"))?,
        },
        ["plan", tail @ ..] => parse_plan(tail)?,
        ["save", path] => Request::PolicySave {
            store: serde_json::from_slice::<PolicyStore>(&fs::read(path)?)?,
            note: None,
        },
        ["save", path, "--note", note] => Request::PolicySave {
            store: serde_json::from_slice::<PolicyStore>(&fs::read(path)?)?,
            note: Some((*note).to_owned()),
        },
        ["migrate", path] => Request::PolicyMigrate {
            legacy: serde_json::from_slice::<Config>(&fs::read(path)?)?,
            apply: false,
        },
        ["migrate", path, "--apply"] => Request::PolicyMigrate {
            legacy: serde_json::from_slice::<Config>(&fs::read(path)?)?,
            apply: true,
        },
        ["import", path] => Request::PolicyImport {
            store: serde_json::from_slice::<PolicyStore>(&fs::read(path)?)?,
        },
        _ => return Err(Error::other(POLICY_HELP)),
    };
    Ok(Some(req))
}

pub(crate) fn format(value: &Value) -> Option<String> {
    if let (Some(id), Some(source), Some(steps)) = (
        value["workload_id"].as_str(),
        value["source"].as_str(),
        value["steps"].as_array(),
    ) {
        let mut out = format!(
            "Plan: {id} ({source})   Executable: {}",
            if value["executable"] == true {
                "yes"
            } else {
                "no"
            }
        );
        for (i, step) in steps.iter().enumerate() {
            let domain = step["domain"].as_str().unwrap_or("unknown");
            let action = step["action"].as_str().unwrap_or("");
            let state = step["status"]["state"].as_str().unwrap_or("unknown");
            let _ = write!(out, "\n  {}. [{state}] {domain}: {action}", i + 1);
        }
        if let Some(blockers) = value["blockers"].as_array()
            && !blockers.is_empty()
        {
            out.push_str("\nBlockers:");
            for item in blockers {
                if let Some(msg) = item.as_str() {
                    out.push_str("\n  - ");
                    out.push_str(msg);
                }
            }
        }
        return Some(out);
    }
    if let Some(store) = value.get("store").filter(|s| s.is_object()) {
        let rev = store["revision"].as_u64().unwrap_or(0);
        let count = store["workloads"]
            .as_object()
            .map_or(0, serde_json::Map::len);
        let history = value["history_count"].as_u64().unwrap_or(0);
        let persisted = if value["persisted"] == true {
            "saved"
        } else {
            "templates (not saved yet)"
        };
        return Some(format!(
            "Policy v{}   Revision: {rev} ({persisted})   Workloads: {count}   History: {history}",
            store["version"].as_u64().unwrap_or(0)
        ));
    }
    if value["saved"] == true && value["applied"] == false && value["revision"].is_u64() {
        return Some(format!(
            "Saved policy revision {} (not applied to hardware)",
            value["revision"]
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_policy_subcommands_and_rejects_bad_arguments() -> Result<()> {
        assert!(matches!(
            request(&["policy", "status"])?,
            Some(Request::PolicyStatus)
        ));
        assert!(matches!(
            request(&["policy", "history"])?,
            Some(Request::PolicyHistory)
        ));
        assert!(matches!(
            request(&["policy", "export", "gaming"])?,
            Some(Request::PolicyExport { ref id }) if id == "gaming"
        ));
        assert!(matches!(
            request(&["policy", "preset-users", "cooling", "turbo_rust"])?,
            Some(Request::PolicyPresetUsers { domain: Domain::Cooling, ref id }) if id == "turbo_rust"
        ));
        assert!(matches!(
            request(&["policy", "plan", "gaming", "usb-c"])?,
            Some(Request::PolicyPlan { ref id, draft: None, source: Some(PowerSource::UsbC) }) if id == "gaming"
        ));
        assert!(matches!(
            request(&["policy", "restore", "4"])?,
            Some(Request::PolicyRestoreRevision { revision: 4 })
        ));
        assert!(request(&["status"])?.is_none());
        for invalid in [
            &["policy"][..],
            &["policy", "plan"],
            &["policy", "plan", "gaming", "invalid-source"],
            &["policy", "preset-users", "battery", "x"],
            &["policy", "restore", "abc"],
        ] {
            assert!(request(invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn formats_plan_and_status_for_interactive_terminals() {
        let plan = json!({
            "workload_id": "gaming",
            "source": "ac",
            "executable": false,
            "steps": [
                {"domain": "platform", "action": "Set platform profile to Performance", "status": {"state": "blocked"}}
            ],
            "blockers": ["platform: unmanaged in current deployment"]
        });
        let rendered = format(&plan).unwrap_or_default();
        assert!(rendered.contains("Plan: gaming (ac)"));
        assert!(rendered.contains("Executable: no"));
        assert!(rendered.contains("platform: unmanaged in current deployment"));

        let status = json!({
            "persisted": false,
            "history_count": 0,
            "store": {"version": 2, "revision": 0, "workloads": {"gaming": {}}}
        });
        let rendered = format(&status).unwrap_or_default();
        assert!(rendered.contains("Policy v2"));
        assert!(rendered.contains("templates (not saved yet)"));
    }
}
