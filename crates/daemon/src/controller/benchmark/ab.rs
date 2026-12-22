pub(super) const GATED_WRITE_ERROR: &str =
    "CPU A/B candidate writes are gated pending reviewed restore integration";

pub(super) const fn candidate_write_gate() -> Result<(), &'static str> {
    Err(GATED_WRITE_ERROR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Controller, Paths, benchmark::Active};
    use std::{
        cell::Cell,
        fs::{self, File},
        io::Result as IoResult,
        path::PathBuf,
        sync::{
            MutexGuard,
            atomic::{AtomicBool, AtomicU64, Ordering},
        },
    };
    use tuf_core::{
        benchmark::{
            Conditions, Configuration, PackageMeter, Side,
            ab::{
                AbAbort, AbEnvironmentBackend, AbFailureReason, AbPlan, AbRunResult,
                AbSettingsBackend, AbWorkerBackend, BatchAck, BatchPermit, DriftKind, EnvFailure,
                EnvironmentSnapshot, RestorationStatus, SensorSample, WorkerFailure, run_ab,
            },
        },
        cpu::{Frequency, Limits, Policy, Snapshot},
        graphics::Mode,
        policy::{CpuSettings, Epp, PlatformProfile, PowerSource},
    };
    use tuf_hardware::{cooling, cpu, graphics};

    struct GatedCpuSettings<'a> {
        paths: &'a Paths,
        baseline: Snapshot,
    }

    impl AbSettingsBackend for GatedCpuSettings<'_> {
        fn read_settings(&mut self) -> Result<Snapshot, String> {
            let frequency = cpu::frequency(&self.paths.sys).map_err(|e| e.to_string())?;
            Ok(Snapshot {
                frequency,
                limits: self.baseline.limits,
            })
        }

        fn apply_settings(&mut self, _target: &Snapshot) -> Result<(), String> {
            candidate_write_gate().map_err(str::to_owned)
        }

        fn is_hardware_verified(&self) -> bool {
            false
        }
    }

    struct FakeClock(Cell<u64>);

    impl FakeClock {
        const fn new(start: u64) -> Self {
            Self(Cell::new(start))
        }

        fn now_ms(&self) -> u64 {
            self.0.get()
        }

        fn advance(&self, ms: u64) {
            self.0.set(self.0.get() + ms);
        }
    }

    struct DaemonAbEnvironment<'a> {
        controller: &'a Controller,
        cancel: &'a AtomicBool,
        clock: &'a FakeClock,
        writer: Option<MutexGuard<'a, ()>>,
        file_lock: Option<File>,
        active: Option<Active<'a>>,
    }

    impl<'a> DaemonAbEnvironment<'a> {
        const fn new(
            controller: &'a Controller,
            cancel: &'a AtomicBool,
            clock: &'a FakeClock,
        ) -> Self {
            Self {
                controller,
                cancel,
                clock,
                writer: None,
                file_lock: None,
                active: None,
            }
        }
    }

    impl AbEnvironmentBackend for DaemonAbEnvironment<'_> {
        fn acquire_lock(&mut self) -> Result<(), String> {
            if self.controller.mode != "managed"
                || self.controller.paths.ryzen.is_none()
                || !self.controller.paths.cooling
            {
                return Err("requires Managed with CPU control enabled".to_owned());
            }
            let writer = self
                .controller
                .writer
                .try_lock()
                .map_err(|_| "controller busy".to_owned())?;
            let file_lock = self.controller.paths.lock().map_err(|e| e.to_string())?;
            self.controller
                .benchmark_active
                .store(true, Ordering::Release);
            self.active = Some(Active(&self.controller.benchmark_active));
            self.file_lock = Some(file_lock);
            self.writer = Some(writer);
            Ok(())
        }

        fn release_lock(&mut self) {
            self.active = None;
            self.file_lock = None;
            self.writer = None;
        }

        fn now_ms(&mut self) -> u64 {
            self.clock.now_ms()
        }

        fn sleep_ms(&mut self, ms: u64) -> Result<(), EnvFailure> {
            if self.cancel.load(Ordering::Acquire) {
                return Err(EnvFailure::Cancelled);
            }
            self.clock.advance(ms);
            if self.cancel.load(Ordering::Acquire) {
                return Err(EnvFailure::Cancelled);
            }
            Ok(())
        }

        fn is_cancelled(&mut self) -> bool {
            self.cancel.load(Ordering::Acquire)
        }

        fn check_guards(&mut self) -> Result<(), EnvFailure> {
            self.controller
                .paths
                .benchmark_clear()
                .map_err(|e| EnvFailure::GuardBlocked(e.to_string()))?;
            self.controller
                .window_guard()
                .map_err(|e| EnvFailure::GuardBlocked(e.to_string()))
        }

        fn observe_conditions(&mut self) -> Result<EnvironmentSnapshot, EnvFailure> {
            let cond = self
                .controller
                .paths
                .benchmark_conditions()
                .map_err(|e| EnvFailure::Io(e.to_string()))?;
            let display = graphics::display_context(&self.controller.paths.sys)
                .map_err(|e| EnvFailure::Io(e.to_string()))?;
            let wake_generation = self.controller.wake_generation.load(Ordering::Acquire);
            Ok(EnvironmentSnapshot {
                source: PowerSource::Ac,
                cooling: cond.cooling,
                scaling_bounds_khz: cond.scaling_bounds_khz,
                battery_identity: cond.battery,
                battery_status: cond.status,
                display_routing: display.and_then(|d| d.routing()),
                wake_generation,
            })
        }

        fn read_sensors(&mut self) -> Result<SensorSample, EnvFailure> {
            let sys = &self.controller.paths.sys;
            let tctl_mc = cpu::tctl(sys).map_err(|e| EnvFailure::Io(e.to_string()))?;
            Ok(SensorSample {
                at_ms: self.clock.now_ms(),
                tctl_mc,
                fan_rpm: cooling::rpm(sys),
                package_energy: cpu::package_energy(sys),
                package_meter_available: cpu::package_meter_available(sys),
            })
        }
    }

    struct FakeSettings {
        current: Snapshot,
        applies: usize,
    }

    impl AbSettingsBackend for FakeSettings {
        fn read_settings(&mut self) -> Result<Snapshot, String> {
            Ok(self.current.clone())
        }

        fn apply_settings(&mut self, target: &Snapshot) -> Result<(), String> {
            self.applies += 1;
            self.current = target.clone();
            Ok(())
        }

        fn is_hardware_verified(&self) -> bool {
            false
        }
    }

    struct CallbackWorker<'a, F> {
        clock: &'a FakeClock,
        hook: F,
    }

    impl<F> AbWorkerBackend for CallbackWorker<'_, F>
    where
        F: FnMut(BatchPermit) -> Result<(), WorkerFailure>,
    {
        fn execute_batch(&mut self, permit: BatchPermit) -> Result<BatchAck, WorkerFailure> {
            self.clock.advance(match permit.side {
                Side::Baseline => 25,
                Side::Candidate => 20,
            });
            (self.hook)(permit)?;
            Ok(BatchAck {
                step: permit.step,
                batch: permit.batch,
                correct: true,
            })
        }
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> IoResult<Self> {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tuf-ab-daemon-{}-{}-{id}",
                std::process::id(),
                name
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path)?;
            Ok(Self(path))
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_file(path: &std::path::Path, content: &str) -> IoResult<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, content)
    }

    fn setup_graphics_sysfs(root: &std::path::Path, sys: &std::path::Path) -> IoResult<()> {
        let asus_wmi = sys.join("devices/platform/asus-nb-wmi");
        write_file(&asus_wmi.join("gpu_mux_mode"), "1\n")?;
        write_file(&asus_wmi.join("dgpu_disable"), "0\n")?;
        let firmware = sys.join("class/firmware-attributes/asus-armoury/attributes");
        write_file(&firmware.join("gpu_mux_mode/current_value"), "1\n")?;
        write_file(&firmware.join("dgpu_disable/current_value"), "0\n")?;

        let nv = sys.join("bus/pci/devices/0000:01:00.0");
        write_file(&nv.join("class"), "0x030000\n")?;
        write_file(&nv.join("vendor"), "0x10de\n")?;
        write_file(&nv.join("device"), "0x2860\n")?;
        write_file(&nv.join("power/runtime_status"), "active\n")?;
        fs::create_dir_all(nv.join("drm/card0/card0-eDP-1"))?;
        write_file(&nv.join("drm/card0/card0-eDP-1/status"), "disconnected\n")?;
        write_file(&nv.join("drm/card0/card0-eDP-1/enabled"), "disabled\n")?;
        let drv_nv = root.join("drivers/nvidia");
        fs::create_dir_all(&drv_nv)?;
        std::os::unix::fs::symlink(&drv_nv, nv.join("driver"))?;

        let amd = sys.join("bus/pci/devices/0000:66:00.0");
        write_file(&amd.join("class"), "0x030000\n")?;
        write_file(&amd.join("vendor"), "0x1002\n")?;
        write_file(&amd.join("device"), "0x1900\n")?;
        write_file(&amd.join("power/runtime_status"), "active\n")?;
        fs::create_dir_all(amd.join("drm/card1/card1-eDP-2"))?;
        write_file(&amd.join("drm/card1/card1-eDP-2/status"), "connected\n")?;
        write_file(&amd.join("drm/card1/card1-eDP-2/enabled"), "enabled\n")?;
        let drv_amd = root.join("drivers/amdgpu");
        fs::create_dir_all(&drv_amd)?;
        std::os::unix::fs::symlink(&drv_amd, amd.join("driver"))?;

        Ok(())
    }

    fn setup_thermal_sysfs(sys: &std::path::Path) -> IoResult<()> {
        let hw0 = sys.join("devices/platform/asus-nb-wmi/hwmon/hwmon7");
        fs::create_dir_all(sys.join("class/hwmon"))?;
        write_file(&hw0.join("name"), "asus_custom_fan_curve\n")?;
        std::os::unix::fs::symlink(&hw0, sys.join("class/hwmon/hwmon7"))?;
        for fan in [1, 2] {
            write_file(&hw0.join(format!("pwm{fan}_enable")), "2\n")?;
            for point in 1..=8 {
                write_file(
                    &hw0.join(format!("pwm{fan}_auto_point{point}_temp")),
                    "50\n",
                )?;
                write_file(
                    &hw0.join(format!("pwm{fan}_auto_point{point}_pwm")),
                    "100\n",
                )?;
            }
        }
        let hw1 = sys.join("class/hwmon/hwmon1");
        for (name, val) in [
            ("name", "asus"),
            ("fan1_label", "cpu_fan"),
            ("fan2_label", "gpu_fan"),
            ("fan1_input", "2700"),
            ("fan2_input", "2900"),
        ] {
            write_file(&hw1.join(name), val)?;
        }
        let smu = sys.join("kernel/ryzen_smu_drv");
        for (name, val) in [
            ("drv_version", "0.1.7"),
            ("pm_table", ""),
            ("pm_table_size", ""),
            ("smn", ""),
        ] {
            write_file(&smu.join(name), val)?;
        }
        let hw2 = sys.join("class/hwmon/hwmon2");
        write_file(&hw2.join("name"), "k10temp\n")?;
        write_file(&hw2.join("temp1_label"), "Tctl\n")?;
        write_file(&hw2.join("temp1_input"), "45000\n")?;

        Ok(())
    }

    fn setup_sysfs(root: &std::path::Path) -> IoResult<Paths> {
        let sys = root.join("sys");
        write_file(&sys.join("class/dmi/id/board_name"), "FA507UI\n")?;
        write_file(
            &sys.join("class/dmi/id/product_name"),
            "ASUS TUF Gaming A15 FA507UI\n",
        )?;
        write_file(&root.join("cpuinfo"), "model name\t: AMD Ryzen 9 8945H\n")?;
        write_file(&root.join("boot_id"), "boot-ab-test\n")?;
        write_file(&root.join("fake-ryzenadj"), "not executable")?;
        write_file(&sys.join("class/power_supply/ACAD/type"), "Mains\n")?;
        write_file(&sys.join("class/power_supply/ACAD/online"), "1\n")?;
        write_file(&sys.join("class/power_supply/BAT1/type"), "Battery\n")?;
        write_file(&sys.join("class/power_supply/BAT1/present"), "1\n")?;
        write_file(&sys.join("class/power_supply/BAT1/status"), "Full\n")?;
        write_file(&sys.join("class/power_supply/BAT1/capacity"), "100\n")?;
        write_file(
            &sys.join("class/power_supply/BAT1/charge_control_end_threshold"),
            "80\n",
        )?;
        write_file(&sys.join("firmware/acpi/platform_profile"), "balanced\n")?;
        write_file(
            &sys.join("firmware/acpi/platform_profile_choices"),
            "quiet balanced performance\n",
        )?;
        write_file(
            &sys.join("devices/system/cpu/amd_pstate/status"),
            "active\n",
        )?;
        write_file(&sys.join("devices/system/cpu/online"), "0-15\n")?;
        write_file(&sys.join("devices/system/cpu/cpufreq/boost"), "1\n")?;
        for id in 0..16 {
            let p = sys.join(format!("devices/system/cpu/cpufreq/policy{id}"));
            write_file(&p.join("affected_cpus"), &format!("{id}\n"))?;
            write_file(&p.join("scaling_driver"), "amd-pstate-epp\n")?;
            write_file(&p.join("scaling_governor"), "powersave\n")?;
            write_file(
                &p.join("energy_performance_preference"),
                "balance_performance\n",
            )?;
            write_file(
                &p.join("energy_performance_available_preferences"),
                "power balance_power balance_performance performance\n",
            )?;
            write_file(&p.join("boost"), "1\n")?;
            write_file(&p.join("scaling_min_freq"), "400000\n")?;
            write_file(&p.join("scaling_max_freq"), "5000000\n")?;
        }
        setup_thermal_sysfs(&sys)?;
        setup_graphics_sysfs(root, &sys)?;
        let paths = Paths {
            sys,
            cpuinfo: root.join("cpuinfo"),
            boot: root.join("boot_id"),
            journal: root.join("journal.json"),
            lock: root.join("control.lock"),
            legacy: root.join("legacy"),
            benchmark: root.join("legacy-bench"),
            units: root.join("units"),
            cooling: true,
            ryzen: Some(root.join("fake-ryzenadj")),
            policy: |_| crate::upower::Writers {
                upower: crate::upower::Policy::NoControl {
                    saved_enabled: false,
                },
                asusd: Some(false),
            },
            check_writers: || Ok(()),
            ..Paths::default()
        };
        fs::create_dir_all(&paths.legacy)?;
        fs::create_dir_all(&paths.benchmark)?;
        fs::create_dir_all(&paths.units)?;
        for writer in crate::controller::thermal::WRITERS {
            std::os::unix::fs::symlink("/dev/null", paths.units.join(format!("{writer}.service")))?;
        }
        Ok(paths)
    }

    fn make_plan() -> AbPlan {
        let policy = Policy {
            driver: "amd-pstate-epp".to_owned(),
            governor: "powersave".to_owned(),
            epp: "balance_performance".to_owned(),
            available: vec![
                "power".to_owned(),
                "balance_power".to_owned(),
                "balance_performance".to_owned(),
                "performance".to_owned(),
            ],
            boost: true,
        };
        let freq = Frequency {
            boost: true,
            policies: vec![policy; 16],
        };
        let base_cpu = CpuSettings {
            sustained_power_w: 20,
            slow_ppt_w: 30,
            fast_ppt_w: 35,
            temperature_limit_c: 85,
            curve_optimizer_steps: 0,
            boost: true,
            epp: Epp::BalancePerformance,
        };
        let mut cand_cpu = base_cpu;
        cand_cpu.sustained_power_w = 25;
        let conditions = Conditions {
            machine: "FA507UI-8945H-synthetic".to_owned(),
            bios: "fixture".to_owned(),
            kernel: "test-1".to_owned(),
            gpu_driver: "fixture".to_owned(),
            source: PowerSource::Ac,
            platform: PlatformProfile::Balanced,
            gpu_mode: Mode::Hybrid,
            cooling: "factory".to_owned(),
            gpu_policy: "default".to_owned(),
            display: "internal-60".to_owned(),
            fixture: "pbkdf2-sha256-10k-ring-v1".to_owned(),
            charging: false,
            meter: Some(PackageMeter::CpuPackageCounter),
            threads: 1,
            batches: 4,
        };
        AbPlan {
            baseline: Configuration {
                workload: "compile".to_owned(),
                revision: 1,
                cpu: base_cpu,
                conditions: conditions.clone(),
            },
            candidate: Configuration {
                workload: "compile".to_owned(),
                revision: 2,
                cpu: cand_cpu,
                conditions,
            },
            baseline_snapshot: Snapshot {
                frequency: freq.clone(),
                limits: Limits::from(base_cpu),
            },
            candidate_snapshot: Snapshot {
                frequency: freq,
                limits: Limits::from(cand_cpu),
            },
            repetitions: 3,
            cooldown_timeout_ms: 5_000,
            max_batch_ms: 500,
            max_run_ms: 5_000,
        }
    }

    fn run_with(
        controller: &Controller,
        plan: &AbPlan,
        settings: &mut impl AbSettingsBackend,
        worker: &mut impl AbWorkerBackend,
        cancel: &AtomicBool,
        clock: &FakeClock,
    ) -> Result<AbRunResult, AbAbort> {
        let mut env = DaemonAbEnvironment::new(controller, cancel, clock);
        run_ab(plan, &mut env, settings, worker)
    }

    #[test]
    fn controller_runs_full_ab_with_fake_backends_and_releases_locks() -> IoResult<()> {
        let dir = TempDir::new("happy")?;
        let paths = setup_sysfs(&dir.0)?;
        let controller = Controller::new(paths, "managed");
        let plan = make_plan();
        let clock = FakeClock::new(1_000);
        let cancel = AtomicBool::new(false);
        let mut settings = FakeSettings {
            current: plan.baseline_snapshot.clone(),
            applies: 0,
        };
        let mut worker = CallbackWorker {
            clock: &clock,
            hook: |_| Ok(()),
        };

        let result = run_with(
            &controller,
            &plan,
            &mut settings,
            &mut worker,
            &cancel,
            &clock,
        )
        .unwrap();
        assert!(result.evidence.restoration_verified);
        assert!(!result.evidence.hardware_verified);
        assert!(result.evidence.validate().is_ok());
        assert_eq!(settings.current, plan.baseline_snapshot);
        assert!(!controller.benchmark_active.load(Ordering::Acquire));
        assert!(controller.writer.try_lock().is_ok());
        assert!(controller.paths.lock().is_ok());
        assert!(!dir.0.join("cpu.json").exists());
        Ok(())
    }

    #[test]
    fn gated_settings_backend_refuses_candidate_writes() -> IoResult<()> {
        let dir = TempDir::new("gated")?;
        let paths = setup_sysfs(&dir.0)?;
        let controller = Controller::new(paths, "managed");
        let plan = make_plan();
        let clock = FakeClock::new(1_000);
        let cancel = AtomicBool::new(false);
        let mut settings = GatedCpuSettings {
            paths: &controller.paths,
            baseline: plan.baseline_snapshot.clone(),
        };
        let mut worker = CallbackWorker {
            clock: &clock,
            hook: |_| Ok(()),
        };

        let abort = run_with(
            &controller,
            &plan,
            &mut settings,
            &mut worker,
            &cancel,
            &clock,
        )
        .unwrap_err();
        assert!(matches!(
            abort.reason,
            AbFailureReason::SettingsApplyFailed {
                side: Side::Candidate,
                ref detail
            } if detail == GATED_WRITE_ERROR
        ));
        assert!(!controller.benchmark_active.load(Ordering::Acquire));
        assert!(controller.writer.try_lock().is_ok());
        Ok(())
    }

    #[test]
    fn controller_lock_contention_and_legacy_marker_block_ab() -> IoResult<()> {
        let dir = TempDir::new("locks")?;
        let paths = setup_sysfs(&dir.0)?;
        let controller = Controller::new(paths, "managed");
        let plan = make_plan();
        let clock = FakeClock::new(1_000);
        let cancel = AtomicBool::new(false);
        let mut settings = FakeSettings {
            current: plan.baseline_snapshot.clone(),
            applies: 0,
        };
        let mut worker = CallbackWorker {
            clock: &clock,
            hook: |_| Ok(()),
        };

        let held = controller.writer.try_lock().unwrap();
        let abort = run_with(
            &controller,
            &plan,
            &mut settings,
            &mut worker,
            &cancel,
            &clock,
        )
        .unwrap_err();
        assert!(matches!(
            abort.reason,
            AbFailureReason::LockContention { .. }
        ));
        assert_eq!(settings.applies, 0);
        drop(held);

        write_file(&controller.paths.benchmark.join("active.json"), "{}")?;
        let abort = run_with(
            &controller,
            &plan,
            &mut settings,
            &mut worker,
            &cancel,
            &clock,
        )
        .unwrap_err();
        assert!(matches!(abort.reason, AbFailureReason::GuardBlocked { .. }));
        assert_eq!(settings.applies, 0);
        assert!(!controller.benchmark_active.load(Ordering::Acquire));
        Ok(())
    }

    #[test]
    fn sysfs_thermal_wake_and_cancel_abort_and_verify_restore() -> IoResult<()> {
        let dir = TempDir::new("drift")?;
        let paths = setup_sysfs(&dir.0)?;
        let sys = paths.sys.clone();
        let controller = Controller::new(paths, "managed");
        let plan = make_plan();
        let clock = FakeClock::new(1_000);
        let cancel = AtomicBool::new(false);
        let mut settings = FakeSettings {
            current: plan.baseline_snapshot.clone(),
            applies: 0,
        };
        let mut worker = CallbackWorker {
            clock: &clock,
            hook: |permit: BatchPermit| {
                if permit.step == 1 && permit.batch == 2 {
                    controller.wake_generation.fetch_add(1, Ordering::Release);
                }
                Ok(())
            },
        };
        let abort = run_with(
            &controller,
            &plan,
            &mut settings,
            &mut worker,
            &cancel,
            &clock,
        )
        .unwrap_err();
        assert!(matches!(
            abort.reason,
            AbFailureReason::Drift {
                drift: DriftKind::SystemWake,
                ..
            }
        ));
        assert_eq!(abort.restoration, RestorationStatus::Verified);
        assert_eq!(settings.current, plan.baseline_snapshot);

        let mut worker = CallbackWorker {
            clock: &clock,
            hook: |permit: BatchPermit| {
                if permit.step == 1 && permit.batch == 2 {
                    let _ = fs::write(sys.join("class/hwmon/hwmon2/temp1_input"), "92000\n");
                }
                Ok(())
            },
        };
        let abort = run_with(
            &controller,
            &plan,
            &mut settings,
            &mut worker,
            &cancel,
            &clock,
        )
        .unwrap_err();
        assert!(matches!(
            abort.reason,
            AbFailureReason::Drift {
                drift: DriftKind::ThermalCutoff,
                ..
            }
        ));
        assert_eq!(abort.restoration, RestorationStatus::Verified);
        assert!(!controller.benchmark_active.load(Ordering::Acquire));
        Ok(())
    }
}
