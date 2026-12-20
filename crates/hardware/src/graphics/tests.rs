use super::*;
use std::path::PathBuf;
pub(super) struct Fixture(pub(super) PathBuf);
impl Fixture {
    pub(super) fn new(name: &str) -> Result<Self> {
        let root = std::env::temp_dir().join(format!("graphics-{}-{name}", std::process::id()));
        fs::create_dir(&root)?;
        fs::create_dir_all(root.join("bus/pci/devices"))?;
        Ok(Self(root))
    }
    pub(super) fn add(&self, addr: &str, v: &str, id: &str, driver: &str) -> Result<PathBuf> {
        let p = self.0.join("bus/pci/devices").join(addr);
        fs::create_dir_all(p.join("power"))?;
        fs::write(p.join("class"), "0x030000\n")?;
        fs::write(p.join("vendor"), format!("0x{v}"))?;
        fs::write(p.join("device"), format!("0x{id}"))?;
        fs::write(p.join("power/runtime_status"), "active\n")?;
        std::os::unix::fs::symlink(driver, p.join("driver"))?;
        Ok(p)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn pci_inventory_distinguishes_absence_and_invalid_input() -> Result<()> {
    let f = Fixture::new("inventory")?;
    assert_eq!(inventory(&f.0)?["devices"], json!([]));
    let p = f.add("0000:01:00.1", "10de", "1111", "snd_hda_intel")?;
    fs::write(p.join("class"), "0x040300")?;
    assert_eq!(inventory(&f.0)?["devices"], json!([]));
    fs::write(p.join("class"), "unknown")?;
    assert!(inventory(&f.0).is_err());
    assert!(bdf("0000:ab:1f.7"));
    for addr in ["0000:01:00.8", "0000:01:20.0", "0:1:0.0", "not-a-device"] {
        assert!(!bdf(addr));
    }
    Ok(())
}
#[test]
fn amd_is_device_local_and_partial_or_sleeping_is_not_zero() -> Result<()> {
    let f = Fixture::new("radeon")?;
    let p = f.add("0000:0a:00.0", "1002", "15bf", "amdgpu")?;
    let h = p.join("hwmon/hwmon17");
    fs::create_dir_all(&h)?;
    fs::write(h.join("name"), "amdgpu")?;
    fs::write(h.join("temp1_input"), "44000")?;
    fs::write(h.join("freq1_input"), "800000000")?;
    fs::write(p.join("gpu_busy_percent"), "0")?;
    let data = inventory(&f.0)?;
    let s = &data["devices"][0]["amd"];
    assert_eq!(s["edge_millicelsius"], 44000);
    assert_eq!(s["graphics_hz"], 800_000_000);
    assert!(s["average_microwatts"].is_null());
    assert_eq!(s["busy_percent"], 0);
    fs::write(p.join("gpu_busy_percent"), "101")?;
    assert!(inventory(&f.0)?["devices"][0]["amd"]["busy_percent"].is_null());
    fs::write(p.join("power/runtime_status"), "suspended")?;
    assert!(inventory(&f.0)?["devices"][0]["amd"].is_null());
    Ok(())
}

#[test]
fn panel_evidence_is_local_cached_and_not_a_mode_verdict() -> Result<()> {
    let f = Fixture::new("panels")?;
    let p = f.add("0000:0a:00.0", "10de", "2860", "nvidia")?;
    let card = p.join("drm/card12");
    let panel = card.join("card12-eDP-1");
    fs::create_dir_all(&panel)?;
    fs::write(panel.join("status"), "connected\n")?;
    fs::write(panel.join("enabled"), "enabled\n")?;
    fs::create_dir(card.join("card11-eDP-1"))?;
    fs::create_dir(card.join("card12-DP-1"))?;
    std::os::unix::fs::symlink(&panel, card.join("card12-eDP-2"))?;
    let before = inventory(&f.0)?;
    assert_eq!(
        before["devices"][0]["edp"],
        json!([{"connector":"card12-eDP-1","status":"connected","enabled":true}])
    );
    fs::write(panel.join("enabled"), "bad")?;
    fs::remove_file(panel.join("status"))?;
    let after = inventory(&f.0)?;
    assert_eq!(
        after["devices"][0]["edp"],
        json!([{"connector":"card12-eDP-1","status":null,"enabled":null}])
    );
    fs::write(p.join("power/runtime_status"), "suspended")?;
    assert!(inventory(&f.0)?["devices"][0]["edp"].is_null());
    Ok(())
}

#[test]
fn lact_id_requires_one_active_adapter_and_complete_subsystem() -> Result<()> {
    let f = Fixture::new("lact")?;
    let p = f.add("0000:0b:00.0", "10de", "2860", "nvidia")?;
    fs::write(p.join("subsystem_vendor"), "0x1043")?;
    assert!(lact_identity(&f.0).is_err());
    fs::write(p.join("subsystem_device"), "0xabcd")?;
    assert_eq!(lact_identity(&f.0)?.0, "10DE:2860-1043:ABCD-0000:0b:00.0");
    fs::write(p.join("power/runtime_status"), "suspended")?;
    assert!(lact_identity(&f.0).is_err());
    Ok(())
}
