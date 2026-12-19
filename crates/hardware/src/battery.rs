use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Error, ErrorKind, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    sync::Arc,
};

const THRESHOLD: &str = "charge_control_end_threshold";

#[derive(Clone, Debug)]
pub struct Battery {
    sys: PathBuf,
    name: String,
    directory: Arc<File>,
}

fn attribute(directory: &Path, key: &str) -> io::Result<String> {
    Ok(fs::read_to_string(directory.join(key))?.trim().to_owned())
}

fn percentage(directory: &Path, key: &str) -> io::Result<u8> {
    attribute(directory, key)?
        .parse()
        .ok()
        .filter(|value| *value <= 100)
        .ok_or_else(|| Error::new(ErrorKind::InvalidData, format!("Invalid {key} percentage")))
}

fn directory_path(directory: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
}

#[doc = include_str!("../docs/battery.md")]
pub fn discover(sys: &Path) -> io::Result<Battery> {
    let mut found = None;
    for entry in fs::read_dir(sys.join("class/power_supply"))? {
        let entry = entry?;
        let directory = File::open(entry.path())?;
        let path = directory_path(&directory);
        if attribute(&path, "type")? != "Battery" {
            continue;
        }
        match attribute(&path, "present")?.as_str() {
            "0" => continue,
            "1" => (),
            _ => {
                return Err(Error::new(
                    ErrorKind::InvalidData,
                    "Invalid battery presence",
                ));
            }
        }
        if found.is_some() {
            return Err(Error::other("Multiple present batteries"));
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::new(ErrorKind::InvalidData, "Invalid battery name"))?;
        found = Some(Battery {
            sys: sys.to_owned(),
            name,
            directory: Arc::new(directory),
        });
    }
    found.ok_or_else(|| Error::new(ErrorKind::NotFound, "No present battery"))
}

impl Battery {
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn identity(&self) -> Option<(u64, u64)> {
        let meta = self.directory.metadata().ok()?;
        Some((meta.dev(), meta.ino()))
    }

    fn checked_directory(&self) -> io::Result<PathBuf> {
        let current = discover(&self.sys)?;
        let expected = self.directory.metadata()?;
        let actual = current.directory.metadata()?;
        if self.name != current.name
            || expected.dev() != actual.dev()
            || expected.ino() != actual.ino()
        {
            return Err(Error::other("Battery device changed"));
        }
        Ok(directory_path(&self.directory))
    }

    #[doc = include_str!("../docs/battery-threshold.md")]
    pub fn threshold(&self) -> io::Result<u8> {
        percentage(&self.checked_directory()?, THRESHOLD)
    }

