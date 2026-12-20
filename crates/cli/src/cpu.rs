use serde_json::{Value, json};
use std::io::{Error, Result};
use tuf_protocol::{Request, call, cpu_preview};

pub(super) fn run(args: &[&str]) -> Result<Value> {
    if args == ["status"] {
        return call(Request::CpuStatus);
    }
    if args == ["probe"] {
        return call(Request::CpuProbe);
    }
    let status = call(Request::CpuStatus)?;
    if status["age_ms"].as_u64().is_none_or(|age| age >= 15000) {
        return Err(Error::other("stale CPU observations"));
    }
    match args {
        ["workload", id] => Ok(
            json!({"applied":false,"scope":"CPU only; CO zero requested first, no voltage readback","preview":cpu_preview(&status,id)?}),
        ),
        ["workload", id, "--apply"] | ["workload", id, "--apply", "--confirm-co"] => {
            let preview = cpu_preview(&status, id)?;
            let confirm_co = args.len() == 4;
            if (preview.settings.curve_optimizer_steps < 0) != confirm_co {
                return Err(Error::other(
                    "--confirm-co must be supplied only for explicitly authorized negative CO",
                ));
            }
            call(Request::CpuApply {
                preview,
                confirm_co,
            })
        }
        ["restore"] if status["restore"].is_object() => Ok(
            json!({"applied":false,"preview":status["restore"],"co_requested":0,"from_stage":status["journal"]["stage"]}),
        ),
        ["restore", "--apply"] if status["restore"].is_object() => {
            call(tuf_protocol::cpu_restore(&status)?)
        }
        ["reduce", "--keep-snapshot"] if status["can_retain_snapshot"] == true => Ok(json!({
            "applied":false,"boost":false,"co_requested":0,"limits_restored":false,
            "co_locked":true,"restore_requires_confirmation":true,"snapshot":status["restore"]
        })),
        ["reduce", "--keep-snapshot", "--apply"] if status["can_retain_snapshot"] == true => {
            call(Request::CpuReduceKeep {
                expected: serde_json::from_value(status["restore"].clone())?,
            })
        }
        ["reduce"] if status["can_reduce"] == true => Ok(
            json!({"applied":false,"boost":false,"co_requested":0,"limits_restored":false,"co_locked":true}),
        ),
        ["reduce", "--apply"] if status["can_reduce"] == true => call(Request::CpuReduce),
        ["restore" | "reduce", ..] => {
            Err(Error::other("CPU action unavailable; inspect cpu status"))
        }
        _ => Err(Error::other(super::HELP)),
    }
}
