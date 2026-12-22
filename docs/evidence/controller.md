# Central controller checkpoint — 2026-12-19

## What passed

Source check, `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `cargo build --release --locked --workspace`, `nix flake check --print-build-logs` and `nix build --no-link .#tuf-control .#tufctl .#tuf-controld` passed. Cargo warns about future incompatibility in transitive `proc-macro-error2` 2.0.1. Final Rust check excerpts (separate package results in workspace order):

```text
Finished `dev` profile [unoptimized] target(s) in 0.18s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

`nix build --no-link .#test-controller` ran the actual packaged service and CLI in two isolated NixOS VMs (see `nix/test.nix`):

- Observation: group access succeeds, outsider denied, writes and legacy recovery refused, restart succeeds, no managed journal or legacy socket.
- Managed: synthetic model, CPU and battery files bound only into the VM service. A trusted user changed 100→80, the VM independently read the file, restarted the controller, checked the previous threshold and restored 100. A second undo was rejected. This is not a physical battery test.
- `crates/daemon/src/server/tests.rs` exercises cached reads under contention, invalid persistence, partial writes, failed verification, interruption, boot mismatch and restore. `crates/hardware/src/{battery,discovery}.rs` test dynamic identity and unknown readings. GPUI state logic tested; visual behavior not verified.

## Host build before the physical test

A local flake override plus `extendModules` evaluated and built the host's legacy parent with `testBoots = true`, without changing its lock file. Both test specialisations contain `tuf-controld.service`, supergfxd and NVIDIA powerd units but no legacy TUF startup, timer, socket or restoration, asusd, asus-shutdown or lactd. The parent retains the old stack. A unit's existence does not prove runtime activity. This build step did not change the bootloader or activate a generation.

To reproduce from the product checkout with a compatible host flake and its `tuf` output, set `HOST_FLAKE` to the host flake directory. This builds without switching or creating a boot entry:

```sh
drv=$(nix eval --raw --no-write-lock-file \
  --override-input tuf-control "git+file://$PWD" \
  "$HOST_FLAKE#nixosConfigurations.tuf" \
  --apply 'host: (host.extendModules {modules = [{services.tuf-control.testBoots = true;}];}).config.system.build.toplevel.drvPath') &&
nix build --no-link --print-out-paths "$drv^out"
```

## Physical battery test — 2026-12-19

**Passed: explicit set, same-boot service restart and explicit restore. Exclusive ownership not established.** Tested the branch at `e9874d5` (application and module through `5a9acca`) on the FA507UI / Ryzen 9 8945H. Verified private backups, dry-activated, then used `switch-to-configuration test` on `tuf-managed` from the isolated boot. No reboot, profile installation or bootloader change. Generation 65 remains the normal boot default. GameMode was absent from the temporary environment. The running CLI and daemon resolved to the same package. The legacy socket was inactive, asusd/ASUS shutdown/LACT and legacy automatic units masked, TLP absent. NVIDIA powerd and supergfxd remained active.

The CLI reported `managed`, `supported: true`, conventional AC online, both UCSI inputs offline, BAT1 present and no prior transaction. The battery was already full. No CPU, GPU or cooling tuning requested.

| Step | Daemon evidence | Independent BAT1 `charge_control_end_threshold` |
|---|---|---:|
| Initial | 100%, no interruption | 100% |
| Unprivileged `tufctl battery set 80` | changed, verified, previous 100% | 80% immediately and 2 seconds later |
| `systemctl restart tuf-controld.service` | new process, verified journal, previous 100%, no interruption | 80% |
| Unprivileged `tufctl battery restore` | changed, verified, previous 80% | 100% |
| After another sampling interval | restored journal, no pending undo, no interruption | 100% at 6 seconds and on final recheck |

These are threshold readbacks, not proof of charging cutoff under load, forced discharge, crash rollback or persistence across suspend, power changes or reboot. Raw logs remain outside Git.

### Additional writer: UPower

UPower 1.91.5 reported `ChargeThresholdEnabled=true`, configured start/end 75/80 and end-only settings support. The udev property was `CHARGE_LIMIT=75,80`; the actual end threshold read 100% before and after this test. No start threshold was exposed in sysfs. `src/up-device-battery.c` restores enabled thresholds when a battery becomes present (lines 470–493, 538–552) and handles explicit `EnableChargeThreshold` requests (661–722). This does not imply a continuous write on every refresh. Its process stayed unchanged during the trial; no competing write was observed. We did not change UPower preferences or restart it.

