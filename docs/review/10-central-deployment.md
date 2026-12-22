# Lane 10 Review Handoff — Clean Permanent Central Deployment (M12)

## Scope

Prepare a bounded, reproducible, opt-in clean permanent central NixOS deployment profile and offline/VM acceptance checks for human review. No live host activation, deployment, service manipulation, hardware write, or merge was performed.

### Workflow, baseline, and regression target

- **Affected workflow:** Declarative NixOS module composition for a clean permanent central `mode = "managed"` deployment without a legacy parent generation, legacy tuning/restore/timer units, `/etc/asusd/asusd.ron` edits, or temporary `/run/systemd/system` runtime masks, paired with a standalone `tuf-recovery` specialisation and clean rollback to a known-good generation.
- **Baseline:** `review/10-central-deployment` at `d98a554`. Host generation 66 is legacy and not this branch. Before editing, `python3 .github/check-source.py` (longest Rust function: 99 lines) and `nix flake check --no-build` passed.
- **Defects and gaps addressed:**
  1. `nix/specialisations.nix` omitted `services.tuned.enable = lib.mkForce false;` from its `isolated` helper, even though `nix/central.nix` asserts `!config.services.tuned.enable` for `baseline` and `nativeCooling` modes and `nix/console-isolation.nix` already disabled `tuned`.
  2. `nix/specialisations.nix` only exposed `tuf-recovery` through `testBoots = true`, which also creates `tuf-baseline` and `tuf-managed`. A clean permanent central host already runs `mode = "managed"` as its primary generation and needs an opt-in `recoveryBoot = true` option to emit only `specialisation.tuf-recovery` without redundant test boots.
  3. `flake.nix` previously had only positive assertions on `module` and no negative NixOS evaluation tests for incompatible option combinations (`managedCpu` vs `dynamicBoostTrial`, stock `hardware.nvidia.dynamicBoost` vs `dynamicBoostTrial`, `lactCurve`/`services.lact` vs `nativeCooling`, stock `services.supergfxd` vs `graphicsSwitch`, `takeOwnership` in central/recovery modes, competing writers, or nested `recoveryBoot`).
  4. No standalone host-independent VM acceptance test exercised cold-start writer exclusion, restricted socket permissions, absence of legacy units/timers/runtime masks, declarative-vs-hardware honesty on generic guest hardware, `tuf-recovery` specialisation packaging, and live generation rollback for a clean permanent central profile.

### Changes in this branch

- `nix/specialisations.nix`:
  - Added `services.tuned.enable = lib.mkForce false;` to `isolated`.
  - Added opt-in `services.tuf-control.recoveryBoot` (default `false`) to generate `specialisation.tuf-recovery` standalone, with an assertion forbidding `recoveryBoot = true` inside a top-level `mode = "recovery"` console.
  - Preserved `testBoots = true` behavior and all existing defaults (`mode = "observe"` when `takeOwnership = false`).
- `nix/check-central-deployment.nix` (wired into `flake.nix` as `checks.x86_64-linux.central-deployment`):
  - Declarative NixOS evaluation checks for default `observe` safety, clean permanent central profile composition (thermal + CPU + accessories + Niri session + NVML + guarded MUX + `recoveryBoot`), clean Dynamic Boost trial profile (without `managedCpu`), `tuned`-enabled legacy parent with `testBoots = true`, and 17 negative assertion tests.
- `nix/test-central-deployment.nix` (wired into `flake.nix` as `packages.x86_64-linux.test-central-deployment`):
  - Standalone, host-independent NixOS VM acceptance test for a clean permanent central Managed deployment, cold-start writer exclusion, restricted sockets, absence of legacy units/timers/runtime masks, declarative role isolation vs unverified hardware reporting, `tuf-recovery` specialisation layout, and rollback to a known-good `observe` generation.

## Reference and evidence

### Upstream reference inventory (read-only inspection of `../tuf-control-sources/`)

Audit notes under `../tuf-control-sources/audit/` are historical read-only observations of the legacy host, **not** live verification of this branch. No upstream code was copied.

