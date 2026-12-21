use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

pub(super) fn attribute(path: &Path) -> Option<String> {
    let mut value = fs::read_to_string(path).ok()?;
    if value.ends_with('\n') {
        value.pop();
    }
    (!value.trim().is_empty() && !value.contains(['\n', '\r', '\0'])).then_some(value)
}

fn cpu_matches(cpuinfo: &str) -> bool {
    if cpuinfo.contains('\0') {
        return false;
    }
    let mut found = false;
    let mut processor = false;
    for line in cpuinfo.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim() {
            "processor" => {
                if processor && !found {
                    return false;
                }
                processor = true;
                found = false;
            }
            "model name" => {
                if !value.split_ascii_whitespace().any(|word| word == "8945H") {
                    return false;
                }
                found = true;
            }
            _ => (),
        }
    }
    found
}

#[must_use]
pub fn supported(sys: &Path, cpuinfo: &Path) -> bool {
    attribute(&sys.join("class/dmi/id/product_name"))
        .is_some_and(|product| product.split([' ', '_']).any(|word| word == "FA507UI"))
        && fs::read_to_string(cpuinfo).is_ok_and(|info| cpu_matches(&info))
}

pub(super) fn flag(path: &Path) -> Option<bool> {
    match attribute(path)?.as_str() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn supplies(sys: &Path) -> Option<BTreeMap<String, Option<bool>>> {
    let mut ports = BTreeMap::new();
    for entry in fs::read_dir(sys.join("class/power_supply")).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if name == "ACAD"
            || name
                .strip_prefix("ucsi-source-psy-")
                .is_some_and(|id| !id.is_empty())
        {
            ports.insert(name, flag(&entry.path().join("online")));
        }
    }
    Some(ports)
}

#[must_use]
pub fn power(sys: &Path) -> Value {
    let supplies = supplies(sys).unwrap_or_default();
    let online = supplies
        .values()
        .filter(|state| **state == Some(true))
        .count();
    let acad = supplies.get("ACAD").copied().flatten();
    let complete = acad.is_some() && supplies.values().all(Option::is_some);
    let source = match online {
        2.. => "multiple",
        _ if !complete => "unknown",
        0 => "battery",
        _ if acad == Some(true) => "ac",
        _ => "usb_c",
    };
    let ports = supplies
        .iter()
        .map(|(name, online)| json!({"name": name, "online": online}))
        .collect::<Vec<_>>();
    json!({
        "source": source,
        "external": (complete || online > 0).then_some(online > 0),
        "ports": ports
    })
}

fn fan_enabled(path: &Path) -> Option<bool> {
    match attribute(path)?.as_str() {
        "1" => Some(true),
        "2" => Some(false),
        _ => None,
    }
}

pub(super) fn curve_controller(sys: &Path) -> Option<std::path::PathBuf> {
    platform_hwmon(sys, "asus_custom_fan_curve")
}

pub(super) fn platform_hwmon(sys: &Path, name: &str) -> Option<std::path::PathBuf> {
    let mut controller = None;
    let sys = sys.canonicalize().ok()?;
    let class = sys.join("class/hwmon");
    let platform = sys.join("devices/platform");
    for entry in fs::read_dir(&class).ok()? {
        let path = entry.ok()?.path().canonicalize().ok()?;
        if !path.starts_with(&platform) && path.parent() != Some(&class) {
            continue;
        }
        if attribute(&path.join("name")).as_deref() == Some(name) {
            if controller.is_some() {
                return None;
            }
            controller = Some(path);
        }
    }
    controller
}

fn fans(sys: &Path) -> Option<Value> {
    let path = curve_controller(sys)?;
    Some(json!({
        "interface": "asus_custom_fan_curve",
        "cpu_enabled": fan_enabled(&path.join("pwm1_enable")),
        "gpu_enabled": fan_enabled(&path.join("pwm2_enable"))
    }))
}

