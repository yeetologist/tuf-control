//! One request per systemd socket connection. No shell or user-selected paths.
#[path = "../limits.rs"]
mod limits;
use limits::{Limits, Policy};
use std::{
    fs,
    io::{Error, Result},
    process::Command,
};
const BOOST: &str = "/sys/devices/system/cpu/cpufreq/boost";
const FILE: &str = "/run/tuf-control-original";
const KEYS: [&str; 4] = ["stapm-limit", "slow-limit", "fast-limit", "tctl-temp"];
fn ryzen(args: &[String]) -> Result<String> {
    let o =
        Command::new(option_env!("TUF_RYZENADJ").unwrap_or("/run/current-system/sw/bin/ryzenadj"))
            .env_clear()
            .args(args)
            .output()?;
    if !o.status.success() {
        return Err(Error::other("RyzenAdj failed; check ryzen_smu"));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}
fn current() -> Result<Limits> {
    let info = ryzen(&["--info".into()])?;
    let mut a = [0; 6];
    for (i, k) in KEYS.iter().enumerate() {
        a[i] = info
            .lines()
            .find_map(|l| {
                let fields = l.split('|').map(str::trim).collect::<Vec<_>>();
                if fields.get(3) != Some(k) {
                    return None;
                }
                fields[2].parse::<f32>().ok()
            })
            .filter(|n| *n >= 5. && *n <= 110. && n.fract() == 0.)
            .ok_or(Error::other("Missing or fractional limit"))? as i32;
    }
    a[5] = fs::read_to_string(BOOST)?
        .trim()
        .parse()
        .map_err(Error::other)?;
    Ok(Limits(a))
}
fn source() -> Result<String> {
    Ok(format!(
        "{}:{}",
        supply()?,
        fs::read_to_string("/sys/firmware/acpi/platform_profile")?.trim()
    ))
}
fn co(n: i32) -> Result<()> {
    let x = n & 0xfffff;
    let r = ryzen(&[format!("--set-coall={x}")])?;
    if !r
        .lines()
        .any(|l| l.trim() == format!("Successfully set coall to {x}"))
    {
        return Err(Error::other("CO not acknowledged"));
    }
    Ok(())
}
fn apply(x: Limits, src: &str) -> Result<()> {
    if source()? != src {
        return Err(Error::other("Power source/profile changed"));
    }
    fs::write(BOOST, "0")?;
    co(0)?;
    let args = KEYS
        .iter()
        .enumerate()
        .map(|(i, k)| format!("--{k}={}", x.0[i] * if i == 3 { 1 } else { 1000 }))
        .collect::<Vec<_>>();
    ryzen(&args)?;
    std::thread::sleep(std::time::Duration::from_millis(400));
    if current()?.0[..4] != x.0[..4] || source()? != src {
        return Err(Error::other("Firmware limit mismatch"));
    }
    fs::write(BOOST, x.0[5].to_string())?;
    if current()?.0[5] != x.0[5] {
        return Err(Error::other("Boost mismatch"));
    }
    if x.0[4] != 0 {
        co(x.0[4])?
    }
    Ok(())
}
const POLICY: &str = "/var/lib/tuf-control/policy";
const PENDING: &str = "/var/lib/tuf-control/undervolted";
fn store(path: &str, value: &str) -> Result<()> {
    use std::io::Write;
    let tmp = format!("{path}.tmp");
    let mut file = fs::File::create(&tmp)?;
    file.write_all(value.as_bytes())?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    fs::File::open("/var/lib/tuf-control")?.sync_all()
}
fn remove(path: &str) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}
fn policy() -> Result<Option<Policy>> {
    match fs::read_to_string(POLICY) {
        Ok(s) => Policy::decode(&s)
            .map(Some)
            .ok_or(Error::other("Invalid stored policy")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn supply() -> Result<usize> {
    let path = "/sys/class/power_supply";
    for node in fs::read_dir(path)? {
        let node = node?;
        if node
            .file_name()
            .as_encoded_bytes()
            .starts_with(b"ucsi-source-psy-")
            && fs::read_to_string(node.path().join("online"))?.trim() == "1"
        {
            return Ok(1);
        }
    }
    match fs::read_to_string(format!("{path}/ACAD/online"))?.trim() {
        "0" => Ok(0),
        "1" => Ok(2),
        _ => Err(Error::other("Unknown supply")),
    }
}
fn mark(x: Limits) -> Result<()> {
    if x.0[4] < 0 {
        store(
            PENDING,
            &fs::read_to_string("/proc/sys/kernel/random/boot_id")?,
        )?;
    }
    Ok(())
}
fn disable() -> Result<()> {
    remove(POLICY)?;
    remove(PENDING)
}
fn handle(request: Request) -> Result<()> {
    let lock = fs::File::create("/run/tuf-control.lock")?;
    lock.lock()?;
    match request {
        Request::Status => {
            if let Some(p) = policy()? {
                println!("POLICY {}", p.encode());
            }
            return Ok(());
        }
        Request::Configure(p) => {
            if p.mode == 0 {
                return disable();
            }
            if p.mode == 1 {
                mark(p.profiles[0])?;
                hardware(Request::Apply(p.profiles[0]), None)?;
            }
            store(POLICY, &p.encode())?;
            return Ok(());
        }
        Request::Shutdown => return remove(PENDING),
        Request::Auto => {
            let Some(mut p) = policy()? else {
                return Ok(());
            };
            let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
            if std::path::Path::new(PENDING).try_exists()? && fs::read_to_string(PENDING)? != boot {
                eprintln!("Unclean shutdown: automatic undervolting disabled");
                p.undervolt = false;
                store(POLICY, &p.encode())?;
                remove(PENDING)?;
            }
            let idx = supply()?;
            let Some(x) = p.target(idx) else {
                return Ok(());
            };
            if x.0[4] < 0 {
                store(PENDING, &boot)?;
            }
            eprintln!("Auto supply {idx}: {x:?}");
            if let Err(e) = hardware(Request::Apply(x), Some(idx)) {
                disable()?;
                let safe = hardware(Request::Safe, None);
                return Err(Error::other(format!(
                    "Automation disabled: {e}; safe reset: {safe:?}"
                )));
            }
            return Ok(());
        }
        Request::Safe | Request::Restore => disable()?,
        Request::Apply(x) => {
            let saved = policy()?;
            if saved.is_some() {
                mark(x)?;
            }
            let last = saved.filter(|p| p.mode == 1);
            hardware(request, None)?;
            if let Some(mut p) = last {
                p.profiles[0] = x;
                store(POLICY, &p.encode())
                    .map_err(|e| Error::other(format!("Applied but not saved: {e}")))?;
            }
            return Ok(());
        }
    }
    hardware(request, None)
}
fn hardware(request: Request, expected: Option<usize>) -> Result<()> {
    if !fs::read_to_string("/sys/class/dmi/id/product_name")?.contains("FA507UI") {
        return Err(Error::other("Expected ASUS FA507UI"));
    }

    if request == Request::Safe {
        fs::write(BOOST, "0")?;
        return co(0);
    }
    let restore = request == Request::Restore;
    let src = source()?;
    if expected.is_some_and(|i| !src.starts_with(&format!("{i}:"))) {
        return Err(Error::other("Supply changed before apply"));
    }
    let before = current()?;
    let target = if restore {
        let line =
            fs::read_to_string(FILE).map_err(|_| Error::other("No original snapshot this boot"))?;
        let mut parts = line.split_whitespace();
        if parts.next() != Some(&src) {
            return Err(Error::other(
                "Reconnect original power and platform profile before restore",
            ));
        }
        Limits::parse(&parts.map(String::from).collect::<Vec<_>>())
            .ok_or(Error::other("Bad snapshot"))?
    } else {
        let Request::Apply(x) = request else {
            unreachable!()
        };
        if !std::path::Path::new(FILE).exists() {
            fs::write(FILE, format!("{src} {}", before.args().join(" ")))?;
        }
        x
    };
    if let Err(e) = apply(target, &src) {
        let _ = co(0);
        let _ = fs::write(BOOST, "0");
        let result = apply(before, &src);
        return Err(Error::other(format!("{e}; rollback: {result:?}")));
    }
    if restore {
        fs::remove_file(FILE)?
    }
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Request {
    Configure(Policy),
    Status,
    Auto,
    Shutdown,
    Apply(Limits),
    Restore,
    Safe,
}
fn parse(input: &str) -> Result<Request> {
    let mut tokens = input.split_ascii_whitespace();
    let op = tokens.next();
    let args = tokens.map(String::from).collect::<Vec<_>>();
    match op {
        Some("status") if args.is_empty() => Ok(Request::Status),
        Some("configure") => Policy::decode(&args.join(" "))
            .map(Request::Configure)
            .ok_or(Error::other("Invalid automation settings")),
        Some("safe") if args.is_empty() => Ok(Request::Safe),
        Some("restore") if args.is_empty() => Ok(Request::Restore),
        Some("apply") => Limits::parse(&args)
            .filter(Limits::valid)
            .map(Request::Apply)
            .ok_or(Error::other("Invalid CPU settings")),
        _ => Err(Error::other("Invalid operation")),
    }
}
fn serve(reader: impl std::io::Read) -> Result<()> {
    use std::io::Read;
    let mut input = String::new();
    reader.take(193).read_to_string(&mut input)?;
    if input.len() > 192 {
        return Err(Error::other("Request too long"));
    }
    if input == "ping" {
        return Ok(());
    }
    handle(parse(&input)?)
}
fn main() {
    if let Some(arg) = std::env::args().nth(1) {
        let r = match arg.as_str() {
            "auto" => Request::Auto,
            "shutdown" => Request::Shutdown,
            _ => std::process::exit(2),
        };
        if let Err(e) = handle(r) {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
    match serve(std::io::stdin().lock()) {
        Ok(()) => println!("OK"),
        Err(e) => {
            eprintln!("CPU request failed: {e}");
            println!("ERR {e}")
        }
    }
}
#[cfg(test)]
mod protocol {
    use super::*;
    #[test]
    fn strict() {
        assert_eq!(
            parse("apply 20 20 25 93 -15 0").unwrap(),
            Request::Apply(Limits([20, 20, 25, 93, -15, 0]))
        );
        assert_eq!(parse("safe").unwrap(), Request::Safe);
        assert_eq!(parse("restore").unwrap(), Request::Restore);
        for s in [
            "",
            "safe extra",
            "restore 1",
            "apply 1",
            "apply 20 20 25 93 -50 0",
            "apply 20 20 25 93 0 0 extra",
            "--info",
        ] {
            assert!(parse(s).is_err())
        }
    }
    #[test]
    fn framing() {
        assert!(serve(&b"ping"[..]).is_ok());
        assert!(serve(&[b' '; 193][..]).is_err());
    }
}
