# Control map

[Roadmap](docs/architecture/roadmap.md) · [Decisions](docs/architecture/decisions.md) · [Historical baseline](docs/evidence/fa507ui-baseline.md) · [Handoff](HANDOFF.md)

The table tracks the **new** controller, not what the existing applications can do. All rows have design decisions. Record progress as discovered → investigated → designed → implemented → offline tested → integrated → hardware verified → recovery verified → owned → complete. Split out individual controls before granting ownership. No live verification by inference from previous tools.

| Capability | Previous path / reference | Intended owner or backend | Evidence / open gate |
|---|---|---|---|
| Identity, supply, platform observation | `power::check_model`, `power::supply` | passive sysfs | `discovery::snapshot` integrated and offline tested; AC and both offline UCSI ports observed live; USB-C negotiation untested |
| Charge threshold | asusd, UPower | native battery (temporary Managed) | [Set, controller restart and restore](docs/evidence/controller.md#physical-battery-test--2026-12-19) and [UPower handoff](docs/evidence/controller.md#physical-upower-handoff--2026-12-19) verified on AC; barrel disconnect/reconnect verified below; suspend, USB-C and cold boot pending |
| Conservation and one-time full charge | asusd `one_shot_full_charge`, `restore_charge_limit` | `charging::FullCharge`, `controller::conservation` | [Offline checks](docs/evidence/controller.md#one-time-full-charge); [save, restart, cancel and automatic unplug restoration](docs/evidence/controller.md#physical-one-time-charge-and-barrel-adapter--2026-12-19) verified live; timer-only expiry verified in VM |
| Typed workloads and policy engine | legacy v1 `Config`, `Profile`, `Fan` | `tuf_core::policy`, `controller::policy`, `tufctl policy` | [Offline and VM verified](docs/evidence/controller.md#typed-workloads-migration-and-execution-planner-m4); versioned v2 store, presets, variants, dry-run/backed-up v1 migration, bounded history, export and read-only execution planner; hardware execution remains blocked for unowned domains |
| CPU boost / EPP | `power::apply`, `epps` | native policy | passive boost discovery only; test per-policy rollback |
| CPU limits / CO | RyzenAdj `lib/api.c` | RyzenAdj then validated SMU | no CO readback; firmware values exceed workload bounds |
| Platform / custom fans | asusd `ctrl_platform.rs`, `rog-profiles` | ACPI / hwmon | passive flags only; verify both after platform writes |
| GPU clocks, V/F and caps | LACT `gpu_controller/nvidia.rs` | delegated then NVML where supported | avoid default-profile carryover; GPU rollback missing |
| Dynamic Boost | ASUS, supergfxd, nvidia-powerd | coordinated service | ceiling changed; actual allocation unproven |
| Radeon / NVIDIA monitoring | kernel, NVML | passive-aware telemetry | validate sleep behavior |
| GPU switching | supergfxctl `actions.rs` | supergfxd | logout/reboot and pending state; manual only |
| Display / VRR | Niri IPC | session agent | discover connector, rollback, preserve layout |
| Overdrive / lighting | ASUS Armoury, `rog-aura` | firmware / LED | RGB write-only, visual confirmation needed |
| Application rules / pin | `Config::select`, Niri IPC | policy resolver | existing pin ignored |
| Benchmarks | host `tuf-bench` | exclusive user session | separate markers and divergent CO bounds |
| Recovery | legacy `safe`, `recover` | standalone `tuf-recover` + `tuf-recovery` specialisation | [Offline and VM verified](docs/evidence/controller.md#independent-recovery--tuf-recover-and-tuf-recovery); disables boost and custom fan curves with independent readback without touching state; physical recovery boot pending |
