use super::*;
use std::{
    cell::{Cell, RefCell},
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};
use tuf_core::{
    automation::{Lifetime, Manual, Restrictions, Scenario},
    policy::{Control, CoolingPreset, CpuSettings, GpuPolicy, PlatformProfile},
};
use tuf_hardware::{cooling as hw_cooling, cpu as hw_cpu};

type Hook = Box<dyn Fn(&FakeBackend)>;

struct FakeBackend {
    env_ok: Cell<bool>,
    source: Cell<PowerSource>,
    store: RefCell<PolicyStore>,
    cooling: RefCell<cooling::State>,
    rpm: Cell<[Option<u32>; 2]>,
    ryzen_ok: Cell<bool>,
    frequency: RefCell<Frequency>,
    limits: Cell<Limits>,
    pending_limits: Cell<Option<Limits>>,
    limit_delay: Cell<usize>,
    trace: RefCell<Vec<String>>,
    on_profile: RefCell<Option<Hook>>,
    on_activate_gpu: RefCell<Option<Hook>>,
    on_set_epp_done: RefCell<Option<Hook>>,
    on_set_boost_on: RefCell<Option<Hook>>,
    on_wait: RefCell<Option<Hook>>,
}

fn base_store() -> PolicyStore {
    let mut store = PolicyStore {
        revision: 5,
        ..PolicyStore::default()
    };
    for workload in store.workloads.values_mut() {
        workload.base.gpu = GpuPolicy::Unmanaged;
        workload.base.display_hz = Control::Unmanaged;
        for variant in workload.variants.values_mut() {
            variant.gpu = GpuPolicy::Unmanaged;
            variant.display_hz = Control::Unmanaged;
        }
    }
    store
}

fn factory_cooling(profile: PlatformProfile) -> cooling::State {
    let fan = FanState {
        enabled: false,
        temp_c: [20, 56, 64, 70, 75, 80, 85, 88],
        pwm: [5, 33, 90, 120, 156, 181, 214, 255],
    };
    cooling::State {
        profile,
        cpu: fan,
        gpu: fan,
    }
}

fn cpu_snapshot(boost: bool, epp: &str, count: usize, limits: Limits) -> cpu::Snapshot {
    let policy = Policy {
        driver: "amd-pstate-epp".into(),
        governor: "powersave".into(),
        epp: epp.into(),
        available: vec![
            "power".into(),
            "balance_power".into(),
            "balance_performance".into(),
            "performance".into(),
        ],
        boost,
    };
    cpu::Snapshot {
        frequency: Frequency {
            boost,
            policies: vec![policy; count],
        },
        limits,
    }
}

fn proposal_for(
    store: &PolicyStore,
    workload: &str,
    cooling_before: cooling::State,
    cpu_before: &cpu::Snapshot,
) -> Proposal {
    let sim = Scenario {
        now_ms: 1000,
        source: PowerSource::Ac,
        automatic: false,
        paused: false,
        restrictions: Restrictions::default(),
        battery_percent: Some(90),
        running: None,
        focused: None,
        manual: Some(Manual {
            workload: workload.into(),
            lifetime: Lifetime::UntilSourceChange(PowerSource::Ac),
        }),
        command: None,
        rules: Vec::new(),
    }
    .simulate(store)
    .unwrap();
    Proposal::from_simulation(&sim, cooling_before, cpu_before).unwrap()
}

fn fake_setup(
    workload: &str,
    cooling_before: cooling::State,
    cpu_before: &cpu::Snapshot,
) -> (FakeBackend, Proposal) {
    let store = base_store();
    let proposal = proposal_for(&store, workload, cooling_before, cpu_before);
    let backend = FakeBackend {
        env_ok: Cell::new(true),
        source: Cell::new(PowerSource::Ac),
        store: RefCell::new(store),
        cooling: RefCell::new(cooling_before),
        rpm: Cell::new([Some(2400), Some(2500)]),
        ryzen_ok: Cell::new(true),
        frequency: RefCell::new(cpu_before.frequency.clone()),
        limits: Cell::new(cpu_before.limits),
        pending_limits: Cell::new(None),
        limit_delay: Cell::new(0),
        trace: RefCell::default(),
        on_profile: RefCell::default(),
        on_activate_gpu: RefCell::default(),
        on_set_epp_done: RefCell::default(),
        on_set_boost_on: RefCell::default(),
        on_wait: RefCell::default(),
    };
    (backend, proposal)
}

