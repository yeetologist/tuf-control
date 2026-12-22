use super::*;
use std::cell::{Cell, RefCell};
use tuf_core::{
    cooling::FanState,
    policy::{CpuSettings, PlatformProfile},
};

struct Fake {
    frequency: RefCell<Frequency>,
    limits: Cell<Limits>,
    old: Limits,
    trace: RefCell<Vec<String>>,
    delay: Cell<usize>,
    failure: Cell<Option<&'static str>>,
    context: Cell<bool>,
}
fn setup() -> (Fake, Journal) {
    let policies = ["power", "balance_performance"]
        .into_iter()
        .map(|epp| Policy {
            driver: "amd-pstate-epp".into(),
            governor: "powersave".into(),
            epp: epp.to_owned(),
            available: vec![
                "power".into(),
                "balance_power".into(),
                "balance_performance".into(),
            ],
            boost: true,
        })
        .collect();
    let before = Snapshot {
        frequency: Frequency {
            boost: true,
            policies,
        },
        limits: Limits {
            stapm_w: 65,
            slow_ppt_w: 70,
            fast_ppt_w: 80,
            tctl_c: 93,
        },
    };
    let cpu = CpuSettings {
        boost: true,
        curve_optimizer_steps: -5,
        ..CpuSettings::default()
    };
    let target = Snapshot {
        frequency: before.frequency.target(cpu).unwrap(),
        limits: cpu.into(),
    };
    let hw = Fake {
        frequency: RefCell::new(before.frequency.clone()),
        limits: Cell::new(before.limits),
        old: before.limits,
        trace: RefCell::default(),
        delay: Cell::new(0),
        failure: Cell::new(None),
        context: Cell::new(true),
    };
    let fan = FanState {
        enabled: false,
        temp_c: [0; 8],
        pwm: [0; 8],
    };
    let j = Journal {
        boot: "same".into(),
        source: PowerSource::Ac,
        cooling: State {
            profile: PlatformProfile::Balanced,
            cpu: fan,
            gpu: fan,
        },
        before,
        target,
        workload: Some(("compile".into(), 1)),
        co_steps: -5,
        stage: Stage::Pending,
        failure: None,
        recovery_error: None,
        co_locked: false,
    };
    (hw, j)
}
impl Fake {
    fn event(&self, name: &str) -> Result<()> {
        self.trace.borrow_mut().push(name.to_owned());
        if self.failure.get() == Some(name) {
            self.failure.set(None);
            return Err(Error::other(name.to_owned()));
        }
        Ok(())
    }
}
impl Backend for Fake {
    fn guard(&self) -> Result<()> {
        if !self.context.get() {
            return Err(Error::other("supply or profile changed"));
        }
        Ok(())
    }
    fn frequency(&self) -> Result<Frequency> {
        Ok(self.frequency.borrow().clone())
    }
    fn boost(&self, on: bool) -> Result<()> {
        self.event(if on { "boost-on" } else { "boost-off" })?;
        let next = self.frequency()?.with_boost(on);
        self.frequency.replace(next);
        if on && self.failure.get() == Some("post-boost") {
            self.limits.set(self.old);
        }
        Ok(())
    }
    fn epp(&self, id: usize, _: &Policy, to: &str) -> Result<()> {
        self.event(&format!("epp-{id}"))?;
        to.clone_into(
            &mut self
                .frequency
                .borrow_mut()
                .policies
                .get_mut(id)
                .unwrap()
                .epp,
        );
        Ok(())
    }
    fn co(&self, steps: i8) -> Result<()> {
        self.event(&format!("co-{steps}"))
    }
    fn limits(&self) -> Result<Limits> {
        self.event("read")?;
        if self.limits.get() != self.old && self.delay.get() > 0 {
            self.delay.set(self.delay.get() - 1);
            return Ok(self.old);
        }
        Ok(self.limits.get())
    }
    fn set_limits(&self, limits: Limits) -> Result<()> {
        self.event("set")?;
        self.limits.set(limits);
        Ok(())
    }
    fn wait(&self, _: u64) {
        match self.failure.get() {
            Some("context") => self.context.set(false),
            Some("unexpected-boost") => self.frequency.borrow_mut().boost = true,
            _ => (),
        }
    }
}
#[test]
fn delayed_limits_are_rechecked_after_boost_before_negative_co() -> Result<()> {
    let (hw, j) = setup();
    hw.delay.set(2);
    transaction::execute(&hw, &j, |_| Ok(()))?;
    assert_eq!(
        *hw.trace.borrow(),
        [
            "boost-off",
            "co-0",
            "epp-0",
            "epp-1",
            "read",
            "set",
            "read",
            "read",
            "read",
            "boost-on",
            "read",
            "co--5",
            "read"
        ]
    );
    Ok(())
}
#[test]
fn failure_before_co_never_sends_negative_request() {
    for failure in [
        "context",
        "unexpected-boost",
        "post-boost",
        "read",
        "set",
        "co-0",
        "boost-on",
        "persistent",
    ] {
        let (hw, j) = setup();
        hw.failure.set(Some(failure));
        if failure == "persistent" {
            hw.delay.set(5);
        }
        assert!(transaction::execute(&hw, &j, |_| Ok(())).is_err());
        assert!(!hw.trace.borrow().iter().any(|s| s == "co--5"));
        if failure == "persistent" {
            assert_eq!(hw.delay.get(), 1);
        }
    }
}
#[test]
fn partial_epp_failure_restores_distinct_policy_values_without_enabling_boost() -> Result<()> {
    let (hw, j) = setup();
    hw.failure.set(Some("epp-1"));
    assert!(transaction::execute(&hw, &j, |_| Ok(())).is_err());
    transaction::fallback(&hw, &j)?;
    assert_eq!(hw.frequency()?, j.before.frequency.with_boost(false));
    assert!(!hw.trace.borrow().iter().any(|s| s == "set"));
    Ok(())
}
#[test]
fn failed_undervolt_is_not_retried_or_replaced_by_higher_limits() -> Result<()> {
    let (hw, j) = setup();
    hw.failure.set(Some("co--5"));
    assert!(transaction::execute(&hw, &j, |_| Ok(())).is_err());
    assert!(transaction::fallback(&hw, &j).is_err());
    assert_eq!(hw.frequency()?, j.before.frequency.with_boost(false));
    assert_eq!(hw.limits.get(), j.target.limits);
    assert_eq!(
        hw.trace
            .borrow()
            .iter()
            .filter(|s| s.as_str() == "co--5")
            .count(),
        1
    );
    assert_eq!(
        hw.trace
            .borrow()
            .iter()
            .filter(|s| s.as_str() == "co-0")
            .count(),
        2
    );
    Ok(())
}
#[test]
fn incomplete_or_unclean_undervolt_locks_without_cross_boot_replay() {
    let (_, mut j) = setup();
    for stage in [
        Stage::Pending,
        Stage::DisablingBoost,
        Stage::ClearingCo,
        Stage::Preferences,
        Stage::Limits,
        Stage::Boost,
        Stage::Undervolt,
        Stage::Drifted,
        Stage::Recovering,
        Stage::Incomplete,
    ] {
        j.stage = stage;
        assert!(j.blocks("same") && j.blocks("new"));
        assert!(!j.restore_allowed("same", j.source, j.cooling, &j.target.frequency));
    }
    j.stage = Stage::Applied;
    assert!(j.blocks("new"));
    assert!(j.restore_allowed("same", j.source, j.cooling, &j.target.frequency));
    assert!(!j.restore_allowed("new", j.source, j.cooling, &j.target.frequency));
    assert!(!j.restore_allowed("same", PowerSource::Battery, j.cooling, &j.target.frequency));
    let mut changed = j.cooling;
    changed.profile = PlatformProfile::Quiet;
    assert!(!j.restore_allowed("same", j.source, changed, &j.target.frequency));
}

