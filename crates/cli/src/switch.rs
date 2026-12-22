use serde_json::Value;
use std::io::{Error, Result};
use tuf_core::graphics::Mode;
use tuf_protocol::{Request, call};

fn parse_target(value: &str) -> Result<Mode> {
    match value {
        "hybrid" | "Hybrid" => Ok(Mode::Hybrid),
        "dedicated" | "AsusMuxDgpu" => Ok(Mode::AsusMuxDgpu),
        _ => Err(Error::other(
            "gpu switch only supports hybrid or dedicated targets",
        )),
    }
}

pub(super) fn review(args: &[&str]) -> Result<Value> {
    let [target, boot, "--confirm"] = args else {
        return Err(Error::other(
            "review-mux hybrid|dedicated ORIGIN_BOOT --confirm",
        ));
    };
    call(Request::GpuReviewMux {
        origin_boot: (*boot).to_owned(),
        target: parse_target(target)?,
    })
}

fn parse(args: &[&str]) -> Result<(Mode, bool)> {
    match args {
        [target] => Ok((parse_target(target)?, false)),
        [target, "--confirm"] => Ok((parse_target(target)?, true)),
        _ => Err(Error::other(
            "usage: tufctl gpu switch hybrid|dedicated [--confirm]",
        )),
    }
}

pub(super) fn run(args: &[&str]) -> Result<Value> {
    let (target, confirm) = parse(args)?;
    let status = call(Request::GpuStatus {})?;
    if !confirm {
        return Err(Error::other(
            "preview only: review `tufctl gpu status` and pass --confirm to stage a reboot-required graphics switch",
        ));
    }
    if status["can_switch"] != true {
        return Err(Error::other(
            "controller graphics switching is disabled, blocked, or has an unresolved attempt",
        ));
    }
    let expected_target = serde_json::to_value(target)?;
    let allowed = status["switchable_targets"]
        .as_array()
        .is_some_and(|list| list.contains(&expected_target));
    if !allowed {
        return Err(Error::other(
            "requested graphics target is not currently switchable",
        ));
    }
    let expected_source: Mode = serde_json::from_value(status["supergfxd"]["reported"].clone())
        .map_err(|_| Error::other("current supergfxd mode unavailable"))?;
    call(Request::GpuSwitch {
        target,
        expected_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supported_switch_targets_and_confirmation() -> Result<()> {
        assert_eq!(parse(&["hybrid"])?, (Mode::Hybrid, false));
        assert_eq!(parse(&["hybrid", "--confirm"])?, (Mode::Hybrid, true));
        assert_eq!(
            parse(&["dedicated", "--confirm"])?,
            (Mode::AsusMuxDgpu, true)
        );
        for bad in [
            &[][..],
            &["integrated", "--confirm"],
            &["hybrid", "--apply"],
            &["hybrid", "--confirm", "extra"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        Ok(())
    }
}