At the physical-test revision, the controller’s `owner` described the requested deployment, not proven exclusivity.


## UPower coordination

The 45 Rust tests, formatting, source checks, strict workspace Clippy, release build, flake and package checks and both VM test targets passed. The new UPower VM checked `ChargeThresholdSupported` directly: false in isolation, then true under a deliberately reintroduced rule; the controller rejected the conflicting write.

UPower 1.91.5 `src/linux/up-device-supply-battery.c` reads `CHARGE_LIMIT` in `up_device_supply_battery_get_charge_control_limits` and caches support. Alternative control via `charge_types` can exist on other devices. Removing a udev property is therefore not proof of isolation. `src/up-device-battery.c` can publish a saved enabled preference while declaring threshold support false. Check capability, device identity and presence, not the preference alone.

`crates/daemon/src/upower.rs` queries the current unique system bus owner and rechecks its identity after reading the matching device. `controller.rs` gates changes and undo independently from the GUI. The live read-only probe on the earlier temporary generation returned competing, enabled, end 80; sysfs still reported 100%. No new generation activated or hardware write performed in this checkpoint.

`nix/test-upower.nix` boots an emulated FA507UI board with Linux `test_power`, an earlier synthetic 75/80 rule and a saved enabled preference. UPower sees a standard-only charge type in its namespace; the controller gets a matching synthetic writable threshold. These are separate fixtures, not a claim that `test_power` has the laptop’s numeric limit. The test covers removal of the udev property, battery telemetry, support and saved preference, blocked undo during UPower downtime without D-Bus activation, subsequent restoration, and a later competing rule after rediscovery. Test only, no host policy edits. The critical battery action itself is not exercised.

The host override built normal, baseline and managed variants. Only the two isolated environments contained the suppression rule. The physical follow-up below used the new service, not the original temporary deployment.


## ASUS charge ownership

ASUS 6.5.0 (`ec09e76`, MPL-2.0, inspected only) publishes `xyz.ljones.Asusd` in `asusd/src/lib.rs`. `ctrl_platform.rs::create_tasks` can restore the base threshold on shutdown and calls `restore_charge_limit` on disconnect even outside an automatic workload selection. This is **asusd**, not the separate `asus-shutdown` deferred graphics helper. The NixOS service conflict alone cannot detect a daemon running under another unit.

With UPower reporting `no_control` in `nix/test-upower.nix`, the original packaged `tufctl battery set 80` succeeded while an independently named guest fixture held that ASUS bus name. `upower.rs::inspect` now asks the system bus for name ownership on the existing connection without calling or activating ASUS software. The battery report keeps the UPower assessment separate. A known competitor takes precedence over incomplete evidence. Failed inspection without a known competitor means unknown, never permission. `conservation.rs::guard` independently uses this check under the transaction lock on set, save, full charge and restoration. No changes to hardware permissions or automatic restore eligibility.

The guest requires a shared, non-writable result, unchanged 100% and no journal, then tests normal operation after **the fixture** releases the name. `asusd_ownership_defers_charge_restore_without_losing_unplug` checks interruption of an existing one-time override: the unplug reason survives contention and reconnect; same-boot restoration to 80% only proceeds once ownership is clear. These checks do not exclude a later owner or a writer that does not register the name. No physical acceptance or asusd retirement.

## Physical UPower handoff — 2026-12-19

**Passed on conventional AC during the same boot.** Verified backups and previewed activation, then temporarily activated the `tuf-managed` specialisation built with the `7e5e8ba` guard and `22b9a80` isolation rule. The CLI and daemon were from the same package. No bootloader or default generation change. ASUS management, LACT and legacy restore remained masked; TLP and the old socket were absent.

