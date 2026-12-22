# 09-backend-retirement: Selective backend retirement (M7 / M11)

## Scope

This lane implements the bounded **09-backend-retirement** objective for the ASUS TUF A15 FA507UI (Ryzen 9 8945H, RTX 4070 Mobile, Radeon 780M, x86_64 NixOS) on branch `review/09-backend-retirement` (branched from `d98a554`).

- **Strict offline / VM scope:** No host changes, no `pkexec`/`sudo`, no live service operations, no live controller requests, no hardware writes, no tuning, no stress tests, no reboots, no MUX switching and no host NixOS deployment. Current laptop generation 66 is legacy and is not this checkout.
- **No premature retirement or default changes:** No backend is removed, disabled, masked by default, deployed or replaced on the host. Policy follows [ADR 0001](../adr/0001-single-authority.md) (*own policy, not every driver*) and [ADR 0002](../adr/0002-separate-boot-environments.md) (*separate observation, baseline, management and recovery*).
- **Concrete ownership and lifecycle gaps closed in this branch:**
  1. `nix/specialisations.nix`: excluded `services.tuned.enable = lib.mkForce false` in `isolated` (`tuf-baseline` and `tuf-managed`), closing an inconsistency with `nix/central.nix` assertions and `nix/console-isolation.nix`.
  2. `crates/daemon/src/upower.rs` (enforced by `crates/daemon/src/controller/conservation.rs` and `crates/daemon/src/controller.rs`): extended `upower::Writers` with runtime `org.freedesktop.systemd1` inspection of non-D-Bus and lifecycle battery charge writers (`tlp.service`, `asusd.service`, `asus-shutdown.service`), closing a gap where an active or pending `tlp.service` (which has no D-Bus service name) or starting/stopping ASUS unit bypassed `conservation.rs::guard()` in battery-only Managed mode.
  3. `crates/daemon/src/controller/powerd/system.rs` and `crates/daemon/src/controller/graphics.rs`: extracted pure, unit-tested `evaluate_writers` and added lifecycle transition guards for `sleep.target`, `shutdown.target`, and `systemd-backlight@leds:asus::kbd_backlight.service` (preserving steady-state `active/exited` while refusing `activating`/`deactivating`/`reloading`/pending transitions).
- **Out of scope:** No edits to shared `HANDOFF.md`, `CONTROL_MAP.md`, `README.md`, `docs/architecture/roadmap.md`, `docs/evidence/milestones.md`, lane 05's control map (`crates/daemon/src/controller/control_map.rs`), lane 10's image, or unrelated dependencies.

## Reference and evidence

### Upstream reference inventory (read-only)

Inspected read-only from `../tuf-control-sources/README.md` and `../tuf-control-sources/audit/*.md` (audit notes are historical observations, **not** live verification for this checkout; no upstream code was copied; original TUF Control code remains MIT):

