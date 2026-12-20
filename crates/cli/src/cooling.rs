use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
};
use tuf_core::{cooling::Target, policy::PlatformProfile};
use tuf_protocol::{Request, call, cooling_request};

pub(super) fn run(args: &[&str]) -> Result<Value> {
    let status = call(Request::CoolingStatus)?;
    if args == ["status"] {
        return Ok(status);
    }
    let (args, apply) = match args {
        [args @ .., "--apply"] => (args, true),
        _ => (args, false),
    };
    let request = preview(&status, args)?;
    if apply {
        call(request)
    } else {
        Ok(json!({"preview":request,"applied":false,"scope":"platform and cooling only"}))
    }
}

fn preview(status: &Value, args: &[&str]) -> Result<Request> {
    if status["age_ms"].as_u64().is_none_or(|age| age >= 15000) {
        return Err(Error::other("stale cooling status"));
    }
    if args == ["revalidate"] {
        let expected = serde_json::from_value(status["factory_review"].clone())
            .map_err(|_| Error::other("no eligible legacy factory identity review"))?;
        return Ok(Request::CoolingRevalidate { expected });
    }
    let (target, id) = match args {
        ["workload", id] => (
            serde_json::from_value(status["workloads"][id].clone())
                .map_err(|_| Error::other("no applicable cooling target for this workload"))?,
            Some(*id),
        ),
        ["factory"] | ["factory", _] | ["custom", _, _] => {
            let profile = if args.len() == 1 {
                status["profile"].as_str()
            } else {
                args.get(1).copied()
            }
            .and_then(PlatformProfile::parse)
            .ok_or_else(|| Error::other("unknown platform profile"))?;
            let curves = if let Some(path) = args.get(2) {
                Some(serde_json::from_slice(&fs::read(path)?)?)
            } else {
                None
            };
            (Target { profile, curves }, None)
        }
        _ => return Err(Error::other(super::HELP)),
    };
    cooling_request(status, target, id)
}

#[test]
fn preview_binds_observed_state_and_rejects_unavailable_profiles() {
    let fan = json!({"enabled":false,"temp_c":vec![0;8],"pwm":vec![0;8]});
    let status = json!({"observed":{"cpu":fan,"gpu":fan,"profile":"balanced"},"profile":"balanced","owner":"tuf-control","writable":true,"source":"ac","choices":["balanced"],"age_ms":5});
    assert!(matches!(
        preview(&status, &["factory"]),
        Ok(Request::CoolingApply { .. })
    ));
    assert!(preview(&status, &["factory", "quiet"]).is_err());
    assert!(preview(&status, &["workload", "missing"]).is_err());
}