    #[doc = include_str!("../docs/battery-write.md")]
    pub fn write_threshold(&self, percent: u8) -> io::Result<()> {
        if !(40..=100).contains(&percent) {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Charge limit must be 40..=100",
            ));
        }
        let mut file = File::options()
            .write(true)
            .truncate(true)
            .open(self.checked_directory()?.join(THRESHOLD))?;
        let request = format!("{percent}\n");
        if file.write(request.as_bytes())? != request.len() {
            return Err(Error::other("Incomplete charge limit write"));
        }
        Ok(())
    }

    #[must_use]
    pub fn telemetry(&self) -> Value {
        let Ok(directory) = self.checked_directory() else {
            return Value::Null;
        };
        let read = |key| attribute(&directory, key).ok();
        let unsigned = |key| read(key)?.parse::<u32>().ok();
        let signed = |key| read(key)?.parse::<i32>().ok();
        let status = read("status").filter(|value| {
            matches!(
                value.as_str(),
                "Unknown" | "Charging" | "Discharging" | "Not charging" | "Full"
            )
        });
        let full = unsigned("charge_full");
        let design = unsigned("charge_full_design");
        let retention = full
            .zip(design.filter(|&value| value > 0))
            .map(|(full, design)| 100.0 * f64::from(full) / f64::from(design));
        let current = signed("current_now");
        let voltage = unsigned("voltage_now");
        let power = signed("power_now")
            .map(|value| f64::from(value).abs() / 1e6)
            .or_else(|| Some(f64::from(current?).abs() * f64::from(voltage?) / 1e12));
        json!({
            "status": status,
            "capacity_percent": percentage(&directory, "capacity").ok(),
            "charge_full_uah": full,
            "charge_full_design_uah": design,
            "retention_percent": retention,
            "current_now_ua": current,
            "voltage_now_uv": voltage,
            "power_w": power,
            "cycle_count": unsigned("cycle_count"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{THRESHOLD, discover};
    use serde_json::json;
    use std::{
        env, fs,
        io::{ErrorKind, Result},
        os::unix::fs::symlink,
        path::{Path, PathBuf},
        process,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct Sys(PathBuf);

    impl Sys {
        fn new() -> Result<Self> {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = env::temp_dir().join(format!(
                "tuf-battery-{}-{}",
                process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root)?;
            let sys = Self(root);
            fs::create_dir_all(sys.supplies())?;
            Ok(sys)
        }

        fn supplies(&self) -> PathBuf {
            self.0.join("class/power_supply")
        }

        fn battery(&self, name: &str) -> Result<PathBuf> {
            let path = self.supplies().join(name);
            create_battery(&path)?;
            Ok(path)
        }
    }

    impl Drop for Sys {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn create_battery(path: &Path) -> Result<()> {
        fs::create_dir(path)?;
        fs::write(path.join("type"), "Battery\n")?;
        fs::write(path.join("present"), "1\n")
    }

    #[test]
    fn selects_by_type_and_presence_without_requiring_a_threshold() -> Result<()> {
        let sys = Sys::new()?;
        let ac = sys.supplies().join("BAT1");
        fs::create_dir(&ac)?;
        fs::write(ac.join("type"), "Mains\n")?;
        let slot = sys.battery("BAT0")?;
        fs::write(slot.join("present"), "0")?;
        assert!(discover(&sys.0).is_err_and(|e| e.kind() == ErrorKind::NotFound));
        let path = sys.battery("internal")?;
        let battery = discover(&sys.0)?;
        assert_eq!(battery.name(), "internal");
        assert!(battery.threshold().is_err());
        assert!(battery.write_threshold(60).is_err());
        assert!(!path.join(THRESHOLD).try_exists()?);
        Ok(())
    }

    #[test]
    fn refuses_ambiguous_or_uncertain_presence() -> Result<()> {
        let sys = Sys::new()?;
        let path = sys.battery("first")?;
        fs::write(path.join(THRESHOLD), "80")?;
        let battery = discover(&sys.0)?;
        let other = sys.battery("second")?;
        for present in ["1", "unknown", ""] {
            fs::write(other.join("present"), present)?;
            assert!(discover(&sys.0).is_err());
            assert!(battery.write_threshold(70).is_err());
        }
        fs::remove_file(other.join("present"))?;
        assert!(battery.write_threshold(70).is_err());
        assert_eq!(fs::read_to_string(path.join(THRESHOLD))?, "80");
        Ok(())
    }

    #[test]
    fn stale_handles_cannot_follow_a_retargeted_class_link() -> Result<()> {
        let sys = Sys::new()?;
        let original = sys.0.join("original");
        let replacement = sys.0.join("replacement");
        for path in [&original, &replacement] {
            create_battery(path)?;
            fs::write(path.join(THRESHOLD), "60")?;
        }
        let link = sys.supplies().join("pack");
        symlink(&original, &link)?;
        let battery = discover(&sys.0)?;
        battery.write_threshold(75)?;
        fs::remove_file(&link)?;
        symlink(&replacement, &link)?;
        assert!(battery.threshold().is_err());
        assert!(battery.telemetry().is_null());
        assert!(battery.write_threshold(90).is_err());
        assert_eq!(fs::read_to_string(original.join(THRESHOLD))?.trim(), "75");
        assert_eq!(discover(&sys.0)?.threshold()?, 60);
        Ok(())
    }

    #[test]
    fn rechecks_type_and_presence_before_writing() -> Result<()> {
        let sys = Sys::new()?;
        let path = sys.battery("pack")?;
        fs::write(path.join(THRESHOLD), "80")?;
        let battery = discover(&sys.0)?;
        fs::write(path.join("present"), "0")?;
        assert!(battery.write_threshold(50).is_err());
        fs::write(path.join("present"), "1")?;
        fs::write(path.join("type"), "USB")?;
        assert!(battery.write_threshold(50).is_err());
        assert_eq!(fs::read_to_string(path.join(THRESHOLD))?, "80");
        Ok(())
    }

    #[test]
    fn bounds_requests_and_reads_actual_threshold() -> Result<()> {
        let sys = Sys::new()?;
        let path = sys.battery("BAT9")?;
        let threshold = path.join(THRESHOLD);
        let start = path.join("charge_control_start_threshold");
        fs::write(&start, "20")?;
        fs::write(&threshold, "100\n")?;
        let battery = discover(&sys.0)?;
        for invalid in [0, 39, 101, 255] {
            assert!(
                battery
                    .write_threshold(invalid)
                    .is_err_and(|e| e.kind() == ErrorKind::InvalidInput)
            );
        }
        assert_eq!(fs::read_to_string(&threshold)?, "100\n");
        for limit in [40, 85, 100] {
            battery.write_threshold(limit)?;
            assert_eq!(battery.threshold()?, limit);
        }
        assert_eq!(fs::read_to_string(start)?, "20");
        fs::write(&threshold, "30\n")?;
        assert_eq!(battery.threshold()?, 30);
        for malformed in ["-1", "101", "256", "80.0", "", "60%"] {
            fs::write(&threshold, malformed)?;
            assert!(
                battery
                    .threshold()
                    .is_err_and(|e| e.kind() == ErrorKind::InvalidData)
            );
        }
        Ok(())
    }

    #[test]
    fn separates_capacity_retention_and_power_magnitude() -> Result<()> {
        let sys = Sys::new()?;
        let path = sys.battery("pack")?;
        for (key, value) in [
            ("status", "Discharging\n"),
            ("capacity", "60\n"),
            ("charge_full", "3500000"),
            ("charge_full_design", "4000000"),
            ("current_now", "-1500000"),
            ("voltage_now", "15000000"),
            ("cycle_count", "42"),
        ] {
            fs::write(path.join(key), value)?;
        }
        let battery = discover(&sys.0)?;
        assert_eq!(
            battery.telemetry(),
            json!({
                "status": "Discharging",
                "capacity_percent": 60,
                "charge_full_uah": 3_500_000,
                "charge_full_design_uah": 4_000_000,
                "retention_percent": 87.5,
                "current_now_ua": -1_500_000,
                "voltage_now_uv": 15_000_000,
                "power_w": 22.5,
                "cycle_count": 42,
            })
        );
        fs::write(path.join("power_now"), "-20250000")?;
        assert_eq!(battery.telemetry()["power_w"], json!(20.25));
        Ok(())
    }

    #[test]
    fn missing_and_invalid_readings_are_distinct_from_zero() -> Result<()> {
        let sys = Sys::new()?;
        let path = sys.battery("pack")?;
        let battery = discover(&sys.0)?;
        fs::write(path.join("status"), "\n")?;
        fs::write(path.join("capacity"), "101")?;
        fs::write(path.join("charge_full"), "3000000")?;
        fs::write(path.join("charge_full_design"), "0")?;
        fs::write(path.join("current_now"), "NaN")?;
        fs::write(path.join("cycle_count"), "-1")?;
        let sample = battery.telemetry();
        for key in [
            "status",
            "capacity_percent",
            "retention_percent",
            "current_now_ua",
            "voltage_now_uv",
            "power_w",
            "cycle_count",
        ] {
            assert!(sample[key].is_null());
        }
        fs::write(path.join("capacity"), "0")?;
        fs::write(path.join("cycle_count"), "0")?;
        fs::write(path.join("power_now"), "0")?;
        let sample = battery.telemetry();
        assert_eq!(sample["capacity_percent"], 0);
        assert_eq!(sample["cycle_count"], 0);
        assert_eq!(sample["power_w"], json!(0.0));
        Ok(())
    }
}
