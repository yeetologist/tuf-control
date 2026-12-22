mod accessories;
mod cooling;
mod cpu;
mod display;
mod draft;
mod policy;
mod powerd;
mod switch;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Error, IsTerminal, Result, Write},
    process::{Command, ExitCode},
};
use tuf_core::{
    Config, Fan, Profile,
    charging::{DEFAULT_MINUTES, valid_minutes},
};
use tuf_hardware::{Action, execute};
use tuf_protocol::{
    Request,
    Request::{Apply, Inspect, ResetCo, Restore, Safe, Save, Status},
    call,
};
const HELP: &str = "tufctl COMMAND [--json]
status | capabilities | inspect | export | import FILE | defaults
accessories status | accessories brightness 0..3|restore [--apply] | accessories overdrive on|off|restore [--apply]
accessories rgb preset ID | static '#RRGGBB' | breathe|pulse '#RRGGBB' SPEED | rainbow-cycle|rainbow-wave SPEED
  SPEED: slow|medium|fast · preview only; append --apply to send temporary RGB (no readback)
display status | display refresh HZ | display vrr on|off | display workload ID (preview; append --apply for 15 s trial)
display keep TRIAL_ID | display revert TRIAL_ID
cpu status | cpu probe | cpu workload ID [--apply [--confirm-co]] | cpu restore [--apply] | cpu reduce [--keep-snapshot] [--apply]
cooling status | cooling factory [PROFILE] [--apply] | cooling custom PROFILE FILE [--apply]
cooling revalidate [--apply] (review legacy factory identity only; no hardware writes)
cooling workload ID [--apply] (platform and cooling only; default is preview)
battery status | battery save PERCENT (preference only) | battery set PERCENT | battery restore
battery full-once [MINUTES] (default 240, range 1..1440) | battery cancel
charge PERCENT (alias for battery set; 40..100)
policy status | plan ID [SOURCE] [--draft FILE] | save FILE [--note TEXT]
policy history | restore REV | migrate FILE [--apply] | import FILE | export ID | preset-users DOMAIN ID
profile list | show ID | apply ID [--pin] | duplicate ID NEW | rename ID NAME | delete ID | put ID FILE
fan list | put ID FILE | delete ID | verify ID
gpu status | gpu probe | gpu curve (explicit NVIDIA or LACT V/F inspection; may affect runtime power)
gpu switch hybrid|dedicated [--confirm] (guarded Managed MUX switch; reboot required)
gpu review-mux hybrid|dedicated ORIGIN_BOOT --confirm (root only; archive after independent post-reboot review)
gpu audit (private LACT + direct NVML recovery checks; may affect runtime power)
gpu compare BEFORE AFTER (offline comparison of saved gpu status JSON)
gpu review FILE (offline LACT curve limits and rollback warnings)
gpu import-lact CAPTURE.json CONFIG.yaml (offline V/F draft only)
gpu draft FILE [FIRST LAST shift MHZ|flatten ANCHOR|restore|configured] (offline JSON only)
gpu render [--apply --confirm-stress] (5 s FurMark Vulkan + Dynamic Boost; no sudo)
gpu powerd status | trial [--apply] | session [--apply] | workload ID [--apply] | revert ID (15 s trial or opt-in 1 h session)
Legacy only: gpu list | gpu mode Hybrid|AsusMuxDgpu|Integrated | screen 60|165
run --preview-workload ID -- PROGRAM [ARGS...] (runs the real program; workload preview only)
explain [--apps [--stable|--watch]] (watch: preview until Ctrl+C; stable: switch focus within 3 seconds) | automation preview pause|resume|release|pin ID|select ID [MINUTES] (session preview, no apply)
workload activate ID REVISION [--apply] (saved manual AC selection, platform and cooling only)
workload restore RESTORE_ID [--apply] (one use, prior profile and both fan settings)
automation simulate|replay FILE [--policy STORE] (offline preview only)
Legacy only: automation enable|disable|map BATTERY USB_C AC
undervolt lock|allow-experimental|restore-experimental|reset
bench history | bench sensors | bench window (Managed CPU observations only) | bench compare FILE [--policies BASELINE CANDIDATE] (offline fixed-work comparison only)
bench candidate ID REVISION --probe (active SMU readback only; no settings or load)
bench gpu [quick|boost-quick|standard|stress 5|15|30|60] [--confirm-stress] (5 s, 60 s or stress minutes; preview by default)
bench baseline --confirm-stress (Managed, 32 single-thread CPU batches at current settings, no sudo)
recover safe|restore | benchmark [tuf-bench args]";
fn main() -> ExitCode {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|s| s == "run") {
        return match scoped(&args[1..]) {
            Ok(code) => code,
            Err(e) => {
                eprintln!("tufctl: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let Some(mut args) = args.iter().map(|s| s.to_str()).collect::<Option<Vec<_>>>() else {
        eprintln!("tufctl: invalid text argument");
        return ExitCode::FAILURE;
    };
    let interactive = interactive_output(&mut args, io::stdout().is_terminal());
    match run(&args, interactive) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tufctl: {error}");
            ExitCode::FAILURE
        }
    }
}
fn scoped(args: &[std::ffi::OsString]) -> Result<ExitCode> {
    use std::os::unix::process::ExitStatusExt;
    let usage = || {
        Error::other(
            "run --preview-workload ID -- PROGRAM [ARGS...] · runs PROGRAM without applying a workload",
        )
    };
    let [flag, workload, separator, program, rest @ ..] = args else {
        return Err(usage());
    };
    if flag != "--preview-workload" || separator != "--" || program.is_empty() {
        return Err(usage());
    }
    let id = workload.to_str().ok_or_else(usage)?;
    let lease = tuf_protocol::command_preview(id)?;
    writeln!(
        io::stderr(),
        "tufctl: running command as caller · {id} preview only · no workload applied"
    )?;
    let status = Command::new(program).args(rest).status()?;
    drop(lease);
    let code = status
        .code()
        .or_else(|| status.signal().map(|n| 128 + n))
        .unwrap_or(1);
    Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)))
}