| Reference | Revision | License | Relevant entry points | Expected writer / deployment behavior | Differences & independent checks |
|---|---|---|---|---|---|
| `asusctl` | `6.5.0` (`ec09e762`) | MPL-2.0 | `asusd/src/ctrl_platform.rs`, `ctrl_fancurves.rs`, `asus_armoury.rs`, `asus-shutdown/src/main.rs` | Restores charge threshold, firmware settings, and fan curves at startup/AC/resume even when automatic profiles/EPP are disabled; toggles `nvidia-powerd`; queues GPU writes for shutdown. | Central `managed`/`baseline` never edits `/etc/asusd/asusd.ron` (`takeOwnership` forbidden); excludes `asusd.service` and `asus-shutdown.service` declaratively via assertions, `conflicts`/`after`, and static unit masks under `nativeCooling`. |
| `LACT` | `v0.10.1` (`30dc1823`) | MIT | `lact-daemon/src/server/handler.rs`, `suspend.rs`, `gpu_controller/nvidia.rs` | Reapplies persisted GPU clocks/V/F/power cap at startup, DRM events, and resume even with automatic switching off. | Excluded under `baseline` and `nativeCooling`; `lactCurve` and `privateLactAudit` are mutually exclusive with `nativeCooling` (verified by negative evaluation tests). |
| `supergfxctl` | `5.2.7` (`a86383e1`) | MPL-2.0 | `src/controller.rs`, `actions.rs`, `special_asus.rs`, `daemon.rs` | Startup reconciles firmware/modprobe/Vulkan ICD/`nvidia-powerd`; conflicts with `asusd`/`asus-shutdown`. | Stock `services.supergfxd.enable` is rejected when `graphicsSwitch = true`; pinned `nix/supergfxctl` runs as `supergfxd.service` with `Restart = "no"` and `StateDirectory = "tuf-mux"`, inactive on cold boot until explicitly staged. |
| `RyzenAdj` / `ryzen_smu` | `v0.19.0` (`ea71739b`) / `0.1.7` (`d2983668`) | GPL-2.0 / LGPLv3 / GPL-2.0 | `lib/linux/osdep_linux.c`, `ryzen_smu/drv.c`, `smu.c` | Sequential non-transactional SMU writes; `ryzen_smu` exposes global sysfs state; `managedCpu` conflicts with NixOS CPU governor writers and Dynamic Boost trials. | `managedCpu = true` requires `nativeCooling = true`, `powerManagement.cpuFreqGovernor == null`, and `!dynamicBoostTrial`; adds `ryzen_smu` only when opted in. |
| `niri` | `v26.04` (`8ed0da44`) | GPL-3.0-or-later | `niri-ipc/src/lib.rs`, `src/ipc/server.rs` | Unprivileged per-user compositor IPC over `$NIRI_SOCKET`. | `niriSession = true` enables unprivileged `systemd.user.services.tuf-session` gated by `ConditionEnvironment = "NIRI_SOCKET"` with `NoNewPrivileges = true`. |
| NVIDIA companion sources | `615.78.08` (`ac85dc0b`, `1a82fbfd`) | GPLv2 / MIT (proprietary `nvidia-powerd` not included) | `ctrl0000system.h`, `subdevice.c`, `NvCtrlAttributesNvml.c` | `nvidia-powerd` is proprietary and can overlap with CPU/LACT power control. | `dynamicBoostTrial = true` requires `nativeCooling`, `nvmlProbe`, `!managedCpu`, and `!hardware.nvidia.dynamicBoost.enable`, masking stock `nvidia-powerd.service` and bounding trials to `tuf-powerd@` (`RuntimeMaxSec = 16`, `Restart = "no"`). |

### Internal design references reviewed

- `docs/adr/0001-single-authority.md`: single persistent policy owner, retain justified executors, never run concurrent policy writers.
- `docs/adr/0002-separate-boot-environments.md`: separate observation, baseline, management, and recovery; opt-in deployment modes; no startup edits to external configs; recovery without loading workload DB.
- `docs/evidence/controller.md` and `docs/evidence/milestones.md`: generation 66 is legacy; M3/M12 require clean permanent central deployment without legacy restore jobs, `tuf-power.timer`, or temporary boot masks, and clear separation between declarative isolation, VM checks, and physical hardware verification.
- `nix/{module,central,specialisations,recovery,charge-isolation,console-isolation}.nix` and `flake.nix`.

### Declarative role isolation vs. hardware proof

Role isolation in NixOS (`assertions`, `conflicts`, `after`, `systemd.units.*.enable = false`, restricted sockets, and sandboxing) establishes **declarative unit/process policy only**. It does **not** prove FA507UI firmware behavior, physical charge cutoff, fan RPM settling, SMU response, or GPU power-state behavior. In `nix/test-central-deployment.nix`, the clean permanent central Managed profile boots on generic QEMU hardware with all isolation intact, and `tufctl status --json` / `tufctl capabilities --json` / `control_map` honestly report `supported: false`, non-writable battery, unavailable cooling/CPU limits, and unmanaged GPU tuning/switching.

