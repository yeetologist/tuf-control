mod review;
use super::{Controller, GFX, Services, backend, services, sessions};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Error, ErrorKind, Result, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use tuf_core::graphics::{Action, Mode, Switching};
use tuf_hardware::graphics::recovery_firmware;
use zbus::{
    blocking::{Connection, Proxy, fdo::DBusProxy},
    names::BusName,
};

const RUN: &str = "/run/tuf-mux";
pub(super) const JOURNAL: &str = "/var/lib/tuf-mux/unresolved.json";
const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";

#[derive(Clone, Copy)]
pub(super) struct Transition {
    pub(super) target: Mode,
    pub(super) expected_source: Mode,
}

fn mode_code(mode: Mode) -> Option<u32> {
    match mode {
        Mode::Hybrid => Some(0),
        Mode::AsusMuxDgpu => Some(5),
        _ => None,
    }
}

fn preview_unblocked(previews: Option<&Value>, target: Mode) -> bool {
    let Ok(expected) = serde_json::to_value(target) else {
        return false;
    };
    previews
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|p| p["target"] == expected)
        .is_some_and(|p| p["blockers"].as_array().is_some_and(Vec::is_empty))
}

pub(super) fn switchable_targets(
    enabled: bool,
    backend: Option<&Switching>,
    previews: Option<&Value>,
    journal_path: &Path,
) -> Vec<Mode> {
    if !enabled || journal_path.try_exists().unwrap_or(true) {
        return Vec::new();
    }
    let Some(state) = backend else {
        return Vec::new();
    };
    if !state.idle() || mode_code(state.reported).is_none() {
        return Vec::new();
    }
    [Mode::Hybrid, Mode::AsusMuxDgpu]
        .into_iter()
        .filter(|&target| state.reported != target && preview_unblocked(previews, target))
        .collect()
}

