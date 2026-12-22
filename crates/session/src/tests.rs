use super::*;
use std::{cell::RefCell, rc::Rc};
use tuf_core::display::{Change, Desktop, Policy};

struct Fake {
    current: Desktop,
    policy: Policy,
    actions: Vec<Desktop>,
    ignore: bool,
    delay: bool,
}
impl Backend for Rc<RefCell<Fake>> {
    fn explain_apps(&mut self, _: bool) -> Result<Value> {
        Ok(json!({"application_sample":true}))
    }
    fn desktop(&mut self) -> Result<Desktop> {
        let mut state = self.borrow_mut();
        let observed = state.current.clone();
        if state.delay
            && let Some(next) = state.actions.last().cloned()
        {
            state.current = next;
            state.delay = false;
        }
        Ok(observed)
    }
    fn policy(&self) -> Result<Policy> {
        Ok(self.borrow().policy.clone())
    }
    fn change(&mut self, _: &Desktop, to: &Desktop) -> Result<()> {
        let mut state = self.borrow_mut();
        state.actions.push(to.clone());
        if !state.delay && !state.ignore {
            state.current = to.clone();
        }
        Ok(())
    }
    fn wait(&self, _: u64) {}
}
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixture() -> Result<(Fixture, Agent, Rc<RefCell<Fake>>, Preview)> {
    let dir = std::env::temp_dir().join(format!(
        "tuf-session-{}",
        fs::read_to_string("/proc/sys/kernel/random/uuid")?.trim()
    ));
    fs::create_dir(&dir)?;
    let agent = Agent::open(&dir)?;
    let current: Desktop =
        serde_json::from_value(json!({"compositor_pid":812,"outputs":{"eDP-7":{
            "name":"eDP-7","make":"Demo","model":"Test","current_mode":0,"is_custom_mode":false,
            "vrr_supported":true,"vrr_enabled":false,"modes":[
                {"width":1920,"height":1080,"refresh_rate":59940,"is_preferred":true},
                {"width":1920,"height":1080,"refresh_rate":165_003,"is_preferred":false},
                {"width":1280,"height":720,"refresh_rate":120_000,"is_preferred":false}],
            "logical":{"x":10,"y":0,"width":1536,"height":864,"scale":1.25,"transform":"Normal"}
        }}}))?;
    let policy: Policy =
        serde_json::from_value(json!({"revision":6,"source":"ac","workloads":{"gaming":165}}))?;
    let p = Preview {
        before: current.clone(),
        policy: policy.clone(),
        change: Change::Workload("gaming".into()),
    };
    Ok((
        Fixture(dir),
        agent,
        Rc::new(RefCell::new(Fake {
            current,
            policy,
            actions: vec![],
            ignore: false,
            delay: false,
        })),
        p,
    ))
}
#[test]
fn delayed_readback_then_expiry_verifies_previous_exact_mode() -> Result<()> {
    let (_dir, mut agent, mut hw, p) = fixture()?;
    hw.borrow_mut().delay = true;
    let start = now();
    let result = agent.apply(&mut hw, &p, start)?;
    assert_eq!(result["kept"], false);
    assert_eq!(
        hw.desktop()?.panel().unwrap().current().unwrap().hz(),
        "165.003"
    );
    assert!(agent.finish(&mut hw, "stale", true, start).is_err());
    agent.expire(start + 15_000, || Ok(Rc::clone(&hw)));
    assert_eq!(hw.desktop()?, p.before);
    assert_eq!(hw.borrow().actions.len(), 2);
    assert!(!agent.file.exists());
    Ok(())
}
#[test]
fn hotplug_or_new_compositor_never_replays_target() -> Result<()> {
    for replace in [true, false] {
        let (_dir, mut a, mut hw, p) = fixture()?;
        a.apply(&mut hw, &p, now())?;
        if replace {
            hw.borrow_mut().current.compositor_pid += 1;
        } else {
            hw.borrow_mut().current.outputs.clear();
        }
        a.expire(u64::MAX, || Ok(Rc::clone(&hw)));
        assert!(a.error.is_some() && a.file.exists());
        assert_eq!(hw.borrow().actions.len(), 1);
    }
    Ok(())
}
#[test]
fn ignored_acknowledgement_and_interrupted_record_block_keep_and_replay() -> Result<()> {
    let (dir, mut a, mut hw, p) = fixture()?;
    hw.borrow_mut().ignore = true;
    assert!(a.apply(&mut hw, &p, now()).is_err());
    let id = a.trial.as_ref().unwrap().id.clone();
    assert!(a.error.is_some() && a.file.exists());
    assert!(a.finish(&mut hw, &id, true, now()).is_err());
    assert!(a.finish(&mut hw, &id, false, now()).is_err());
    a.expire(u64::MAX, || Ok(Rc::clone(&hw)));
    assert!(a.trial.is_none() && a.file.exists() && a.error.is_some());
    let mut restarted = Agent::open(&dir.0)?;
    assert!(restarted.apply(&mut hw, &p, now()).is_err());
    assert_eq!(hw.borrow().actions.len(), 1);
    Ok(())
}
#[test]
fn late_mode_change_is_reverted_but_never_kept_or_resent() -> Result<()> {
    let (_dir, mut a, mut hw, p) = fixture()?;
    hw.borrow_mut().ignore = true;
    assert!(a.apply(&mut hw, &p, now()).is_err());
    let id = a.trial.as_ref().unwrap().id.clone();
    hw.borrow_mut().ignore = false;
    hw.borrow_mut().current = p.target().unwrap();
    assert!(a.finish(&mut hw, &id, true, now()).is_err());
    assert!(a.apply(&mut hw, &p, now()).is_err());
    a.expire(u64::MAX, || Ok(Rc::clone(&hw)));
    assert_eq!(hw.desktop()?, p.before);
    assert_eq!(hw.borrow().actions.len(), 2);
    assert!(!a.file.exists() && a.error.is_none());
    Ok(())
}
#[test]
fn rejects_wrong_resolution_ambiguous_disabled_custom_and_stale_policy() -> Result<()> {
    let (_dir, mut a, mut hw, mut p) = fixture()?;
    hw.borrow_mut().policy.revision += 1;
    assert!(a.apply(&mut hw, &p, now()).is_err());
    assert!(hw.borrow().actions.is_empty() && !a.file.exists());
    p.change = Change::Refresh(120_000);
    assert!(p.target().is_none());
    p.change = Change::Vrr(true);
    let panel = p.before.panel().unwrap().clone();
    for field in [
        "disabled",
        "custom",
        "unsupported",
        "duplicate",
        "ambiguous",
        "external",
    ] {
        let mut q = p.clone();
        let out = q.before.outputs.get_mut("eDP-7").unwrap();
        match field {
            "disabled" => out.current_mode = None,
            "custom" => out.is_custom_mode = true,
            "unsupported" => out.vrr_supported = false,
            "duplicate" => {
                out.modes.push(panel.modes[0]);
                q.change = Change::Refresh(165_003);
            }
            "ambiguous" => {
                let mut other = panel.clone();
                other.name = "eDP-2".into();
                q.before.outputs.insert(other.name.clone(), other);
            }
            _ => {
                let mut other = panel.clone();
                other.name = "DP-1".into();
                q.before.outputs.clear();
                q.before.outputs.insert(other.name.clone(), other);
            }
        }
        assert!(q.target().is_none(), "{field}");
    }
    Ok(())
}
#[test]
fn vrr_is_explicit_and_keep_only_accepts_current_verified_trial() -> Result<()> {
    let (_dir, mut a, mut hw, mut p) = fixture()?;
    p.change = Change::Vrr(false);
    assert_eq!(a.apply(&mut hw, &p, now())?["changed"], false);
    assert_eq!(hw.borrow().actions.len(), 0);
    p.change = Change::Vrr(true);
    a.apply(&mut hw, &p, now())?;
    let id = a.trial.as_ref().unwrap().id.clone();
    assert!(a.finish(&mut hw, &id, true, u64::MAX).is_err());
    assert_eq!(a.finish(&mut hw, &id, true, now())?["kept"], true);
    assert!(a.finish(&mut hw, &id, false, now()).is_err());
    assert!(hw.desktop()?.panel().unwrap().vrr_enabled);
    Ok(())
}

#[test]
fn application_checks_yield_to_display_recovery() -> Result<()> {
    let (dir, mut agent, mut hw, preview) = fixture()?;
    let check = Request::ExplainApps {};
    assert_eq!(
        agent.handle(&mut hw, check.clone())?["application_sample"],
        true
    );
    agent.apply(&mut hw, &preview, now())?;
    assert!(agent.handle(&mut hw, check.clone()).is_err());
    assert!(
        agent
            .handle(&mut hw, Request::ExplainStableApps {})
            .is_err()
    );
    let mut restarted = Agent::open(&dir.0)?;
    assert!(restarted.handle(&mut hw, check).is_err());
    assert!(
        restarted
            .handle(&mut hw, Request::ExplainStableApps {})
            .is_err()
    );
    agent.expire(u64::MAX, || Ok(Rc::clone(&hw)));
    assert_eq!(hw.desktop()?, preview.before);
    Ok(())
}