#[doc = include_str!("../docs/discovery.md")]
#[must_use]
pub fn snapshot(sys: &Path, cpuinfo: &Path) -> Value {
    json!({
        "supported": supported(sys, cpuinfo),
        "power": power(sys),
        "platform": attribute(&sys.join("firmware/acpi/platform_profile")),
        "boost": flag(&sys.join("devices/system/cpu/cpufreq/boost")),
        "fans": fans(sys)
    })
}

#[cfg(test)]
mod tests {
    use super::{snapshot, supported};
    use serde_json::{Value, json};
    use std::{env, fs, io, os::unix::fs::symlink, path::PathBuf, process};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str) -> io::Result<Self> {
            let root = env::temp_dir().join(format!("tuf-discovery-{}-{name}", process::id()));
            fs::create_dir(&root)?;
            Ok(Self(root))
        }

        fn write(&self, path: &str, value: &str) -> io::Result<()> {
            let file = self.0.join(path);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, value)
        }

        fn port(&self, name: &str, value: &str) -> io::Result<()> {
            self.write(&format!("class/power_supply/{name}/online"), value)
        }

        fn read(&self) -> Value {
            snapshot(&self.0, &self.0.join("cpuinfo"))
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_observations_are_not_negative_readings() -> io::Result<()> {
        let sys = Fixture::new("empty")?;
        assert_eq!(
            sys.read(),
            json!({
                "supported": false,
                "power": {"source": "unknown", "external": null, "ports": []},
                "boost": null,
                "platform": null,
                "fans": null
            })
        );
        Ok(())
    }

    #[test]
    fn requires_matching_product_and_consistent_cpu_models() -> io::Result<()> {
        let sys = Fixture::new("identity")?;
        let product = "class/dmi/id/product_name";
        let cpu = "model name\t: AMD Ryzen 9 8945H w/ Radeon 780M Graphics\n";
        let matches = || supported(&sys.0, &sys.0.join("cpuinfo"));
        sys.write("cpuinfo", cpu)?;
        assert!(!matches());
        for wrong in ["FA507U", "FA507UIX", "XFA507UI", "FA507UI\nother"] {
            sys.write(product, wrong)?;
            assert!(!matches());
        }
        sys.write(product, "ASUS TUF Gaming A15 FA507UI_FA507UI\n")?;
        sys.write(
            "cpuinfo",
            &format!("processor: 0\n{cpu}\nprocessor: 1\n{cpu}"),
        )?;
        assert_eq!(sys.read()["supported"], true);
        for wrong in [
            "",
            "flags: 8945H",
            "model name: 8945HS",
            "model name: 18945H",
        ] {
            sys.write("cpuinfo", wrong)?;
            assert!(!matches());
        }
        sys.write("cpuinfo", &format!("{cpu}model name: 8845H"))?;
        assert!(!matches());
        sys.write("cpuinfo", &format!("processor: 0\n\nprocessor: 1\n{cpu}"))?;
        assert!(!matches());
        fs::remove_file(sys.0.join("cpuinfo"))?;
        assert!(!matches());
        Ok(())
    }

    #[test]
    fn reports_all_inputs_without_prioritizing_a_connector() -> io::Result<()> {
        let sys = Fixture::new("inputs")?;
        sys.port("BAT1", "1")?;
        sys.port("ACAD2", "1")?;
        sys.port("ucsi-source-psy-", "1")?;
        sys.port("ACAD", "1")?;
        assert_eq!(sys.read()["power"]["source"], "ac");
        sys.port("ACAD", "0")?;
        assert_eq!(sys.read()["power"]["source"], "battery");
        sys.port("ucsi-source-psy-USBC000:001", "0\n")?;
        for (acad, usb, expected) in [
            ("0", "0", "battery"),
            ("1", "0", "ac"),
            ("0", "1", "usb_c"),
            ("1", "1", "multiple"),
        ] {
            sys.port("ACAD", acad)?;
            sys.port("ucsi-source-psy-USBC000:002", usb)?;
            assert_eq!(
                sys.read()["power"],
                json!({
                    "source": expected,
                    "external": expected != "battery",
                    "ports": [
                        {"name": "ACAD", "online": acad == "1"},
                        {"name": "ucsi-source-psy-USBC000:001", "online": false},
                        {"name": "ucsi-source-psy-USBC000:002", "online": usb == "1"}
                    ]
                })
            );
        }
        sys.port("ACAD", "0")?;
        sys.port("ucsi-source-psy-USBC000:001", "1")?;
        assert_eq!(sys.read()["power"]["source"], "multiple");
        Ok(())
    }

    #[test]
    fn incomplete_input_does_not_fall_back_to_ac_or_battery() -> io::Result<()> {
        let sys = Fixture::new("partial")?;
        sys.port("ucsi-source-psy-1", "1")?;
        assert_eq!(sys.read()["power"]["source"], "unknown");
        assert_eq!(sys.read()["power"]["external"], true);
        sys.port("ACAD", "0")?;
        fs::create_dir(sys.0.join("class/power_supply/ucsi-source-psy-2"))?;
        assert_eq!(sys.read()["power"]["source"], "unknown");
        sys.port("ucsi-source-psy-1", "0")?;
        for invalid in ["", "2", "01", "1\n0", " 1", "true"] {
            sys.port("ucsi-source-psy-2", invalid)?;
            let state = sys.read();
            assert_eq!(state["power"]["source"], "unknown");
            assert!(state["power"]["external"].is_null());
            assert!(state["power"]["ports"][2]["online"].is_null());
        }
        sys.port("ACAD", "1")?;
        assert_eq!(sys.read()["power"]["source"], "unknown");
        assert_eq!(sys.read()["power"]["external"], true);
        sys.port("ucsi-source-psy-2", "0")?;
        sys.port("ACAD", "yes")?;
        assert!(sys.read()["power"]["external"].is_null());
        Ok(())
    }

    #[test]
    fn reads_platform_and_boost_independently() -> io::Result<()> {
        let sys = Fixture::new("profile")?;
        let platform = "firmware/acpi/platform_profile";
        let boost = "devices/system/cpu/cpufreq/boost";
        sys.write(platform, "performance\n")?;
        sys.write(boost, "0\n")?;
        let state = sys.read();
        assert_eq!(state["platform"], "performance");
        assert_eq!(state["boost"], false);
        sys.write(platform, "quiet\nbalanced\n")?;
        sys.write(boost, "1")?;
        assert!(sys.read()["platform"].is_null());
        assert_eq!(sys.read()["boost"], true);
        sys.write(boost, "2")?;
        assert!(sys.read()["boost"].is_null());
        Ok(())
    }

    #[test]
    fn only_reads_flags_from_a_unique_platform_curve_interface() -> io::Result<()> {
        let sys = Fixture::new("fans")?;
        let class = sys.0.join("class/hwmon");
        let interface = "asus_custom_fan_curve\n";
        sys.write("class/hwmon/hwmon0/name", "asus\n")?;
        sys.write("devices/pci0000:00/hwmon0/name", interface)?;
        symlink(
            sys.0.join("devices/pci0000:00/hwmon0"),
            class.join("hwmon1"),
        )?;
        assert!(sys.read()["fans"].is_null());
        let path = "devices/platform/asus-nb-wmi/hwmon/hwmon42";
        sys.write(&format!("{path}/name"), interface)?;
        symlink(sys.0.join(path), class.join("hwmon42"))?;
        sys.write(&format!("{path}/pwm1_enable"), "1\n")?;
        sys.write(&format!("{path}/pwm2_enable"), "2\n")?;
        assert_eq!(
            sys.read()["fans"],
            json!({
                "interface": "asus_custom_fan_curve",
                "cpu_enabled": true,
                "gpu_enabled": false
            })
        );
        sys.write(&format!("{path}/pwm1_enable"), "3")?;
        fs::remove_file(sys.0.join(path).join("pwm2_enable"))?;
        let state = sys.read();
        assert!(state["fans"]["cpu_enabled"].is_null());
        assert!(state["fans"]["gpu_enabled"].is_null());
        sys.write("class/hwmon/hwmon2/name", interface)?;
        assert!(sys.read()["fans"].is_null());
        Ok(())
    }
}
