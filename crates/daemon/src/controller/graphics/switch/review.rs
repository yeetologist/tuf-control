use super::{
    BOOT_ID, Controller, JOURNAL, Mode, RUN, Transition, absent, backend, journal_matches, pinned,
    preview_unblocked, private_dir, read_boot_id, recovery_firmware, services, sessions,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Error, Result},
    path::Path,
    time::Duration,
};
use zbus::blocking::connection::Builder;

fn boot_id(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn reviewed(origin: &str, target: Mode) -> Result<Transition> {
    if !boot_id(origin) || read_boot_id(Path::new(BOOT_ID))? == origin {
        return Err(Error::other(
            "expected the originating boot ID after reboot",
        ));
    }
    let expected_source = match target {
        Mode::Hybrid => Mode::AsusMuxDgpu,
        Mode::AsusMuxDgpu => Mode::Hybrid,
        _ => return Err(Error::other("unsupported MUX review")),
    };
    Ok(Transition {
        target,
        expected_source,
    })
}

impl Controller {
    pub(crate) fn review_mux(&self, origin: &str, target: Mode) -> Result<Value> {
        let req = reviewed(origin, target)?;
        let expected = self
            .paths
            .graphics_switch
            .as_deref()
            .filter(|_| self.mode == "managed")
            .ok_or_else(|| Error::other("Managed MUX review disabled"))?;
        let _lease = self.paths.lock()?;
        let _tracker = self
            .graphics_lock
            .try_lock()
            .map_err(|_| Error::other("graphics observation busy"))?;
        let run = Path::new(RUN);
        let journal = Path::new(JOURNAL);
        let dir = journal
            .parent()
            .ok_or_else(|| Error::other("missing MUX state directory"))?;
        let archive = dir.join(format!("reviewed-{origin}.json"));
        let bus = Builder::system()
            .and_then(|b| b.method_timeout(Duration::from_millis(500)).build())
            .map_err(Error::other)?;
        let blocked = || {
            Error::other("MUX attempt, backend or physical return not confirmed; retain journal")
        };
        let (owner, state) = backend(&bus).ok_or_else(blocked)?;
        let units = services(&bus, true).ok_or_else(blocked)?;
        if !state.idle()
            || state.reported != target
            || !tuf_hardware::discovery::supported(&self.paths.sys, &self.paths.cpuinfo)
        {
            return Err(blocked());
        }
        for _ in 0..2 {
            private_dir(run)?;
            private_dir(dir)?;
            self.switch_clear()?;
            let inventory = self.graphics_inventory()?;
            let firmware = recovery_firmware(&self.paths.sys);
            let previews = state.previews(
                Some(0),
                &units.states,
                Some(units.job_pending),
                firmware[0],
                &inventory["devices"],
            );
            if !absent(&run.join("permit"))
                || !absent(&run.join("attempted"))
                || !absent(&archive)
                || !tuf_core::graphics::recovery::mux_returned(target, &inventory)
                || !firmware.iter().all(|v| v.blocker(target).is_none())
                || !preview_unblocked(Some(&json!(previews)), req.expected_source)
                || !pinned(&bus, &owner, &units, expected)
                || sessions(&bus) != Some(0)
                || services(&bus, true).as_ref() != Some(&units)
                || backend(&bus).is_none_or(|(o, s)| o != owner || s != state)
                || !journal_matches(journal, req, origin)
            {
                return Err(blocked());
            }
        }
        let directory = File::open(dir)?;
        fs::hard_link(journal, archive)?;
        directory.sync_all()?;
        fs::remove_file(journal)?;
        directory.sync_all()?;
        Ok(json!({
            "archived": true,
            "source": req.expected_source,
            "target": target,
            "hardware_write": false,
            "observed_after_reboot": true,
        }))
    }
}
