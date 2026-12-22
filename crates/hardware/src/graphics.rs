use crate::discovery::{attribute, flag};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
    os::unix::fs::MetadataExt,
    path::Path,
};
use tuf_core::graphics::AsusGraphics;

pub(crate) mod audio;
pub(crate) mod branch;
#[cfg(feature = "guest-pci")]
pub(crate) use audio::guest_playback_registered;
pub use audio::nvidia_audio;
pub use branch::dgpu_topology;
#[cfg(feature = "nvml-wrapper")]
mod nvidia;
mod panels;
#[cfg(feature = "nvml-wrapper")]
pub use nvidia::{audit, probe};

#[must_use]
pub fn asus_graphics(sys: &Path) -> AsusGraphics {
    if attribute(&sys.join("class/dmi/id/board_name")).as_deref() != Some("FA507UI") {
        return AsusGraphics::default();
    }
    wmi_graphics(sys)
}

fn wmi_graphics(sys: &Path) -> AsusGraphics {
    let wmi = sys.join("devices/platform/asus-nb-wmi");
    AsusGraphics {
        mux_optimus: flag(&wmi.join("gpu_mux_mode")),
        dgpu_disabled: flag(&wmi.join("dgpu_disable")),
    }
}

#[must_use]
pub fn recovery_firmware(sys: &Path) -> [AsusGraphics; 2] {
    if attribute(&sys.join("class/dmi/id/board_name")).as_deref() != Some("FA507UI") {
        return [AsusGraphics::default(); 2];
    }
    let mirror = sys.join("class/firmware-attributes/asus-armoury/attributes");
    let armoury = AsusGraphics {
        mux_optimus: flag(&mirror.join("gpu_mux_mode/current_value")),
        dgpu_disabled: flag(&mirror.join("dgpu_disable/current_value")),
    };
    [wmi_graphics(sys), armoury]
}

#[derive(Debug, PartialEq, Eq)]
struct Adapter {
    address: String,
    vendor: String,
    device: String,
    driver: Option<String>,
    runtime: String,
    inode: u64,
}

impl Adapter {
    fn display_row(&self, sys: &Path) -> Value {
        let ports = panels::observe(sys, self);
        let mut row = self.row();
        row["edp"] = json!(ports.edp);
        row["external"] = json!(ports.external);
        row
    }
    fn row(&self) -> Value {
        json!({"address":self.address,"vendor":self.vendor,"device":self.device,
            "driver":self.driver,"runtime":self.runtime})
    }
}

fn hex(path: &Path, digits: usize) -> Option<String> {
    let value = attribute(path)?;
    let n = value.strip_prefix("0x")?;
    (n.len() == digits && n.bytes().all(|b| b.is_ascii_hexdigit())).then(|| n.to_ascii_lowercase())
}
fn bdf(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 12
        && b[8] <= b'1'
        && b[11] <= b'7'
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b':',
            10 => *c == b'.',
            _ => c.is_ascii_hexdigit(),
        })
}
fn adapter(p: &Path, addr: String, vendor: String) -> Result<Adapter> {
    if !bdf(&addr) {
        return Err(Error::other("unexpected PCI address"));
    }
    let driver = match fs::read_link(p.join("driver")) {
        Ok(link) => Some(
            link.file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| Error::other("invalid PCI driver link"))?
                .to_owned(),
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let runtime = match attribute(&p.join("power/runtime_status")).as_deref() {
        Some(
            v @ ("active" | "resuming" | "suspending" | "suspended" | "unsupported" | "error"),
        ) => v.to_owned(),
        _ => "unknown".into(),
    };
    Ok(Adapter {
        address: addr,
        driver,
        runtime,
        inode: fs::metadata(p)?.ino(),
        vendor,
        device: hex(&p.join("device"), 4).ok_or_else(|| Error::other("missing PCI device ID"))?,
    })
}

struct PciInventory {
    displays: Vec<Adapter>,
    nvidia_audio: Option<Vec<Adapter>>,
}

fn scan(sys: &Path) -> Result<Vec<Adapter>> {
    Ok(scan_pci(sys, false)?.displays)
}

fn collect_audio(list: &mut Vec<Adapter>, p: &Path, addr: String) -> Option<()> {
    let vendor = hex(&p.join("vendor"), 4)?;
    if vendor == "10de" {
        if list.len() >= 16 {
            return None;
        }
        list.push(adapter(p, addr, vendor).ok()?);
    }
    Some(())
}

fn scan_pci(sys: &Path, include_audio: bool) -> Result<PciInventory> {
    let mut displays = Vec::new();
    let mut nvidia_audio = include_audio.then(Vec::new);
    for entry in fs::read_dir(sys.join("bus/pci/devices"))? {
        let entry = entry?;
        let p = entry.path();
        let addr = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::other("invalid PCI entry"))?;
        let class =
            hex(&p.join("class"), 6).ok_or_else(|| Error::other("incomplete PCI inventory"))?;
        if class == "040300"
            && let Some(list) = &mut nvidia_audio
        {
            if collect_audio(list, &p, addr).is_none() {
                nvidia_audio = None;
            }
            continue;
        }
        if !class.starts_with("03") {
            continue;
        }
        if displays.len() >= 16 {
            return Err(Error::other("unexpected PCI inventory"));
        }
        let vendor = hex(&p.join("vendor"), 4).ok_or_else(|| Error::other("missing GPU vendor"))?;
        displays.push(adapter(&p, addr, vendor)?);
    }
    displays.sort_by(|a, b| a.address.cmp(&b.address));
    if let Some(list) = &mut nvidia_audio {
        list.sort_by(|a, b| a.address.cmp(&b.address));
    }
    Ok(PciInventory {
        displays,
        nvidia_audio,
    })
}
fn number(p: &Path) -> Option<u64> {
    attribute(p)?
        .parse()
        .ok()
        .filter(|&n| n < u64::from(u32::MAX))
}
fn amd(p: &Path) -> Value {
    let mut data = json!({"busy_percent":number(&p.join("gpu_busy_percent")).filter(|&n|n<=100)});
    let Ok(entries) = fs::read_dir(p.join("hwmon")) else {
        return data;
    };
    let nodes = entries
        .flatten()
        .map(|e| e.path())
        .filter(|n| !n.is_symlink() && attribute(&n.join("name")).as_deref() == Some("amdgpu"))
        .collect::<Vec<_>>();
    if let [n] = nodes.as_slice() {
        data["edge_millicelsius"] = json!(
            attribute(&n.join("temp1_input"))
                .and_then(|s| s.parse::<i32>().ok())
                .filter(|t| (-50_000..=200_000).contains(t))
        );
        data["average_microwatts"] = json!(number(&n.join("power1_average")));
        data["graphics_hz"] = json!(number(&n.join("freq1_input")));
        data["memory_hz"] = json!(number(&n.join("freq2_input")));
    }
    data
}
fn eligible(devices: &[Adapter]) -> Option<&Adapter> {
    let mut nv = devices.iter().filter(|d| d.vendor == "10de");
    let d = nv.next()?;
    (nv.next().is_none()
        && d.device == "2860"
        && d.driver.as_deref() == Some("nvidia")
        && d.runtime == "active")
        .then_some(d)
}