| Reference | Pinned revision / version | License | Key entry points traced | Expected policy / lifecycle behavior | Prior evidence & remaining differences |
| --- | --- | --- | --- | --- | --- |
| `asusctl` / `asusd` / `asus-shutdown` | `6.5.0` (`ec09e7629da3e4081d9c342e7f323e30158cccfd`) | MPL-2.0 | `asusd/src/ctrl_platform.rs::{reload,update_policy_ac_or_bat,create_tasks,restore_charge_limit,write_platform_profile,reapply_fan_curves}`, `ctrl_fancurves.rs`, `aura_laptop/trait_impls.rs::{reload,create_tasks,set_brightness}`, `asus_armoury.rs`, `asus-shutdown/src/main.rs` | Startup restores charge threshold, firmware settings, curves, keyboard brightness/RGB; missing curves cycle profiles. AC/DC and wake reapply fans, charge limit, brightness and toggle `nvidia-powerd`. `asus-shutdown` applies queued GPU/MUX firmware writes on `PrepareForShutdown`. Disabling automatic profiles/EPP does **not** make `asusd` passive. | Physical AC trials passed for battery ([M2](../evidence/controller.md)), platform/fans + s2idle ([M5](../evidence/cooling.md)), and keyboard/overdrive ([M7](../evidence/accessories.md)). Cold boot, USB-C, battery-source cooling, keyboard lifecycle and shutdown remain unverified without `asusd`. |
| `supergfxctl` / `supergfxd` | `5.2.7` (`a86383e1b2f32d4f87f8dd47f0d6b06690877c64`) | MPL-2.0 | `src/daemon.rs`, `src/controller.rs::reload`, `src/actions.rs`, `src/special_asus.rs`, `src/config.rs::create_modprobe_conf`, `nix/supergfxctl/{default,staging,fa507ui,readback}.nix` | Stock `supergfxd` reconciles firmware, modprobe, Vulkan ICD, runtime PM and `nvidia-powerd` on startup; resume reasserts `dgpu_disable` with ASUS hotplug; Integrated can stop display manager / SIGKILL NVIDIA clients with hardcoded 30 s timeout. Pinned FA507UI backend (`nix/supergfxctl/`) restricts to explicit Hybrid/Dedicated staging only. | Physical Dedicated ↔ Hybrid ↔ Dedicated round trip completed, but **live dGPU re-enable failed** despite clear flags; SAFE reboot restored the pair ([M8](../evidence/graphics.md)). Revised deferred MUX receipt is VM-tested only. |
| `LACT` / `lactd` | `v0.10.1` (`30dc182391e2c002f6f7c988e76aa477a4772aa2`) | MIT | `lact-daemon/src/server/handler.rs`, `src/suspend.rs`, `src/system.rs` (DRM udev), `src/server/gpu_controller/nvidia.rs`, `nvidia/nvapi.rs` | Applies persisted `/etc/lact/config.yaml` (including non-stock default V/F curve and +500 MHz memory offset on host) at startup, DRM hotplug and resume (`PrepareForSleep` with `start=false`); resets clocks first and can overwrite power caps. V/F curves rely on undocumented NVAPI. | Read-only profile metadata, opt-in curve inspection and offline V/F drafts only ([M8](../evidence/graphics.md)). Real NVML/NVAPI V/F writes and rollback unverified. |
| `RyzenAdj` & `ryzen_smu` | `v0.19.0` (`ea71739b4a3e1a0a624dfd1c9c268a31cb2a4182`) / `0.1.7` (`d2983668300dd2a598e5a7dc40e71ce0678cc270`) | CLI GPL-2.0, lib LGPL-3.0 / `ryzen_smu` GPL-2.0 | `RyzenAdj/lib/api.c`, `lib/linux/osdep_linux_smu_kernel_module.c`, `ryzen_smu/{drv.c,smu.c}` | `RyzenAdj` executes sequential, non-transactional Hawk Point SMU mailbox writes via raw SMN + PM-table sysfs (no built-in persistence). `ryzen_smu` exposes shared global sysfs state and has an upstream non-OK retry fall-through defect (`smu.c:200–244`). | Physical manual AC limits + planned reduction + same-boot restore verified ([M6](../evidence/cpu.md)). CO zero acknowledged only (no voltage readback); negative CO, wake, power transitions and fault recovery remain open. |
| `niri` | `v26.04` (`8ed0da44d974c32c6877d2f4630c314da0717ecb`) | GPL-3.0-or-later | `niri-ipc/src/lib.rs`, `src/ipc/server.rs`, `src/backend/tty.rs` | User-session compositor owning outputs, modes, VRR and `~/.config/niri/config.kdl` persistence. IPC requests are transient and acknowledged before apply. Independent JSON IPC used in `crates/session` to keep MIT. | Physical 165 → 60 → 165 Hz and VRR rollback verified on AC ([M7](../evidence/display.md)). Desktop panel brightness stays with Niri/Noctalia. |
| `nvidia-powerd` & NVIDIA drivers | Driver `615.78.08` (`open-gpu-kernel-modules` `1a82fbfda8f321b056eb3568850f9316c5e465c5`, `nvidia-settings` `ac85dc0b7dc4b6dd4fdcd734ccf8146581b3a160`); `nvidia-powerd` proprietary | Kernel MIT/GPL-2.0; `nvidia-settings` GPL-2.0; `nvidia-powerd` proprietary | `nix/central.nix` (`tuf-powerd@.service`), `crates/daemon/src/controller/powerd/system.rs` | Proprietary daemon managing Dynamic Boost ceiling via `nvidia.powerd.server`. Stock `nvidia-powerd.service` is also started/stopped by `asusd` and `supergfxd`. Central controller wraps it in bounded `tuf-powerd@<uuid>.service` (`RuntimeMaxSec=16`, `Conflicts=sleep.target`, `StopPropagatedFrom=tuf-controld.service`). | Bounded physical Dynamic Boost trial and return verified on AC ([M8](../evidence/graphics.md)). FurMark renderer failed (exit 139) and integrated telemetry aborted; no general production replacement exists. |
| `UPower` | `1.91.5` (NixOS host package) | GPL-2.0-or-later | `src/up-device-battery.c`, `src/linux/up-device-supply-battery.c`, `nix/charge-isolation.nix`, `crates/daemon/src/upower.rs` | Restores `ChargeThresholdEnabled` on battery presence/add and handles `EnableChargeThreshold`. `nix/charge-isolation.nix` strips `CHARGE_LIMIT` on FA507UI in `baseline`/`managed`/`recovery`, keeping UPower for telemetry and critical battery actions. | Physical UPower handoff and AC charge limit/one-time full charge verified ([M2](../evidence/controller.md)). Cold boot, suspend, USB-C and timer-only expiry unverified on hardware. |
| `systemd-backlight@*` | systemd (NixOS host) | LGPL-2.1-or-later | `systemd-backlight@leds:asus::kbd_backlight.service`, `systemd-backlight@backlight:*.service` | Oneshot (`RemainAfterExit=yes`): loads saved brightness at boot (`ExecStart`) and saves current brightness at shutdown (`ExecStop`). Separate lifecycle writer, not a continuous loop. | Observed `active/exited` on host ([M7](../evidence/accessories.md)). Must be preserved; never claim cross-boot ownership of keyboard or panel brightness without explicit lifecycle handoff. |
| `tuf-bench` | Nix store copy (not Git) | No license supplied (do not copy) | `tuf-bench.py`, `benchlog.py`, `/var/lib/tuf-bench/active.json` | Root CO comparison tool sharing `/run/tuf-control.lock` and writing `/var/lib/tuf-bench/active.json` interruption marker. Divergent CO bounds vs central policy. | Interruption marker blocks Managed tuning (`crates/daemon/src/main.rs::benchmark_clear`). Supervised current-settings baseline exists; no A/B replacement yet ([M10](../evidence/benchmarks.md)). |

### Lifecycle writer audit across all six phases

Checking only currently active daemons misses oneshot, udev, sleep, backlight and shutdown writers:

1. **Startup (boot):**
   - `asusd.service` restores charge threshold, firmware attributes, fan curves (cycling profiles if missing) and keyboard brightness/RGB.
   - `tlp.service` applies battery charge thresholds and CPU/power tuning (`RemainAfterExit=yes`, no D-Bus name).
   - `lactd.service` applies `/etc/lact/config.yaml` (non-stock V/F curve and memory offset on host).
   - `supergfxd.service` reconciles MUX/dGPU firmware, modprobe rules, Vulkan ICD, runtime PM and `nvidia-powerd.service`.
   - `upower.service` restores enabled charge threshold if `CHARGE_LIMIT` is present.
   - `systemd-backlight@leds:asus::kbd_backlight.service` and `systemd-backlight@backlight:*` load saved LED/panel brightness.
   - Legacy `tuf-initialize.service` writes `0 > /sys/devices/system/cpu/cpufreq/boost` and (with `takeOwnership`) patches `/etc/asusd/asusd.ron`; `tuf-restore.service` runs `tuf-controld auto`.
   - `tuned.service`, `power-profiles-daemon.service`, `auto-cpufreq.service` apply platform/CPU governor/EPP policies.
