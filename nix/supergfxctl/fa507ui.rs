use super::{Device, GfxError, GfxVendor};
use std::{fs, path::Path};

fn require(path: &Path, attr: &str, expected: &[&str]) -> Result<(), GfxError> {
    let value = fs::read_to_string(path.join(attr))?;
    if !expected.contains(&value.strip_suffix('\n').unwrap_or(&value)) {
        return Err(GfxError::NotSupported(format!(
            "FA507UI: unexpected {attr}"
        )));
    }
    Ok(())
}

fn function(sys: &Path, name: &str, display: bool) -> Result<Device, GfxError> {
    let path = sys.join("bus/pci/devices").join(name).canonicalize()?;
    if !path.starts_with(sys.join("devices")) || path.file_name() != Some(name.as_ref()) {
        return Err(GfxError::DgpuNotFound);
    }
    require(&path, "vendor", &["0x10de"])?;
    require(&path, "subsystem_vendor", &["0x1043"])?;
    require(&path, "subsystem_device", &["0x35a8"])?;
    let id = if display {
        require(&path, "class", &["0x030000", "0x030200"])?;
        require(&path, "device", &["0x2860"])?;
        "10DE:2860"
    } else {
        require(&path, "class", &["0x040300"])?;
        require(&path, "device", &["0x22bd"])?;
        "10DE:22BD"
    };
    Ok(Device {
        dev_path: path,
        hotplug_path: None,
        vendor: GfxVendor::Nvidia,
        is_dgpu: display,
        name: name.to_owned(),
        pci_id: id.to_owned(),
    })
}

pub(super) fn devices(sys: &Path) -> Result<Vec<Device>, GfxError> {
    let dmi = sys.join("class/dmi/id");
    require(&dmi, "board_name", &["FA507UI"])?;
    require(&dmi, "sys_vendor", &["ASUSTeK COMPUTER INC."])?;
    let wmi = sys.join("devices/platform/asus-nb-wmi");
    require(&wmi, "dgpu_disable", &["0"])?;
    require(&wmi, "gpu_mux_mode", &["0", "1"])?;
    let gpu = function(sys, "0000:01:00.0", true)?;
    let audio = function(sys, "0000:01:00.1", false)?;
    if gpu.dev_path.parent() != audio.dev_path.parent() {
        return Err(GfxError::DgpuNotFound);
    }
    for entry in fs::read_dir(sys.join("bus/pci/devices"))? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().ok_or(GfxError::DgpuNotFound)?;
        if name == gpu.name || name == audio.name {
            continue;
        }
        if name.starts_with("0000:01:00.")
            || fs::read_to_string(entry.path().join("vendor"))?.trim() == "0x10de"
        {
            return Err(GfxError::NotSupported(
                "FA507UI: ambiguous NVIDIA inventory".into(),
            ));
        }
    }
    Ok(vec![gpu, audio])
}