impl Backend for FakeBackend {
    fn check_environment(&self) -> Result<()> {
        self.env_ok
            .get()
            .then_some(())
            .ok_or_else(|| Error::other("writer isolation failed"))
    }
    fn power_source(&self) -> Result<PowerSource> {
        Ok(self.source.get())
    }
    fn policy_store(&self) -> Result<PolicyStore> {
        Ok(self.store.borrow().clone())
    }
    fn read_cooling(&self) -> Result<cooling::State> {
        Ok(*self.cooling.borrow())
    }
    fn fan_rpm(&self) -> Result<[Option<u32>; 2]> {
        Ok(self.rpm.get())
    }
    fn set_profile(&self, profile: PlatformProfile) -> Result<()> {
        self.trace
            .borrow_mut()
            .push(format!("profile:{}", profile.as_str()));
        let mut state = self.cooling.borrow_mut();
        state.profile = profile;
        state.cpu.enabled = false;
        state.gpu.enabled = false;
        drop(state);
        if let Some(hook) = self.on_profile.borrow().as_ref() {
            hook(self);
        }
        Ok(())
    }
    fn stage_fan(&self, gpu: bool, fan: FanState) -> Result<()> {
        self.trace
            .borrow_mut()
            .push(format!("stage:{}", if gpu { "gpu" } else { "cpu" }));
        let mut state = self.cooling.borrow_mut();
        state.cpu.enabled = false;
        state.gpu.enabled = false;
        let slot = if gpu { &mut state.gpu } else { &mut state.cpu };
        slot.temp_c = fan.temp_c;
        slot.pwm = fan.pwm;
        Ok(())
    }
    fn activate_fan(&self, gpu: bool, enabled: bool) -> Result<()> {
        self.trace.borrow_mut().push(format!(
            "activate:{}:{enabled}",
            if gpu { "gpu" } else { "cpu" }
        ));
        let mut state = self.cooling.borrow_mut();
        if gpu {
            state.gpu.enabled = enabled;
        } else {
            state.cpu.enabled = enabled;
        }
        drop(state);
        if gpu
            && enabled
            && let Some(hook) = self.on_activate_gpu.borrow().as_ref()
        {
            hook(self);
        }
        Ok(())
    }
    fn ryzen_preflight(&self) -> Result<()> {
        self.ryzen_ok
            .get()
            .then_some(())
            .ok_or_else(|| Error::other("ryzen_smu unavailable"))
    }
    fn read_frequency(&self) -> Result<Frequency> {
        Ok(self.frequency.borrow().clone())
    }
    fn set_boost(&self, on: bool) -> Result<()> {
        self.trace.borrow_mut().push(format!("boost:{on}"));
        let next = self.frequency.borrow().with_boost(on);
        *self.frequency.borrow_mut() = next;
        if on && let Some(hook) = self.on_set_boost_on.borrow().as_ref() {
            hook(self);
        }
        Ok(())
    }
    fn set_epp(&self, id: usize, _from: &Policy, to: &str) -> Result<()> {
        self.trace.borrow_mut().push(format!("epp:{id}:{to}"));
        let mut freq = self.frequency.borrow_mut();
        freq.policies[id].epp = to.to_owned();
        let last = id + 1 == freq.policies.len();
        drop(freq);
        if last && let Some(hook) = self.on_set_epp_done.borrow().as_ref() {
            hook(self);
        }
        Ok(())
    }
    fn set_co(&self, steps: i8) -> Result<()> {
        self.trace.borrow_mut().push(format!("co:{steps}"));
        Ok(())
    }
    fn read_limits(&self) -> Result<Limits> {
        Ok(self.limits.get())
    }
    fn set_limits(&self, limits: Limits) -> Result<()> {
        self.trace.borrow_mut().push(format!(
            "limits:{}/{}/{}/{}",
            limits.stapm_w, limits.slow_ppt_w, limits.fast_ppt_w, limits.tctl_c
        ));
        if self.limit_delay.get() == 0 {
            self.limits.set(limits);
        } else {
            self.pending_limits.set(Some(limits));
        }
        Ok(())
    }
    fn wait_ms(&self, ms: u64) {
        self.trace.borrow_mut().push(format!("wait:{ms}"));
        if let Some(hook) = self.on_wait.borrow().as_ref() {
            hook(self);
        }
        let left = self.limit_delay.get();
        if left > 0 {
            let next = left - 1;
            self.limit_delay.set(next);
            if next == 0
                && let Some(pending) = self.pending_limits.take()
            {
                self.limits.set(pending);
            }
        }
    }
}