2. **Power events (AC / battery / USB-C):**
   - `asusd` reacts to power supply events (`update_policy_ac_or_bat`, `restore_charge_limit`, `nvidia-powerd` start/stop).
   - `tlp` udev rules reapply power and battery thresholds.
   - Legacy udev rule (`nix/module.nix:78`) restarts `tuf-power.timer` (4 s debounce) -> `tuf-restore.service`.
   - Central udev rule (`nix/central.nix:72`) runs `tuf-controld power-event` (updates passive snapshot + conservation reconcile; no automatic workload apply).
3. **Sleep / Resume (`s2idle` / hibernate):**
   - `asusd` `create_tasks` restores charge limit, keyboard brightness and (on supply change) platform/curves/PPT.
   - `lactd` `suspend.rs` reapplies GPU clocks/V/F/power cap on `PrepareForSleep(false)`.
   - `supergfxd` reasserts `dgpu_disable` on resume when `hotplug_type = Asus`.
   - `tlp` sleep hooks reapply battery/power settings on resume.
   - Legacy `tuf-restore.service` is `WantedBy=suspend.target hibernate.target hybrid-sleep.target suspend-then-hibernate.target`.
   - Central `tuf-resample.service` runs `tuf-controld resume-event` (passive refresh + drift check only, never rewrites drifted cooling/CPU).
   - Central `tuf-powerd@.service` declares `Conflicts=sleep.target` and `Before=sleep.target`.
   - **New guard in this branch:** `powerd/system.rs::evaluate_writers` now refuses native hardware writes whenever `sleep.target` is active, transitioning, or has a pending job.
4. **Display backlight and keyboard backlight:**
   - Panel backlight (`amdgpu_bl*` / `nvidia_*` / `systemd-backlight@backlight:*`) is owned by Niri/Noctalia and `systemd-backlight`; intentionally unowned by TUF Control, with no recovery TTY handler.
   - Keyboard backlight (`asus::kbd_backlight/brightness`) has **two** distinct external writers: `asusd` (`aura_laptop` on boot/wake/events) and `systemd-backlight@leds:asus::kbd_backlight.service` (`load` on boot, `save` on shutdown).
   - **New guard in this branch:** `powerd/system.rs::evaluate_writers` permits steady-state `systemd-backlight@leds:asus::kbd_backlight.service` (`active/exited` with no pending job) while refusing writes if it is `activating`, `deactivating`, `reloading`, `active/running`, or has a pending job.
5. **Shutdown:**
   - `asus-shutdown.service` applies queued Armoury GPU/MUX firmware writes on `PrepareForShutdown` (conflicts with `supergfxd`).
   - `asusd.service` restores charge threshold on shutdown (`create_tasks`).
   - `systemd-backlight@leds:asus::kbd_backlight.service` and `systemd-backlight@backlight:*` persist current brightness on `ExecStop`.
   - Legacy `tuf-clean-shutdown.service` runs `tuf-controld shutdown` (`ExecStop`) to clear `/var/lib/tuf-control/undervolted`.
   - **New guard in this branch:** `powerd/system.rs::evaluate_writers` refuses native writes whenever `shutdown.target` is active, transitioning, or has a pending job, and `upower.rs` now checks `asus-shutdown.service` alongside `tlp.service` and `asusd.service`.
6. **Recovery:**
   - `tuf-recovery` specialisation (`nix/recovery.nix`, `nix/console-isolation.nix`) boots to `multi-user.target` with `tuf_control.recovery=1`, masks all 16 tuning/controller units (`crates/recovery/src/gate.rs::UNITS`), omits `tuf-controld` and GUI, and installs only `tuf-recover`.
   - `tuf-recover safe` requires root, `tuf_control.recovery=1`, exclusive `/run/tuf-control.lock`, all 16 units `LoadState=masked` & `ActiveState=inactive`, and absent controller sockets before disabling boost and releasing custom fan curves.

### Backend-by-backend Keep / Retire / Block Matrix

Verdict legend:
- **RETIRE_POLICY (BLOCKED):** Policy writer intended for retirement in Managed mode, currently blocked on listed physical/lifecycle proof. Never remove on host until gate passes.
- **KEEP_EXECUTOR:** Retained execution backend or kernel/firmware interface; TUF Control owns policy/orchestration, not the driver/executor.
- **KEEP_EXTERNAL:** Capability intentionally remains outside TUF Control.
- **BLOCK_CONCURRENT:** External competing policy writer that must remain excluded (via NixOS assertions, masks and runtime guards) rather than co-writing.