fn interactive_output(args: &mut Vec<&str>, terminal: bool) -> bool {
    let interactive = terminal && !args.contains(&"--json");
    args.retain(|arg| *arg != "--json");
    interactive
}
fn offline_automation(kind: &str, rest: &[&str], interactive: bool) -> Result<()> {
    use tuf_protocol::automation::{Simulator, text};
    let (path, policy) = match rest {
        [path] => (*path, None),
        [path, "--policy", store] => (*path, Some(store.as_ref())),
        _ => {
            return Err(Error::other(
                "automation simulate|replay FILE [--policy STORE] · offline only",
            ));
        }
    };
    if kind == "replay" {
        let report = tuf_protocol::automation::Timeline::load(path.as_ref(), policy)
            .map_err(Error::other)?;
        return if interactive {
            output(&report.lines.join("\n"))
        } else {
            show(&report.data)
        };
    }
    let report = Simulator::load(path.as_ref(), policy)
        .and_then(|sim| sim.report())
        .ok_or_else(|| Error::other("invalid automation scenario or workload store"))?;
    if interactive {
        output(&text(&report))
    } else {
        show(&report)
    }
}
fn bench_gpu(args: &[&str], interactive: bool) -> Result<()> {
    use tuf_core::benchmark::gpu::Mode;
    let confirmed = args.strip_suffix(&["--confirm-stress"]);
    let mode = match confirmed.unwrap_or(args) {
        [] | ["quick"] => Mode::Quick,
        ["boost-quick"] => Mode::BoostQuick,
        ["standard"] => Mode::Standard,
        ["stress", "5"] => Mode::Stress5,
        ["stress", "15"] => Mode::Stress15,
        ["stress", "30"] => Mode::Stress30,
        ["stress", "60"] => Mode::Stress60,
        _ => {
            return Err(Error::other(
                "expected bench gpu [quick|boost-quick|standard|stress MINUTES] [--confirm-stress]; minutes: 5, 15, 30, 60",
            ));
        }
    };
    if confirmed.is_none() {
        return show(&tuf_render::native::preview(mode)?);
    }
    let value =
        tuf_render::native::run(mode, &std::sync::atomic::AtomicBool::new(false), |line| {
            if interactive {
                eprintln!("{line}");
            }
        })?;
    if interactive {
        output(&tuf_render::native::summary(&value))
    } else {
        show(&value)
    }
}