#[test]
fn fail_closed_live_boundary_refuses_without_touching_backend() {
    let cooling = factory_cooling(PlatformProfile::Quiet);
    let cpu = cpu_snapshot(
        false,
        "power",
        2,
        Limits {
            stapm_w: 15,
            slow_ppt_w: 15,
            fast_ppt_w: 20,
            tctl_c: 80,
        },
    );
    let (hw, proposal) = fake_setup("render", cooling, &cpu);
    hw.env_ok.set(false);
    let receipt = execute(Boundary::Live, &hw, &proposal);
    assert_eq!(receipt.execution_mode, ExecutionMode::LiveBlocked);
    assert_eq!(receipt.outcome, Outcome::Refused);
    assert!(!receipt.workload_applied);
    assert!(!receipt.mutations.writes_issued);
    assert!(!receipt.verification.recovery_required);
    assert_eq!(receipt.failed_stage, Some(Stage::Preflight));
    assert!(hw.trace.borrow().is_empty());
    assert!(receipt.invariants_hold());
}

#[test]
fn preflight_refuses_stale_ac_loss_writer_and_zero_rpm_with_zero_writes() {
    let cooling = factory_cooling(PlatformProfile::Quiet);
    let cpu = cpu_snapshot(
        false,
        "power",
        2,
        Limits {
            stapm_w: 15,
            slow_ppt_w: 15,
            fast_ppt_w: 20,
            tctl_c: 80,
        },
    );

    let (hw, proposal) = fake_setup("render", cooling, &cpu);
    hw.store.borrow_mut().revision = 6;
    let r = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(r.outcome, Outcome::Refused);
    assert!(hw.trace.borrow().is_empty());
    assert!(r.invariants_hold());

    let (hw, proposal) = fake_setup("render", cooling, &cpu);
    hw.source.set(PowerSource::Battery);
    let r = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(r.outcome, Outcome::Refused);
    assert!(hw.trace.borrow().is_empty());
    assert!(r.invariants_hold());

    let (hw, proposal) = fake_setup("render", cooling, &cpu);
    hw.env_ok.set(false);
    let r = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(r.outcome, Outcome::Refused);
    assert!(hw.trace.borrow().is_empty());
    assert!(r.invariants_hold());

    let (hw, proposal) = fake_setup("render", cooling, &cpu);
    hw.rpm.set([Some(2400), Some(0)]);
    let r = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(r.outcome, Outcome::Refused);
    assert!(hw.trace.borrow().is_empty());
    assert!(r.invariants_hold());

    let (hw, proposal) = fake_setup("render", cooling, &cpu);
    hw.ryzen_ok.set(false);
    let r = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(r.outcome, Outcome::Refused);
    assert!(hw.trace.borrow().is_empty());
    assert!(r.invariants_hold());
}

