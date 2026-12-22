mod transaction;
use super::{Paths, boot_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, Result},
    path::PathBuf,
    thread,
    time::Duration,
};
use transaction::Backend;
use tuf_core::{
    cooling::State,
    cpu::{Frequency, Limits, Policy, Preview, Snapshot},
    policy::{PolicyStore, PowerSource},
};
use tuf_hardware::{
    cooling,
    cpu::{self, Ryzen},
    discovery,
};
use tuf_protocol::Request;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Pending,
    DisablingBoost,
    ClearingCo,
    Preferences,
    Limits,
    Boost,
    Undervolt,
    Applied,
    Restored,
    Recovering,
    Reduced,
    Incomplete,
    DemandReduced,
    ReducedWithSnapshot,
    Drifted,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    boot: String,
    source: PowerSource,
    cooling: State,
    before: Snapshot,
    target: Snapshot,
    workload: Option<(String, u64)>,
    co_steps: i8,
    stage: Stage,
    failure: Option<String>,
    recovery_error: Option<String>,
    co_locked: bool,
}
impl Journal {
    fn save(&mut self, paths: &Paths, stage: Stage) -> Result<()> {
        self.stage = stage;
        crate::write(
            paths
                .cpu_file()
                .to_str()
                .ok_or_else(|| Error::other("invalid CPU journal path"))?,
            &serde_json::to_vec(self)?,
        )
    }
    fn drift(&mut self, paths: &Paths, reason: &str) -> Result<()> {
        self.failure = Some(reason.to_owned());
        self.co_locked = true;
        self.save(paths, Stage::Drifted)
    }
    fn tracked(&self) -> bool {
        matches!(self.stage, Stage::Applied | Stage::ReducedWithSnapshot)
    }
    fn expected_frequency(&self) -> Frequency {
        if self.stage == Stage::ReducedWithSnapshot {
            self.target.frequency.with_boost(false)
        } else {
            self.target.frequency.clone()
        }
    }
    fn can_retain(&self) -> bool {
        self.stage == Stage::Applied
            && self.co_steps == 0
            && self.failure.is_none()
            && self.recovery_error.is_none()
            && self.workload.is_some()
    }
    fn blocks(&self, boot: &str) -> bool {
        match self.stage {
            Stage::DemandReduced | Stage::Restored => false,
            Stage::Applied => self.boot == boot || self.co_steps < 0,
            _ => true,
        }
    }
    fn restore_allowed(
        &self,
        boot: &str,
        source: PowerSource,
        cooling: State,
        current: &Frequency,
    ) -> bool {
        self.tracked()
            && self.boot == boot
            && self.source == source
            && self.cooling == cooling
            && self.expected_frequency() == *current
            && self.before.limits.restorable()
            && self.before.frequency.compatible()
    }
}

struct Machine<'a> {
    paths: &'a Paths,
    ryzen: Ryzen<'a>,
    cooling: State,
    source: PowerSource,
}
impl Backend for Machine<'_> {
    fn guard(&self) -> Result<()> {
        let (state, source) = self.paths.cpu_environment()?;
        if state != self.cooling || source != self.source {
            return Err(Error::other("supply, platform or cooling changed"));
        }
        Ok(())
    }
    fn frequency(&self) -> Result<Frequency> {
        cpu::frequency(&self.paths.sys)
    }
    fn boost(&self, on: bool) -> Result<()> {
        cpu::boost(&self.paths.sys, on)
    }
    fn epp(&self, id: usize, from: &Policy, to: &str) -> Result<()> {
        cpu::set_epp(&self.paths.sys, id, from, to)
    }
    fn co(&self, steps: i8) -> Result<()> {
        self.ryzen.co(steps)
    }
    fn limits(&self) -> Result<Limits> {
        self.ryzen.limits()
    }
    fn set_limits(&self, limits: Limits) -> Result<()> {
        self.ryzen.set_limits(limits)
    }
    fn wait(&self, ms: u64) {
        thread::sleep(Duration::from_millis(ms));
    }
}

