use crate::gate;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{Error, Read, Result, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use tuf_hardware::recovery::DgpuEnable;

const SESSION: &str = "/run/tuf-recover-dgpu";
const STATE: &str = "/var/lib/tuf-recover-dgpu";

fn require(ok: bool, msg: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(Error::other(msg)) }
}

fn private_dir(dir: &Path, uid: u32) -> Result<()> {
    let meta = dir.symlink_metadata()?;
    require(
        meta.is_dir() && meta.uid() == uid && meta.mode() & 0o777 == 0o700,
        "invalid private recovery directory",
    )
}

fn read_private(path: &Path, uid: u32) -> Result<(fs::Metadata, String)> {
    let before = path.symlink_metadata()?;
    require(
        before.is_file()
            && before.uid() == uid
            && before.mode() & 0o777 == 0o600
            && before.nlink() == 1,
        "invalid recovery permit",
    )?;
    let file = File::open(path)?;
    let meta = file.metadata()?;
    require(
        meta.ino() == before.ino() && meta.dev() == before.dev(),
        "recovery permit changed during open",
    )?;
    let mut contents = String::new();
    file.take(257).read_to_string(&mut contents)?;
    require(contents.len() <= 256, "recovery permit too large")?;
    Ok((meta, contents))
}

fn claim(session: &Path, expected: &str, uid: u32) -> Result<()> {
    let path = session.join("permit");
    let attempted = session.join("claimed");
    let (meta, contents) = read_private(&path, uid)?;
    require(contents == expected, "recovery permit mismatch")?;
    fs::hard_link(&path, &attempted)?;
    let claimed = attempted.symlink_metadata()?;
    require(
        claimed.ino() == meta.ino() && claimed.dev() == meta.dev() && claimed.nlink() == 2,
        "failed to claim recovery permit",
    )?;
    fs::remove_file(path)?;
    require(
        attempted.symlink_metadata()?.nlink() == 1 && fs::read_to_string(attempted)? == expected,
        "recovery permit claim verification failed",
    )
}

fn boot_consent(boot_id_path: &Path) -> Result<String> {
    let raw = fs::read_to_string(boot_id_path)?;
    let boot = raw.trim();
    require(
        !boot.is_empty() && !boot.contains(char::is_whitespace),
        "invalid kernel boot_id",
    )?;
    Ok(format!("{boot} enable-dgpu\n"))
}

fn enable_in(
    sys: &Path,
    cpuinfo: &Path,
    boot_id_path: &Path,
    session: &Path,
    state: &Path,
    uid: u32,
) -> Result<(Value, u8)> {
    private_dir(session, uid)?;
    private_dir(state, uid)?;
    let journal = state.join("unresolved");
    require(
        !journal.try_exists()?,
        "unresolved dgpu return attempt requires review",
    )?;
    let expected = boot_consent(boot_id_path)?;
    let action = DgpuEnable::prepare(sys, cpuinfo)?;
    claim(session, &expected, uid)?;
    let mut record = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(journal)?;
    record.write_all(expected.as_bytes())?;
    record.sync_all()?;
    File::open(state)?.sync_all()?;
    action.verify()?;
    let (report, cleared) = action.execute()?;
    Ok((report, if cleared { 2 } else { 1 }))
}

pub(super) fn enable() -> Result<(Value, u8)> {
    let _lease = gate::exclusive()?;
    enable_in(
        Path::new("/sys"),
        Path::new("/proc/cpuinfo"),
        Path::new("/proc/sys/kernel/random/boot_id"),
        Path::new(SESSION),
        Path::new(STATE),
        0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::{PermissionsExt, symlink},
        path::PathBuf,
    };

    struct Env(PathBuf);

    impl Env {
        fn new(id: &str) -> Result<Self> {
            let root =
                std::env::temp_dir().join(format!("tuf-recover-dgpu-{}-{id}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir(&root)?;
            let sys = root.join("sys");
            for (path, data) in [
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
                let file = sys.join(path);
                fs::create_dir_all(file.parent().unwrap())?;
                fs::write(file, data)?;
            }
            let mirror = sys.join(
                "class/firmware-attributes/asus-armoury/attributes/dgpu_disable/current_value",
            );
            fs::create_dir_all(mirror.parent().unwrap())?;
            fs::hard_link(
                sys.join("devices/platform/asus-nb-wmi/dgpu_disable"),
                mirror,
            )?;
            let driver = sys.join("bus/pci/drivers/amdgpu");
            fs::create_dir_all(&driver)?;
            symlink(&driver, sys.join("bus/pci/devices/0000:66:00.0/driver"))?;
            fs::write(root.join("cpuinfo"), "model name: AMD Ryzen 9 8945H\n")?;
            fs::write(root.join("boot_id"), "boot-a\n")?;
            for dir in ["session", "state"] {
                let p = root.join(dir);
                fs::create_dir(&p)?;
                fs::set_permissions(&p, fs::Permissions::from_mode(0o700))?;
            }
            Ok(Self(root))
        }

        fn write_permit(&self, content: &str, mode: u32) -> Result<()> {
            let p = self.0.join("session/permit");
            fs::write(&p, content)?;
            fs::set_permissions(&p, fs::Permissions::from_mode(mode))
        }

        fn run(&self) -> Result<(Value, u8)> {
            enable_in(
                &self.0.join("sys"),
                &self.0.join("cpuinfo"),
                &self.0.join("boot_id"),
                &self.0.join("session"),
                &self.0.join("state"),
                rustix::process::geteuid().as_raw(),
            )
        }
    }

    impl Drop for Env {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn enforces_boot_bound_consent_and_unresolved_attempt() -> Result<()> {
        let env = Env::new("flow")?;
        assert!(env.run().is_err());

        env.write_permit("boot-other enable-dgpu\n", 0o600)?;
        assert!(env.run().is_err());

        env.write_permit("boot-a enable-dgpu\n", 0o644)?;
        assert!(env.run().is_err());

        env.write_permit("boot-a enable-dgpu\n", 0o600)?;
        let (report, code) = env.run()?;
        assert_eq!(code, 2);
        assert_eq!(report["flag_cleared"], true);
        assert_eq!(report["after"], "incomplete_pci_pair");
        assert!(!env.0.join("session/permit").exists());
        assert_eq!(
            fs::read_to_string(env.0.join("session/claimed"))?,
            "boot-a enable-dgpu\n"
        );
        assert_eq!(
            fs::read_to_string(env.0.join("state/unresolved"))?,
            "boot-a enable-dgpu\n"
        );

        fs::write(
            env.0.join("sys/devices/platform/asus-nb-wmi/dgpu_disable"),
            "1\n",
        )?;
        fs::write(env.0.join("boot_id"), "boot-b\n")?;
        fs::remove_file(env.0.join("session/claimed"))?;
        env.write_permit("boot-b enable-dgpu\n", 0o600)?;
        assert!(env.run().is_err());
        assert_eq!(
            fs::read_to_string(env.0.join("sys/devices/platform/asus-nb-wmi/dgpu_disable"))?.trim(),
            "1"
        );
        Ok(())
    }
}