#[test]
fn ordered_platform_paired_cooling_and_cpu_demand_increase_succeeds_with_rechecks() {
    let cooling = factory_cooling(PlatformProfile::Quiet);
    let cpu = cpu_snapshot(
        false,
        "power",
        2,
        Limits {
            stapm_w: 15,
            slow_ppt_w: 15,
            fast_ppt_w: 20,
            tctl_c: 80,
        },
    );
    let (hw, proposal) = fake_setup("render", cooling, &cpu);
    hw.limit_delay.set(3);
    assert!(proposal.increases_cpu_demand);

    let receipt = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(receipt.outcome, Outcome::Applied);
    assert!(receipt.workload_applied);
    assert!(receipt.mutations.writes_issued);
    assert!(receipt.mutations.cooling_mutated);
    assert!(receipt.mutations.cpu_mutated);
    assert!(receipt.verification.cooling_verified_before_cpu);
    assert_eq!(receipt.co_acknowledged, Some(0));
    assert_eq!(receipt.co_readback, None);
    assert!(!receipt.verification.recovery_required);
    assert!(receipt.invariants_hold());

    let trace = hw.trace.borrow();
    let expected: Vec<&str> = vec![
        "profile:performance",
        "stage:cpu",
        "stage:gpu",
        "activate:cpu:true",
        "activate:gpu:true",
        "co:0",
        "epp:0:performance",
        "epp:1:performance",
        "limits:35/35/40/90",
        "wait:400",
        "wait:200",
        "wait:400",
        "boost:true",
    ];
    let actual: Vec<&str> = trace.iter().map(String::as_str).collect();
    assert_eq!(actual, expected);
}

#[test]
fn cooling_gate_failure_halts_before_any_cpu_write() {
    let cooling = factory_cooling(PlatformProfile::Quiet);
    let cpu = cpu_snapshot(
        false,
        "power",
        2,
        Limits {
            stapm_w: 15,
            slow_ppt_w: 15,
            fast_ppt_w: 20,
            tctl_c: 80,
        },
    );
    let (hw, proposal) = fake_setup("render", cooling, &cpu);
    *hw.on_activate_gpu.borrow_mut() = Some(Box::new(|b| {
        b.rpm.set([Some(0), Some(2500)]);
    }));

    let receipt = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(receipt.outcome, Outcome::HaltedAfterWrite);
    assert!(!receipt.workload_applied);
    assert!(receipt.verification.recovery_required);
    assert!(receipt.mutations.cooling_mutated);
    assert!(!receipt.mutations.cpu_mutated);
    assert!(!receipt.verification.cooling_verified_before_cpu);
    assert_eq!(receipt.failed_stage, Some(Stage::CoolingGate));
    assert!(receipt.invariants_hold());
    assert!(
        hw.trace
            .borrow()
            .iter()
            .all(|entry| !entry.starts_with("co:")
                && !entry.starts_with("epp:")
                && !entry.starts_with("limits:")
                && !entry.starts_with("boost:"))
    );
}

#[test]
fn ac_loss_mid_execution_halts_without_false_partial_success() {
    let cooling = factory_cooling(PlatformProfile::Quiet);
    let cpu = cpu_snapshot(
        false,
        "power",
        2,
        Limits {
            stapm_w: 15,
            slow_ppt_w: 15,
            fast_ppt_w: 20,
            tctl_c: 80,
        },
    );
    let (hw, proposal) = fake_setup("render", cooling, &cpu);
    *hw.on_profile.borrow_mut() = Some(Box::new(|b| {
        b.source.set(PowerSource::Battery);
    }));

    let receipt = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(receipt.outcome, Outcome::HaltedAfterWrite);
    assert!(!receipt.workload_applied);
    assert!(receipt.verification.recovery_required);
    assert!(receipt.mutations.cooling_mutated);
    assert!(!receipt.mutations.cpu_mutated);
    assert_eq!(receipt.failed_stage, Some(Stage::Platform));
    assert!(receipt.invariants_hold());

    let (hw2, proposal2) = fake_setup("render", cooling, &cpu);
    *hw2.on_wait.borrow_mut() = Some(Box::new(|b| {
        b.source.set(PowerSource::UsbC);
    }));
    let r2 = execute(Boundary::Simulated, &hw2, &proposal2);
    assert_eq!(r2.outcome, Outcome::HaltedAfterWrite);
    assert!(!r2.workload_applied);
    assert!(r2.verification.recovery_required);
    assert!(r2.verification.cooling_verified_before_cpu);
    assert!(r2.mutations.cpu_mutated);
    assert_eq!(r2.failed_stage, Some(Stage::CpuLimits));
    assert!(r2.invariants_hold());
}

