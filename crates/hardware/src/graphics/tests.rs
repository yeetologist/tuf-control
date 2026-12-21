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
fn asus_readback_is_board_specific_and_strictly_binary() -> Result<()> {
    let f = Fixture::new("asus-flags")?;
    let dmi = f.0.join("class/dmi/id");
    let wmi = f.0.join("devices/platform/asus-nb-wmi");
    fs::create_dir_all(&dmi)?;
    fs::create_dir_all(&wmi)?;
    fs::write(wmi.join("gpu_mux_mode"), "0\n")?;
    fs::write(wmi.join("dgpu_disable"), "0")?;
    fs::write(dmi.join("board_name"), "FA507UI-other")?;
    assert_eq!(asus_graphics(&f.0), AsusGraphics::default());
    fs::write(dmi.join("board_name"), "FA507UI\n")?;
    let dedicated = asus_graphics(&f.0);
    assert_eq!(dedicated.mux_optimus, Some(false));
    assert_eq!(dedicated.dgpu_disabled, Some(false));
    fs::write(wmi.join("gpu_mux_mode"), "1")?;
    assert_eq!(asus_graphics(&f.0).mux_optimus, Some(true));
    fs::remove_file(wmi.join("gpu_mux_mode"))?;
    for bad in ["2", "01", "1\n0", "", " 0"] {
        fs::write(wmi.join("dgpu_disable"), bad)?;
        assert_eq!(asus_graphics(&f.0), AsusGraphics::default());
    }
    Ok(())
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
fn external_connectors_follow_the_active_adapter_without_replacing_edp() -> Result<()> {
    let f = Fixture::new("external")?;
    let gpu = f.add("0000:01:00.0", "10de", "2860", "nvidia")?;
    let card = gpu.join("drm/card7");
    let dp = card.join("card7-DP-1");
    fs::create_dir_all(&dp)?;
    fs::write(dp.join("status"), "connected")?;
    fs::write(dp.join("enabled"), "enabled")?;
    let hdmi = card.join("card7-HDMI-A-2");
    fs::create_dir(&hdmi)?;
    fs::write(hdmi.join("status"), "disconnected")?;
    fs::write(hdmi.join("enabled"), "disabled")?;
    for name in [
        "card8-DP-1",
        "card7-DP-",
        "card7-HDMI-A-x",
        "card7-DP-1-extra",
    ] {
        fs::create_dir(card.join(name))?;
    }
    std::os::unix::fs::symlink(&dp, card.join("card7-DP-2"))?;
    let apu = f.add("0000:66:00.0", "1002", "1900", "amdgpu")?;
    fs::create_dir_all(apu.join("drm/card1/card1-eDP-1"))?;
    let before = inventory(&f.0)?;
    let devices = &before["devices"];
    assert_eq!(
        devices[0]["external"],
        json!([
            {"connector":"card7-DP-1","status":"connected","enabled":true},
            {"connector":"card7-HDMI-A-2","status":"disconnected","enabled":false}
        ])
    );
    assert_eq!(devices[0]["edp"], json!([]));
    assert_eq!(devices[1]["external"], json!([]));
    assert_eq!(devices[1]["edp"][0]["connector"], "card1-eDP-1");
    fs::remove_file(dp.join("status"))?;
    fs::write(dp.join("enabled"), "bad")?;
    assert_eq!(
        inventory(&f.0)?["devices"][0]["external"][0],
        json!({"connector":"card7-DP-1","status":null,"enabled":null})
    );
    fs::write(gpu.join("power/runtime_status"), "suspended")?;
    assert_eq!(
        inventory(&f.0)?["devices"][0].get("external"),
        Some(&Value::Null)
    );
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

#[test]
fn nvidia_audio_is_independent_of_display_presence_and_eligibility() -> Result<()> {
    let f = Fixture::new("audio")?;
    let amd = f.add("0000:66:00.1", "1002", "1640", "snd_hda_intel")?;
    fs::write(amd.join("class"), "0x040300")?;
    assert_eq!(inventory(&f.0)?["nvidia_audio"], json!([]));
    let audio = f.add("0000:01:00.1", "10de", "22bd", "snd_hda_intel")?;
    fs::write(audio.join("class"), "0x040300")?;
    let orphan = inventory(&f.0)?;
    assert_eq!(orphan["devices"], json!([]));
    assert_eq!(orphan["nvidia_audio"][0]["runtime"], "active");
    assert!(orphan["active_nvidia"].is_null());
    f.add("0000:01:00.0", "10de", "2860", "nvidia")?;
    fs::remove_file(audio.join("driver"))?;
    fs::remove_file(audio.join("power/runtime_status"))?;
    let both = inventory(&f.0)?;
    assert_eq!(both["active_nvidia"], "0000:01:00.0");
    assert_eq!(
        both["nvidia_audio"],
        json!([{"address":"0000:01:00.1", "vendor":"10de", "device":"22bd", "driver":null,"runtime":"unknown"}])
    );
    fs::remove_file(audio.join("device"))?;
    let partial = inventory(&f.0)?;
    assert_eq!(partial.get("nvidia_audio"), Some(&Value::Null));
    assert_eq!(partial["devices"], both["devices"]);
    assert_eq!(active_identity(&f.0)?.0, "0000:01:00.0");
    Ok(())
}

#[test]
fn malformed_driver_is_not_an_unbound_device() -> Result<()> {
    let f = Fixture::new("driver-link")?;
    let gpu = f.add("0000:01:00.0", "10de", "2860", "nvidia")?;
    fs::remove_file(gpu.join("driver"))?;
    assert!(inventory(&f.0)?["devices"][0]["driver"].is_null());
    fs::create_dir(gpu.join("driver"))?;
    assert!(inventory(&f.0).is_err());
    Ok(())
}