### Remaining gates for M12 deployment acceptance

1. **All prerequisite capability and lifecycle lanes reviewed and integrated:**
   - GUI/CLI v2 policy parity (`01-policy-editor`), coordinated multi-domain apply & rollback (`02-coordinated-apply`), interruption recovery (`03-interruption-recovery`), automation lifecycle (`04-auto-lifecycle`), capability map accuracy (`05-capability-map`), managed thermal acceptance (`06-managed-acceptance`), CPU A/B and fault recovery (`07-cpu-ab`), GPU/MUX evidence or explicit exclusion (`08-gpu-evidence`), and per-capability backend retirement sign-off (`09-backend-retirement`).
2. **Physical clean permanent central cold boot and rollback (Proposal 1 below):**
   - Explicitly approved build and cold boot into the permanent central profile on FA507UI without temporary runtime masks, verifying restricted sockets, excluded writers, central udev `ACAD` delivery, s2idle `tuf-resample`, orderly shutdown, and clean rollback to known-good generation 66.
3. **Physical standalone `tuf-recovery` boot and `tuf-recover safe` verification (Proposal 2 below):**
   - Explicitly approved console boot into `specialisation.tuf-recovery`, verifying unprivileged `inspect`, root `safe` readback of boost `0` and dual fan release `2` (`recovery_incomplete`, exit 2), untouched battery threshold and `/var/lib/tuf-control*` checksums, and return to generation 66.
4. **Explicit capability scope statement at sign-off:**
   - Any capability whose physical gate remains open (for example, GPU V/F tuning or negative Curve Optimizer) must remain explicitly excluded/unmanaged in the permanent central profile rather than silently assumed ready.

## Verification

All checks ran strictly offline or inside sandboxed NixOS VMs. No host NixOS activation, `pkexec`/`sudo`, live controller requests, service operations, or physical hardware writes were performed.

### Executed checks (passed)

| Check | Command | Result |
|---|---|---|
| Source policy | `python3 .github/check-source.py` | **Pass** — `Longest Rust function: 99 lines`, zero policy violations across `.rs` and `.nix` files. |
| Flake evaluation and checks | `target/assignment/heavy nix flake check --print-build-logs` | **Pass** — evaluated all packages, `devShells.default`, `nixosModules.default`, and built `checks.x86_64-linux.{package,recovery,module,central-deployment}`. `central-deployment` verified defaults, full clean permanent central profile, Dynamic Boost trial profile, `tuned` specialisation exclusion, and all 17 negative assertion cases. |
| Standalone central deployment VM | `target/assignment/heavy nix build --no-link -L --print-out-paths .#test-central-deployment` | **Pass** (`13.55s` test script; `/nix/store/k9qzc83sly9mv86i25jjzfjjms2g6vl6-vm-test-run-tuf-central-deployment`) — verified cold-start `tuf-controld`, restricted sockets (`660:tuf-control` `control.sock`, `600:root` `power.sock` and `tuf-nvml.sock`, no legacy `/run/tuf-control.sock`), `700:root` `/var/lib/tuf-control-central`, outsider denial, all 11 writer/legacy units masked and inactive (`systemctl start` refused), `tuf-clean-shutdown.service` and `tuf-power.timer` absent (`not-found`), zero `/run/systemd/system` runtime masks, no `/etc/asusd/asusd.ron` edits, central udev + UPower `CHARGE_LIMIT=""` rules, `supergfxd.service` loaded/inactive/`Restart=no`, honest `supported=false` / non-managed `control_map` on generic guest hardware, standalone `specialisation/tuf-recovery` packaging, and live rollback to `tuf-known-good` (`observe` mode, `tuf-nvml.socket` stopped and socket removed). |

### Skipped checks (with rationale)

- **Rust `cargo fmt` / `cargo clippy` / `cargo test` / `cargo build --release`:** Skipped because zero `.rs` or `Cargo.*` files were modified in this lane; `nix flake check` rebuilt/verified the Nix-packaged `tuf-control` and `tuf-recover` derivations.
- **Physical FA507UI boot, AC/resume/shutdown, `tuf-recover safe`, and host generation rollback:** Deferred to the pooled human-reviewed Physical Verification Queue below under strict offline/VM scope.