#[test]
fn limit_drift_non_convergence_and_post_boost_drift_halt_honestly() {
    let cooling = factory_cooling(PlatformProfile::Quiet);
    let cpu = cpu_snapshot(
        false,
        "power",
        2,
        Limits {
            stapm_w: 15,
            slow_ppt_w: 15,
            fast_ppt_w: 20,
            tctl_c: 80,
        },
    );

    let (hw, proposal) = fake_setup("render", cooling, &cpu);
    *hw.on_set_epp_done.borrow_mut() = Some(Box::new(|b| {
        b.limits.set(Limits {
            stapm_w: 19,
            slow_ppt_w: 19,
            fast_ppt_w: 20,
            tctl_c: 80,
        });
    }));
    let r = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(r.outcome, Outcome::HaltedAfterWrite);
    assert_eq!(r.failed_stage, Some(Stage::CpuLimits));
    assert!(!r.workload_applied);
    assert!(r.invariants_hold());
    assert!(hw.trace.borrow().iter().all(|e| !e.starts_with("limits:")));

    let (hw2, proposal2) = fake_setup("render", cooling, &cpu);
    hw2.limit_delay.set(5);
    let r2 = execute(Boundary::Simulated, &hw2, &proposal2);
    assert_eq!(r2.outcome, Outcome::HaltedAfterWrite);
    assert_eq!(r2.failed_stage, Some(Stage::CpuLimits));
    assert!(!r2.workload_applied);
    assert!(r2.invariants_hold());

    let (hw3, proposal3) = fake_setup("render", cooling, &cpu);
    *hw3.on_set_boost_on.borrow_mut() = Some(Box::new(|b| {
        b.limits.set(Limits {
            stapm_w: 25,
            slow_ppt_w: 35,
            fast_ppt_w: 40,
            tctl_c: 90,
        });
    }));
    let r3 = execute(Boundary::Simulated, &hw3, &proposal3);
    assert_eq!(r3.outcome, Outcome::HaltedAfterWrite);
    assert_eq!(r3.failed_stage, Some(Stage::CpuBoost));
    assert!(!r3.workload_applied);
    assert!(r3.invariants_hold());
}

#[test]
fn unchanged_platform_and_cooling_still_runs_cooling_gate_and_final_recheck() {
    let cooling = factory_cooling(PlatformProfile::Balanced);
    let cpu = cpu_snapshot(
        false,
        "power",
        2,
        Limits {
            stapm_w: 15,
            slow_ppt_w: 15,
            fast_ppt_w: 20,
            tctl_c: 80,
        },
    );
    let (hw, proposal) = fake_setup("balanced", cooling, &cpu);
    let receipt = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(receipt.outcome, Outcome::Applied);
    assert!(receipt.workload_applied);
    assert!(!receipt.mutations.cooling_mutated);
    assert!(receipt.mutations.cpu_mutated);
    assert!(receipt.verification.cooling_verified_before_cpu);
    assert_eq!(receipt.stages[1].status, StageStatus::SkippedUnchanged);
    assert_eq!(receipt.stages[2].status, StageStatus::SkippedUnchanged);
    assert_eq!(receipt.stages[3].stage, Stage::CoolingGate);
    assert_eq!(receipt.stages[3].status, StageStatus::Passed);
    assert_eq!(receipt.stages[9].stage, Stage::FinalRecheck);
    assert_eq!(receipt.stages[9].status, StageStatus::Passed);
    assert!(receipt.invariants_hold());
}

struct SyntheticHardware {
    root: PathBuf,
    sys: PathBuf,
    cpuinfo: PathBuf,
    ryzen_bin: PathBuf,
    store: PolicyStore,
}