#[test]
fn cpu_wire_roundtrip_preserves_policy_order_and_confirmation() -> Result<()> {
    let (_, j) = setup();
    let preview = Preview {
        id: "compile".into(),
        revision: 1,
        frequency: j.before.frequency,
        cooling: j.cooling,
        source: j.source,
        settings: CpuSettings::default(),
    };
    let request = Request::CpuApply {
        preview: preview.clone(),
        confirm_co: false,
    };
    let bytes = serde_json::to_vec(&tuf_protocol::Message {
        version: 1,
        request,
    })?;
    assert!(
        matches!(tuf_protocol::decode(&bytes[..])?,Request::CpuApply{preview:actual,confirm_co:false} if actual==preview)
    );
    Ok(())
}

#[test]
fn retained_reduction_disables_boost_without_rewriting_limits_or_preferences() -> Result<()> {
    let (hw, mut j) = setup();
    j.stage = Stage::Applied;
    assert!(!j.can_retain());
    j.co_steps = 0;
    assert!(j.can_retain());
    hw.frequency.replace(j.target.frequency.clone());
    hw.limits.set(j.target.limits);
    transaction::reduce(&hw)?;
    transaction::verify_reduction(&hw, &j.target)?;
    assert_eq!(*hw.trace.borrow(), ["boost-off", "co-0", "read"]);
    j.stage = Stage::ReducedWithSnapshot;
    j.co_locked = true;
    assert!(j.blocks("same") && !j.can_retain());
    assert!(j.restore_allowed("same", j.source, j.cooling, &hw.frequency()?));
    assert!(!j.restore_allowed("other", j.source, j.cooling, &hw.frequency()?));
    assert!(!j.restore_allowed("same", PowerSource::Battery, j.cooling, &hw.frequency()?));
    assert!(!j.restore_allowed("same", j.source, j.cooling, &j.target.frequency));
    hw.limits.set(j.before.limits);
    assert!(transaction::verify_reduction(&hw, &j.target).is_err());
    hw.limits.set(j.target.limits);
    hw.context.set(false);
    assert!(transaction::verify_reduction(&hw, &j.target).is_err());
    for stage in [
        Stage::DemandReduced,
        Stage::Recovering,
        Stage::Drifted,
        Stage::Incomplete,
        Stage::Reduced,
    ] {
        j.stage = stage;
        assert!(
            !j.can_retain() && !j.restore_allowed("same", j.source, j.cooling, &hw.frequency()?)
        );
    }
    Ok(())
}

#[test]
fn restore_refuses_limit_drift_after_staging_preferences() -> Result<()> {
    let (hw, mut restore) = setup();
    std::mem::swap(&mut restore.before, &mut restore.target);
    restore.workload = None;
    restore.co_steps = 0;
    hw.frequency.replace(restore.before.frequency.clone());
    hw.limits.set(restore.before.limits);
    let changed = Limits {
        stapm_w: 19,
        ..restore.before.limits
    };
    let result = transaction::execute(&hw, &restore, |stage| {
        if stage == Stage::Limits {
            hw.limits.set(changed);
        }
        Ok(())
    });
    assert!(
        result.is_err(),
        "unexpected restoration to {:?}",
        hw.limits.get()
    );
    assert!(transaction::fallback(&hw, &restore).is_err());
    assert_eq!(hw.limits.get(), changed);
    assert_eq!(hw.frequency()?, restore.before.frequency.with_boost(false));
    assert!(
        !hw.trace
            .borrow()
            .iter()
            .any(|s| matches!(s.as_str(), "set" | "boost-on" | "co--5"))
    );
    Ok(())
}