| Step | Controller / UPower evidence | Independent BAT1 end threshold |
|---|---|---:|
| After activation, before rediscovery | `shared`, `writable=false`, competing UPower policy enabled at 80 | 100% |
| Battery-scoped udev change, then UPower restart | `CHARGE_LIMIT` absent, D-Bus `ChargeThresholdSupported=false`; controller `no_control`, owner `tuf-control`, writable | 100% |
| `tufctl battery set 80` as trusted user | Verified, previous 100, no interruption | 80% immediately and after 6 s |
| `tufctl battery restore` | Verified, previous 80 | 100% |
| Second UPower restart | New process, support still false, journal restored, no pending undo | 100% immediately, after 7 s and on final recheck |

UPower continued to report BAT1 present, fully charged, 100%. `ChargeThresholdEnabled=true` reflected the preserved preference, not an active control capability. The saved preference file’s checksum matched before and after both restarts. No evidence that UPower reapplied its 80% preference during this trial.

This verifies handoff against the identified UPower writer in the temporary managed environment, not every possible external writer. The battery was already full; no charging cutoff, critical-power action, suspend/resume, unplug, cold boot, or automatic policy was tested. No CPU, GPU or cooling changes requested. Private activation records and measurements remain outside Git.

## One-time full charge

Reference: asusctl 6.5.0 `asusd/src/ctrl_platform.rs` keeps a base threshold and a temporary 100% setting in `one_shot_full_charge` and restores the base on disconnect via `restore_charge_limit`. The Rust controller requires an explicitly saved and observed matching base and adds bounded elapsed-time expiry, verified cancellation and same-boot recovery. `battery set` continues to apply without saving. There is no implicit migration of an 80% preference or boot-time write.

`charging::FullCharge` counts Linux boot time including suspend. The managed controller binds a full-charge journal to the battery name, directory identity and boot. A verified full-charge entry survives daemon restart. A due reason is saved before restoration so reconnect cannot undo an already recorded unplug. Ownership and readback are checked again. An interrupted write remains pending for manual recovery. A normal threshold already present on two reads closes the session without a write. A third value stops the session as `drifted` and blocks changes for the matching boot and battery, even if the threshold goes back to 100% later. Synthetic tests verified the no-write case and rejection of set, save, restore, full-once and cancel after drift and restart. An old boot or different device cannot authorize an automatic write. Prior to downgrading the controller, finish any override and preserve the journal: older readers reject additional fields.

The udev rule for ACAD/UCSI sends a nonblocking, root-only Unix datagram to the existing controller, never a target or a command. It does not start a service or restart a timer. After a short burst-coalescing window the controller rereads the actual power supplies. Five-second sampling remains a fallback for lost notifications. This is not a guarantee of detecting every transient during sleep, controller downtime or writer contention.

**Offline evidence.** Source and format checks, strict workspace Clippy, 56 Rust tests, release, flake and package builds passed. Both VM suites passed with the event handler. The packaged managed guest verified save without a write, rejection while the saved value differed, cancellation after daemon restart, refusal of non-root notifications, and simulated AC loss via the root helper (80% observed by the first 1 s recheck). The real one-minute timer restored 80% on AC (observed at 61.00 s). Rebooting the guest during another override preserved `normal_percent=80`, marked the previous session expired, rejected undo across boot identities, left the fresh fixture at 100% and accepted a new manual 80% request. The UPower VM still rejected competing policy. The separate host build produced normal and both test environments using the temporary override above, without activation, lock-file updates or host edits. The GUI state logic was tested, not its visual rendering.

