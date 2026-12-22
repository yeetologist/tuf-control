use serde_json::Value;
use std::io::{Error, Result};
use tuf_protocol::{Request, call};

pub(super) fn run(args: &[&str]) -> Result<Value> {
    match args {
        ["status"] => return call(Request::PowerdStatus {}),
        ["revert", id] => return call(Request::PowerdRevert { id: (*id).into() }),
        _ => (),
    }
    let (action, apply) = args
        .strip_suffix(&["--apply"])
        .map_or((args, false), |a| (a, true));
    if action == ["session"] {
        let preview = call(Request::PowerdSessionPreview {})?;
        if !apply {
            return Ok(preview);
        }
        return call(Request::PowerdSessionStart {
            expected: serde_json::from_value(preview["preview"].clone())?,
        });
    }
    let workload = match action {
        ["trial"] => None,
        ["workload", id] if tuf_core::valid_id(id) => Some((*id).into()),
        _ => return Err(Error::other(super::HELP)),
    };
    let v = call(Request::PowerdPreview { workload })?;
    if !apply {
        return Ok(v);
    }
    call(Request::PowerdStart {
        expected: serde_json::from_value(v["preview"].clone())?,
    })
}

pub(super) fn render(args: &[&str]) -> Result<Value> {
    match args {
        [] => Ok(
            serde_json::json!({"applied":false,"preview":tuf_render::preview()?,"scope":"FurMark Vulkan 800x600 for 5 s with temporary Dynamic Boost. GPU stress: save work, ensure clear ventilation and supervise. Ctrl-C stops the client; verify restoration in gpu powerd status."}),
        ),
        ["--apply", "--confirm-stress"] => tuf_render::run(
            tuf_render::preview()?,
            &std::sync::atomic::AtomicBool::new(false),
        ),
        _ => Err(Error::other(
            "expected gpu render [--apply --confirm-stress]",
        )),
    }
}

#[test]
fn rejects_partial_stress_consent_and_extra_options() {
    for args in [
        &["--apply"][..],
        &["--confirm-stress"],
        &["--apply", "--confirm-stress", "--duration", "30"],
    ] {
        assert!(
            render(args)
                .unwrap_err()
                .to_string()
                .starts_with("expected gpu render")
        );
    }
}
