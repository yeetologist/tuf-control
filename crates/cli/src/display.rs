use serde_json::{Value, json};
use std::io::{Error, Result};
use tuf_core::display::Change;
use tuf_protocol::session::{Request, call, preview};

fn millihertz(text: &str) -> Option<u32> {
    let (hz, frac) = match text.split_once('.') {
        Some((hz, frac)) if (1..=3).contains(&frac.len()) => (hz, frac),
        Some(_) => return None,
        None => (text, ""),
    };
    if hz.is_empty() || !hz.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    format!("{hz}{frac:0<3}")
        .parse()
        .ok()
        .filter(|n| (1..=1_000_000).contains(n))
}
pub(super) fn run(args: &[&str]) -> Result<Value> {
    match args {
        ["status"] => return call(&Request::Status),
        ["keep", id] => return call(&Request::Keep { id: (*id).into() }),
        ["revert", id] => return call(&Request::Revert { id: (*id).into() }),
        _ => (),
    }
    let (args, apply) = match args {
        [rest @ .., "--apply"] => (rest, true),
        _ => (args, false),
    };
    let change = match args {
        ["refresh", hz] => Change::Refresh(
            millihertz(hz)
                .ok_or_else(|| Error::other("use exact advertised Hz with up to three decimals"))?,
        ),
        ["vrr", value @ ("on" | "off")] => Change::Vrr(*value == "on"),
        ["workload", id] => Change::Workload((*id).into()),
        _ => return Err(Error::other(super::HELP)),
    };
    let p = preview(&call(&Request::Status)?, change)?;
    if apply {
        return call(&Request::Apply {
            preview: Box::new(p),
        });
    }
    let target = p
        .target()
        .ok_or_else(|| Error::other("no eligible display target"))?;
    Ok(
        json!({"applied":false,"scope":"internal panel only","trial_seconds":15,"preview":p,"target":target.panel()}),
    )
}

#[test]
fn exact_decimal_refresh_rates() {
    for (s, n) in [
        ("165.003", 165_003),
        ("60", 60_000),
        ("59.94", 59_940),
        ("120.1", 120_100),
    ] {
        assert_eq!(millihertz(s), Some(n));
    }
    for s in [
        "0",
        "1e2",
        "60.",
        "60.0001",
        "-60",
        "NaN",
        ".1",
        "+1",
        "99999999999",
    ] {
        assert_eq!(millihertz(s), None);
    }
}