fn bench(args: &[&str], interactive: bool) -> Result<()> {
    use tuf_protocol::benchmark;
    let data = match args {
        ["gpu", rest @ ..] => return bench_gpu(rest, interactive),
        ["history"] => call(Request::BenchmarkHistory {})?,
        ["sensors"] => call(Request::BenchmarkSensors {})?,
        ["window"] => call(Request::BenchmarkWindow {})?,
        ["candidate", id, revision, "--probe"] if tuf_core::valid_id(id) => {
            call(Request::BenchmarkCandidate {
                workload: (*id).to_owned(),
                revision: revision.parse().map_err(Error::other)?,
            })?
        }
        ["baseline", "--confirm-stress"] => {
            benchmark::run(&std::sync::atomic::AtomicBool::new(false))?
        }
        ["compare", path, rest @ ..] => {
            let policies = match rest {
                [] => None,
                ["--policies", a, b] => Some((a.as_ref(), b.as_ref())),
                _ => {
                    return Err(Error::other(
                        "bench compare FILE [--policies BASELINE CANDIDATE]",
                    ));
                }
            };
            let report = benchmark::load(path.as_ref(), policies).map_err(Error::other)?;
            return if interactive {
                output(&report.lines.join("\n"))
            } else {
                show(&report.data)
            };
        }
        _ => {
            return Err(Error::other(
                "bench history | bench sensors | bench window | bench candidate ID REVISION --probe | bench baseline --confirm-stress | bench compare FILE [--policies BASELINE CANDIDATE]",
            ));
        }
    };
    if interactive {
        output(&benchmark::sensor_summary(&data))
    } else {
        show(&data)
    }
}

fn watch_apps(interactive: bool) -> Result<()> {
    let mut watch = tuf_protocol::session::AppWatch::open()?;
    loop {
        let report = watch.sample()?;
        let text = if interactive {
            controller_output(&report, true)?
        } else {
            serde_json::to_string(&report)?
        };
        match writeln!(io::stdout().lock(), "{text}") {
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
            result => result?,
        }
    }
}