#[doc = include_str!("../docs/telemetry.md")]
pub fn inventory(sys: &Path) -> Result<Value> {
    let before = scan_pci(sys, true)?;
    let mut rows = Vec::new();
    for d in &before.displays {
        let sensors =
            if d.vendor == "1002" && d.driver.as_deref() == Some("amdgpu") && d.runtime == "active"
            {
                amd(&sys.join("bus/pci/devices").join(&d.address))
            } else {
                Value::Null
            };
        let mut row = d.display_row(sys);
        row["amd"] = sensors;
        rows.push(row);
    }
    let after = scan_pci(sys, true)?;
    if before.displays != after.displays {
        return Err(Error::other("GPU inventory changed during observation"));
    }
    let audio = before
        .nvidia_audio
        .filter(|a| Some(a) == after.nvidia_audio.as_ref())
        .map(|list| list.iter().map(Adapter::row).collect::<Vec<_>>());
    Ok(
        json!({"devices":rows,"nvidia_audio":audio,"active_nvidia":eligible(&before.displays).map(|d|&d.address)}),
    )
}

#[doc = include_str!("../docs/telemetry.md")]
pub fn display_context(sys: &Path) -> Result<Option<tuf_core::benchmark::DisplayContext>> {
    if !sys.join("bus/pci/devices").try_exists()? {
        return Ok(None);
    }
    let firmware = recovery_firmware(sys);
    let devices = scan(sys)?;
    let rows = devices.iter().map(|d| d.display_row(sys)).collect();
    if devices != scan(sys)? || firmware != recovery_firmware(sys) {
        return Err(Error::other("graphics changed during display observation"));
    }
    Ok(Some(tuf_core::benchmark::DisplayContext::observe(
        firmware, rows,
    )))
}

#[cfg(test)]
mod tests;

#[doc = include_str!("../docs/telemetry.md")]
pub fn active_identity(sys: &Path) -> Result<(String, u64)> {
    let devices = scan(sys)?;
    let gpu =
        eligible(&devices).ok_or_else(|| Error::other("requires one active RTX 4070 Laptop"))?;
    Ok((gpu.address.clone(), gpu.inode))
}

#[doc = include_str!("../docs/telemetry.md")]
pub fn lact_identity(sys: &Path) -> Result<(String, u64)> {
    let (address, inode) = active_identity(sys)?;
    let path = sys.join("bus/pci/devices").join(&address);
    let id = |field: &str| {
        hex(&path.join(field), 4)
            .filter(|v| v != "0000" && v != "ffff")
            .map(|v| v.to_ascii_uppercase())
            .ok_or_else(|| Error::other("missing NVIDIA subsystem identity"))
    };
    let vendor = id("subsystem_vendor")?;
    let device = id("subsystem_device")?;
    if active_identity(sys)? != (address.clone(), inode) {
        return Err(Error::other("GPU changed during LACT identification"));
    }
    Ok((format!("10DE:2860-{vendor}:{device}-{address}"), inode))
}