| Backend / Unit | Capability | Role | Verdict | Lifecycle write phases | Necessary proof before retirement / change | Reversal / rollback path | No-double-writer guard |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `asusd.service` + `asusctl` | Battery charge, platform profile, fan curves, panel overdrive, keyboard brightness/RGB, `nvidia-powerd` toggle | Policy writer + D-Bus executor | **RETIRE_POLICY (BLOCKED)** | Startup, AC/DC, wake, shutdown | Prove cold boot, battery/USB-C cooling & charge transitions, s2idle/wake, shutdown and clean recovery on one Managed build without `asusd`; verify keyboard backlight lifecycle handoff (Proposals 1–3). | Re-enable `services.asusd.enable = true` (or boot legacy generation 66) with backed-up `/etc/asusd/asusd.ron.before-tuf`. | NixOS assertion (`!asusd.enable`), `Conflicts=`, mask in `nativeCooling`/`recovery`, runtime `xyz.ljones.Asusd` D-Bus check (`upower.rs`, `powerd/system.rs`, `graphics/switch.rs`) + `asusd.service` systemd1 check (added here). |
| `asus-shutdown.service` | Deferred ASUS Armoury MUX/dGPU shutdown writes | Shutdown policy writer | **RETIRE_POLICY (BLOCKED)** | Shutdown (`PrepareForShutdown`) | Retired alongside `asusd.service` once Proposal 1 passes and M8 MUX ownership is settled. | Restored with `services.asusd.enable = true` / previous NixOS generation. | Masked in `nativeCooling`/`recovery`; checked at runtime in `powerd/system.rs`, `graphics.rs`, `lact.rs` and now `upower.rs` (charge guard). |
| `upower.service` (`CHARGE_LIMIT` policy) | Battery charge threshold policy vs telemetry/critical action | Telemetry executor (KEEP) / charge policy (ISOLATE) | **KEEP_EXECUTOR** (telemetry) / **ISOLATE_POLICY** (charge) | Battery presence/add, D-Bus `EnableChargeThreshold` | Physical AC handoff verified; still need cold boot, s2idle, USB-C and timer-only expiry on hardware (Proposal 3). Never uninstall UPower. | Remove `nix/charge-isolation.nix` rule (or boot `observe`/`legacy` generation) and restart `upower.service`. | `nix/charge-isolation.nix` strips `CHARGE_LIMIT` on FA507UI; `upower.rs` checks `ChargeThresholdSupported` without activating UPower and blocks writes if `Competing` or `Unavailable`. |
| `tlp.service` (+ `tlp-sleep` / udev) | Battery charge thresholds, CPU/power tuning | Competing policy writer | **BLOCK_CONCURRENT** | Startup, AC/DC udev, sleep/resume | Never co-write with TUF Control. No retirement work needed beyond maintaining exclusion. | Host choice: disable `services.tuf-control` isolated mode if returning to TLP. | NixOS assertion (`!tlp.enable`), `specialisations.nix` force-off, `Conflicts=`, mask in `nativeCooling`/`recovery`, runtime check in `powerd/system.rs` and now `upower.rs` (added here). |
| `tuned.service`, `power-profiles-daemon.service`, `auto-cpufreq.service`, `gamemoded` | Platform profile, CPU governor/EPP | Competing policy writers | **BLOCK_CONCURRENT** | Startup, AC/DC, session/game launch | Maintain exclusion in `baseline`, `nativeCooling`, `specialisations` and `recovery`. | Host choice: boot non-isolated generation. | NixOS assertions (`central.nix`), `specialisations.nix` force-off (including `tuned` fixed in this branch), masks in `nativeCooling`/`recovery`, runtime check in `powerd/system.rs` (`gamemoded` is user-session, gated by NixOS assertion). |
| Legacy TUF units (`tuf-initialize`, `tuf-restore`, `tuf-power.timer`, `tuf-clean-shutdown`, `tuf-controld.socket/@`) | Legacy boot boost-off, `asusd.ron` patching, auto-restore, shutdown CO cleanup | Legacy policy writer | **RETIRE_POLICY (BLOCKED)** | Startup, AC/DC (4 s timer), wake, shutdown | M12 single-build acceptance: clean Managed boot, central udev, wake, shutdown, interruption and independent recovery without legacy scripts or temporary masks (Proposal 4). | Boot legacy generation 66 or set `services.tuf-control.mode = "legacy"`. | `nix/central.nix` omits legacy units in central modes and masks `tuf-restore`/`tuf-initialize`/`tuf-controld.socket/@` in `nativeCooling`; `powerd/system.rs` blocks active/pending legacy units and `/run/tuf-control.sock`; `recovery/gate.rs` requires all 6 masked. |
| `systemd-backlight@leds:asus::kbd_backlight.service` | Keyboard LED brightness persistence across reboot | Boot/shutdown lifecycle writer | **KEEP_EXTERNAL** (until M7 lifecycle handoff) | Startup (`load`), shutdown (`save`) | Do not mask or retire until cross-boot keyboard brightness ownership is explicitly designed and verified (Proposal 2). | Unit remains enabled and intact; saved state under `/var/lib/systemd/backlight/` preserved. | `powerd/system.rs::evaluate_writers` (added here) allows steady-state `active/exited` and refuses writes during `activating`/`deactivating`/`reloading`/pending transitions. |
| `systemd-backlight@backlight:*` + Niri/Noctalia | Internal panel brightness | External desktop/lifecycle owner | **KEEP_EXTERNAL** | Startup, desktop session, shutdown | Explicitly out of scope for TUF Control (no recovery TTY brightness handler). | N/A (never owned by TUF Control). | TUF Control performs zero writes to `/sys/class/backlight/*`. |
| `niri` (via unprivileged `tuf-session`) | Output discovery, refresh rate, VRR | Retained compositor executor | **KEEP_EXECUTOR** | Desktop session IPC (transient) | Physical AC refresh and VRR rollback verified; external outputs and persistence remain unowned. | Transient IPC reverts automatically on 15 s expiry or `~/.config/niri/config.kdl` reload. | Unprivileged user service (`tuf-session`), `display_policy` acquires `/run/tuf-control.lock` and checks benchmark/powerd markers before permitting trials. |
| `RyzenAdj` + `ryzen_smu` | Hawk Point CPU STAPM/PPT/Tctl/CO | Retained SMU executor | **KEEP_EXECUTOR** (revisit only in M11 with evidence) | On-demand manual AC transaction only (no persistence) | Direct Rust SMU replacement is blocked until `ryzen_smu` non-OK response fall-through (`smu.c:200–244`) is resolved and M6 wake/fault/CO gates pass. | Keep `TUF_RYZENADJ` adapter or boot legacy generation; `tuf-recover safe` disables boost. | Shared `/run/tuf-control.lock`, `thermal::isolated()`, `check_native_writers()`, `benchmark_clear()`, `legacy_clear()`, `cpu_blocks_cooling()`. |
| `lactd.service` (LACT 0.10.1) | NVIDIA GPU V/F curve, clocks, PowerMizer, power cap | Policy writer + NVAPI executor | **KEEP_EXECUTOR** (BLOCKED on M8 V/F) | Startup, DRM hotplug, resume (`PrepareForSleep`) | Retain for V/F tuning until independent NVML/NVAPI readback, write verification and timed rollback are proven on FA507UI (lane 08 / M8). | Keep `services.lact.enable = true` in non-cooling modes or boot generation 66 with `/etc/lact/config.yaml`. | Mutually exclusive with `baseline` and `nativeCooling` via NixOS assertions, masks (`central.nix`) and runtime `check_writers()`; `privateLactAudit` isolates socket when opted in. |
| `supergfxd.service` (stock 5.2.7 vs pinned FA507UI staging) | Hybrid ↔ Dedicated MUX staging | Retained switching executor (pinned) / policy writer (stock) | **KEEP_EXECUTOR (PINNED, BLOCKED)** / **RETIRE_STOCK (BLOCKED)** | Startup, resume (stock Asus hotplug), explicit switch | Stock `supergfxd` conflicts with central isolation; pinned `nix/supergfxctl/` requires physical verification of deferred MUX readback and live dGPU return recovery (lane 08 / M8). | Boot generation 66 (`services.supergfxd.enable = true`) or `tuf-recovery` console boot. | NixOS assertion rejects `graphicsSwitch` with stock `supergfxd.enable`; `switch.rs` pins executable path, PID, `asusd_owner == Some(false)` and unresolved attempt journals. |
| `nvidia-powerd.service` (stock) vs `tuf-powerd@.service` | NVIDIA Dynamic Boost ceiling | Proprietary runtime executor | **KEEP_EXECUTOR** (bounded trial only) | Continuous while running; stopped before `sleep.target` | Proprietary binary cannot be reimplemented; retain bounded `tuf-powerd@.service` wrapper until M8/M10 workload & render stability gates close. | Stop `tuf-powerd@*`, verify bus release + 55 W ceiling, or boot generation 66. | NixOS assertion requires `hardware.nvidia.dynamicBoost.enable = false`; `nvidia-powerd.service` masked in `trial`/`recovery`; `powerd/system.rs` checks unit fragment, PID/InvocationID, `RuntimeMaxUSec=16s` and `asusd`/writer exclusion. |
| `tuf-bench` | Legacy root CO A/B benchmark | External root tool | **BLOCK_CONCURRENT** (until M10 A/B) | On-demand root invocation | Retain block until M10 supervised A/B runner with verified cancellation and restoration replaces it (lane 07). | Do not run concurrently with Managed tuning; clear/inspect `/var/lib/tuf-bench/active.json` explicitly. | Shared `/run/tuf-control.lock` and `benchmark_clear()` check on `/var/lib/tuf-bench/active.json`. |

