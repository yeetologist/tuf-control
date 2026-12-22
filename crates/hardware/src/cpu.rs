use crate::discovery::attribute;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Error, Result, Write},
    path::Path,
    process::Command,
};
use tuf_core::cpu::{Frequency, Limits, Policy};

const ROOT: &str = "devices/system/cpu/cpufreq";
const EPP: &str = "energy_performance_preference";
fn read(path: &Path) -> Result<String> {
    attribute(path).ok_or_else(|| Error::other(format!("missing or invalid {}", path.display())))
}
fn flag(path: &Path) -> Result<bool> {
    match read(path)?.as_str() {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(Error::other("invalid boost flag")),
    }
}
fn write(path: &Path, value: &str) -> Result<()> {
    let mut file = File::options().write(true).truncate(true).open(path)?;
    if file.write(value.as_bytes())? != value.len() {
        return Err(Error::other("short cpufreq write"));
    }
    if read(path)? != value {
        return Err(Error::other(format!(
            "readback mismatch: {}",
            path.display()
        )));
    }
    Ok(())
}
#[doc = include_str!("../docs/cpu.md")]
pub fn frequency(sys: &Path) -> Result<Frequency> {
    let base = sys.join(ROOT);
    let boost = flag(&base.join("boost"))?;
    let mut policies = BTreeMap::new();
    for entry in fs::read_dir(&base)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(index) = name.to_str().and_then(|s| s.strip_prefix("policy")) else {
            continue;
        };
        let id = index.parse::<u16>().map_err(Error::other)?;
        let path = entry.path();
        if !entry.file_type()?.is_dir()
            || index != id.to_string()
            || read(&path.join("affected_cpus"))? != index
        {
            return Err(Error::other("unexpected CPU policy mapping"));
        }
        policies.insert(
            id,
            Policy {
                driver: read(&path.join("scaling_driver"))?,
                governor: read(&path.join("scaling_governor"))?,
                epp: read(&path.join(EPP))?,
                available: read(&path.join("energy_performance_available_preferences"))?
                    .split_ascii_whitespace()
                    .map(str::to_owned)
                    .collect(),
                boost: flag(&path.join("boost"))?,
            },
        );
    }
    if !policies.keys().copied().eq(0..16)
        || read(&sys.join("devices/system/cpu/online"))? != "0-15"
        || read(&sys.join("devices/system/cpu/amd_pstate/status"))? != "active"
    {
        return Err(Error::other(
            "requires all 16 FA507UI policies online and active AMD P-State",
        ));
    }
    Ok(Frequency {
        boost,
        policies: policies.into_values().collect(),
    })
}

#[doc = include_str!("../docs/cpu.md")]
pub fn scaling_bounds_khz(sys: &Path) -> Result<[[u32; 2]; 16]> {
    let mut bounds = [[0; 2]; 16];
    for (id, pair) in bounds.iter_mut().enumerate() {
        let policy = sys.join(ROOT).join(format!("policy{id}"));
        let limit =
            |name: &str| -> Result<u32> { read(&policy.join(name))?.parse().map_err(Error::other) };
        let min = limit("scaling_min_freq")?;
        let max = limit("scaling_max_freq")?;
        if min == 0 || min > max || read(&policy.join("affected_cpus"))? != id.to_string() {
            return Err(Error::other("invalid CPU scaling bounds or policy mapping"));
        }
        *pair = [min, max];
    }
    Ok(bounds)
}

#[doc = include_str!("../docs/cpu.md")]
pub fn boost(sys: &Path, on: bool) -> Result<()> {
    let path = sys.join(ROOT).join("boost");
    write(&path, if on { "1" } else { "0" })?;
    let now = frequency(sys)?;
    if now.boost != on || now.policies.iter().any(|p| p.boost != on) {
        return Err(Error::other("per-policy boost mismatch"));
    }
    Ok(())
}

#[doc = include_str!("../docs/cpu.md")]
pub fn set_epp(sys: &Path, id: usize, from: &Policy, to: &str) -> Result<()> {
    let root = sys.join(ROOT).join(format!("policy{id}"));
    if id >= 16
        || read(&root.join("affected_cpus"))? != id.to_string()
        || read(&root.join("scaling_governor"))? != "powersave"
        || read(&root.join(EPP))? != from.epp
        || !from.available.iter().any(|v| v == to)
    {
        return Err(Error::other("EPP policy changed or unsupported"));
    }
    write(&root.join(EPP), to)
}

