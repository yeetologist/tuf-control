use std::{
    fs,
    io::{Error, Result},
    process::Command,
};
use tuf_core::{Fan, Limits, Profile};
const BOOST: &str = "/sys/devices/system/cpu/cpufreq/boost";

pub(super) const KEYS: [&str; 4] = ["stapm-limit", "slow-limit", "fast-limit", "tctl-temp"];
fn ryzen(args: &[String]) -> Result<String> {
    let o = Command::new("/run/current-system/sw/bin/timeout")
        .args(["3", "/run/current-system/sw/bin/ryzenadj"])
        .env_clear()
        .args(args)
        .output()?;
    if !o.status.success() {
        return Err(Error::other("RyzenAdj failed; check ryzen_smu"));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}
fn whole_limit(value: &str) -> Option<i32> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if !fraction.bytes().all(|digit| digit == b'0') {
        return None;
    }
    whole.parse().ok().filter(|n| (5..=110).contains(n))
}
#[test]
fn exact_limit_readback() {
    for value in ["25", "25.000"] {
        assert_eq!(whole_limit(value), Some(25));
    }
    for value in ["25.0000001", "NaN", "4", "111", "25.0.0"] {
        assert_eq!(whole_limit(value), None);
    }
}
pub(super) fn parse_limits(info: &str) -> Result<[i32; 4]> {
    let mut values = [0; 4];
    for (i, key) in KEYS.iter().enumerate() {
        let mut matches = info.lines().filter_map(|line| {
            let mut fields = line.split('|').map(str::trim);
            let value = fields.nth(2)?;
            (fields.next()? == *key).then_some(value)
        });
        let raw = matches
            .next()
            .ok_or_else(|| Error::other(format!("Missing RyzenAdj field: {key}")))?;
        if matches.next().is_some() {
            return Err(Error::other(format!("Duplicate RyzenAdj field: {key}")));
        }
        values[i] = whole_limit(raw)
            .ok_or_else(|| Error::other(format!("Invalid or fractional {key} readback: {raw}")))?;
    }
    Ok(values)
}
#[doc = include_str!("../docs/limits.md")]
pub fn current() -> Result<Limits> {
    let info = ryzen(&["--info".into()])?;
    let mut a = [0; 6];
    a[..4].copy_from_slice(&parse_limits(&info)?);
    a[5] = fs::read_to_string(BOOST)?
        .trim()
        .parse()
        .map_err(Error::other)?;
    Ok(Limits(a))
}
#[doc = include_str!("../docs/platform.md")]
pub fn source() -> Result<String> {
    Ok(format!(
        "{}:{}",
        supply()?,
        fs::read_to_string("/sys/firmware/acpi/platform_profile")?.trim()
    ))
}
#[doc = include_str!("../docs/limits.md")]
pub fn co(n: i32) -> Result<()> {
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
fn check_source(expected: &str) -> Result<()> {
    let actual = source()?;
    if actual != expected {
        return Err(Error::other(format!(
            "Power source/profile changed: expected {expected}, observed {actual}"
        )));
    }
    Ok(())
}

fn differences(target: Limits, observed: Limits) -> String {
    [
        ("STAPM", "W"),
        ("Slow PPT", "W"),
        ("Fast PPT", "W"),
        ("Thermal limit", "°C"),
    ]
    .into_iter()
    .zip(target.0)
    .zip(observed.0)
    .filter(|((_, requested), actual)| requested != actual)
    .map(|(((name, unit), requested), actual)| {
        format!("{name}: requested {requested} {unit}, observed {actual} {unit}")
    })
    .collect::<Vec<_>>()
    .join("; ")
}

fn verify_limits(target: Limits, mut sample: impl FnMut(u64) -> Result<Limits>) -> Result<()> {
    let mut mismatch = String::new();
    for delay in [400, 200, 400, 600] {
        let actual = sample(delay)?;
        if actual.0[5] != 0 {
            return Err(Error::other("CPU boost changed during limit verification"));
        }
        mismatch = differences(target, actual);
        if mismatch.is_empty() {
            return Ok(());
        }
    }
    Err(Error::other(format!(
        "Firmware mismatch after 4 checks: {mismatch}"
    )))
}

#[doc = include_str!("../docs/limits.md")]
pub fn apply(x: Limits, src: &str) -> Result<()> {
    check_source(src)?;
    boost_off()?;
    co(0)?;
    let args = KEYS
        .iter()
        .enumerate()
        .map(|(i, k)| {
            format!(
                "--{k}={}",
                i64::from(x.0[i]) * if i == 3 { 1 } else { 1000 }
            )
        })
        .collect::<Vec<_>>();
    check_source(src)?;
    ryzen(&args)?;
    verify_limits(x, |delay| {
        std::thread::sleep(std::time::Duration::from_millis(delay));
        check_source(src)?;
        let observed = current()?;
        check_source(src)?;
        Ok(observed)
    })?;
    fs::write(BOOST, x.0[5].to_string())?;
    let final_state = current()?;
    check_source(src)?;
    let mismatch = differences(x, final_state);
    if !mismatch.is_empty() {
        return Err(Error::other(format!(
            "Limits changed after boost setting: {mismatch}"
        )));
    }
    if final_state.0[5] != x.0[5] {
        return Err(Error::other(format!(
            "Boost: requested {}, observed {}",
            x.0[5], final_state.0[5]
        )));
    }
    if x.0[4] != 0 {
        co(x.0[4])?;
    }
    Ok(())
}
#[doc = include_str!("../docs/platform.md")]
pub fn supply() -> Result<usize> {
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
#[doc = include_str!("../docs/platform.md")]
pub fn check_model() -> Result<()> {
    if fs::read_to_string("/sys/class/dmi/id/product_name")?.contains("FA507UI")
        && fs::read_to_string("/proc/cpuinfo")?.contains("8945H")
    {
        Ok(())
    } else {
        Err(Error::other("requires FA507UI / 8945H"))
    }
}
fn cmd(tool: &str, args: &[&str]) -> Result<String> {
    let o = Command::new("/run/current-system/sw/bin/timeout")
        .args(["4", &format!("/run/current-system/sw/bin/{tool}")])
        .args(args)
        .output()?;
    if !o.status.success() {
        return Err(Error::other(format!(
            "{tool}: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().into())
}
#[doc = include_str!("../docs/platform.md")]
pub fn platform() -> Result<String> {
    Ok(fs::read_to_string("/sys/firmware/acpi/platform_profile")?
        .trim()
        .into())
}
#[doc = include_str!("../docs/platform.md")]
pub fn set_platform(mode: &str) -> Result<()> {
    if platform()? != mode {
        cmd("asusctl", &["profile", "set", mode])?;
        for _ in 0..10 {
            if platform()? == mode {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        return Err(Error::other("platform readback mismatch"));
    }
    Ok(())
}
#[doc = include_str!("../docs/cooling.md")]
pub fn cooling(mode: &str, fan: Option<&Fan>) -> Result<()> {
    let run = |extra: &[&str]| {
        let mut a = vec!["fan-curve", "--mod-profile", mode];
        a.extend_from_slice(extra);
        cmd("asusctl", &a)
    };
    if let Some(f) = fan {
        for (name, gpu) in [("cpu", false), ("gpu", true)] {
            run(&["--fan", name, "--data", &f.data(gpu)])?;
        }
    }
    run(&[
        "--enable-fan-curves",
        if fan.is_some() { "true" } else { "false" },
    ])?;
    let text = run(&[])?;
    let expected = if fan.is_some() {
        "enabled: true"
    } else {
        "enabled: false"
    };
    if text.matches(expected).count() != 2 {
        return Err(Error::other("fan enable readback mismatch"));
    }
    if let Some(f) = fan {
        verify_curve(f)?;
    }
    Ok(())
}
#[doc = include_str!("../docs/cooling.md")]
pub fn verify_curve(f: &Fan) -> Result<()> {
    let path = fs::read_dir("/sys/class/hwmon")?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            fs::read_to_string(p.join("name")).is_ok_and(|s| s.trim() == "asus_custom_fan_curve")
        })
        .ok_or_else(|| Error::other("no fan controller"))?;
    for (n, points) in [(1, f.cpu), (2, f.gpu)] {
        for (i, (t, p)) in f.temp.iter().zip(points).enumerate() {
            let read = |suffix: &str| -> Result<i32> {
                fs::read_to_string(path.join(format!("pwm{n}_auto_point{}_{suffix}", i + 1)))?
                    .trim()
                    .parse()
                    .map_err(Error::other)
            };
            if read("temp")? != i32::from(*t)
                || read("pwm")?.abs_diff((i32::from(p) * 255 + 50) / 100) > 1
            {
                return Err(Error::other("curve readback mismatch"));
            }
        }
    }
    Ok(())
}
#[doc = include_str!("../docs/policy.md")]
pub fn epps(set: Option<&str>) -> Result<Vec<String>> {
    let mut v = Vec::new();
    for entry in fs::read_dir("/sys/devices/system/cpu/cpufreq")? {
        let entry = entry?;
        if !entry.file_name().to_string_lossy().starts_with("policy") {
            continue;
        }
        let path = entry.path();
        let attr = path.join("energy_performance_preference");
        if let Some(e) = set {
            fs::write(path.join("scaling_governor"), "powersave")?;
            fs::write(&attr, e)?;
        }
        let state = fs::read_to_string(attr)?.trim().to_owned();
        if set.is_some_and(|s| s != state) {
            return Err(Error::other("EPP mismatch"));
        }
        v.push(state);
    }
    if v.is_empty() {
        return Err(Error::other("no EPP policies"));
    }
    v.sort();
    v.dedup();
    Ok(v)
}
#[doc = include_str!("../docs/policy.md")]
pub fn boost_off() -> Result<()> {
    disable_boost(std::path::Path::new(BOOST))
}
pub(super) fn disable_boost(path: &std::path::Path) -> Result<()> {
    fs::write(path, "0")?;
    if fs::read_to_string(path)?.trim() != "0" {
        return Err(Error::other("boost still enabled"));
    }
    Ok(())
}
#[doc = include_str!("../docs/graphics.md")]
pub fn lact(name: Option<&str>) -> Result<String> {
    if let Some(n) = name {
        cmd("lact", &["cli", "profile", "set", n])?;
    }
    let result = cmd("lact", &["cli", "profile", "get"])?;
    if name.is_some_and(|n| n != result) {
        return Err(Error::other("LACT profile readback mismatch"));
    }
    Ok(result)
}
#[must_use]
pub fn inspect() -> serde_json::Value {
    let limits = current();
    serde_json::json!({
        "limits": limits.as_ref().ok().map(|l| &l.0[..4]),
        "read_error": limits.err().map(|e| e.to_string()),
        "co": "no readback",
        "boost": super::read(BOOST),
        "platform": platform().ok(),
        "epp": epps(None).ok(),
        "source": supply().ok(),
        "lact": lact(None).ok(),
        "gpu_profiles": cmd("lact", &["cli", "profile", "list"]).ok(),
        "fans": super::fans()
    })
}
pub trait Control {
    #[doc = include_str!("../docs/stages.md")]
    fn step(&mut self, stage: Stage) -> Result<()>;
    #[doc = include_str!("../docs/stages.md")]
    fn fallback(&mut self) -> Result<()>;
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Platform,
    Cooling,
    Cpu,
    Graphics,
}
#[derive(Debug)]
pub struct Failure {
    pub stage: Stage,
    pub cause: Error,
    pub fallback: Result<()>,
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}; ", self.stage, self.cause)?;
        match &self.fallback {
            Ok(()) => f.write_str("fallback succeeded; boost off, CO 0 requested"),
            Err(error) => write!(f, "fallback failed: {error}"),
        }
    }
}
#[doc = include_str!("../docs/change.md")]
pub fn transaction(hw: &mut impl Control) -> std::result::Result<Vec<String>, Failure> {
    for stage in [Stage::Platform, Stage::Cooling, Stage::Cpu] {
        if let Err(cause) = hw.step(stage) {
            return Err(Failure {
                stage,
                cause,
                fallback: hw.fallback(),
            });
        }
    }
    Ok(hw
        .step(Stage::Graphics)
        .err()
        .map(|e| e.to_string())
        .into_iter()
        .collect())
}
pub struct Machine<'a> {
    pub p: &'a Profile,
    pub fan: Option<&'a Fan>,
    pub src: usize,
    pub original: String,
    pub before: Limits,
    pub epp: Option<String>,
}
impl Control for Machine<'_> {
    fn step(&mut self, s: Stage) -> Result<()> {
        if self.src != supply()? {
            return Err(Error::other("power changed"));
        }
        let p = self.p;
        match s {
            Stage::Platform => {
                boost_off()?;
                co(0)?;
                set_platform(&p.mode)?;
            }
            Stage::Cooling => {
                if p.fan != "unchanged" {
                    cooling(&p.mode, self.fan)?;
                }
            }
            Stage::Cpu => {
                epps(Some(&p.epp))?;
                apply(p.cpu, &format!("{}:{}", self.src, p.mode))?;
                if supply()? != self.src || platform()? != p.mode {
                    return Err(Error::other("power or platform changed"));
                }
            }
            Stage::Graphics => {
                if let Some(gpu) = &p.gpu {
                    lact(Some(gpu))?;
                }
            }
        }
        Ok(())
    }
    fn fallback(&mut self) -> Result<()> {
        let b = boost_off();
        let c = co(0);
        let fans = platform().and_then(|mode| cooling(&mode, None));
        if supply()? != self.src {
            return Err(Error::other("power source changed before fallback"));
        }
        set_platform(&self.original)?;
        if let Some(e) = &self.epp {
            epps(Some(e))?;
        }
        self.before.0[5] = 0;
        apply(self.before, &format!("{}:{}", self.src, self.original))?;
        b.and(c).and(fans)
    }
}
#[test]
fn stages() {
    struct Mock(Stage, bool);
    impl Control for Mock {
        fn step(&mut self, s: Stage) -> Result<()> {
            if self.0 == s {
                Err(Error::other("injected failure"))
            } else {
                Ok(())
            }
        }
        fn fallback(&mut self) -> Result<()> {
            self.1 = true;
            Ok(())
        }
    }
    for stage in [Stage::Cpu, Stage::Platform, Stage::Cooling, Stage::Graphics] {
        let mut m = Mock(stage, false);
        let out = transaction(&mut m);
        assert_eq!(m.1, stage != Stage::Graphics);
        assert_eq!(out.is_err(), m.1);
        if let Ok(w) = out {
            assert_eq!(w.len(), 1);
        }
    }
}

#[test]
fn delayed_readback() -> Result<()> {
    let target = Limits([20, 20, 25, 93, -30, 1]);
    let mut attempts = 0;
    verify_limits(target, |_| {
        attempts += 1;
        Ok(if attempts == 1 {
            Limits([80, 80, 30, 95, 0, 0])
        } else {
            Limits([20, 20, 25, 93, 0, 0])
        })
    })?;
    assert_eq!(attempts, 2);
    Ok(())
}
#[test]
fn verification_stops_on_error() {
    let mut attempts = 0;
    let result = verify_limits(Limits::default(), |_| {
        attempts += 1;
        Err(Error::other("power changed"))
    });
    assert!(result.is_err());
    assert_eq!(attempts, 1);
}
#[test]
fn persistent_mismatch() {
    let mut attempts = 0;
    let result = verify_limits(Limits([20, 20, 25, 93, 0, 0]), |_| {
        attempts += 1;
        Ok(Limits([80, 20, 25, 95, 0, 0]))
    });
    assert_eq!(attempts, 4);
    assert!(result.is_err_and(|e| e.to_string()=="Firmware mismatch after 4 checks: STAPM: requested 20 W, observed 80 W; Thermal limit: requested 93 °C, observed 95 °C"));
}
