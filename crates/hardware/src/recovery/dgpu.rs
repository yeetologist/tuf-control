use crate::{
    discovery,
    graphics::{
        self,
        branch::{Branch, branch_absent, empty_branch},
    },
};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{Error, Read, Result, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use tuf_core::graphics::{AsusGraphics, Mode, recovery::DgpuReturn};

const DGPU_DISABLE: &str = "devices/platform/asus-nb-wmi/dgpu_disable";

fn observe_dgpu_return(sys: &Path, cpuinfo: &Path) -> (DgpuReturn, [AsusGraphics; 2]) {
    let supported = discovery::supported(sys, cpuinfo)
        && discovery::attribute(&sys.join("class/dmi/id/board_name")).as_deref() == Some("FA507UI");
    let before = graphics::recovery_firmware(sys);
    let inventory = graphics::inventory(sys).unwrap_or_else(|e| json!({"error": e.to_string()}));
    let after = graphics::recovery_firmware(sys);
    let observed = DgpuReturn::observe(supported, before, after, &inventory);
    (observed, after)
}

fn flag_identity(sys: &Path) -> Result<(u64, u64)> {
    let path = sys.join(DGPU_DISABLE);
    let meta = path.symlink_metadata()?;
    if !meta.is_file() {
        return Err(Error::other("dgpu_disable must be a regular file"));
    }
    let file = File::open(&path)?;
    let opened = file.metadata()?;
    if (opened.dev(), opened.ino()) != (meta.dev(), meta.ino()) {
        return Err(Error::other("dgpu_disable changed during open"));
    }
    let mut contents = String::new();
    file.take(16).read_to_string(&mut contents)?;
    if contents.trim() != "1" {
        return Err(Error::other("dgpu_disable is not set to 1"));
    }
    Ok((opened.dev(), opened.ino()))
}

#[derive(Debug)]
enum Topology {
    Empty(Branch),
    Missing(Value),
}

fn peer_identities(neighbors: &Value) -> Result<Value> {
    let all = neighbors
        .as_object()
        .ok_or_else(|| Error::other("no PCI baseline"))?;
    let mut ids = serde_json::Map::new();
    for (name, row) in all {
        let row = if matches!(name.as_str(), "0000:66:00.1" | "0000:66:00.6") {
            &row[0]
        } else {
            row
        };
        let Some([_, _, _, vendor, device, class, _]) = row.as_array().map(Vec::as_slice) else {
            return Err(Error::other("incomplete PCI baseline"));
        };
        ids.insert(name.clone(), json!([vendor, device, class]));
    }
    Ok(Value::Object(ids))
}

fn missing_peers(sys: &Path) -> Result<Value> {
    let neighbors = super::pair::peers(sys)?;
    if !branch_absent(sys) || discovery::power(sys)["source"] != "ac" {
        return Err(Error::other("bridge absence or AC not confirmed"));
    }
    Ok(neighbors)
}

#[doc = include_str!("../../docs/dgpu-enable.md")]
#[derive(Debug)]
pub struct DgpuEnable {
    sys: PathBuf,
    cpuinfo: PathBuf,
    topology: Topology,
    dev: u64,
    ino: u64,
}

impl DgpuEnable {
    #[doc = include_str!("../../docs/dgpu-enable.md")]
    pub fn prepare(sys: &Path, cpuinfo: &Path) -> Result<Self> {
        let (state, _) = observe_dgpu_return(sys, cpuinfo);
        if state != DgpuReturn::DisabledAbsent {
            return Err(Error::other(format!(
                "enable-dgpu requires disabled_absent state, observed {state:?}"
            )));
        }
        let empty = empty_branch(sys)
            .ok_or_else(|| Error::other("unverified or occupied NVIDIA PCI branch"))?;
        Self::pin(sys, cpuinfo, Topology::Empty(empty))
    }

    #[doc=include_str!("../../docs/dgpu-enable.md")]
    pub fn missing_bridge(baseline: &Value) -> Result<Self> {
        let sys = Path::new("/sys");
        let mut expected = peer_identities(&baseline["neighbors"])?;
        let bridge = expected
            .as_object_mut()
            .and_then(|map| map.remove("0000:00:01.1"));
        let current = missing_peers(sys)?;
        if bridge != Some(json!(["0x1022", "0x14ed", "0x060400"]))
            || peer_identities(&current)? != expected
        {
            return Err(Error::other(
                "expected exactly the reviewed upstream bridge to be absent",
            ));
        }
        let action = Self::pin(sys, Path::new("/proc/cpuinfo"), Topology::Missing(current))?;
        action.verify()?;
        Ok(action)
    }

    fn pin(sys: &Path, cpuinfo: &Path, topology: Topology) -> Result<Self> {
        let (dev, ino) = flag_identity(sys)?;
        Ok(Self {
            sys: sys.to_path_buf(),
            cpuinfo: cpuinfo.to_path_buf(),
            topology,
            dev,
            ino,
        })
    }

    #[doc = include_str!("../../docs/dgpu-enable.md")]
    pub fn verify(&self) -> Result<()> {
        let (state, _) = observe_dgpu_return(&self.sys, &self.cpuinfo);
        let stable = match &self.topology {
            Topology::Empty(branch) => empty_branch(&self.sys).as_ref() == Some(branch),
            Topology::Missing(peers) => missing_peers(&self.sys)? == *peers,
        };
        if state != DgpuReturn::DisabledAbsent || !stable {
            return Err(Error::other(
                "dgpu state or PCI branch changed before write",
            ));
        }
        if flag_identity(&self.sys)? != (self.dev, self.ino) {
            return Err(Error::other("dgpu_disable identity changed before write"));
        }
        Ok(())
    }

    #[doc = include_str!("../../docs/dgpu-enable.md")]
    pub fn execute(self) -> Result<(Value, bool)> {
        self.verify()?;
        let path = self.sys.join(DGPU_DISABLE);
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || (meta.dev(), meta.ino()) != (self.dev, self.ino) {
            return Err(Error::other("dgpu_disable identity changed before write"));
        }
        let mut file = File::options().write(true).open(&path)?;
        let opened = file.metadata()?;
        if (opened.dev(), opened.ino()) != (self.dev, self.ino) {
            return Err(Error::other("dgpu_disable replaced during open"));
        }
        self.verify()?;
        file.write_all(b"0")?;
        Ok(self.readback())
    }

    fn readback(&self) -> (Value, bool) {
        let (after, firmware) = observe_dgpu_return(&self.sys, &self.cpuinfo);
        let cleared = after != DgpuReturn::FirmwareChanged
            && firmware
                .iter()
                .all(|view| view.blocker(Mode::Hybrid).is_none());
        let report = json!({
            "outcome": "recovery_incomplete",
            "action": "enable_dgpu",
            "missing_bridge_recovery":matches!(self.topology,Topology::Missing(_)),
            "before": DgpuReturn::DisabledAbsent,
            "after": after,
            "asus_graphics": firmware[0],
            "armoury_graphics": firmware[1],
            "flag_cleared": cleared,
            "pci_rescan_requested": false,
            "review_required": true
        });
        (report, cleared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(id: &str) -> Result<Self> {
            let root =
                std::env::temp_dir().join(format!("tuf-dgpu-enable-{}-{id}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir(&root)?;
            for (path, data) in [
                ("cpuinfo", "model name: AMD Ryzen 9 8945H\n"),
                ("class/dmi/id/product_name", "FA507UI_FA507UI\n"),
                ("class/dmi/id/board_name", "FA507UI\n"),
                ("devices/platform/asus-nb-wmi/gpu_mux_mode", "1\n"),
                ("devices/platform/asus-nb-wmi/dgpu_disable", "1\n"),
                (
                    "class/firmware-attributes/asus-armoury/attributes/gpu_mux_mode/current_value",
                    "1\n",
                ),
                ("bus/pci/rescan", "untouched\n"),
                ("bus/pci/devices/0000:66:00.0/class", "0x030000\n"),
                ("bus/pci/devices/0000:66:00.0/vendor", "0x1002\n"),
                ("bus/pci/devices/0000:66:00.0/device", "0x1900\n"),
                (
                    "bus/pci/devices/0000:66:00.0/power/runtime_status",
                    "active\n",
                ),
                (
                    "bus/pci/devices/0000:66:00.0/drm/card2/card2-eDP-2/status",
                    "connected\n",
                ),
                (
                    "bus/pci/devices/0000:66:00.0/drm/card2/card2-eDP-2/enabled",
                    "enabled\n",
                ),
            ] {
                let file = root.join(path);
                fs::create_dir_all(file.parent().unwrap())?;
                fs::write(file, data)?;
            }
            let mirror = root.join(
                "class/firmware-attributes/asus-armoury/attributes/dgpu_disable/current_value",
            );
            fs::create_dir_all(mirror.parent().unwrap())?;
            fs::hard_link(root.join(DGPU_DISABLE), mirror)?;
            let bridge = root.join("devices/pci0000:00/0000:00:01.1");
            let bus = bridge.join("pci_bus/0000:01");
            fs::create_dir_all(&bus)?;
            fs::create_dir_all(root.join("class/pci_bus"))?;
            symlink(&bus, root.join("class/pci_bus/0000:01"))?;
            symlink(&bridge, root.join("bus/pci/devices/0000:00:01.1"))?;
            for (name, value) in [
                ("class", "0x060400"),
                ("vendor", "0x1022"),
                ("device", "0x14ed"),
                ("subsystem_vendor", "0x1043"),
                ("subsystem_device", "0x1c23"),
                ("secondary_bus_number", "1"),
                ("subordinate_bus_number", "1"),
            ] {
                fs::write(bridge.join(name), value)?;
            }
            let driver = root.join("bus/pci/drivers/amdgpu");
            fs::create_dir_all(&driver)?;
            symlink(&driver, root.join("bus/pci/devices/0000:66:00.0/driver"))?;
            Ok(Self(root))
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn clears_disabled_absent_without_rescan() -> Result<()> {
        let f = Fixture::new("clear")?;
        let action = DgpuEnable::prepare(&f.0, &f.0.join("cpuinfo"))?;
        let (report, cleared) = action.execute()?;
        assert!(cleared);
        assert_eq!(report["outcome"], "recovery_incomplete");
        assert_eq!(report["after"], "incomplete_pci_pair");
        assert_eq!(report["flag_cleared"], true);
        assert_eq!(report["pci_rescan_requested"], false);
        assert_eq!(fs::read_to_string(f.0.join(DGPU_DISABLE))?.trim(), "0");
        assert_eq!(
            fs::read_to_string(f.0.join("bus/pci/rescan"))?.trim(),
            "untouched"
        );
        assert!(DgpuEnable::prepare(&f.0, &f.0.join("cpuinfo")).is_err());
        Ok(())
    }

    #[test]
    fn rejects_dedicated_conflict_or_replaced_flag() -> Result<()> {
        let f = Fixture::new("reject")?;
        let action = DgpuEnable::prepare(&f.0, &f.0.join("cpuinfo"))?;
        fs::remove_file(f.0.join(DGPU_DISABLE))?;
        fs::write(f.0.join(DGPU_DISABLE), "1\n")?;
        assert!(action.verify().is_err());

        let f2 = Fixture::new("conflict")?;
        let mirror = f2
            .0
            .join("class/firmware-attributes/asus-armoury/attributes/dgpu_disable/current_value");
        fs::remove_file(&mirror)?;
        fs::write(&mirror, "0\n")?;
        assert!(DgpuEnable::prepare(&f2.0, &f2.0.join("cpuinfo")).is_err());
        assert_eq!(fs::read_to_string(f2.0.join(DGPU_DISABLE))?.trim(), "1");
        Ok(())
    }

    #[test]
    fn reports_post_write_mirror_conflict_honestly() -> Result<()> {
        let f = Fixture::new("split-post")?;
        let mirror = f
            .0
            .join("class/firmware-attributes/asus-armoury/attributes/dgpu_disable/current_value");
        fs::remove_file(&mirror)?;
        fs::write(&mirror, "1\n")?;
        let action = DgpuEnable::prepare(&f.0, &f.0.join("cpuinfo"))?;
        let (report, cleared) = action.execute()?;
        assert!(!cleared);
        assert_eq!(report["after"], "firmware_conflict");
        assert_eq!(report["flag_cleared"], false);
        Ok(())
    }

    #[test]
    fn refuses_unexpected_members_and_replaced_bus() -> Result<()> {
        let f = Fixture::new("membership")?;
        let prepare = || DgpuEnable::prepare(&f.0, &f.0.join("cpuinfo"));
        let action = prepare()?;
        let other = f.0.join("bus/pci/devices/0000:01:00.2");
        fs::create_dir(&other)?;
        fs::write(other.join("class"), "0x0c0330")?;
        assert!(prepare().is_err());
        assert!(action.execute().is_err());
        fs::remove_dir_all(other)?;
        let action = prepare()?;
        let bus = f.0.join("class/pci_bus/0000:01").canonicalize()?;
        fs::rename(&bus, f.0.join("old-bus"))?;
        fs::create_dir(bus)?;
        assert!(action.execute().is_err());
        assert_eq!(fs::read_to_string(f.0.join(DGPU_DISABLE))?.trim(), "1");
        Ok(())
    }

    #[test]
    fn spontaneous_pair_does_not_hide_a_clear_flag() -> Result<()> {
        let f = Fixture::new("pair")?;
        let action = DgpuEnable::prepare(&f.0, &f.0.join("cpuinfo"))?;
        for (fnid, class, device, driver) in [
            ("0", "030000", "2860", "nvidia"),
            ("1", "040300", "22bd", "snd_hda_intel"),
        ] {
            let path = f.0.join(format!("bus/pci/devices/0000:01:00.{fnid}"));
            fs::create_dir_all(path.join("power"))?;
            for (attr, data) in [("class", class), ("vendor", "10de"), ("device", device)] {
                fs::write(path.join(attr), format!("0x{data}\n"))?;
            }
            fs::write(path.join("power/runtime_status"), "active\n")?;
            symlink(driver, path.join("driver"))?;
        }
        fs::write(f.0.join(DGPU_DISABLE), "0\n")?;
        let (report, cleared) = action.readback();
        assert!(cleared);
        assert_eq!(report["after"], "hybrid_bindings_observed");
        assert_eq!(report["outcome"], "recovery_incomplete");
        Ok(())
    }
}