### Branch commits

- `55e1739` — `feat(nix): add opt-in recoveryBoot and exclude tuned in isolated specialisations`
- `68372de` — `test(nix): add central deployment evaluation, negative and VM acceptance checks`
- Documentation commit adding this handoff (`docs/review/10-central-deployment.md`).

## Physical verification queue

### 1. Clean permanent central Managed cold boot, writer exclusion, and rollback to generation 66 — PROPOSED / NOT RUN

- **Status:** PROPOSED / NOT RUN
- **Priority:** High (final M12 deployment acceptance gate, after prerequisite capability lanes clear)
- **Prerequisite lane(s):** `01-policy-editor`, `02-coordinated-apply`, `03-interruption-recovery`, `04-auto-lifecycle`, `05-capability-map`, `06-managed-acceptance`, `07-cpu-ab`, `08-gpu-evidence`, `09-backend-retirement`, `10-central-deployment`
- **Owner / excluded writers:** `tuf-controld.service` (central Managed) is the sole policy owner. Excluded/masked declaratively: `asusd.service`, `asus-shutdown.service`, `tlp.service`, `lactd.service`, `power-profiles-daemon.service`, `auto-cpufreq.service`, `tuned.service`, `tuf-restore.service`, `tuf-initialize.service`, `tuf-controld.socket`, `tuf-controld@.service`. Absent: `tuf-power.timer`, `tuf-clean-shutdown.service`. UPower `CHARGE_LIMIT=""` suppressed. `takeOwnership = false` (no `/etc/asusd/asusd.ron` edits). Zero `/run/systemd/system` temporary runtime masks.
- **Exact scope & operating conditions:** ASUS TUF A15 FA507UI (BIOS 313, Ryzen 9 8945H, Linux 7.3.5), conventional AC barrel adapter, GPU mode recorded before boot. Build and boot a clean permanent central NixOS generation (`mode = "managed"`, selected verified opt-ins, `recoveryBoot = true`, no legacy parent) from cold start; observe boot state, unplug/replug barrel AC (`tuf-controld power-event`), perform one s2idle suspend/resume (`tuf-resample`), perform orderly shutdown, and roll back to generation 66.
- **Prior evidence:** Offline NixOS evaluation checks (`checks.x86_64-linux.central-deployment`) and standalone VM test (`test-central-deployment`, `test-controller`); historical temporary Observe daemon run (`docs/evidence/automation.md`) and ephemeral `testBoots` host builds (`docs/evidence/controller.md`, `docs/evidence/cooling.md`, `docs/evidence/cpu.md`). Current generation 66 is legacy.
- **Required separate approval and hands-on participation:** Explicit user approval for NixOS generation build/installation, cold reboot into the candidate generation, physical AC unplug/replug, suspend/wake, and bootloader rollback to generation 66.
- **Baseline / private backup:** Record `readlink /nix/var/nix/profiles/system` (generation 66); private backup + SHA-256 checksums of `/var/lib/tuf-control*`, `/etc/asusd/asusd.ron`, `/etc/lact/config.yaml`, `/etc/supergfxd.conf`; pre-boot snapshot of BAT1 `charge_control_end_threshold`, ACPI `platform_profile`, all 34 fan attributes, CPU boost/EPP/limits, and active systemd services.
- **Independent readback:** `systemctl show -P LoadState,ActiveState` for all 11 masked units, `tuf-controld`, `tuf-resample`, `tuf-nvml.socket`, and `supergfxd.service`; `stat` on `/run/tuf-control/{control,power}.sock` and `/run/tuf-nvml.sock`; `find /run/systemd/system -maxdepth 1 -type l` empty; `tufctl status --json` and `tufctl capabilities --json` cross-checked against direct sysfs reads.
- **Success and abort criteria:** Success requires clean cold boot, all excluded writers `masked`/`inactive`, restricted sockets verified, zero temporary masks, central udev and resume refresh working without `tuf-power.timer` or `start-limit-hit`, no unauthorized hardware mutations, and clean return to generation 66. Abort immediately (reboot to generation 66 or `tuf-recovery`) on any unmasked competing writer, unexpected boost/fan/limit write, daemon crash loop, or thermal anomaly.
- **Recovery and restoration checks:** Boot generation 66; verify `readlink /run/current-system`, verify `/etc/asusd/asusd.ron` checksum unchanged, verify BAT1 threshold (80%), platform profile, fan enable flags, and legacy stack health.
- **Grouping / isolation:** Must stay isolated from thermal stress/benchmark runs (lanes 06/07) and MUX switching (lane 08). May be followed sequentially by Proposal 2 in a separate console boot after verifying generation 66 restoration.