fn absent(path: &Path) -> bool {
    path.symlink_metadata()
        .is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

fn private_dir(path: &Path) -> Result<()> {
    let dir = path.symlink_metadata()?;
    if !dir.is_dir() || dir.uid() != 0 || dir.mode() & 0o7777 != 0o700 {
        return Err(Error::other("invalid private MUX directory"));
    }
    Ok(())
}

fn validate_paths(run_dir: &Path, journal_path: &Path) -> Result<()> {
    private_dir(run_dir)?;
    private_dir(
        journal_path
            .parent()
            .ok_or_else(|| Error::other("missing MUX state directory"))?,
    )?;
    if !absent(&run_dir.join("permit")) || !absent(&run_dir.join("attempted")) {
        return Err(Error::other("existing graphics switch permit or attempt"));
    }
    if !absent(journal_path) {
        return Err(Error::other(
            "unresolved graphics switch attempt requires review",
        ));
    }
    Ok(())
}

fn read_boot_id(path: &Path) -> Result<String> {
    let raw = fs::read_to_string(path)?;
    let boot = raw.trim();
    if boot.is_empty() || boot.contains(char::is_whitespace) {
        return Err(Error::other("invalid kernel boot_id"));
    }
    Ok(boot.to_owned())
}

fn pinned(c: &Connection, owner: &str, units: &Services, expected: &Path) -> bool {
    let Some(service) = units.identities.get("supergfxd.service") else {
        return false;
    };
    let Ok(bus) = DBusProxy::new(c) else {
        return false;
    };
    let Ok(unique) = BusName::try_from(owner) else {
        return false;
    };
    let pid = service.main_pid;
    pid >= 2
        && !units.job_pending
        && crate::asusd_owner(&bus) == Some(false)
        && bus.get_connection_unix_process_id(unique).ok() == Some(pid)
        && fs::read_link(format!("/proc/{pid}/exe")).as_deref().ok() == Some(expected)
}

impl Controller {
    pub(in crate::controller) fn gpu_clear(&self) -> Result<()> {
        self.switch_clear()?;
        Self::mux_clear()
    }
    pub(in crate::controller) fn gpu_recovery_clear() -> Result<()> {
        Self::pci_clear()?;
        Self::mux_clear()
    }
    fn mux_clear() -> Result<()> {
        if !absent(Path::new(JOURNAL))
            || !absent(Path::new(RUN).join("permit").as_path())
            || !absent(Path::new(RUN).join("attempted").as_path())
        {
            return Err(Error::other("unresolved MUX request"));
        }
        Ok(())
    }
    fn pci_clear() -> Result<()> {
        for path in [
            "/var/lib/tuf-recover-dgpu/unresolved",
            "/var/lib/tuf-recover-pair/pair.intent",
            "/var/lib/tuf-recover-pair/firmware.intent",
            "/var/lib/tuf-recover-pair/eco.intent",
        ] {
            if !absent(Path::new(path)) {
                return Err(Error::other("unreviewed PCI or firmware recovery"));
            }
        }
        Ok(())
    }
    fn switch_clear(&self) -> Result<()> {
        Self::pci_clear()?;
        self.paths.benchmark_clear()?;
        self.paths.legacy_clear()?;
        self.check_trial()?;
        if self.paths.cpu_blocks_cooling()?
            || crate::charge::Record::load(&self.paths.journal)?
                .is_some_and(|r| r.active().is_some() || r.pending() || r.drift().is_some())
        {
            return Err(Error::other("active or unresolved hardware transaction"));
        }
        Ok(())
    }

    pub(super) fn mux_ready(
        &self,
        c: Option<&Connection>,
        observed: Option<&(String, Switching)>,
        units: Option<&Services>,
    ) -> bool {
        let (Some(c), Some((owner, state)), Some(units), Some(expected)) =
            (c, observed, units, self.paths.graphics_switch.as_deref())
        else {
            return false;
        };
        self.mode == "managed"
            && self.switch_clear().is_ok()
            && validate_paths(Path::new(RUN), Path::new(JOURNAL)).is_ok()
            && pinned(c, owner, units, expected)
            && tuf_hardware::discovery::supported(&self.paths.sys, &self.paths.cpuinfo)
            && recovery_firmware(&self.paths.sys)
                .iter()
                .all(|v| v.blocker(state.reported).is_none())
    }

    pub(super) fn stage_switch(
        &self,
        c: Option<&Connection>,
        observed: Option<&(String, Switching)>,
        units: Option<&Services>,
        req: Transition,
        tracker: &mut tuf_core::graphics::Tracker,
        v: &mut Value,
    ) -> Result<()> {
        let (Some(c), Some((owner, state)), Some(units), Some(expected)) =
            (c, observed, units, self.paths.graphics_switch.as_deref())
        else {
            return Err(Error::other("missing switch evidence"));
        };
        let code = mode_code(req.target).ok_or_else(|| Error::other("unsupported MUX target"))?;
        if v["can_switch"] != true
            || state.reported != req.expected_source
            || !switchable_targets(true, Some(state), v.get("previews"), Path::new(JOURNAL))
                .contains(&req.target)
        {
            return Err(Error::other("graphics switch blocked or stale"));
        }
        let check = || {
            if backend(c).as_ref() != observed
                || sessions(c) != Some(0)
                || services(c, true).as_ref() != Some(units)
                || !self.mux_ready(Some(c), observed, Some(units))
            {
                return Err(Error::other("graphics switch evidence changed"));
            }
            self.switch_clear()
        };
        let proxy =
            Proxy::new(c, owner.as_str(), "/org/supergfxctl/Gfx", GFX).map_err(Error::other)?;
        let boot = read_boot_id(Path::new(BOOT_ID))?;
        check()?;
        let uncertain = || {
            Error::other(
                "MUX staging unverified; review firmware, permit and journal before any further action",
            )
        };
        let claimed = request(&proxy, code, owner, req, &boot).map_err(|_| uncertain())?;
        let refreshed = backend(c);
        v["last_transition"] =
            json!(tracker.observe(refreshed.as_ref().map(|(o, s)| (o.as_str(), s))));
        let (new_owner, new_state) = refreshed.as_ref().ok_or_else(uncertain)?;
        let firmware = recovery_firmware(&self.paths.sys);
        let observed = req.readback(new_state, firmware).ok_or_else(uncertain)?;
        if new_owner != owner
            || !claimed
            || sessions(c) != Some(0)
            || services(c, true).as_ref() != Some(units)
            || !pinned(c, owner, units, expected)
            || self.switch_clear().is_err()
        {
            return Err(uncertain());
        }
        v["supergfxd"] = json!(new_state);
        v["asus_graphics"] = json!(firmware[0]);
        v["previews"] = json!(new_state.previews(
            Some(0),
            &units.states,
            Some(false),
            firmware[0],
            &v["devices"]
        ));
        v["switchable_targets"] = json!([]);
        for key in ["can_switch", "can_probe", "can_read_curve", "can_audit"] {
            v[key] = json!(false);
        }
        v["switched"] = json!({
            "source": req.expected_source,
            "target": req.target,
            "required_action": "Reboot",
            "review_required": true,
            "write_acknowledged": true,
            "reboot_required": true,
            "target_readback": observed == req.target,
        });
        Ok(())
    }
}

impl Transition {
    fn readback(
        self,
        state: &Switching,
        firmware: [tuf_core::graphics::AsusGraphics; 2],
    ) -> Option<Mode> {
        if state.reported != self.expected_source
            || state.configured != self.expected_source
            || state.pending != Some(self.target)
            || state.required != Action::Reboot
        {
            return None;
        }
        [self.expected_source, self.target]
            .into_iter()
            .find(|&mode| firmware.iter().all(|v| v.blocker(mode).is_none()))
    }
}

fn journal_matches(path: &Path, req: Transition, boot: &str) -> bool {
    let Ok(meta) = path.symlink_metadata() else {
        return false;
    };
    if !meta.is_file()
        || meta.uid() != 0
        || meta.mode() & 0o7777 != 0o600
        || meta.nlink() != 1
        || meta.len() > 1024
    {
        return false;
    }
    let Some(tuf_protocol::curve::UniqueValue(value)) = fs::read(path)
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
    else {
        return false;
    };
    value
        == json!({"boot":boot,"stage":"attempted","source":req.expected_source,"target":req.target})
}

fn request(proxy: &Proxy<'_>, code: u32, owner: &str, req: Transition, boot: &str) -> Result<bool> {
    let run = Path::new(RUN);
    let path = run.join("permit");
    let mut permit = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    let identity = permit.metadata()?;
    let consent = format!("{boot} {owner} {:?}\n", req.target);
    let result = permit
        .write_all(consent.as_bytes())
        .and_then(|()| permit.sync_all())
        .and_then(|()| {
            proxy
                .call::<_, _, u32>("SetMode", &(code,))
                .map_err(Error::other)
        });
    let same = |m: &fs::Metadata| m.dev() == identity.dev() && m.ino() == identity.ino();
    if path.symlink_metadata().as_ref().is_ok_and(same) {
        fs::remove_file(path)?;
        return Ok(false);
    }
    let attempted = run.join("attempted");
    let claimed = attempted.symlink_metadata()?;
    Ok(result? == 1
        && absent(&path)
        && same(&claimed)
        && claimed.nlink() == 1
        && fs::read_to_string(attempted)? == consent
        && journal_matches(Path::new(JOURNAL), req, boot))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tuf_core::graphics::{Action, BackendVendor, Hotplug};

    fn idle(reported: Mode) -> Switching {
        Switching {
            vendor: Some(BackendVendor::Nvidia),
            reported,
            configured: reported,
            supported: vec![Mode::Hybrid, Mode::AsusMuxDgpu],
            pending: None,
            required: Action::Nothing,
            always_reboot: false,
            no_logind: false,
            hotplug_type: Hotplug::None,
        }
    }

    #[test]
    fn reboot_acknowledgement_needs_pending_target_and_both_firmware_views() {
        let mut state = idle(Mode::Hybrid);
        let req = Transition {
            expected_source: Mode::Hybrid,
            target: Mode::AsusMuxDgpu,
        };
        let target = tuf_core::graphics::AsusGraphics {
            mux_optimus: Some(false),
            dgpu_disabled: Some(false),
        };
        let source = tuf_core::graphics::AsusGraphics {
            mux_optimus: Some(true),
            ..target
        };
        assert_eq!(req.readback(&state, [source; 2]), None);
        assert_eq!(req.readback(&state, [target; 2]), None);
        state.pending = Some(req.target);
        assert_eq!(req.readback(&state, [target; 2]), None);
        state.required = Action::Reboot;
        assert_eq!(req.readback(&state, [target, source]), None);
        assert_eq!(req.readback(&state, [target; 2]), Some(req.target));
    }

    #[test]
    fn deferred_mux_readback_requires_pending_reboot_in_both_directions() {
        for (expected_source, target) in [
            (Mode::Hybrid, Mode::AsusMuxDgpu),
            (Mode::AsusMuxDgpu, Mode::Hybrid),
        ] {
            let req = Transition {
                target,
                expected_source,
            };
            let mut state = idle(expected_source);
            let source = tuf_core::graphics::AsusGraphics {
                mux_optimus: Some(expected_source == Mode::Hybrid),
                dgpu_disabled: Some(false),
            };
            state.pending = Some(target);
            assert_eq!(req.readback(&state, [source; 2]), None);
            state.required = Action::Reboot;
            assert_eq!(req.readback(&state, [source; 2]), Some(expected_source));
            for invalid in [Some(true), None] {
                let bad = tuf_core::graphics::AsusGraphics {
                    dgpu_disabled: invalid,
                    ..source
                };
                assert_eq!(req.readback(&state, [bad; 2]), None);
            }
            state.pending = Some(expected_source);
            assert_eq!(req.readback(&state, [source; 2]), None);
        }
    }

    #[test]
    fn switchable_targets_enforces_opt_in_journal_blockers_and_mode_set() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("tuf-switch-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir)?;
        let journal = dir.join("unresolved.json");
        let state = idle(Mode::AsusMuxDgpu);
        let previews = json!([
            {"target": "Hybrid", "action": "Reboot", "blockers": [], "warnings": []},
            {"target": "Integrated", "action": "Logout", "blockers": [], "warnings": []}
        ]);

        assert_eq!(
            switchable_targets(false, Some(&state), Some(&previews), &journal),
            Vec::<Mode>::new()
        );
        assert_eq!(
            switchable_targets(true, Some(&state), Some(&previews), &journal),
            vec![Mode::Hybrid]
        );

        let blocked = json!([
            {"target": "Hybrid", "action": "Reboot", "blockers": ["active writer"], "warnings": []}
        ]);
        assert_eq!(
            switchable_targets(true, Some(&state), Some(&blocked), &journal),
            Vec::<Mode>::new()
        );

        fs::write(&journal, "{}")?;
        assert_eq!(
            switchable_targets(true, Some(&state), Some(&previews), &journal),
            Vec::<Mode>::new()
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