### Deliberate differences and closed gaps

1. **`nix/specialisations.nix` (`services.tuned.enable = lib.mkForce false`):** Aligns `tuf-baseline` and `tuf-managed` with `nix/central.nix` assertions and `nix/console-isolation.nix`. Does not alter the parent system configuration.
2. **`crates/daemon/src/upower.rs` (`Writers::charge_service`):** Queries `org.freedesktop.systemd1.Manager.ListUnitsByPatterns` on the existing system D-Bus connection for `["tlp.service", "asusd.service", "asus-shutdown.service"]`. Any unit with a pending job or `ActiveState` outside `inactive`/`failed` sets `charge_service = Some(true)` (`owner: "shared"`, `writable: false`); systemd1 query failure sets `charge_service = None` (`owner: "unknown"`, `writable: false`). Preserves UPower and `xyz.ljones.Asusd` semantics while blocking non-D-Bus `tlp.service` and starting/stopping ASUS services in battery-only Managed deployments.
3. **`crates/daemon/src/controller/powerd/system.rs` (`evaluate_writers`, `check_writers`) and `crates/daemon/src/controller/graphics.rs` (`UnitState::sub_state`):** Adds `sleep.target`, `shutdown.target`, and `systemd-backlight@leds:asus::kbd_backlight.service` to the native writer admission check. `systemd-backlight@leds:asus::kbd_backlight.service` is allowed when `inactive`, `failed`, or steady-state `active/exited` (with `job_pending == false`), and refused during any active transition or pending job. `sleep.target` and `shutdown.target` refuse native writes whenever active, transitioning, or pending.

## Verification

All checks below ran offline or inside Nix sandboxed VMs on branch `review/09-backend-retirement` (commits `c0c816c`, `246d052`, `5dea9f9`). **None of these checks is physical hardware validation.**

### Offline checks

- `python3 .github/check-source.py`: passed (`Longest Rust function: 99 lines`, zero code comments or lint overrides).
- `nix develop -c cargo fmt --all -- --check`: passed.
- `nix develop -c cargo clippy --locked --workspace --all-targets -- -D warnings`: passed (``Finished `dev` profile [unoptimized] target(s) in 0.22s``).
- `nix develop -c cargo test --locked --workspace`: **311 passed, 0 failed, 0 ignored** (up from 307 baseline with 4 new ownership/lifecycle refusal tests):
  - `tuf-control` (GUI): `19 passed; 0 failed; 0 ignored`
  - `tuf-controld` (daemon): `99 passed; 0 failed; 0 ignored` (includes new `upower::tests::competing_or_unverified_charge_services_block_writes`, `server::tests::charge_service_conflict_blocks_writes_and_defers_unplug_restore`, `controller::powerd::system::writer_guard_allows_quiescent_backlight_and_blocks_lifecycle_transitions`, and `controller::powerd::system::writer_guard_blocks_competing_services_sockets_and_bus_owners`)
  - `tuf-core`: `86 passed; 0 failed; 0 ignored`
  - `tuf-hardware`: `43 passed; 0 failed; 0 ignored`
  - `tuf-protocol`: `28 passed; 0 failed; 0 ignored`
  - `tuf-recover`: `3 passed; 0 failed; 0 ignored`
  - `tuf-render`: `3 passed; 0 failed; 0 ignored`
  - `tuf-session`: `15 passed; 0 failed; 0 ignored`
  - `tufctl`: `15 passed; 0 failed; 0 ignored`
  - Doc-tests (`tuf_core`, `tuf_hardware`, `tuf_protocol`, `tuf_render`): `0 passed; 0 failed`