```text
Finished `dev` profile [unoptimized] target(s) in 0.23s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.11s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

## Physical one-time charge and barrel adapter — 2026-12-19

The battery-only session used a temporary `test` activation with `e80f3b6` on FA507UI. Backups and activation preview checked first. UPower still reported no threshold support and its saved policy checksum did not change. The unprivileged packaged CLI requested changes; the monitor read ACAD and BAT1 directly, independently of cached controller status.

| Action | Observed end threshold and controller state |
|---|---|
| Save 80%, without applying | BAT1 stayed at 100%; saved normal limit became 80% |
| Apply 80%, start five-minute full charge | 80% then 100%; saved limit unchanged |
| Restart controller | 100%; new process, same start time, remaining time 300→297 s |
| Cancel | 80%; journal `restored`, reason `cancelled` |
| Start another override with a ten-minute deadline | 100%, normal 80% |
| Disconnect barrel adapter, no active USB-C input | ACAD offline first seen at 100%; 80% first seen about 0.6 s later. Journal subsequently showed `restored` / `unplugged` on battery |
| Reconnect after about 51 s | 80% on reconnection and about 31 s later; no override or undo left |
| Explicitly return to initial test threshold | 100% immediately and after 7 s; normal preference still 80%, no active override, final journal `verified`, previous 80% |

The time difference is between sampled observations, not a guaranteed latency or proof of which wakeup triggered restoration. Cached status briefly lagged the sysfs change. The monitor exited and 45 private session files passed checksums. Both services remained active and the default generation stayed at 65. The controller was left in the temporary Managed deployment.

This verifies restoration after loss of conventional AC, not a physical charge cutoff: the battery was already full. Timer-only expiry and reboot behavior were tested in the VM, not on the laptop. Suspend/resume, USB-C charging and physical crash recovery remain unverified.


## Independent recovery — `tuf-recover` and `tuf-recovery`

Implemented the standalone `tuf-recover` binary (`crates/recovery`) and conservative hardware helper (`crates/hardware/src/recovery.rs`) independently of `tuf-controld`, GPUI and persistent state files.

- `tuf-recover inspect` is read-only and works unprivileged, reporting `recovery_boot` (from `/proc/cmdline` containing `tuf_control.recovery=1`), passive platform/supply/fan observations, battery telemetry and [independent graphics evidence](graphics.md#graphics-inspection-on-the-recovery-console).
- `tuf-recover safe` requires root, `tuf_control.recovery=1`, an unheld root-owned `0600` `/run/tuf-control.lock`, absence of legacy and central controller sockets, and all 16 known TUF/competing writer units masked and inactive via `systemctl show` under a 3 s timeout.
- Preflight verifies FA507UI DMI product, board name and Ryzen 9 8945H CPU before any write. It then independently attempts to disable CPU boost (`0`) and release both ASUS custom fan curves (`2`, verified against a unique canonicalized `asus-nb-wmi/hwmon` device handle) without touching battery thresholds, display, lighting, configuration or recovery markers.
- Results are emitted as JSON with `outcome: "recovery_incomplete"` and exit code `2` so callers never mistake verified kernel flags for full stock restoration (`curve_optimizer`, `cpu_limits`, `gpu_tuning` and `physical_cooling` remain explicitly `unverified`).
- `nix/recovery.nix` adds `mode = "recovery"` and `specialisation.tuf-recovery` (under `testBoots = true`): `multi-user.target` default, `tuf_control.recovery=1`, all 16 writer units masked, display managers/greetd/supergfxd/nvidia-powerd disabled, `tuf-recover` packaged separately without `tuf-controld` or GPUI, and UPower `CHARGE_LIMIT` suppression shared via `nix/charge-isolation.nix`.

**Offline and VM evidence.** Source check (longest Rust function: 98 lines), `cargo fmt --all -- --check`, strict workspace Clippy, 60 Rust tests, release build, `nix flake check` (including `checks.recovery`, `checks.package`, `checks.module`), package builds (`tuf-control`, `tufctl`, `tuf-controld`, `tuf-recover`) and all three isolated VM suites (`test-recovery`, `test-controller`, `test-upower`) passed.

```text
Finished `dev` profile [unoptimized] target(s) in 0.68s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.12s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

- `nix/test-recovery.nix` verified console target (`default.target -> multi-user.target`, `graphical.target` inactive), absence of `tuf-controld`/`tuf-control`, masked unit refusal, unprivileged `inspect` and rejected `safe`, socket-presence and lock-contention refusal, synthetic FA507UI boost + dual-curve release, partial failure reporting when `pwm2_enable` is missing, untouched battery threshold (80%) and unchanged checksums across `/var/lib/tuf-control*` including broken config and `undervolted` markers.
- `nix/test.nix` verified `tuf-recover safe` rejects execution outside `tuf-recovery`.
- The ephemeral host build with `testBoots = true` built normal + `tuf-baseline`, `tuf-managed` and `tuf-recovery` without host edits or lock-file changes, confirming `tuf-recovery` contains `tuf-recover`, `multi-user.target`, `tuf_control.recovery=1` and the UPower `CHARGE_LIMIT` rule while omitting `tuf-controld` and `tuf-control`. Physical `tuf-recovery` boot remains pending separate approval.


## Typed workloads, migration and execution planner (M4)

