use std::{
    fs,
    io::{Error, Result},
    process::Command,
};
use tuf_core::{Fan, Limits, Profile};
const BOOST: &str = "/sys/devices/system/cpu/cpufreq/boost";

const KEYS: [&str; 4] = ["stapm-limit", "slow-limit", "fast-limit", "tctl-temp"];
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
pub fn current() -> Result<Limits> {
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
pub fn source() -> Result<String> {
    Ok(format!(
        "{}:{}",
        supply()?,
        fs::read_to_string("/sys/firmware/acpi/platform_profile")?.trim()
    ))
}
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
pub fn apply(x: Limits, src: &str) -> Result<()> {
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
pub fn platform() -> Result<String> {
    Ok(fs::read_to_string("/sys/firmware/acpi/platform_profile")?
        .trim()
        .into())
}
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
        verify_curve(f)?
    }
    Ok(())
}
pub fn verify_curve(f: &Fan) -> Result<()> {
    let path = fs::read_dir("/sys/class/hwmon")?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            fs::read_to_string(p.join("name")).is_ok_and(|s| s.trim() == "asus_custom_fan_curve")
        })
        .ok_or(Error::other("no fan controller"))?;
    for (n, points) in [(1, f.cpu), (2, f.gpu)] {
        for (i, (t, p)) in f.temp.iter().zip(points).enumerate() {
            let read = |suffix: &str| -> Result<i32> {
                fs::read_to_string(path.join(format!("pwm{n}_auto_point{}_{suffix}", i + 1)))?
                    .trim()
                    .parse()
                    .map_err(Error::other)
            };
            if read("temp")? != i32::from(*t)
                || (read("pwm")? - (i32::from(p) * 255 + 50) / 100).abs() > 1
            {
                return Err(Error::other("curve readback mismatch"));
            }
        }
    }
    Ok(())
}
pub fn epps(set: Option<&str>) -> Result<Vec<String>> {
    let mut v = Vec::new();
    for entry in fs::read_dir("/sys/devices/system/cpu/cpufreq")? {
        let path = entry?.path();
        if !path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("policy")
        {
            continue;
        }
        let attr = path.join("energy_performance_preference");
        if let Some(e) = set {
            fs::write(path.join("scaling_governor"), "powersave")?;
            fs::write(&attr, e)?;
        }
        let state = fs::read_to_string(attr)?.trim().to_string();
        if set.is_some_and(|s| s != state) {
            return Err(Error::other("EPP mismatch"));
        }
        v.push(state)
    }
    if v.is_empty() {
        return Err(Error::other("no EPP policies"));
    }
    v.sort();
    v.dedup();
    Ok(v)
}
pub fn boost_off() -> Result<()> {
    fs::write(BOOST, "0")?;
    if fs::read_to_string(BOOST)?.trim() != "0" {
        return Err(Error::other("boost still enabled"));
    }
    Ok(())
}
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
pub fn inspect() -> serde_json::Value {
    let limits = current();
    serde_json::json!({"limits":limits.as_ref().ok().map(|l|&l.0[..4]),"read_error":limits.err().map(|e|e.to_string()),"co":"no readback", "boost":super::read(BOOST),"platform":platform().ok(),"epp":epps(None).ok(),"source":supply().ok(),"lact":lact(None).ok(),"gpu_profiles":cmd("lact",&["cli","profile","list"]).ok(),"fans":super::fans()})
}
pub trait Control {
    fn step(&mut self, stage: Stage) -> Result<()>;
    fn fallback(&mut self) -> Result<()>;
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stage {
    Platform,
    Cooling,
    Cpu,
    Graphics,
}
pub fn transaction(hw: &mut impl Control) -> Result<Vec<String>> {
    for s in [Stage::Platform, Stage::Cooling, Stage::Cpu] {
        if let Err(e) = hw.step(s) {
            return Err(Error::other(format!(
                "{s:?}: {e}; recovery: {:?}",
                hw.fallback()
            )));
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
                set_platform(&p.mode)?
            }
            Stage::Cooling => {
                if p.fan != "unchanged" {
                    cooling(&p.mode, self.fan)?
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
        if supply()? == self.src {
            set_platform(&self.original)?;
            if let Some(e) = &self.epp {
                epps(Some(e))?;
            }
            self.before.0[5] = 0;
            apply(self.before, &source()?)?;
        }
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
            assert_eq!(w.len(), 1)
        }
    }
}
