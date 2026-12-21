use super::*;
use std::{cell::Cell, fs, os::unix::fs::symlink, path::PathBuf};
use tuf_core::{
    cooling::Target,
    policy::{CoolingPreset, PowerSource},
};

struct Fake {
    state: Cell<State>,
    profiles: Cell<u8>,
    fault: Cell<Option<Fault>>,
    root: PathBuf,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    SecondFan,
    Staging,
    IgnoreEnable,
    NoRecovery,
    NoRestore,
    Unplug,
}

fn initial() -> State {
    let fan = FanState {
        enabled: false,
        temp_c: [99; 8],
        pwm: [0; 8],
    };
    State {
        profile: PlatformProfile::Balanced,
        cpu: fan,
        gpu: fan,
    }
}
fn custom(profile: PlatformProfile) -> State {
    Target {
        profile,
        curves: Some(CoolingPreset::default()),
    }
    .resolve(initial())
    .unwrap()
}
impl Fake {
    fn new(id: &str) -> Result<Self> {
        let root = std::env::temp_dir().join(format!("tuf-pair-{}-{id}", std::process::id()));
        fs::create_dir(&root)?;
        let f = Self {
            state: Cell::new(initial()),
            profiles: Cell::new(0),
            fault: Cell::new(None),
            root,
        };
        let paths = f.paths();
        fs::create_dir(&paths.units)?;
        for name in super::super::WRITERS {
            symlink("/dev/null", paths.units.join(format!("{name}.service")))?;
        }
        fs::create_dir_all(f.root.join("class/power_supply/ACAD"))?;
        fs::write(f.root.join("class/power_supply/ACAD/online"), "1")?;
        Ok(f)
    }
    fn paths(&self) -> Paths {
        Paths {
            units: self.root.join("units"),
            sys: self.root.clone(),
            journal: self.root.join("battery.json"),
            cooling: true,
            check_writers: || Ok(()),
            ..Paths::default()
        }
    }
    fn change(&self, target: State) -> Result<Value> {
        let mut j = Journal {
            boot: "boot".into(),
            identity: (1, 1),
            parent_inode: Some(2),
            source: PowerSource::Ac,
            before: self.state.get(),
            inactive: initial(),
            target,
            stage: Stage::Pending,
            failure: None,
        };
        run(self, &self.paths(), &mut j)
    }
    fn outcome(&self) -> Stage {
        self.paths().read_thermal().unwrap().unwrap().stage
    }
}
impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
impl Backend for Fake {
    fn read(&self) -> Result<State> {
        Ok(self.state.get())
    }
    fn profile(&self, profile: PlatformProfile) -> Result<()> {
        self.profiles.set(self.profiles.get() + 1);
        self.state.set(State {
            profile,
            ..self.state.get().factory()
        });
        Ok(())
    }
    fn points(&self, gpu: bool, mut fan: FanState) -> Result<()> {
        let mut now = self.read()?;
        assert_eq!(now, now.factory());
        fan.enabled = false;
        if gpu {
            now.gpu = fan;
        } else {
            now.cpu = fan;
        }
        if gpu && self.fault.get() == Some(Fault::Staging) {
            now.gpu.pwm[5] = 0;
            self.fault.set(None);
        }
        self.state.set(now);
        Ok(())
    }
    fn activate(&self, gpu: bool, enabled: bool) -> Result<()> {
        let mut now = self.state.get();
        if !enabled {
            if self.fault.get() == Some(Fault::NoRecovery) {
                return Err(Error::other("release failed"));
            }
            self.state.set(now.factory());
            return Ok(());
        }
        if gpu {
            match self.fault.get() {
                Some(Fault::SecondFan) => {
                    self.fault.set(None);
                    return Err(Error::other("gpu failed"));
                }
                Some(Fault::NoRecovery | Fault::NoRestore) => {
                    return Err(Error::other("gpu unavailable"));
                }
                Some(Fault::IgnoreEnable) => {
                    self.fault.set(None);
                    return Ok(());
                }
                Some(Fault::Unplug) => {
                    fs::write(self.root.join("class/power_supply/ACAD/online"), "0")?;
                }
                _ => (),
            }
            now.gpu.enabled = true;
        } else {
            now.cpu.enabled = true;
        }
        self.state.set(now);
        Ok(())
    }
}
#[test]
fn platform_resets_pair_and_identical_request_never_rewrites_profile() -> Result<()> {
    let f = Fake::new("reset")?;
    let first = custom(PlatformProfile::Balanced);
    f.change(first)?;
    assert_eq!(f.profiles.get(), 0);
    let next = custom(PlatformProfile::Quiet);
    f.change(next)?;
    assert_eq!(f.read()?, next);
    assert_eq!(f.change(next)?["changed"], false);
    assert_eq!(f.profiles.get(), 1);
    f.change(next.factory())?;
    assert_eq!(f.read()?, next.factory());
    Ok(())
}
#[test]
fn partial_writes_and_silent_failures_restore_both_fans_and_profile() -> Result<()> {
    let f = Fake::new("partial")?;
    for fault in [Fault::SecondFan, Fault::Staging, Fault::IgnoreEnable] {
        f.fault.set(Some(fault));
        assert!(f.change(custom(PlatformProfile::Performance)).is_err());
        assert_eq!(f.outcome(), Stage::RolledBack);
        assert_eq!(f.read()?, initial());
    }
    let first = custom(PlatformProfile::Balanced);
    f.change(first)?;
    f.fault.set(Some(Fault::SecondFan));
    assert!(f.change(custom(PlatformProfile::Quiet)).is_err());
    assert_eq!(f.outcome(), Stage::RolledBack);
    assert_eq!(f.read()?, first);
    Ok(())
}
#[test]
fn factory_fallback_is_not_a_successful_rollback() -> Result<()> {
    let f = Fake::new("fallback")?;
    f.change(custom(PlatformProfile::Balanced))?;
    f.fault.set(Some(Fault::NoRestore));
    assert!(f.change(custom(PlatformProfile::Quiet)).is_err());
    assert_eq!(f.outcome(), Stage::FactoryFallback);
    assert_eq!(f.read()?, f.read()?.factory());
    Ok(())
}
#[test]
fn interruption_and_failed_recovery_remain_blocked() -> Result<()> {
    let f = Fake::new("unavailable")?;
    f.fault.set(Some(Fault::NoRecovery));
    assert!(f.change(custom(PlatformProfile::Quiet)).is_err());
    assert_eq!(f.outcome(), Stage::Incomplete);
    let mut j = f.paths().read_thermal()?.unwrap();
    for stage in [
        Stage::Pending,
        Stage::Profile,
        Stage::Staging,
        Stage::Activating,
        Stage::RollingBack,
        Stage::Incomplete,
        Stage::FactoryFallback,
        Stage::Drifted,
    ] {
        j.save(&f.paths(), stage)?;
        assert!(f.paths().read_thermal()?.unwrap().expected().is_none());
    }
    Ok(())
}
#[test]
fn power_loss_stops_transaction_and_does_not_replay_custom_curves() -> Result<()> {
    let f = Fake::new("source")?;
    f.change(custom(PlatformProfile::Balanced))?;
    f.fault.set(Some(Fault::Unplug));
    assert!(f.change(custom(PlatformProfile::Quiet)).is_err());
    assert_eq!(f.outcome(), Stage::FactoryFallback);
    assert_eq!(f.read()?, f.read()?.factory());
    Ok(())
}