- `nix develop -c cargo build --release --locked --workspace`: passed (``Finished `release` profile [optimized] target(s) in 29.96s``).
- `nix eval` synthetic NixOS configuration with `services.tuned.enable = true` and `services.tuf-control = { enable = true; mode = "observe"; testBoots = true; }`: confirmed `parentTuned = true`, and `tuf-baseline`, `tuf-managed`, and `tuf-recovery` all evaluate with `tuned = false` and `failedAssertions = []`.

### Nix flake, package and sandboxed VM checks

Ran via `target/assignment/heavy` (logged to ignored `target/assignment/nix-verify.log`, exited 0):

- `nix flake check --print-build-logs`: passed (evaluated all packages, checks `package`, `recovery`, and `module`).
- `nix build --no-link .#tuf-control .#tufctl .#tuf-controld`: passed.
- `nix build --no-link .#test-upower`: passed (exercised `nix/charge-isolation.nix`, UPower `no_control` -> `unavailable` -> `competing`, `xyz.ljones.Asusd` bus owner refusal, and the new transient `tlp.service` refusal verifying `control_map.charge.state == "shared"` and untouched 100% threshold / absent journal).
- `nix build --no-link .#test-accessories`: passed (exercised native accessories with updated `check_writers`).
- `nix build --no-link .#test-cooling`: passed (exercised native cooling and `tuf-clean-shutdown.service` refusal with updated `check_writers`).
- `nix build --no-link .#test-controller`: passed (exercised `observe`/`managed` modes, battery conservation, policy store and ACAD udev).
- `nix build --no-link .#test-recovery`: passed (exercised `tuf-recovery` 16-unit mask gate).

### Skipped checks

- Other NixOS VM targets not touched by this lane (e.g., `test-supergfx*`, `test-powerd*`, `test-render*`, `test-lact-audit`, `test-pci-return`, `test-guarded-pci`, `test-pair`, `test-hda-return`, `test-audio-isolation`, `test-cpu`, `test-session`, `test-automation`, `test-legacy-order`) were not rerun.
- All live physical laptop operations, host deployments, service restarts, sleep/resume cycles and hardware writes were strictly skipped per offline/VM scope and are queued under `## Physical verification queue`.

## Physical verification queue

All proposals below are **PROPOSED / NOT RUN**. No live operations, host deployments, hardware writes or service changes were executed in this lane.

### Proposal 1: Isolated Managed full-lifecycle ASUS (`asusd` / `asus-shutdown`) retirement gate

- **Status:** PROPOSED / NOT RUN
- **Priority:** High (M7 / M12 primary retirement gate)
- **Prerequisite lane(s):** `04-auto-lifecycle`, `09-backend-retirement`, `10-central-deployment`
- **Owner / excluded writers:** Owner: `tuf-controld` (`managed` with `nativeCooling = true`, `nativeAccessories = true`). Excluded: `asusd.service`, `asus-shutdown.service`, `tlp.service`, `lactd.service`, `power-profiles-daemon.service`, `auto-cpufreq.service`, `tuned.service`, `gamemode`, legacy `tuf-initialize`/`tuf-restore`/`tuf-power.timer`/`tuf-clean-shutdown`/`tuf-controld.socket`.
- **Exact scope & operating conditions:** FA507UI (BIOS 313, Ryzen 9 8945H), isolated `tuf-managed` specialisation built from one reviewed commit (not generation 66). Exercise cold boot on AC → barrel AC unplug/replug → one verified platform/cooling transition + explicit factory release → one `s2idle` suspend/resume cycle → orderly shutdown and return to baseline. No CPU undervolt, no GPU V/F or MUX switch, no stress load.
- **Prior evidence:** AC platform/fan transitions and `s2idle` wake passed on earlier temporary M5 build ([cooling.md](../evidence/cooling.md)); AC keyboard/overdrive passed on earlier M7 build ([accessories.md](../evidence/accessories.md)); VM suites `test-cooling`, `test-accessories`, `test-controller` pass with synthetic sysfs. Cold boot, battery-source cooling, and orderly shutdown without `asusd` remain unverified physically.
- **Required separate approval and hands-on participation:** Explicit user approval required before `switch-to-configuration test` or boot-entry selection, physical AC barrel unplug/replug, initiating `s2idle` wake, and reboot/shutdown.
- **Baseline / private backup:** Record deployed system store path, `boot_id`, `/sys/firmware/acpi/platform_profile`, all 34 `asus_custom_fan_curve` attributes, `BAT1/charge_control_end_threshold`, `panel_overdrive`, `asus::kbd_backlight/brightness`, `systemd-backlight@leds:asus::kbd_backlight.service` invocation, and checksummed private backup of `/var/lib/tuf-control-central/` and `/etc/asusd/asusd.ron` outside Git.
- **Independent readback:** Direct `cat` of `/sys/firmware/acpi/platform_profile`, `asus-wmi` and `amd-pmf` class profiles, all 34 hwmon curve/enable files, `BAT1/charge_control_end_threshold`, `panel_overdrive/current_value`, `asus::kbd_backlight/brightness`, `busctl list` confirming no `xyz.ljones.Asusd` owner, and `systemctl show` on all 9 masked writer units + `tuf-resample.service` journal after wake.
- **Success and abort criteria:** Success: zero competing writers across boot, AC/DC, wake and shutdown; cooling journal remains `verified` with zero unexplained drift; factory release and byte-for-byte attribute restoration match baseline. Abort immediately on any unexpected profile/fan/charge drift, zero fan RPM while under load, failed factory release, or active competing writer.
- **Recovery and restoration checks:** Release custom curves to factory (`pwm*_enable == 2`), verify original Balanced profile and attributes byte-for-byte, and revert to the recorded working generation (or boot `tuf-recovery` + `sudo tuf-recover safe` if cooling/boost is stuck).
- **Grouping vs isolation:** Must stay isolated from M6 CPU tuning, M8 MUX/LACT/Dynamic Boost trials and M10 benchmarks. May be sequenced before Proposal 2 in the same approved Managed session if baseline is re-verified between steps.