Implemented the version 2 typed workload model, reusable domain presets, shallow power-source variants, legacy v1 migration, revision-checked persistence with bounded history, and shared read-only execution planner.

- **Core model (`crates/core/src/policy.rs`, `migrate.rs`, `plan.rs`):** Replaces positional CPU limit arrays with named, bounded fields (`CpuSettings`), independent CPU/GPU cooling curves (`CoolingPreset`), explicit `Set`/`Inherit`/`Stock`/`Preserve`/`Unmanaged` control semantics, shallow `base` + `variants` (`battery`, `usb_c`, `ac`) resolution, immutable `ResolvedWorkload` snapshots with `outdated()` drift detection, self-contained `PolicyExport` bundles, and `shared_preset_users` impact inspection.
- **Safe migration and import:** `migrate_legacy` converts validated v1 `Config` files into v2 `PolicyStore`, preserving tuning data (including negative CO requests as saved data and `gpu: null` as explicit `Preserve`) while locking `automatic_switching`, `allow_undervolt` and `allow_auto_undervolt` and emitting review warnings. `sanitize_import` strips experimental permissions and resets revisions on imported stores.
- **Planner invariants:** `plan_workload` shares resolution between preview and execution, orders domains (`preflight` -> `snapshot` -> `platform` -> `cooling` -> `cpu` -> `gpu` -> `display` -> `verify`), enforces `Domain::Cooling` whenever custom curves or high-power/boost CPU targets are requested, separates required blockers from optional unavailable components, and surfaces carryover warnings for `Preserve` fields without modifying hardware or saved state.
- **Daemon and CLI (`crates/daemon/src/controller/policy.rs`, `crates/cli/src/policy.rs`):** `PolicyStatus`, `PolicyPlan`, `PolicyHistory`, `PolicyExport`, `PolicyPresetUsers` and dry-run `PolicyMigrate` are strictly read-only and create no files in `observe`/`baseline`/`managed`. In `managed`, `PolicySave`, `PolicyRestoreRevision`, `PolicyImport` and `PolicyMigrate { apply: true }` hold the writer and lockfile, enforce revision checks, keep bounded history (20 revisions), save `policy-v1-backup.json` before applying migration, clamp permissions on historical restore so revoked permissions can never be reactivated, and never touch hardware.

**Offline and VM evidence.** Source check (longest Rust function: 84 lines), `cargo fmt --all -- --check`, strict workspace Clippy, **70 Rust tests** (GUI 8, daemon 18, core 11, hardware 22, protocol 1, recovery 1, CLI 9), release build, `nix flake check`, and all three VM suites (`test-controller`, `test-upower`, `test-recovery`) passed. `nix/test.nix` verified read-only policy inspection and planning with zero state files in `observe`, and dry-run + backed-up migration, export and planning over the real socket in `managed` without altering the battery threshold.

## Legacy restore ordering with LACT — 2026-12-20

**Observed, not changed on the host.** The generation 66 boot journal reported `multi-user.target` → `tuf-restore.service` → `lactd.service` → `multi-user.target` as an ordering cycle. systemd dropped the boot restore job. Four seconds after `tuf-power.timer` started, queueing the restore also failed with a cyclic transaction (`Result=resources`). This is distinct from the earlier timer start-limit failure. A failed timer is not evidence that the legacy writer is isolated.

LACT 0.10.1 (MIT) `res/lactd.service` specifies `After=multi-user.target`; Nixpkgs `nixos/modules/services/hardware/lact.nix` makes that target want LACT. `nix/module.nix` also made the target want restore, ordered after LACT. As described by `systemd.target(5)`, the target normally orders itself after wanted services. The deployed unit graph showed the implicit `Before=multi-user.target` on restore. Explicitly ordering restore **after** `multi-user.target` removes that reverse edge. Keep the LACT, ASUS, initialization, clean-shutdown and sleep ordering, the power-event debounce and automatic policy checks. No change to central modes.

`nix/test-legacy-order.nix` reproduced the same dropped job before the fix using a harmless oneshot with LACT's ordering, synthetic AC, the packaged legacy `tuf-controld auto` and an empty state directory. After the fix the boot and timer transactions both completed, reporting `no automatic policy` twice. No active request or saved config appeared. An interruption marker blocked a third invocation and remained present. This checks ordering, not LACT readiness, physical tuning or real sleep/resume. The test uses an explicit timer restart rather than generating a physical power event.

