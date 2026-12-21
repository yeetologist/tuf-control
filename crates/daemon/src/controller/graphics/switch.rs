use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Error, ErrorKind, Result, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use tuf_core::graphics::{Mode, Switching};
use zbus::blocking::{Connection, Proxy};

const GFX: &str = "org.supergfxctl.Daemon";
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
    if !state.idle() {
        return Vec::new();
    }
    [Mode::Hybrid, Mode::AsusMuxDgpu]
        .into_iter()
        .filter(|&target| state.reported != target && preview_unblocked(previews, target))
        .collect()
}

fn validate_paths(run_dir: &Path, journal_path: &Path) -> Result<()> {
    let dir = run_dir.symlink_metadata()?;
    if !dir.is_dir() || dir.uid() != 0 || dir.mode() & 0o777 != 0o700 {
        return Err(Error::other("invalid /run/tuf-mux directory"));
    }
    if run_dir.join("permit").try_exists()? || run_dir.join("attempted").try_exists()? {
        return Err(Error::other("existing graphics switch permit or attempt"));
    }
    if journal_path.try_exists()? {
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

pub(super) fn execute(
    c: &Connection,
    owner: &str,
    state: &Switching,
    req: Transition,
    previews: Option<&Value>,
    run_dir: &Path,
) -> Result<Value> {
    let journal_path = Path::new(JOURNAL);
    let code = mode_code(req.target)
        .ok_or_else(|| Error::other("controller switching only supports Hybrid and AsusMuxDgpu"))?;
    if mode_code(req.expected_source).is_none() || req.target == req.expected_source {
        return Err(Error::other("invalid graphics switch source or target"));
    }
    if !state.idle()
        || state.reported != req.expected_source
        || state.configured != req.expected_source
    {
        return Err(Error::other(
            "graphics mode changed or pending before switch",
        ));
    }
    if !switchable_targets(true, Some(state), previews, journal_path).contains(&req.target) {
        return Err(Error::other("requested graphics switch is blocked"));
    }
    validate_paths(run_dir, journal_path)?;
    let boot = read_boot_id(Path::new(BOOT_ID))?;
    let permit_path = run_dir.join("permit");
    let mut permit = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&permit_path)?;
    writeln!(permit, "{boot} {owner} {:?}", req.target)?;
    permit.sync_all()?;
    let call_result: std::result::Result<u32, zbus::Error> =
        Proxy::new(c, owner, "/org/supergfxctl/Gfx", GFX).and_then(|p| p.call("SetMode", &(code,)));
    match call_result {
        Ok(1) => Ok(json!({
            "source": req.expected_source,
            "target": req.target,
            "required_action": "Reboot",
            "review_required": true
        })),
        Ok(other) => {
            let _ = fs::remove_file(&permit_path);
            Err(Error::other(format!(
                "unexpected supergfxd SetMode action: {other}"
            )))
        }
        Err(e) => {
            if let Err(rm) = fs::remove_file(&permit_path)
                && rm.kind() != ErrorKind::NotFound
            {
                return Err(Error::other(format!("supergfxd SetMode failed: {e}")));
            }
            Err(Error::other(format!("supergfxd SetMode failed: {e}")))
        }
    }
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