pub struct Ryzen<'a> {
    pub sys: &'a Path,
    pub program: &'a Path,
}
impl Ryzen<'_> {
    #[doc = include_str!("../docs/cpu.md")]
    pub fn preflight(&self) -> Result<()> {
        let driver = self.sys.join("kernel/ryzen_smu_drv");
        let version = read(&driver.join("drv_version"))?;
        if version
            .strip_prefix("0.1.")
            .and_then(|v| v.parse::<u32>().ok())
            .is_none_or(|n| n < 7)
            || !driver.join("smn").is_file()
            || !driver.join("pm_table_size").is_file()
            || !driver.join("pm_table").is_file()
        {
            return Err(Error::other("compatible ryzen_smu required"));
        }
        if !self.program.is_file() {
            return Err(Error::other("RyzenAdj executable unavailable"));
        }
        Ok(())
    }
    fn run(&self, args: &[String]) -> Result<String> {
        self.preflight()?;
        let out = Command::new("/run/current-system/sw/bin/timeout")
            .env_clear()
            .args(["-k", "1", "3"])
            .arg(self.program)
            .args(args)
            .output()?;
        if !out.status.success()
            || !String::from_utf8_lossy(&out.stderr)
                .lines()
                .any(|line| line == "detected compatible ryzen_smu kernel module")
        {
            return Err(Error::other("RyzenAdj failed or did not confirm ryzen_smu"));
        }
        String::from_utf8(out.stdout).map_err(Error::other)
    }
    #[doc = include_str!("../docs/cpu.md")]
    pub fn limits(&self) -> Result<Limits> {
        parse(&self.run(&["--info".into()])?)
    }
    #[doc = include_str!("../docs/cpu.md")]
    pub fn set_limits(&self, limits: Limits) -> Result<()> {
        if !limits.restorable() {
            return Err(Error::other("invalid CPU limits"));
        }
        let values = [
            u32::from(limits.stapm_w) * 1000,
            u32::from(limits.slow_ppt_w) * 1000,
            u32::from(limits.fast_ppt_w) * 1000,
            u32::from(limits.tctl_c),
        ];
        let args: Vec<_> = crate::power::KEYS
            .into_iter()
            .zip(values)
            .map(|(k, v)| format!("--{k}={v}"))
            .collect();
        let out = self.run(&args)?;
        for (key, v) in crate::power::KEYS.into_iter().zip(values) {
            ack(&out, &key.replace('-', "_"), v)?;
        }
        Ok(())
    }
    #[doc = include_str!("../docs/cpu.md")]
    pub fn co(&self, steps: i8) -> Result<()> {
        if !(-30..=0).contains(&steps) || steps % 5 != 0 {
            return Err(Error::other("invalid Curve Optimizer request"));
        }
        let raw = u32::try_from(i32::from(steps) & 0xfffff).map_err(Error::other)?;
        ack(&self.run(&[format!("--set-coall={raw}")])?, "coall", raw)
    }
}
fn ack(output: &str, key: &str, value: u32) -> Result<()> {
    let expected = format!("Successfully set {key} to {value}");
    if output.lines().filter(|line| *line == expected).count() != 1 {
        return Err(Error::other(format!("{key} not acknowledged")));
    }
    Ok(())
}
fn parse(info: &str) -> Result<Limits> {
    let [stapm, slow, fast, temp] = crate::power::parse_limits(info)?;
    Ok(Limits {
        stapm_w: u16::try_from(stapm).map_err(Error::other)?,
        slow_ppt_w: u16::try_from(slow).map_err(Error::other)?,
        fast_ppt_w: u16::try_from(fast).map_err(Error::other)?,
        tctl_c: u8::try_from(temp).map_err(Error::other)?,
    })
}

#[test]
fn reference_info_requires_one_exact_value_per_parameter() {
    let info = "CPU Family: Hawk Point\n| STAPM LIMIT | 65.000 | stapm-limit |\n| PPT LIMIT FAST | 80.000 | fast-limit |\n| PPT LIMIT SLOW | 70.000 | slow-limit |\n| THM LIMIT CORE | 93.000 | tctl-temp |\n";
    assert_eq!(
        parse(info).unwrap(),
        Limits {
            stapm_w: 65,
            slow_ppt_w: 70,
            fast_ppt_w: 80,
            tctl_c: 93
        }
    );
    for invalid in [
        info.repeat(2),
        info.replace("93.000", "93.001"),
        info.replace("70.000", "NaN"),
        info.replace("slow-limit", "apu-slow-limit"),
    ] {
        assert!(parse(&invalid).is_err());
    }
    assert!(ack("Successfully set coall to 1048571\n", "coall", 1_048_571).is_ok());
    assert!(ack("Successfully set coall to 10485710\n", "coall", 1_048_571).is_err());
    assert!(ack("set_coall is rejected by SMU", "coall", 1_048_571).is_err());
}

#[doc = include_str!("../docs/cpu.md")]
pub fn bounds(sys: &Path) -> Result<Vec<(u32, u32)>> {
    (0..16)
        .map(|n| {
            let p = sys.join(ROOT).join(format!("policy{n}"));
            let khz = |kind: &str| {
                read(&p.join(format!("scaling_{kind}_freq")))?
                    .parse::<u32>()
                    .map_err(Error::other)
            };
            Ok((khz("min")?, khz("max")?))
        })
        .collect()
}

#[doc = include_str!("../docs/cpu.md")]
pub fn tctl(sys: &Path) -> Result<i32> {
    let mut temperature = None;
    for entry in fs::read_dir(sys.join("class/hwmon"))? {
        let path = entry?.path();
        if attribute(&path.join("name")).as_deref() == Some("k10temp") {
            if temperature.is_some() || read(&path.join("temp1_label"))? != "Tctl" {
                return Err(Error::other("ambiguous CPU sensor"));
            }
            temperature = Some(
                read(&path.join("temp1_input"))?
                    .parse()
                    .map_err(Error::other)?,
            );
        }
    }
    temperature.ok_or_else(|| Error::other("CPU temperature unavailable"))
}

#[must_use]
pub fn package_meter_available(sys: &Path) -> bool {
    package_energy(sys).is_some()
}

#[must_use]
pub fn package_energy(sys: &Path) -> Option<tuf_core::benchmark::energy::Sample> {
    use std::os::unix::fs::MetadataExt;
    let zone = sys.join("class/powercap/intel-rapl:0");
    let counter = zone.join("energy_uj");
    let identity = || {
        let m = counter.metadata().ok()?;
        Some((m.dev(), m.ino()))
    };
    let id = identity()?;
    if attribute(&zone.join("name"))? != "package-0" {
        return None;
    }
    let range_uj = attribute(&zone.join("max_energy_range_uj"))?.parse().ok()?;
    let value_uj = attribute(&counter)?.parse().ok()?;
    (value_uj < range_uj && identity()? == id).then_some(tuf_core::benchmark::energy::Sample {
        id,
        range_uj,
        value_uj,
    })
}