### Proposal 2: Keyboard backlight & `systemd-backlight@leds:asus::kbd_backlight.service` lifecycle handoff

- **Status:** PROPOSED / NOT RUN
- **Priority:** Medium (M7 ASUS accessory lifecycle gate)
- **Prerequisite lane(s):** `09-backend-retirement` (Proposal 1 baseline)
- **Owner / excluded writers:** Owner (in-session): `tuf-controld` (`nativeAccessories = true`); Owner (boot/shutdown persistence): `systemd-backlight@leds:asus::kbd_backlight.service`. Excluded: `asusd.service`, `asus-shutdown.service`.
- **Exact scope & operating conditions:** FA507UI on isolated `tuf-managed` (`nativeCooling = true`, `nativeAccessories = true`), conventional AC, Balanced profile, factory fans. Verify steady-state `systemd-backlight@leds:asus::kbd_backlight.service` (`active/exited`) permits `tufctl accessories brightness` changes and explicit restore, verify `/var/lib/systemd/backlight/platform-asus-nb-wmi:leds:asus::kbd_backlight` is untouched while active, and verify post-restore brightness survives `s2idle` without drift. Do not restart `systemd-backlight@*` during a test setting or reboot with a temporary test level active.
- **Prior evidence:** AC brightness 0→1→2→3→0 and explicit restore passed on earlier temporary M7 build ([accessories.md](../evidence/accessories.md)); `evaluate_writers` steady-state vs transitioning guard unit-tested offline in this branch. Cross-sleep and cross-boot persistence behavior remain unverified physically.
- **Required separate approval and hands-on participation:** Explicit user approval required for live brightness write, visual confirmation of LED level, and `s2idle` wake.
- **Baseline / private backup:** Record `asus::kbd_backlight/{brightness,max_brightness,trigger}`, `systemd-backlight@leds:asus::kbd_backlight.service` `ActiveState`/`SubState`/`InvocationID`, and private backup of `/var/lib/systemd/backlight/` and `/var/lib/tuf-control-central/brightness.json`.
- **Independent readback:** Direct read of `/sys/class/leds/asus::kbd_backlight/brightness` and `trigger`, user visual report, and `systemctl show -P ActiveState,SubState,InvocationID systemd-backlight@leds:asus::kbd_backlight.service`.
- **Success and abort criteria:** Success: brightness changes and restores cleanly with `systemd-backlight@*` remaining `active/exited` (same `InvocationID`), zero drift after `s2idle`, and saved backlight file unchanged after returning to baseline level. Abort on readback mismatch, unexpected `InvocationID` change, or trigger change away from `[none]`.
- **Recovery and restoration checks:** Explicitly restore original brightness level (`tufctl accessories brightness restore --apply` or explicit original value), verify `brightness` matches baseline, and confirm `brightness.json` ends in `verified`.
- **Grouping vs isolation:** Can be grouped after Proposal 1 in the same isolated Managed session once cooling is at factory Balanced. Must stay isolated from RGB power-state experiments (which remain intentionally disabled) and display panel brightness.

### Proposal 3: Isolated Managed battery charge lifecycle (cold boot, `s2idle`, USB-C, timer-only expiry)

- **Status:** PROPOSED / NOT RUN
- **Priority:** High (M2 / M11 battery ownership gate)
- **Prerequisite lane(s):** `04-auto-lifecycle`, `09-backend-retirement`
- **Owner / excluded writers:** Owner: `tuf-controld` (`managed`). Excluded: `upower` charge control (`nix/charge-isolation.nix`), `asusd.service`, `asus-shutdown.service`, `tlp.service`.
- **Exact scope & operating conditions:** FA507UI on isolated `tuf-managed`, testing battery threshold retention and one-time full charge across: (a) cold boot, (b) `s2idle` suspend/resume, (c) USB-C PD adapter attach/detach, and (d) timer-only expiry without unplug. Distinguish threshold sysfs readback from actual charge cutoff behavior.
- **Prior evidence:** Same-boot AC threshold set/restore, UPower handoff, and barrel unplug restoration verified physically ([controller.md](../evidence/controller.md)); timer-only expiry and competing `tlp.service`/`asusd` refusal verified in `test-controller` and `test-upower` VMs. Cold boot, suspend, USB-C and physical timer-only expiry remain unverified.
- **Required separate approval and hands-on participation:** Explicit user approval required for Managed boot, setting threshold, physical USB-C PD plug/unplug, `s2idle`, and reboot.
- **Baseline / private backup:** Record `BAT1/charge_control_end_threshold`, `BAT1/status`, `BAT1/capacity`, `upower -i` telemetry and `ChargeThresholdSupported`, `/var/lib/upower/charging-threshold-status`, and private backup of `/var/lib/tuf-control-central/{battery,conservation}.json`.
- **Independent readback:** Direct read of `/sys/class/power_supply/BAT1/{charge_control_end_threshold,status,capacity}`, `busctl get-property org.freedesktop.UPower ... ChargeThresholdSupported` (`false`), and `systemctl show` confirming `tlp.service`/`asusd.service`/`asus-shutdown.service` inactive.
- **Success and abort criteria:** Success: `upower.state == "no_control"`, `owner == "tuf-control"`, threshold preserved or restored to `normal_percent` (80%) across each lifecycle event, `/var/lib/upower/charging-threshold-status` preserved untouched. Abort if `upower` advertises `ChargeThresholdSupported=true`, any competing service activates, or threshold drifts unexpectedly.
- **Recovery and restoration checks:** Restore user's normal threshold (80%), cancel any active `FullOnce` override, verify `battery.json` has no pending/drift state, and return to working generation.
- **Grouping vs isolation:** USB-C and timer-only expiry must be run as separate legs from barrel AC tests so power-source transitions are unambiguous. Must stay isolated from CPU/GPU load trials.

### Proposal 4: Legacy TUF stack retirement gate (`tuf-initialize`, `tuf-restore`, `tuf-power.timer`, `tuf-clean-shutdown`)

