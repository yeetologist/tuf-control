use crate::{
    discovery::{self, attribute},
    recovery,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Error, Result, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};
use tuf_core::{
    cooling::{FanState, State},
    policy::PlatformProfile,
};

const PROFILE: &str = "firmware/acpi/platform_profile";
const CHOICES: &str = "firmware/acpi/platform_profile_choices";

fn read(path: &Path) -> Result<String> {
    attribute(path).ok_or_else(|| Error::other(format!("missing or invalid {}", path.display())))
}

fn choices(sys: &Path) -> Result<Vec<PlatformProfile>> {
    let mut profiles = Vec::new();
    for word in read(&sys.join(CHOICES))?.split_ascii_whitespace() {
        if let Some(profile) = PlatformProfile::parse(word)
            && !profiles.contains(&profile)
        {
            profiles.push(profile);
        }
    }
    Ok(profiles)
}

fn profile(sys: &Path) -> Result<PlatformProfile> {
    PlatformProfile::parse(&read(&sys.join(PROFILE))?)
        .ok_or_else(|| Error::other("unknown or mixed platform profile"))
}

fn points(root: &Path, fan: u8, kind: &str) -> Result<[u8; 8]> {
    let mut points = [0; 8];
    for (i, point) in points.iter_mut().enumerate() {
        let key = format!("pwm{fan}_auto_point{}_{kind}", i + 1);
        *point = read(&root.join(&key))?
            .parse()
            .map_err(|_| Error::other(format!("invalid {key}")))?;
    }
    Ok(points)
}

fn fan_state(root: &Path, fan: u8) -> Result<FanState> {
    let enabled = match read(&root.join(format!("pwm{fan}_enable")))?.as_str() {
        "1" => true,
        "2" => false,
        _ => return Err(Error::other("invalid fan enable flag")),
    };
    Ok(FanState {
        enabled,
        temp_c: points(root, fan, "temp")?,
        pwm: points(root, fan, "pwm")?,
    })
}

#[must_use]
pub fn rpm(sys: &Path) -> [Option<u32>; 2] {
    let sensor = discovery::platform_hwmon(sys, "asus");
    let get = |n, expected| {
        let path = sensor.as_ref()?;
        if attribute(&path.join(format!("fan{n}_label")))? != expected {
            return None;
        }
        attribute(&path.join(format!("fan{n}_input")))?.parse().ok()
    };
    [get(1, "cpu_fan"), get(2, "gpu_fan")]
}

#[must_use]
pub fn observations(sys: &Path) -> Value {
    let [cpu, gpu] = rpm(sys);
    let root = recovery::controller(sys).ok();
    let curve = |n| root.as_ref().and_then(|path| fan_state(path, n).ok());
    json!({"profile":attribute(&sys.join(PROFILE)),"choices":choices(sys).ok(),"cpu":curve(1),"gpu":curve(2),"cpu_rpm":cpu,"gpu_rpm":gpu})
}

fn write(path: &Path, value: &str) -> Result<()> {
    let mut file = File::options().write(true).truncate(true).open(path)?;
    if file.write(value.as_bytes())? != value.len() {
        return Err(Error::other("short sysfs write"));
    }
    Ok(())
}

pub struct Device<'a> {
    sys: &'a Path,
    directory: File,
    root: PathBuf,
    pub choices: Vec<PlatformProfile>,
}

#[doc = include_str!("../docs/native-cooling.md")]
pub fn discover<'a>(sys: &'a Path, cpuinfo: &Path) -> Result<Device<'a>> {
    if !discovery::supported(sys, cpuinfo)
        || read(&sys.join("class/dmi/id/board_name"))? != "FA507UI"
    {
        return Err(Error::other("unsupported platform"));
    }
    let directory = File::open(recovery::controller(sys)?)?;
    let root = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
    if root.join("pwm3_enable").try_exists()? {
        return Err(Error::other("unexpected third fan"));
    }
    let choices = choices(sys)?;
    Ok(Device {
        sys,
        directory,
        root,
        choices,
    })
}

impl Device<'_> {
    #[doc = include_str!("../docs/native-cooling.md")]
    pub fn identity(&self) -> Result<(u64, u64)> {
        let old = self.directory.metadata()?;
        let now = fs::metadata(recovery::controller(self.sys)?)?;
        let id = (old.dev(), old.ino());
        if id != (now.dev(), now.ino()) || self.choices != choices(self.sys)? {
            return Err(Error::other("cooling controller or choices changed"));
        }
        Ok(id)
    }
    #[doc = include_str!("../docs/native-cooling.md")]
    pub fn parent_inode(&self) -> Result<u64> {
        let (mount, _) = self.identity()?;
        let parent = fs::metadata(self.sys.join("devices/platform/asus-nb-wmi"))?;
        if parent.dev() != mount || fs::metadata(self.sys)?.dev() != mount {
            return Err(Error::other(
                "fan controller is outside the platform filesystem",
            ));
        }
        Ok(parent.ino())
    }
    #[doc = include_str!("../docs/native-cooling.md")]
    pub fn state(&self) -> Result<State> {
        self.identity()?;
        let current = profile(self.sys)?;
        let cpu = fan_state(&self.root, 1)?;
        let gpu = fan_state(&self.root, 2)?;
        if !self.choices.contains(&current) || current != profile(self.sys)? {
            return Err(Error::other("platform profile unavailable or changing"));
        }
        Ok(State {
            profile: current,
            cpu,
            gpu,
        })
    }
    #[doc = include_str!("../docs/native-cooling.md")]
    pub fn set_profile(&self, target: PlatformProfile) -> Result<()> {
        self.identity()?;
        if !self.choices.contains(&target) {
            return Err(Error::other("unsupported profile"));
        }
        write(&self.sys.join(PROFILE), target.as_str())
    }
    #[doc = include_str!("../docs/native-cooling.md")]
    pub fn enable(&self, gpu: bool, enabled: bool) -> Result<()> {
        self.identity()?;
        let name = if gpu { "pwm2_enable" } else { "pwm1_enable" };
        write(&self.root.join(name), if enabled { "1" } else { "2" })
    }
    #[doc = include_str!("../docs/native-cooling.md")]
    pub fn stage(&self, gpu: bool, fan: FanState) -> Result<()> {
        self.identity()?;
        let n = if gpu { 2 } else { 1 };
        for (kind, values) in [("pwm", fan.pwm), ("temp", fan.temp_c)] {
            for (i, v) in values.into_iter().enumerate() {
                let name = format!("pwm{n}_auto_point{}_{kind}", i + 1);
                write(&self.root.join(&name), &v.to_string())?;
            }
        }
        Ok(())
    }
}