impl Paths {
    fn cpu_file(&self) -> PathBuf {
        self.journal.with_file_name("cpu.json")
    }
    fn cpu_record(&self) -> Result<Option<Journal>> {
        let file = self.cpu_file();
        if !file.try_exists()? {
            return Ok(None);
        }
        let j: Journal = serde_json::from_slice(&fs::read(file)?)?;
        if j.boot.is_empty()
            || j.source != PowerSource::Ac
            || (j.stage == Stage::Applied && (j.workload.is_none() || j.failure.is_some()))
            || (j.stage == Stage::DemandReduced && !j.co_locked)
            || (j.stage == Stage::ReducedWithSnapshot
                && (!j.co_locked
                    || j.co_steps != 0
                    || j.workload.is_none()
                    || j.failure.is_some()
                    || j.recovery_error.is_some()))
            || j.before.frequency.policies.len() != 16
            || j.target.frequency.policies.len() != 16
            || j.before
                .frequency
                .policies
                .iter()
                .zip(&j.target.frequency.policies)
                .any(|(b, t)| b.available != t.available)
            || !j.before.limits.restorable()
            || !j.target.limits.restorable()
            || !(-30..=0).contains(&j.co_steps)
            || j.co_steps % 5 != 0
            || !j.before.frequency.compatible()
            || !j.target.frequency.compatible()
        {
            return Err(Error::other("invalid CPU recovery record"));
        }
        Ok(Some(j))
    }
    pub(super) fn check_cpu_drift(&self) -> Result<()> {
        if self.ryzen.is_none() {
            return Ok(());
        }
        let Some(mut j) = self.cpu_record()? else {
            return Ok(());
        };
        if !j.tracked() || j.boot != boot_id(&self.boot)? {
            return Ok(());
        }
        if self.cpu_environment().ok() != Some((j.cooling, j.source))
            || cpu::frequency(&self.sys).as_ref().ok() != Some(&j.expected_frequency())
        {
            let _lock = self.lock()?;
            j.drift(
                self,
                "CPU context or frequency policy changed; snapshot replay suspended",
            )?;
        }
        Ok(())
    }
    fn ryzen(&self) -> Result<Ryzen<'_>> {
        let program = self
            .ryzen
            .as_deref()
            .ok_or_else(|| Error::other("managed CPU backend not enabled"))?;
        self.isolated()?;
        if !discovery::supported(&self.sys, &self.cpuinfo)
            || fs::read_to_string(self.sys.join("class/dmi/id/board_name"))?.trim() != "FA507UI"
        {
            return Err(Error::other("unsupported CPU or board"));
        }
        Ok(Ryzen {
            program,
            sys: &self.sys,
        })
    }
    pub(super) fn cpu_environment(&self) -> Result<(State, PowerSource)> {
        self.ryzen()?.preflight()?;
        for file in ["interrupted", "undervolted"] {
            if self.legacy.join(file).try_exists()? {
                return Err(Error::other(
                    "legacy interruption or undervolt marker present",
                ));
            }
        }
        let (cooling, source) = self.verified_cooling()?;
        if cooling::rpm(&self.sys)
            .iter()
            .any(|rpm| rpm.is_none_or(|n| n == 0))
        {
            return Err(Error::other(
                "both fan tachometers must report rotation before CPU tuning",
            ));
        }
        if source != PowerSource::Ac {
            return Err(Error::other(
                "CPU transactions require unambiguous conventional AC",
            ));
        }
        Ok((cooling, source))
    }
    pub(super) fn cpu_blocks_cooling(&self) -> Result<bool> {
        if !self.cpu_file().try_exists()? {
            return Ok(false);
        }
        let boot = boot_id(&self.boot)?;
        Ok(self.cpu_record()?.is_some_and(|j| j.blocks(&boot)))
    }
    fn preview(
        store: &PolicyStore,
        id: &str,
        state: State,
        source: PowerSource,
        freq: &Frequency,
    ) -> Option<Preview> {
        let resolved = store
            .resolve_workload(id, store.workloads.get(id)?, source, false)
            .ok()?;
        Preview::resolve(&resolved, state, freq)
    }
    pub(super) fn cpu_access(
        &self,
        managed: bool,
        work: &tuf_core::policy::ResolvedWorkload,
    ) -> tuf_core::policy::Access {
        use tuf_core::policy::Access;
        if !managed || self.ryzen.is_none() {
            return Access::Unmanaged;
        }
        if self.isolated().is_err() {
            return Access::Shared;
        }
        let available = || {
            let (state, source) = self.cpu_environment().ok()?;
            let boot = boot_id(&self.boot).ok()?;
            let last = self.cpu_record().ok()?;
            let preview = Preview::resolve(work, state, &cpu::frequency(&self.sys).ok()?)?;
            if source != preview.source
                || last.is_some_and(|j| {
                    j.blocks(&boot) || (j.co_locked && preview.settings.curve_optimizer_steps < 0)
                })
            {
                return None;
            }
            Some(())
        };
        if available().is_some() {
            Access::Owned
        } else {
            Access::Unavailable
        }
    }
    fn cpu_options(&self, info: &mut Value, frequency: &Frequency) -> Result<()> {
        let boot = boot_id(&self.boot)?;
        let last = self.cpu_record()?;
        info["journal"] = json!(last);
        info["co_locked"] = json!(
            last.as_ref()
                .is_some_and(|j| j.co_locked || j.blocks(&boot))
        );
        self.ryzen()?.preflight()?;
        info["can_probe"] = json!(true);
        info["can_reduce"] = json!(last.as_ref().is_some_and(|j| j.blocks(&boot)));
        let (cooling, source) = self.cpu_environment()?;
        if let Some(j) = &last
            && j.blocks(&boot)
        {
            if j.restore_allowed(&boot, source, cooling, frequency) {
                info["restore"] = json!(j.before);
                info["can_retain_snapshot"] = json!(j.can_retain());
                return Ok(());
            }
            return Err(Error::other(
                "CPU session interrupted, expired or drifted; manual recovery required",
            ));
        }
        if !frequency.compatible() {
            return Err(Error::other(
                "requires powersave with static EPP and consistent boost on every policy",
            ));
        }
        let (store, _) = self.load_policy()?;
        let locked = last.is_some_and(|j| j.co_locked);
        info["co_locked"] = json!(locked || !store.permissions.allow_undervolt);
        info["source"] = json!(source);
        info["cooling"] = json!(cooling);
        info["revision"] = json!(store.revision);
        let mut previews = json!({});
        for id in store.workloads.keys() {
            if let Some(p) = Self::preview(&store, id, cooling, source, frequency)
                && (!locked || p.settings.curve_optimizer_steps == 0)
            {
                previews[id] = json!(p.settings);
            }
        }
        info["previews"] = previews;
        Ok(())
    }
    pub(super) fn cpu_status(&self, managed: bool) -> Value {
        let mut info = json!({
            "can_probe":false,"can_reduce":false,"co_readback":null,
            "automatic_restore":false,"backend_enabled":managed && self.ryzen.is_some()
        });
        let result = cpu::frequency(&self.sys).and_then(|frequency| {
            info["frequency"] = json!(frequency);
            if managed && self.ryzen.is_some() {
                self.cpu_options(&mut info, &frequency)?;
            }
            Ok(())
        });
        if let Err(e) = result {
            info["error"] = json!(e.to_string());
        }
        info
    }
    fn observe_limits(&self, ryzen: &Ryzen<'_>, last: Option<&Journal>) -> Result<(Limits, bool)> {
        let limits = ryzen.limits()?;
        if let Some(j) = last
            && j.tracked()
            && j.boot == boot_id(&self.boot)?
            && limits != j.target.limits
        {
            j.clone()
                .drift(self, "CPU limits drifted; snapshot replay suspended")?;
            return Ok((limits, true));
        }
        Ok((limits, false))
    }
    fn cpu_plan(
        &self,
        request: &Request,
        hw: &Machine<'_>,
        last: Option<&Journal>,
    ) -> Result<Journal> {
        let boot = boot_id(&self.boot)?;
        let frequency = hw.frequency()?;
        if !frequency.compatible() {
            return Err(Error::other("unsupported CPU policy or mixed boost"));
        }
        let (target, co_steps, workload) = match request {
            Request::CpuApply {
                preview,
                confirm_co,
            } => {
                if last.is_some_and(|j| j.blocks(&boot)) {
                    return Err(Error::other("restore or reduce current CPU session first"));
                }
                let (store, _) = self.load_policy()?;
                let fresh = Self::preview(&store, &preview.id, hw.cooling, hw.source, &frequency);
                if fresh.as_ref() != Some(preview) {
                    return Err(Error::other("stale or ineligible CPU preview"));
                }
                let cpu = preview.settings;
                if cpu.curve_optimizer_steps < 0
                    && (!*confirm_co
                        || !store.permissions.allow_undervolt
                        || last.is_some_and(|j| j.co_locked))
                {
                    return Err(Error::other(
                        "negative CO needs separate authorization and confirmation",
                    ));
                }
                let next = frequency
                    .target(cpu)
                    .ok_or_else(|| Error::other("unsupported CPU policy"))?;
                (
                    Snapshot {
                        frequency: next,
                        limits: cpu.into(),
                    },
                    cpu.curve_optimizer_steps,
                    Some((preview.id.clone(), store.revision)),
                )
            }
            Request::CpuRestore { expected } | Request::CpuRestoreReduced { expected } => {
                let j = last
                    .filter(|j| j.restore_allowed(&boot, hw.source, hw.cooling, &frequency))
                    .ok_or_else(|| Error::other("no eligible same-boot CPU snapshot"))?;
                if &j.before != expected
                    || (j.stage == Stage::ReducedWithSnapshot)
                        != matches!(request, Request::CpuRestoreReduced { .. })
                {
                    return Err(Error::other("stale CPU restore preview"));
                }
                (j.before.clone(), 0, None)
            }
            _ => return Err(Error::other("invalid CPU request")),
        };
        let (limits, drifted) = self.observe_limits(&hw.ryzen, last)?;
        if drifted {
            return Err(Error::other("CPU limits drifted; refusing snapshot replay"));
        }
        let before = Snapshot { frequency, limits };
        hw.guard()?;
        if !before.limits.restorable() || hw.frequency()? != before.frequency {
            return Err(Error::other("unrecoverable or changing CPU state"));
        }
        Ok(Journal {
            boot,
            source: hw.source,
            cooling: hw.cooling,
            before,
            target,
            co_steps,
            workload,
            stage: Stage::Pending,
            failure: None,
            recovery_error: None,
            co_locked: last.is_some_and(|j| j.co_locked),
        })
    }
    fn cpu_reduce(
        &self,
        mut last: Journal,
        ryzen: Ryzen<'_>,
        retain: Option<&Snapshot>,
    ) -> Result<Value> {
        let hw = Machine {
            paths: self,
            ryzen,
            cooling: last.cooling,
            source: last.source,
        };
        if let Some(expected) = retain {
            if !last.can_retain()
                || expected != &last.before
                || !last.restore_allowed(
                    &boot_id(&self.boot)?,
                    last.source,
                    last.cooling,
                    &hw.frequency()?,
                )
            {
                return Err(Error::other(
                    "no eligible clean zero-CO snapshot; use ordinary reduction for recovery",
                ));
            }
            hw.guard()?;
            if self.observe_limits(&hw.ryzen, Some(&last))?.1 {
                return Err(Error::other(
                    "CPU limits drifted; snapshot retention refused",
                ));
            }
            transaction::verify(&hw, &last.target.frequency)?;
        }
        last.co_locked = true;
        last.save(self, Stage::Recovering)?;
        if let Err(e) = transaction::reduce(&hw) {
            last.recovery_error = Some(e.to_string());
            last.save(self, Stage::Incomplete)?;
            return Err(e);
        }
        let stage = if retain.is_some() {
            if let Err(e) = transaction::verify_reduction(&hw, &last.target) {
                last.drift(self, &e.to_string())?;
                return Err(Error::other(format!(
                    "demand reduced but snapshot unavailable: {e}"
                )));
            }
            Stage::ReducedWithSnapshot
        } else {
            Stage::DemandReduced
        };
        last.save(self, stage)?;
        Ok(
            json!({"stage":stage,"boost":false,"co_acknowledged":0,"co_readback":null,
            "limits_restored":false,"recovery_incomplete":true,"co_locked":true,
            "snapshot_retained":retain.is_some()}),
        )
    }
    pub(super) fn cpu_change(&self, request: &Request) -> Result<Value> {
        let _lock = self.lock()?;
        let ryzen = self.ryzen()?;
        let last = self.cpu_record()?;
        if matches!(request, Request::CpuProbe) {
            let (limits, drifted) = self.observe_limits(&ryzen, last.as_ref())?;
            return Ok(
                json!({"observed_limits":limits,"drift_detected":drifted,"co_readback":null}),
            );
        }
        if matches!(request, Request::CpuReduce | Request::CpuReduceKeep { .. }) {
            let boot = boot_id(&self.boot)?;
            if !last.as_ref().is_some_and(|j| j.blocks(&boot)) {
                return Err(Error::other("no unresolved CPU session"));
            }
            return self.cpu_reduce(
                last.ok_or_else(|| Error::other("no CPU session to recover"))?,
                ryzen,
                match request {
                    Request::CpuReduceKeep { expected } => Some(expected),
                    _ => None,
                },
            );
        }
        let (cooling, source) = self.cpu_environment()?;
        let hw = Machine {
            paths: self,
            ryzen,
            cooling,
            source,
        };
        (self.check_writers)()?;
        let mut j = self.cpu_plan(request, &hw, last.as_ref())?;
        (self.check_writers)()?;
        hw.guard()?;
        j.save(self, Stage::Pending)?;
        let plan = j.clone();
        let stage = if matches!(
            request,
            Request::CpuRestore { .. } | Request::CpuRestoreReduced { .. }
        ) {
            Stage::Restored
        } else {
            Stage::Applied
        };
        let result = transaction::execute(&hw, &plan, |step| j.save(self, step))
            .and_then(|()| j.save(self, stage));
        if let Err(e) = result {
            j.failure = Some(e.to_string());
            j.co_locked = true;
            let _ = j.save(self, Stage::Recovering);
            let recovery = self.ryzen().and_then(|_| transaction::fallback(&hw, &j));
            let stage = if let Err(reason) = recovery {
                j.recovery_error = Some(reason.to_string());
                Stage::Incomplete
            } else {
                Stage::Reduced
            };
            j.save(self, stage)?;
            return Err(Error::other(format!(
                "CPU request failed: {e}; recovery {stage:?}: {:?}",
                j.recovery_error
            )));
        }
        Ok(
            json!({"stage":stage,"verified":j.target,"co_acknowledged":j.co_steps,"co_readback":null,"workload_applied":false}),
        )
    }
}

#[cfg(test)]
mod tests;