### 2. Standalone `tuf-recovery` specialisation boot and physical `tuf-recover safe` readback — PROPOSED / NOT RUN

- **Status:** PROPOSED / NOT RUN
- **Priority:** High (closes M3/M12 independent recovery physical gate)
- **Prerequisite lane(s):** `03-interruption-recovery`, `10-central-deployment`
- **Owner / excluded writers:** Standalone `tuf-recover` only; `tuf-controld.service` and all 15 console-isolation writers masked and inactive; display manager / greetd / supergfxd / nvidia-powerd disabled; `multi-user.target` console only.
- **Exact scope & operating conditions:** Boot FA507UI directly into `specialisation.tuf-recovery` (emitted via `recoveryBoot = true`) on AC. Run unprivileged `tuf-recover inspect`, then root `tuf-recover safe`, inspect JSON output and exit code, verify sysfs readback and untouched state, then reboot to generation 66.
- **Prior evidence:** `nix/test-recovery.nix` (VM), `nix/test-central-deployment.nix` (specialisation layout in VM), and M8 console boot/return (`docs/evidence/m8-rounds.md`, `docs/evidence/graphics.md`). Console boot alone has not yet exercised physical `tuf-recover safe` writes.
- **Required separate approval and hands-on participation:** Explicit user approval to select `tuf-recovery` at the bootloader, run root `tuf-recover safe` on the console, and reboot back to generation 66.
- **Baseline / private backup:** Private backup and SHA-256 checksums of `/var/lib/tuf-control*`, plus pre-boot sysfs snapshot of CPU boost, `asus_custom_fan_curve` `pwm{1,2}_enable`, and BAT1 `charge_control_end_threshold`.
- **Independent readback:** Confirm `tuf_control.recovery=1` in `/proc/cmdline`, all 16 writer units `masked`/`inactive`, no controller sockets, direct sysfs readback of `boost == 0`, `pwm1_enable == 2`, `pwm2_enable == 2`, unchanged BAT1 threshold, and unchanged `/var/lib/tuf-control*` checksums.
- **Success and abort criteria:** Success = `tuf-recover inspect` works unprivileged; `tuf-recover safe` exits 2 (`recovery_incomplete`) with verified boost `0` and both fan curves `2`, battery and persistent state untouched, and clean reboot to generation 66. Abort if any masked writer is active, lock/socket preflight fails unexpectedly, or sysfs readback disagrees with JSON output.
- **Recovery and restoration checks:** Reboot to generation 66; verify normal desktop/service startup and unchanged `/var/lib/tuf-control*`.
- **Grouping / isolation:** Must run in its own isolated console boot; never run over a live desktop or combined with Managed tuning trials.

## Integration and review

### Dependencies

- **Upstream / sibling lanes:** This lane does not depend on unreviewed code from sibling worktrees. Full M12 physical sign-off depends on human review and integration of lanes `01`–`09` (and `11` if adaptive trials are scoped).
- **NixOS module interface:** Adds one opt-in boolean option `services.tuf-control.recoveryBoot` (default `false`) in `nix/specialisations.nix`, one flake check `checks.x86_64-linux.central-deployment`, and one VM test package `packages.x86_64-linux.test-central-deployment`.

### Review risks

- **Merge conflict surface:** Minimal — only `nix/specialisations.nix` and 2 lines in `flake.nix` were edited; all new evaluation and VM checks live in standalone files (`nix/check-central-deployment.nix`, `nix/test-central-deployment.nix`) and lane documentation in `docs/review/10-central-deployment.md`.
- **`tuf-clean-shutdown.service` / `tuf-power.timer` in `central.nix`:** Intentionally NOT masked in `nix/central.nix` (they are simply not declared outside `mode = "legacy"`) so `nix/test-powerd.nix` can still inject transient `systemd-run --unit=tuf-clean-shutdown` units to test runtime writer detection. In a clean central deployment without legacy units, both report `LoadState=not-found` and `ActiveState=inactive` (verified in `test-central-deployment`).
- **Declarative vs. hardware gap:** Passing evaluation and VM tests prove NixOS module composition, negative option guards, socket permissions, writer exclusion, and rollback plumbing only — never physical FA507UI hardware support.