**Deployment impact:** fixing the cycle allows previously skipped legacy restores to execute. Check saved automation, same-source requests and interruption markers before any rollout. `crates/core/src/lib.rs::Config::select` can reuse an active same-source selection even when automatic mapping is off. The change does not grant permission to apply a profile, restart a failed timer or change the running system.

## Daily Managed activation — 2026-12-22

FA507UI, Ryzen 9 8945H, generation 66 booted in Dedicated, Balanced on
conventional AC. With operator approval, activated a Managed configuration
pinned to `central-control` at `d98a554`. This is the first daily installation,
not M12 acceptance. No unreviewed worktree changes were included.

### Deployment and rollback boundary

The host checkout had pending changes. Comparing Nix derivations isolated the
unrelated delta from the running system to two Home Manager inputs. A private
staging tree reproduced the exact generation 66 system output **before** the
TUF edits. The build changed the TUF input and laptop module only. The saved
host flake keeps those pending Home Manager edits for its next normal rebuild.
Kernel, initrd, kernel modules, firmware, Home Manager service, mouse service
and display manager matched the running generation for the daily profile.

Verified private host and root-owned state backups, existing journals, no
pending MUX or legacy undervolt marker, and the generation 66 recovery entry
before takeover. Never import boot-specific files from an archive as policy.
Dry activation showed the legacy TUF socket and clean-shutdown hook stopping,
replacement of stock supergfxd, udev and policy service restarts, and removal
of the GameMode group. The profile excludes the old benchmark wrapper and
GameMode rather than allowing separate tuning writers. A live `test`
activation preceded promotion. The bootloader default and all three alternate
entries were checked, including kernel/initrd paths. The existing masked
`tuf-return-66.conf` entry remained intact for independent recovery.

| Generation 67 entry | Scope |
|---|---|
| Default | Dedicated, Managed CPU, platform and paired fans, keyboard and overdrive, battery, Niri, NVML and pinned MUX backend |
| `tuf-hybrid` | Same daily controls with Hybrid firmware expected |
| `tuf-gpu` | Dedicated, supervised Dynamic Boost and renderer instead of Managed CPU |
| `tuf-lact-audit` | Dedicated, private LACT inspection without the native thermal, accessory and CPU writers |

A boot entry **does not switch the MUX**. The backend checks firmware against
its read-only configuration. A mismatch is not permission to retry a switch.
LACT can reapply saved settings even when TUF's inspection is read-only.
Only the default profile was started. No live gaming load, V/F write, CO
change, MUX transition, reboot or automatic workload was requested.

### Observations

- Persistent Managed service and pinned backend active, legacy socket gone,
  root NVML listener present. One graphical session, NVIDIA Dedicated reported
  and configured, no pending switch. Staging was blocked in the desktop.
- Initially UPower still cached charge support and the controller correctly
  reported shared, non-writable battery control. A BAT1-only udev change and
  UPower restart removed `CHARGE_LIMIT`, preserved the saved preference and
  yielded `no_control`, owner `tuf-control`, writable. Threshold stayed 80%.
- Cooling writable, CPU backend enabled and eligible to probe; no SMU probe
  or new tuning test performed. Keyboard brightness, overdrive and RGB reported
  writable; no RGB readback or keyboard power-state write support inferred.
- Started the installed user session agent for the existing graphical session.
  `display status` reported DP-1 and eDP-1, no trial. Niri reported the new
  `tuf-control` window focused, running as the desktop user, not root.
- All 94 recorded sysfs settings matched before, after test activation,
  after charge handoff and after GUI launch. These include fan tables/enables,
  CPU boost/EPP/governors, MUX, dGPU flags, profile, keyboard brightness,
  overdrive, threshold and input online flags. They do not prove SMU limits,
  voltage, physical fan response, or that the next boot will behave identically.

The running and default system was generation 67; the booted kernel was still
from generation 66 with six runtime masks. The new default entry has no such
kernel arguments. Cold boot without these masks, desktop session autostart,
central notification delivery during a physical AC cycle and lifecycle
acceptance remain separate checks. Preserve generation 66 until verified.