- **Status:** PROPOSED / NOT RUN
- **Priority:** Medium (M12 final deployment acceptance — after Proposals 1–3)
- **Prerequisite lane(s):** `02-coordinated-apply`, `03-interruption-recovery`, `04-auto-lifecycle`, `09-backend-retirement`, `10-central-deployment`
- **Owner / excluded writers:** Owner: `tuf-controld` (`managed`) + `tuf-resample.service` + central udev rule. Excluded: all legacy TUF units (`tuf-initialize.service`, `tuf-restore.service`, `tuf-power.timer`, `tuf-clean-shutdown.service`, `tuf-controld.socket`, `tuf-controld@.service`) and temporary kernel masks.
- **Exact scope & operating conditions:** Clean Managed NixOS deployment (no `takeOwnership`, no legacy restore jobs, no temporary `systemd.mask=` boot parameters) exercising boot, central `ACAD` udev delivery, wake, orderly shutdown, and one separate `tuf-recovery` console boot + `tuf-recover safe` readback check.
- **Prior evidence:** Legacy restore ordering cycle fixed and VM-tested (`test-legacy-order`); central udev delivery VM-tested (`test-controller`); `tuf-recovery` console boot verified physically without `safe` writes ([m8-rounds.md](../evidence/m8-rounds.md)). Integrated clean Managed deployment without legacy stack or temporary masks remains unverified physically.
- **Required separate approval and hands-on participation:** Explicit user approval required before switching default or test generation, AC plug/unplug, reboot into `tuf-recovery`, running `sudo tuf-recover safe`, and returning to the prior working generation.
- **Baseline / private backup:** Record current working NixOS generation (e.g., generation 66), `/var/lib/tuf-control/` legacy markers (`interrupted`, `undervolted`), and private backup of `/var/lib/tuf-control-central/`.
- **Independent readback:** `systemctl list-units --all 'tuf-*'`, verify `/run/tuf-control.sock` absent, verify central `tuf-controld.service` receives udev `power-event` before 5 s fallback, and in `tuf-recovery` verify `tuf_control.recovery=1`, all 16 units masked/inactive, `boost == 0`, and `pwm*_enable == 2`.
- **Success and abort criteria:** Success: zero legacy units loaded/active, central udev delivery confirmed, clean shutdown and `tuf-recovery` `safe` verified, and clean boot back to prior working generation. Abort on any legacy unit activation, boot failure, or unrecovered hardware state.
- **Recovery and restoration checks:** Select prior working NixOS generation in bootloader menu; verify `/var/lib/tuf-control/` legacy config untouched and hardware baseline matches pre-trial snapshot.
- **Grouping vs isolation:** Must run **last** (isolated from M8 GPU switching/LACT and M10 benchmark runs) after Proposals 1–3 pass.

*Note on excluded backends:* `LACT`, stock/pinned `supergfxd`, `nvidia-powerd`, `RyzenAdj`/`ryzen_smu`, `Niri`, and display panel backlight are intentionally **not** queued for retirement here: they are either retained executors (`Niri`, `RyzenAdj`, bounded `tuf-powerd@`, pinned `supergfxd`), external desktop owners (panel backlight), or blocked on separate M8/M10/M11 evidence lanes (`07-cpu-ab`, `08-gpu-evidence`, `11-adaptive-trials`).

## Integration and review

### Dependencies

- **Upstream / sibling lane dependencies:**
  - Lane `04-auto-lifecycle`: central udev delivery and lifecycle event handling needed before Proposal 1 / Proposal 4 physical retirement.
  - Lane `07-cpu-ab` & `11-adaptive-trials`: M10/M11 benchmark and stability gates before revisiting `RyzenAdj` or `tuf-bench`.
  - Lane `08-gpu-evidence`: M8 deferred MUX readback, live dGPU return recovery, and LACT V/F readback/rollback before retiring stock `supergfxd` or `LACT`.
  - Lane `10-central-deployment`: single-build Managed deployment acceptance (M12) before retiring the legacy TUF stack.
- **No unreviewed cross-lane code dependencies:** This branch builds and passes standalone on top of `d98a554`.

### Interfaces

- `nix/specialisations.nix`: adds `services.tuned.enable = lib.mkForce false;` inside `isolated`. No option or default changes on parent configurations.
- `crates/daemon/src/upower.rs`: adds `pub charge_service: Option<bool>` to `pub(super) struct Writers` (crate-private to `tuf-controld`; no wire protocol or control-map schema change).
- `crates/daemon/src/controller/graphics.rs`: adds `pub(super) sub_state: String` to `pub(super) struct UnitState` (crate-private).
- `crates/daemon/src/controller/powerd/system.rs`: extracts `evaluate_writers` and adds `sleep.target`, `shutdown.target`, and `systemd-backlight@leds:asus::kbd_backlight.service` to `check_writers` (crate-private; no wire protocol change).
- `nix/test-upower.nix`: adds transient `tlp.service` refusal assertion to the existing UPower VM test.

### Review risks

- **`systemd1` dependency in `upower::inspect`:** Battery ownership checks in `upower.rs` now call `org.freedesktop.systemd1.Manager.ListUnitsByPatterns` on the existing system D-Bus connection. On a real NixOS host or VM with systemd, this succeeds in milliseconds and returns only loaded matching units; if `org.freedesktop.systemd1` is unreachable, `charge_service` becomes `None` and battery writes fail closed (`owner: "unknown"`), matching the existing fail-closed policy for `asusd_owner`.
- **Transient `systemd-backlight` state:** `evaluate_writers` requires `systemd-backlight@leds:asus::kbd_backlight.service` to be `inactive`, `failed`, or `active` with `sub_state == "exited"` and `job_pending == false`. If a future systemd version changes the steady-state `SubState` of `RemainAfterExit=yes` oneshots (unlikely; standard systemd contract), native writes would fail closed until updated.
- **No physical validation yet:** All checks in this branch are offline Rust tests, Nix evaluation/flake checks, and sandboxed NixOS VMs. Hardware lifecycle retirement remains gated by the Physical Verification Queue above.