fn run(a: &[&str], interactive: bool) -> Result<()> {
    if a.is_empty() || a == ["--help"] {
        return output(HELP);
    }
    if let ["bench", rest @ ..] = a {
        return bench(rest, interactive);
    }
    if let ["automation", kind @ ("simulate" | "replay"), rest @ ..] = a {
        return offline_automation(kind, rest, interactive);
    }
    if let ["workload", args @ ..] = a {
        return show(&activation(args)?);
    }
    if a == ["explain", "--apps", "--watch"] {
        return watch_apps(interactive);
    }
    if matches!(a, ["explain", "--apps"] | ["explain", "--apps", "--stable"]) {
        let stable = a.len() == 3;
        if stable && interactive {
            eprintln!("Switch to the target window now · Checking twice in 3 seconds");
        }
        if stable {
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        let report = tuf_protocol::session::explain_apps(stable)?;
        return output(&controller_output(&report, interactive)?);
    }
    if let ["display", rest @ ..] = a {
        return show(&display::run(rest)?);
    }
    if let ["accessories", rest @ ..] = a {
        return show(&accessories::run(rest)?);
    }
    if let ["gpu", "compare", rest @ ..] = a {
        use tuf_protocol::graphics::compare;
        let [before, after] = rest else {
            return Err(Error::other("gpu compare BEFORE AFTER · offline only"));
        };
        let comparison = compare::load(before.as_ref(), after.as_ref())
            .ok_or_else(|| Error::other("expected two saved GPU status JSON files"))?;
        if interactive {
            return output(&compare::lines(&comparison).join("\n"));
        }
        return show(&compare::report(&comparison));
    }
    if let ["gpu", "review", rest @ ..] = a {
        let [file] = rest else {
            return Err(Error::other("gpu review FILE · offline only"));
        };
        let draft = tuf_protocol::curve::load(file.as_ref())
            .ok_or_else(|| Error::other("expected a GPU curve or offline draft JSON"))?;
        if interactive {
            return output(&tuf_protocol::curve::review::lines(&draft).join("\n"));
        }
        return show(&tuf_protocol::curve::review::report(&draft));
    }
    if let ["gpu", "import-lact", rest @ ..] = a {
        return show(&draft::import_lact(rest)?);
    }
    if let ["gpu", "draft", rest @ ..] = a {
        return show(&draft::run(rest)?);
    }
    if let ["gpu", "render", rest @ ..] = a {
        return show(&powerd::render(rest)?);
    }
    if let ["gpu", "review-mux", rest @ ..] = a {
        return show(&switch::review(rest)?);
    }
    if let ["gpu", "switch", rest @ ..] = a {
        let reply = switch::run(rest)?;
        return output(&controller_output(&reply, interactive)?);
    }
    if let ["gpu", "powerd", rest @ ..] = a {
        return show(&powerd::run(rest)?);
    }
    if let ["cpu", rest @ ..] = a {
        return show(&cpu::run(rest)?);
    }
    if let ["cooling", rest @ ..] = a {
        return show(&cooling::run(rest)?);
    }
    if let Some(request) = controller_request(a)? {
        return output(&controller_output(&call(request)?, interactive)?);
    }
    let out = match a {
        ["defaults"] => json!(Config::default()),
        ["inspect"] => call(Inspect)?,
        ["gpu", "list"] => call(Inspect)?["gpu_profiles"].clone(),
        ["recover", "safe"] => call(Safe)?,
        ["recover", "restore"] => call(Restore)?,
        ["undervolt", "reset"] => call(ResetCo)?,
        _ => return legacy(a),
    };
    show(&out)
}
fn activation(args: &[&str]) -> Result<Value> {
    if let ["restore", id, flags @ ..] = args {
        if !matches!(flags, [] | ["--apply"]) {
            return Err(Error::other(HELP));
        }
        let report = call(Request::Explain {})?;
        let expected = tuf_protocol::automation::workload_restore(&report)
            .filter(|r| r.id == *id)
            .ok_or_else(|| Error::other("no matching workload restore; check tufctl explain"))?;
        if flags.is_empty() {
            return Ok(json!({"preview":expected,"applied":false,"scope":"platform_and_cooling"}));
        }
        return call(Request::WorkloadRestore { expected });
    }
    let ["activate", id, revision, flags @ ..] = args else {
        return Err(Error::other(HELP));
    };
    if !matches!(flags, [] | ["--apply"]) || !tuf_core::valid_id(id) {
        return Err(Error::other(HELP));
    }
    let revision: u64 = revision.parse().map_err(Error::other)?;
    let report = call(Request::Explain {})?;
    let expected = tuf_protocol::automation::selected_activation(&report, id, revision)
        .map_err(Error::other)?;
    if flags.is_empty() {
        return Ok(json!({"preview":expected,"applied":false,"automatic_restore":false}));
    }
    call(Request::WorkloadActivate { expected })
}

fn preview(args: &[&str]) -> Result<Request> {
    use tuf_core::automation::Action;
    let change = match args {
        ["pause"] => Action::Pause {},
        ["resume"] => Action::Resume {},
        ["release"] => Action::Release {},
        ["pin", id] => Action::Pin {
            workload: (*id).to_owned(),
        },
        ["select", id] => Action::Select {
            workload: (*id).to_owned(),
        },
        ["select", id, minutes] => Action::Timed {
            workload: (*id).to_owned(),
            minutes: minutes
                .parse()
                .ok()
                .filter(|n| (1..=1440).contains(n))
                .ok_or_else(|| Error::other("expected 1..=1440 minutes"))?,
        },
        _ => return Err(Error::other(HELP)),
    };
    Ok(Request::AutomationPreview { change })
}
fn controller_request(a: &[&str]) -> Result<Option<Request>> {
    if let Some(req) = policy::request(a)? {
        return Ok(Some(req));
    }
    Ok(Some(match a {
        ["status"] => Status,
        ["explain"] => Request::Explain {},
        ["automation", "preview", rest @ ..] => preview(rest)?,
        ["gpu", "status"] => Request::GpuStatus {},
        ["gpu", "probe"] => Request::GpuProbe {},
        ["gpu", "curve"] => Request::GpuCurve {},
        ["gpu", "audit"] => Request::GpuAudit {},
        ["capabilities"] => Request::Capabilities,
        ["battery", "status"] => Request::BatteryStatus,
        ["battery", "restore"] => Request::RestoreCharge,
        ["battery", "save", value] => Request::SaveCharge {
            percent: charge_limit(value)?,
        },
        ["battery", "full-once"] => Request::FullOnce {
            minutes: DEFAULT_MINUTES,
        },
        ["battery", "full-once", value] => Request::FullOnce {
            minutes: value
                .parse()
                .ok()
                .filter(|&n| valid_minutes(n))
                .ok_or_else(|| Error::other("Full charge duration must be 1..=1440 minutes"))?,
        },
        ["battery", "cancel"] => Request::CancelFull,
        ["battery", "set", value] | ["charge", value] => Request::Charge {
            percent: charge_limit(value)?,
        },
        ["gpu", "status" | "probe" | "curve" | "audit", ..]
        | [
            "status" | "explain" | "capabilities" | "battery" | "charge",
            ..,
        ] => return Err(Error::other(HELP)),
        _ => return Ok(None),
    }))
}
fn legacy_config(status: &Value) -> Result<Config> {
    if status.get("mode").is_some() || !status["config"].is_object() {
        return Err(Error::other(
            "This command requires the legacy daemon; see tufctl capabilities",
        ));
    }
    Ok(serde_json::from_value(status["config"].clone())?)
}
fn legacy(a: &[&str]) -> Result<()> {
    let config = legacy_config(&call(Status)?)?;
    if let ["benchmark", rest @ ..] = a {
        let status = Command::new("/run/wrappers/bin/sudo")
            .arg("/run/current-system/sw/bin/tuf-bench")
            .args(rest)
            .status()?;
        std::process::exit(status.code().unwrap_or(1))
    }
    let out = match a {
        ["profile", "apply", id] | ["profile", "apply", id, "--pin"] => {
            let mut r = call(Apply {
                id: id.to_string(),
                draft: None,
                pin: a.len() == 4,
            })?;
            if let Some(hz) = r["profile"]["hz"].as_u64() {
                let screen = execute(Action::Screen(hz == 165));
                if let Err(error) = &screen {
                    eprintln!("tufctl: screen: {error}");
                }
                r["screen"] = json!(screen);
            }
            r
        }
        ["screen", v @ ("60" | "165")] => {
            json!(execute(Action::Screen(*v == "165")).map_err(Error::other)?)
        }
        ["gpu", "mode", v] => {
            let name = ["Hybrid", "AsusMuxDgpu", "Integrated"]
                .into_iter()
                .find(|x| x == v)
                .ok_or_else(|| Error::other("unknown mode"))?;
            json!(execute(Action::Graphics(name)).map_err(Error::other)?)
        }
        _ => return settings(a, config),
    };
    show(&out)
}
fn charge_limit(value: &str) -> Result<u8> {
    value
        .parse()
        .ok()
        .filter(|n| (40..=100).contains(n))
        .ok_or_else(|| Error::other("Charge limit must be between 40 and 100"))
}
#[test]
fn charge_bounds() {
    for v in ["40", "100"] {
        assert!(charge_limit(v).is_ok());
    }
    for v in ["39", "101", "unknown"] {
        assert!(charge_limit(v).is_err());
    }
}
fn settings(a: &[&str], mut c: Config) -> Result<()> {
    let get = |id: &str| {
        c.profiles
            .get(id)
            .cloned()
            .ok_or_else(|| Error::other("unknown profile"))
    };
    match a {
        ["export"] => return show(&json!(c)),
        ["import", path] => {
            let mut n: Config = serde_json::from_slice(&fs::read(path)?)?;
            n.revision = c.revision;
            n.automatic = false;
            n.allow_co = false;
            n.restore_co = false;
            c = n;
        }
        ["profile", "list"] => return show(&json!(c.profiles)),
        ["profile", "show", id] => return show(&json!(get(id)?)),
        ["profile", "duplicate", id, new] if !c.profiles.contains_key(*new) => {
            let mut p = get(id)?;
            p.name = new.to_string();
            c.profiles.insert(new.to_string(), p);
        }
        ["profile", "rename", id, name] => {
            let mut p = get(id)?;
            p.name = name.to_string();
            c.profiles.insert(id.to_string(), p);
        }
        ["profile", "delete", id] => {
            c.profiles.remove(*id);
        }
        ["profile", "put", id, file] => {
            let p: Profile = serde_json::from_slice(&fs::read(file)?)?;
            c.profiles.insert(id.to_string(), p);
        }
        ["fan", "list"] => return show(&json!(c.fans)),
        ["fan", "verify", id] => {
            tuf_hardware::power::verify_curve(
                c.fans
                    .get(*id)
                    .ok_or_else(|| Error::other("unknown fan preset"))?,
            )?;
            return show(&json!("curve points match"));
        }
        ["fan", "put", id, file] => {
            let f: Fan = serde_json::from_slice(&fs::read(file)?)?;
            c.fans.insert(id.to_string(), f);
        }
        ["fan", "delete", id] => {
            c.fans.remove(*id);
        }
        ["automation", "enable"] => c.automatic = true,
        ["automation", "disable"] => c.automatic = false,
        ["automation", "map", bat, usb, ac] => {
            c.mapping = [bat.to_string(), usb.to_string(), ac.to_string()];
        }
        ["undervolt", "lock"] => {
            c.allow_co = false;
            c.restore_co = false;
        }
        ["undervolt", "allow-experimental"] => c.allow_co = true,
        ["undervolt", "restore-experimental"] if c.allow_co => c.restore_co = true,
        _ => return Err(Error::other(HELP)),
    }
    show(&call(Save { config: c })?)
}
fn show(v: &Value) -> Result<()> {
    output(&serde_json::to_string_pretty(v)?)
}
fn output(text: &str) -> Result<()> {
    match writeln!(io::stdout().lock(), "{text}") {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

fn controller_output(value: &Value, interactive: bool) -> Result<String> {
    if interactive
        && value["preview_only"] == true
        && let Some(rows) = value["lines"].as_array()
    {
        return Ok(rows
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n"));
    }
    if interactive && value["devices"].is_array() && value["nvml_enabled"].is_boolean() {
        let mut rows = tuf_protocol::graphics::rows(value);
        rows.extend(tuf_protocol::graphics::curve_rows(value));
        return Ok(rows.join("\n"));
    }
    if interactive && let Some(text) = policy::format(value) {
        return Ok(text);
    }
    if interactive && value["saved"] == true && value["applied"] == false {
        return Ok(format!(
            "Saved normal limit: {} (not applied)",
            number(&value["normal_percent"], "%")
        ));
    }
    if !interactive || (value.get("mode").is_none() && value.get("verified").is_none()) {
        return Ok(serde_json::to_string_pretty(value)?);
    }
    if value.get("verified").is_some() {
        return Ok(format!(
            "Charge limit: {} (previous: {})\nChanged: {}   Verified: {}",
            number(&value["threshold_percent"], "%"),
            number(&value["previous_percent"], "%"),
            yes_no(&value["changed"]),
            yes_no(&value["verified"]),
        ));
    }
    let header = format!(
        "Mode: {}   Snapshot age: {}",
        text(&value["mode"]),
        number(&value["age_ms"], " ms"),
    );
    let Some(battery) = value.get("battery") else {
        return Ok(format!("{header}\n{}", battery_summary(value)));
    };
    let mut summary = format!(
        "{header}   Supported: {}\nPower source: {}   Platform: {}   CPU boost: {}\nCustom fan curves: CPU: {}   GPU: {}\n{}",
        yes_no(&value["supported"]),
        text(&value["power"]["source"]),
        text(&value["platform"]),
        yes_no(&value["boost"]),
        yes_no(&value["fans"]["cpu_enabled"]),
        yes_no(&value["fans"]["gpu_enabled"]),
        battery_summary(battery),
    );
    for line in tuf_protocol::control_map::lines(value) {
        summary.push('\n');
        summary.push_str(&line);
    }
    Ok(summary)
}
fn battery_summary(battery: &Value) -> String {
    let telemetry = &battery["telemetry"];
    let mut summary = format!(
        "Battery: {}   {}   {}\nBattery power: {}   Capacity retention: {}\nCharge limit: {}   Previous: {}\nOwner: {}   Writable: {}   Interrupted: {}",
        text(&battery["name"]),
        number(&telemetry["capacity_percent"], "%"),
        text(&telemetry["status"]),
        number(&telemetry["power_w"], " W"),
        number(&telemetry["retention_percent"], "%"),
        number(&battery["threshold_percent"], "%"),
        number(&battery["previous_percent"], "%"),
        text(&battery["owner"]),
        yes_no(&battery["writable"]),
        yes_no(&battery["interrupted"]),
    );
    if let Some(n) = battery["normal_percent"].as_u64() {
        summary.push_str("\nSaved normal limit: ");
        summary.push_str(&n.to_string());
        summary.push('%');
    }
    let full = &battery["full_once"];
    if full.is_object() {
        summary.push_str("\nFull charge once: ");
        if let Some(end) = full["end"].as_str() {
            summary.push_str(end);
            summary.push_str("; restoration pending");
        } else {
            summary.push_str(&number(
                &full["remaining_seconds"],
                " s remaining, or until unplugged",
            ));
        }
    }
    if battery["expired_session"] == true {
        summary.push_str("\nPrior full charge expired: different boot or device. Review and apply the normal limit manually.");
    }
    if let Some(reason) = battery["ownership_conflict"].as_str() {
        summary.push_str("\nOwnership: ");
        summary.push_str(reason);
    }
    if let Some(reason) = battery["error"].as_str() {
        summary.push_str("\nBattery diagnostic: ");
        summary.push_str(reason);
    }
    summary
}
fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("unavailable")
}
fn yes_no(value: &Value) -> &'static str {
    match value.as_bool() {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unavailable",
    }
}
fn number(value: &Value, unit: &str) -> String {
    if value.is_u64() {
        format!("{value}{unit}")
    } else if let Some(n) = value.as_f64() {
        format!("{n:.1}{unit}")
    } else {
        "unavailable".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_commands() -> Result<()> {
        assert!(matches!(controller_request(&["status"])?, Some(Status)));
        assert!(matches!(
            controller_request(&["gpu", "status"])?,
            Some(Request::GpuStatus {})
        ));
        assert!(matches!(
            controller_request(&["gpu", "probe"])?,
            Some(Request::GpuProbe {})
        ));
        assert!(matches!(
            controller_request(&["capabilities"])?,
            Some(Request::Capabilities)
        ));
        assert!(matches!(
            controller_request(&["battery", "status"])?,
            Some(Request::BatteryStatus)
        ));
        assert!(matches!(
            controller_request(&["battery", "restore"])?,
            Some(Request::RestoreCharge)
        ));
        for percent in [40, 80, 100] {
            let value = percent.to_string();
            for command in [&["charge", value.as_str()][..], &["battery", "set", &value]] {
                assert!(
                    matches!(controller_request(command)?, Some(Request::Charge { percent: n }) if n == percent)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn preference_commands_and_status() -> Result<()> {
        assert!(matches!(
            controller_request(&["battery", "save", "80"])?,
            Some(Request::SaveCharge { percent: 80 })
        ));
        assert!(matches!(
            controller_request(&["battery", "full-once"])?,
            Some(Request::FullOnce { minutes: 240 })
        ));
        assert!(matches!(
            controller_request(&["battery", "full-once", "1440"])?,
            Some(Request::FullOnce { minutes: 1440 })
        ));
        assert!(matches!(
            controller_request(&["battery", "cancel"])?,
            Some(Request::CancelFull)
        ));
        let saved = json!({"normal_percent":80,"saved":true,"applied":false});
        assert!(controller_output(&saved, true)?.contains("80% (not applied)"));
        let status = json!({"mode":"managed","threshold_percent":100,"normal_percent":80,"full_once":{"end":"unplugged"}});
        let msg = controller_output(&status, true)?;
        assert!(
            msg.contains("100%")
                && msg.contains("80%")
                && msg.contains("unplugged; restoration pending")
        );
        Ok(())
    }
    #[test]
    fn invalid_commands_do_not_fall_back_to_legacy() {
        for command in [
            &["battery"][..],
            &["charge"],
            &["gpu", "audit", "--apply"],
            &["gpu", "audit", "id"],
            &["gpu", "probe", "--apply"],
            &["gpu", "curve", "--apply"],
            &["gpu", "curve", "id"],
            &["gpu", "status", "on"],
            &["charge", "39"],
            &["charge", "80", "90"],
            &["battery", "set"],
            &["battery", "save", "39"],
            &["battery", "full-once", "0"],
            &["battery", "full-once", "1441"],
            &["battery", "cancel", "80"],
            &["battery", "set", "101"],
            &["battery", "set", "256"],
            &["battery", "restore", "80"],
            &["capabilities", "extra"],
        ] {
            assert!(controller_request(command).is_err());
        }
    }

    #[test]
    fn legacy_gate_rejects_missing_or_ambiguous_status() {
        let mut status = json!({"config": Config::default()});
        assert!(legacy_config(&status).is_ok());
        for mode in [json!("observe"), json!("managed"), Value::Null] {
            status["mode"] = mode;
            assert!(legacy_config(&status).is_err());
        }
        for invalid in [
            Value::Null,
            json!({}),
            json!({"config":null}),
            json!({"config":{}}),
        ] {
            assert!(legacy_config(&invalid).is_err());
        }
    }

    #[test]
    fn json_output_preserves_replies() -> Result<()> {
        let snapshot = json!({"mode":"observe", "battery":{"writable":false}});
        for (terminal, mut args) in [
            (false, vec!["status"]),
            (true, vec!["status", "--json"]),
            (true, vec!["--json", "status"]),
        ] {
            let interactive = interactive_output(&mut args, terminal);
            assert_eq!(args, ["status"]);
            assert_eq!(
                serde_json::from_str::<Value>(&controller_output(&snapshot, interactive)?)?,
                snapshot
            );
        }
        let legacy = json!({"config": Config::default()});
        assert_eq!(
            serde_json::from_str::<Value>(&controller_output(&legacy, true)?)?,
            legacy
        );
        Ok(())
    }

    #[test]
    fn interactive_snapshots_and_receipts() -> Result<()> {
        let battery = json!({"mode":"managed", "name":"BAT0", "interrupted":true,"ownership_conflict":"UPower can write",
            "threshold_percent":80, "previous_percent":100, "writable":false,
            "telemetry":{"status":"Charging", "capacity_percent":66,"power_w":12.5}});
        let snapshot = json!({"mode":"managed", "battery":battery,"age_ms":12,
            "power":{"source":"ac"}, "boost":null, "fans":null});
        assert!(interactive_output(&mut vec!["battery", "status"], true));
        for value in [&snapshot, &battery] {
            let output = controller_output(value, true)?;
            for field in [
                "BAT0",
                "66%",
                "Charging",
                "12.5 W",
                "80%",
                "100%",
                "Interrupted: yes",
                "Writable: no",
                "Ownership: UPower can write",
            ] {
                assert!(output.contains(field));
            }
        }
        let status = controller_output(&snapshot, true)?;
        assert!(status.contains("CPU boost: unavailable"));
        assert!(status.contains("12 ms"));
        let receipt = json!({"threshold_percent":80, "previous_percent":100, "verified":true, "changed":true});
        assert!(controller_output(&receipt, true)?.contains("Verified: yes"));
        Ok(())
    }
}
