mod dgpu;
mod pair;
use crate::{discovery, power};
pub use dgpu::DgpuEnable;
pub use pair::{PairLeg, PairTrial};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Error, Result, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};

const BOOST: &str = "devices/system/cpu/cpufreq/boost";
const FLAGS: [&str; 2] = ["pwm1_enable", "pwm2_enable"];

fn boost(sys: &Path) -> Result<()> {
    let path = sys.join(BOOST);
    match fs::read_to_string(&path)?.trim_end_matches('\n') {
        "0" => Ok(()),
        "1" => power::disable_boost(&path),
        _ => Err(Error::other("invalid boost flag")),
    }
}

pub(super) fn controller(sys: &Path) -> Result<PathBuf> {
    let path = discovery::curve_controller(sys)
        .ok_or_else(|| Error::other("no unique custom curve controller"))?;
    if !path.starts_with(
        sys.canonicalize()?
            .join("devices/platform/asus-nb-wmi/hwmon"),
    ) {
        return Err(Error::other("unexpected ASUS controller location"));
    }
    Ok(path)
}

fn flags(root: &Path) -> Result<[bool; 2]> {
    let enabled = |name: &str| match fs::read_to_string(root.join(name))?.trim_end_matches('\n') {
        "1" => Ok(true),
        "2" => Ok(false),
        _ => Err(Error::other("invalid curve flag")),
    };
    Ok([enabled(FLAGS[0])?, enabled(FLAGS[1])?])
}

fn cooling(sys: &Path) -> Result<()> {
    let handle = File::open(controller(sys)?)?;
    let old = handle.metadata()?;
    let root = PathBuf::from(format!("/proc/self/fd/{}", handle.as_raw_fd()));
    let verify = || -> Result<[bool; 2]> {
        let current = fs::metadata(controller(sys)?)?;
        if (old.dev(), old.ino()) != (current.dev(), current.ino()) {
            return Err(Error::other("fan controller changed"));
        }
        flags(&root)
    };
    for (i, flag) in FLAGS.iter().enumerate() {
        if verify()?[i] {
            let mut f = File::options()
                .write(true)
                .truncate(true)
                .open(root.join(flag))?;
            f.write_all(b"2")?;
        }
    }
    if verify()? != [false, false] {
        return Err(Error::other("custom fan mode still enabled"));
    }
    Ok(())
}

#[doc = include_str!("../docs/recovery.md")]
pub fn reduce_demand(sys: &Path, cpuinfo: &Path) -> Result<Value> {
    if !discovery::supported(sys, cpuinfo)
        || fs::read_to_string(sys.join("class/dmi/id/board_name"))?.trim() != "FA507UI"
    {
        return Err(Error::other("unsupported laptop; no changes attempted"));
    }
    let before = discovery::snapshot(sys, cpuinfo);
    let boost_error = boost(sys).err().map(|e| e.to_string());
    let cooling_error = cooling(sys).err().map(|e| e.to_string());
    let after = discovery::snapshot(sys, cpuinfo);
    let boost_off = boost_error.is_none() && after["boost"] == false;
    let curves_off = cooling_error.is_none()
        && after["fans"]["cpu_enabled"] == false
        && after["fans"]["gpu_enabled"] == false;
    Ok(json!({
        "outcome":"recovery_incomplete", "before":before,"after":after,
        "boost":{"requested":false,"verified":boost_off,"error":boost_error},
        "custom_curves":{"requested":false,"verified":curves_off,"error":cooling_error},
        "unverified":["curve_optimizer","cpu_limits","gpu_tuning","physical_cooling"],
        "not_requested":["battery","display","lighting","configuration","recovery_markers"]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    const HWMON: &str = "devices/platform/asus-nb-wmi/hwmon/hwmon5";
    struct Fixture(PathBuf);
    impl Fixture {
        fn new(id: &str) -> Result<Self> {
            let f = Self(
                std::env::temp_dir().join(format!("tuf-recovery-{}-{id}", std::process::id())),
            );
            fs::create_dir(&f.0)?;
            for (path, data) in [
                (BOOST, "1\n"),
                ("cpuinfo", "model name: AMD Ryzen 9 8945H"),
                ("class/dmi/id/product_name", "FA507UI_FA507UI"),
                ("class/dmi/id/board_name", "FA507UI"),
                ("class/hwmon/hwmon0/name", "asus"),
                ("class/hwmon/hwmon0/pwm1_enable", "1"),
            ] {
                let file = f.0.join(path);
                fs::create_dir_all(file.parent().unwrap())?;
                fs::write(file, data)?;
            }
            let path = f.0.join(HWMON);
            fs::create_dir_all(&path)?;
            fs::write(path.join("name"), "asus_custom_fan_curve\n")?;
            for flag in FLAGS {
                fs::write(path.join(flag), "1\n")?;
            }
            symlink(&path, f.0.join("class/hwmon/hwmon5"))?;
            Ok(f)
        }
        fn repair(&self) -> Result<Value> {
            reduce_demand(&self.0, &self.0.join("cpuinfo"))
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn board_mismatch_prevents_all_changes() -> Result<()> {
        let f = Fixture::new("board")?;
        fs::write(f.0.join("class/dmi/id/board_name"), "FA507UIX")?;
        assert!(f.repair().is_err());
        assert_eq!(fs::read_to_string(f.0.join(BOOST))?, "1\n");
        assert_eq!(flags(&f.0.join(HWMON))?, [true, true]);
        Ok(())
    }
    #[test]
    fn ambiguous_or_invalid_pair_never_touches_either_flag() -> Result<()> {
        let f = Fixture::new("ambiguous")?;
        let path = f.0.join(HWMON);
        let duplicate = f.0.join("class/hwmon/hwmon9");
        symlink(&path, &duplicate)?;
        let v = f.repair()?;
        assert_eq!(v["boost"]["verified"], true);
        assert_eq!(v["custom_curves"]["verified"], false);
        assert_eq!(flags(&path)?, [true, true]);
        fs::remove_file(duplicate)?;
        fs::write(path.join(FLAGS[1]), "3")?;
        assert_eq!(f.repair()?["custom_curves"]["verified"], false);
        assert_eq!(fs::read_to_string(path.join(FLAGS[0]))?, "1\n");
        Ok(())
    }
    #[test]
    fn verified_flags_are_not_rewritten_or_reported_as_full_recovery() -> Result<()> {
        let f = Fixture::new("independent")?;
        let path = f.0.join(HWMON);
        fs::write(path.join(FLAGS[1]), "2\n")?;
        fs::write(f.0.join(BOOST), "invalid")?;
        let v = f.repair()?;
        assert_eq!(v["boost"]["verified"], false);
        assert_eq!(v["custom_curves"]["verified"], true);
        assert_eq!(flags(&path)?, [false, false]);
        assert_eq!(fs::read_to_string(path.join(FLAGS[1]))?, "2\n");
        assert_eq!(
            fs::read_to_string(f.0.join("class/hwmon/hwmon0/pwm1_enable"))?,
            "1"
        );
        fs::write(f.0.join(BOOST), "0\n")?;
        let v = f.repair()?;
        assert_eq!(v["boost"]["verified"], true);
        assert_eq!(v["outcome"], "recovery_incomplete");
        assert_eq!(fs::read_to_string(f.0.join(BOOST))?, "0\n");
        Ok(())
    }
}