impl Drop for SyntheticHardware {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn write_file(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

fn build_synthetic_hardware(id: &str) -> SyntheticHardware {
    let root = std::env::temp_dir().join(format!("tuf-coord-hw-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let sys = root.join("sys");
    let cpuinfo = root.join("cpuinfo");
    write_file(
        &cpuinfo,
        "model name\t: AMD Ryzen 9 8945H w/ Radeon 780M Graphics\n",
    );
    write_file(
        &sys.join("class/dmi/id/product_name"),
        "ASUS TUF Gaming A15 FA507UI\n",
    );
    write_file(&sys.join("class/dmi/id/board_name"), "FA507UI\n");
    write_file(&sys.join("firmware/acpi/platform_profile"), "quiet\n");
    write_file(
        &sys.join("firmware/acpi/platform_profile_choices"),
        "quiet balanced performance\n",
    );
    let curve = sys.join("devices/platform/asus-nb-wmi/hwmon/hwmon0");
    fs::create_dir_all(sys.join("class/hwmon")).unwrap();
    fs::create_dir_all(&curve).unwrap();
    symlink(&curve, sys.join("class/hwmon/hwmon0")).unwrap();
    write_file(&curve.join("name"), "asus_custom_fan_curve\n");
    let default_curve = CoolingPreset::default().cpu;
    for fan in 1..=2 {
        write_file(&curve.join(format!("pwm{fan}_enable")), "2\n");
        for i in 0..8 {
            write_file(
                &curve.join(format!("pwm{fan}_auto_point{}_temp", i + 1)),
                &format!("{}\n", default_curve.temp_c[i]),
            );
            write_file(
                &curve.join(format!("pwm{fan}_auto_point{}_pwm", i + 1)),
                &format!("{}\n", u16::from(default_curve.duty_percent[i]) * 255 / 100),
            );
        }
    }
    let tach = sys.join("class/hwmon/hwmon1");
    write_file(&tach.join("name"), "asus\n");
    write_file(&tach.join("fan1_label"), "cpu_fan\n");
    write_file(&tach.join("fan1_input"), "2400\n");
    write_file(&tach.join("fan2_label"), "gpu_fan\n");
    write_file(&tach.join("fan2_input"), "2500\n");

    write_file(&sys.join("devices/system/cpu/online"), "0-15\n");
    write_file(
        &sys.join("devices/system/cpu/amd_pstate/status"),
        "active\n",
    );
    write_file(&sys.join("devices/system/cpu/cpufreq/boost"), "0\n");
    for id in 0..16 {
        let p = sys.join(format!("devices/system/cpu/cpufreq/policy{id}"));
        write_file(&p.join("affected_cpus"), &format!("{id}\n"));
        write_file(&p.join("scaling_driver"), "amd-pstate-epp\n");
        write_file(&p.join("scaling_governor"), "powersave\n");
        write_file(&p.join("energy_performance_preference"), "power\n");
        write_file(
            &p.join("energy_performance_available_preferences"),
            "default performance balance_performance balance_power power\n",
        );
        write_file(&p.join("boost"), "0\n");
    }
    let smu = sys.join("kernel/ryzen_smu_drv");
    write_file(&smu.join("drv_version"), "0.1.7\n");
    write_file(&smu.join("smn"), "0\n");
    write_file(&smu.join("pm_table_size"), "4096\n");
    write_file(&smu.join("pm_table"), "0\n");

    let state_file = root.join("limits.txt");
    write_file(&state_file, "15 15 20 80\n");
    let ryzen_bin = root.join("ryzenadj");
    let script = format!(
        "#!/bin/sh\nset -eu\necho 'detected compatible ryzen_smu kernel module' >&2\nstate='{}'\nread -r st sl fa tc < \"$state\"\nif [ \"$1\" = \"--info\" ]; then\n  printf '| STAPM LIMIT | %s.000 | stapm-limit |\\n' \"$st\"\n  printf '| PPT LIMIT SLOW | %s.000 | slow-limit |\\n' \"$sl\"\n  printf '| PPT LIMIT FAST | %s.000 | fast-limit |\\n' \"$fa\"\n  printf '| THM LIMIT CORE | %s.000 | tctl-temp |\\n' \"$tc\"\n  exit 0\nfi\nfor arg in \"$@\"; do\n  case \"$arg\" in\n    --stapm-limit=*) v=${{arg#*=}}; st=$((v/1000)); echo \"Successfully set stapm_limit to $v\" ;;\n    --slow-limit=*) v=${{arg#*=}}; sl=$((v/1000)); echo \"Successfully set slow_limit to $v\" ;;\n    --fast-limit=*) v=${{arg#*=}}; fa=$((v/1000)); echo \"Successfully set fast_limit to $v\" ;;\n    --tctl-temp=*) v=${{arg#*=}}; tc=$v; echo \"Successfully set tctl_temp to $v\" ;;\n    --set-coall=*) v=${{arg#*=}}; echo \"Successfully set coall to $v\" ;;\n    *) exit 1 ;;\n  esac\ndone\nprintf '%s %s %s %s\\n' \"$st\" \"$sl\" \"$fa\" \"$tc\" > \"$state\"\n",
        state_file.display()
    );
    write_file(&ryzen_bin, &script);
    fs::set_permissions(&ryzen_bin, fs::Permissions::from_mode(0o755)).unwrap();

    SyntheticHardware {
        root,
        sys,
        cpuinfo,
        ryzen_bin,
        store: base_store(),
    }
}

impl SyntheticHardware {
    fn run_ryzen_direct(&self, args: &[String]) -> Result<String> {
        self.ryzen_preflight()?;
        let out = std::process::Command::new(&self.ryzen_bin)
            .env_clear()
            .args(args)
            .output()?;
        if !out.status.success()
            || !String::from_utf8_lossy(&out.stderr)
                .lines()
                .any(|line| line == "detected compatible ryzen_smu kernel module")
        {
            return Err(Error::other("RyzenAdj failed or did not confirm ryzen_smu"));
        }
        String::from_utf8(out.stdout).map_err(Error::other)
    }
}

impl Backend for SyntheticHardware {
    fn check_environment(&self) -> Result<()> {
        Ok(())
    }
    fn power_source(&self) -> Result<PowerSource> {
        Ok(PowerSource::Ac)
    }
    fn policy_store(&self) -> Result<PolicyStore> {
        Ok(self.store.clone())
    }
    fn read_cooling(&self) -> Result<cooling::State> {
        hw_cooling::discover(&self.sys, &self.cpuinfo)?.state()
    }
    fn fan_rpm(&self) -> Result<[Option<u32>; 2]> {
        Ok(hw_cooling::rpm(&self.sys))
    }
    fn set_profile(&self, profile: PlatformProfile) -> Result<()> {
        hw_cooling::discover(&self.sys, &self.cpuinfo)?.set_profile(profile)
    }
    fn stage_fan(&self, gpu: bool, fan: FanState) -> Result<()> {
        hw_cooling::discover(&self.sys, &self.cpuinfo)?.stage(gpu, fan)
    }
    fn activate_fan(&self, gpu: bool, enabled: bool) -> Result<()> {
        hw_cooling::discover(&self.sys, &self.cpuinfo)?.enable(gpu, enabled)
    }
    fn ryzen_preflight(&self) -> Result<()> {
        hw_cpu::Ryzen {
            sys: &self.sys,
            program: &self.ryzen_bin,
        }
        .preflight()
    }
    fn read_frequency(&self) -> Result<Frequency> {
        hw_cpu::frequency(&self.sys)
    }
    fn set_boost(&self, on: bool) -> Result<()> {
        let value = if on { "1" } else { "0" };
        for id in 0..16 {
            write_file(
                &self
                    .sys
                    .join(format!("devices/system/cpu/cpufreq/policy{id}/boost")),
                value,
            );
        }
        hw_cpu::boost(&self.sys, on)
    }
    fn set_epp(&self, id: usize, from: &Policy, to: &str) -> Result<()> {
        hw_cpu::set_epp(&self.sys, id, from, to)
    }
    fn set_co(&self, steps: i8) -> Result<()> {
        if Path::new("/run/current-system/sw/bin/timeout").is_file() {
            return hw_cpu::Ryzen {
                sys: &self.sys,
                program: &self.ryzen_bin,
            }
            .co(steps);
        }
        let raw = u32::try_from(i32::from(steps) & 0xfffff).map_err(Error::other)?;
        let out = self.run_ryzen_direct(&[format!("--set-coall={raw}")])?;
        let expected = format!("Successfully set coall to {raw}");
        if out.lines().filter(|line| *line == expected).count() != 1 {
            return Err(Error::other("coall not acknowledged"));
        }
        Ok(())
    }
    fn read_limits(&self) -> Result<Limits> {
        if Path::new("/run/current-system/sw/bin/timeout").is_file() {
            return hw_cpu::Ryzen {
                sys: &self.sys,
                program: &self.ryzen_bin,
            }
            .limits();
        }
        let out = self.run_ryzen_direct(&["--info".into()])?;
        let mut parsed = [None; 4];
        let keys = ["stapm-limit", "slow-limit", "fast-limit", "tctl-temp"];
        for line in out.lines() {
            let cols: Vec<_> = line.split('|').map(str::trim).collect();
            if cols.len() >= 4
                && let Some(idx) = keys.iter().position(|k| *k == cols[3])
            {
                let whole = cols[2]
                    .strip_suffix(".000")
                    .ok_or_else(|| Error::other("fractional limit"))?;
                parsed[idx] = Some(whole.parse::<u16>().map_err(Error::other)?);
            }
        }
        Ok(Limits {
            stapm_w: parsed[0].ok_or_else(|| Error::other("missing stapm"))?,
            slow_ppt_w: parsed[1].ok_or_else(|| Error::other("missing slow"))?,
            fast_ppt_w: parsed[2].ok_or_else(|| Error::other("missing fast"))?,
            tctl_c: u8::try_from(parsed[3].ok_or_else(|| Error::other("missing tctl"))?)
                .map_err(Error::other)?,
        })
    }
    fn set_limits(&self, limits: Limits) -> Result<()> {
        if Path::new("/run/current-system/sw/bin/timeout").is_file() {
            return hw_cpu::Ryzen {
                sys: &self.sys,
                program: &self.ryzen_bin,
            }
            .set_limits(limits);
        }
        let values = [
            u32::from(limits.stapm_w) * 1000,
            u32::from(limits.slow_ppt_w) * 1000,
            u32::from(limits.fast_ppt_w) * 1000,
            u32::from(limits.tctl_c),
        ];
        let args: Vec<_> = ["stapm-limit", "slow-limit", "fast-limit", "tctl-temp"]
            .into_iter()
            .zip(values)
            .map(|(k, v)| format!("--{k}={v}"))
            .collect();
        let out = self.run_ryzen_direct(&args)?;
        for (key, v) in ["stapm-limit", "slow-limit", "fast-limit", "tctl-temp"]
            .into_iter()
            .zip(values)
        {
            let expected = format!("Successfully set {} to {v}", key.replace('-', "_"));
            if out.lines().filter(|line| *line == expected).count() != 1 {
                return Err(Error::other(format!("{key} not acknowledged")));
            }
        }
        Ok(())
    }
    fn wait_ms(&self, _ms: u64) {}
}

#[test]
fn synthetic_sysfs_and_ryzenadj_interfaces_execute_simulated_coordinated_workload() {
    let hw = build_synthetic_hardware("e2e");
    let cooling_before = hw.read_cooling().unwrap();
    let cpu_before = cpu::Snapshot {
        frequency: hw.read_frequency().unwrap(),
        limits: hw.read_limits().unwrap(),
    };
    let mut store = hw.store.clone();
    store.workloads.get_mut("render").unwrap().base.cpu =
        tuf_core::policy::CpuPolicy::Inline(CpuSettings {
            sustained_power_w: 35,
            slow_ppt_w: 35,
            fast_ppt_w: 40,
            temperature_limit_c: 90,
            curve_optimizer_steps: 0,
            boost: true,
            epp: tuf_core::policy::Epp::Performance,
        });
    let proposal = proposal_for(&store, "render", cooling_before, &cpu_before);
    assert!(proposal.increases_cpu_demand);

    let receipt = execute(Boundary::Simulated, &hw, &proposal);
    assert_eq!(receipt.outcome, Outcome::Applied);
    assert!(receipt.workload_applied);
    assert!(receipt.verification.cooling_verified_before_cpu);
    assert!(receipt.mutations.cooling_mutated);
    assert!(receipt.mutations.cpu_mutated);
    assert_eq!(receipt.co_acknowledged, Some(0));
    assert_eq!(receipt.co_readback, None);
    assert!(!receipt.verification.recovery_required);
    assert!(receipt.invariants_hold());

    let observed_cooling = hw.read_cooling().unwrap();
    assert_eq!(observed_cooling, proposal.cooling_desired);
    assert!(observed_cooling.cpu.enabled && observed_cooling.gpu.enabled);
    assert_eq!(hw.read_frequency().unwrap(), proposal.cpu_target.frequency);
    assert_eq!(hw.read_limits().unwrap(), proposal.cpu_target.limits);
}
