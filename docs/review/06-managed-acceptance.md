# 06-managed-acceptance — Managed workload and lifecycle acceptance (M2, M3, M5, M6, M9)

**Status:** Offline and sandboxed NixOS VM rehearsal complete; all physical FA507UI operations are **PROPOSED / NOT RUN** and deferred for pooled human review.

## Scope

This lane prepares physical Managed workload and runtime lifecycle acceptance for the ASUS TUF A15 FA507UI (Ryzen 9 8945H) on x86_64 NixOS across M2 (battery), M3 (NixOS deployment and recovery), M5 (platform and fans), M6 (CPU exclusion boundary), and M9 (automation and quick settings), on branch `review/06-managed-acceptance` (base `d98a554`).

- **Delivered rehearsal:** A standalone NixOS VM test (`nix/test-managed-acceptance.nix`, registered in `flake.nix` as `.#test-managed-acceptance`) exercising the actual packaged `tufctl` client, `tuf-controld` daemon, production `nix/central.nix` udev rule (`ACAD` via guest `ACPI0003`), and `tuf-resample.service` in Managed mode with `nativeCooling = true`.
- **Lifecycle behaviors rehearsed:**
  1. Unprivileged vs. outsider socket permissions (`660:tuf-control` on `control.sock`, `600` on `power.sock`), writer exclusion (`asusd.service` conflicted/masked), and passive initial state.
  2. Saved Desk workload (`platform: quiet`, `cooling: factory`, `cpu`/`gpu`/`display_hz`: `unmanaged`) preview, apply, duplicate no-op preservation of `restore_id`, stale revision/workload/ID refusal, lock and one-time full-charge interlocks, release without automatic restore, and explicit one-use restore on both factory and custom-curve baselines.
  3. Source loss and AC return delivered through the production `nix/central.nix` udev rule (`ACAD` → `tuf-controld power-event` → `power.sock`), verifying immediate battery confirmation, invalidation of source-scoped selection and `restore_id`, no automatic hardware rewrite, refusal of activation during unconfirmed AC, and >= 4,000 ms AC confirmation without resurrecting invalidated offers.
  4. Wake invalidation through the production `tuf-resample.service` (`resume-event`) on matching AC, verifying pre-sleep selection and `restore_id` invalidation, no blind replay, and post-wake AC confirmation.
  5. Daemon restart boundary (`systemctl restart tuf-controld.service`), verifying volatile selection and `restore_id` are dropped while verified `cooling.json` remains intact and hardware is untouched.
  6. Orderly shutdown / full VM reboot boundary (`machine.reboot()`), verifying `boot_id` change, persisted `policy.json`, refusal of cross-boot blind replay and prior-boot `restore_id`, and clean explicit reactivation on the new boot.
  7. Interrupted journal (`stage: "pending"`) refusal across daemon restart, verifying `decision.reason == "recovery"`, non-null `session_blocker`, blocked writes, and zero blind replay.
- **Explicit non-goals and boundaries:**
  - Strict offline/VM scope: zero host changes, `pkexec`/`sudo`, live service operations, charging changes, hardware writes, tuning, stress tests, reboots, or extra passive unplug requests.
  - Does not weaken or alter `nix/test.nix`, `nix/test-cpu.nix`, `nix/test-cooling.nix`, `nix/module.nix`, `nix/central.nix`, or `.github/workflows/ci.yml`.
  - Clean host deployment image and permanent generation transition belong to lane `10-central-deployment`. Multi-domain coordinated apply (adding CPU to workload activation) belongs to lane `02-coordinated-apply`; interruption recovery expansion to lane `03-interruption-recovery`; automatic rule execution to lane `04-auto-lifecycle`; CPU A/B benchmarking to lane `07-cpu-ab`.

## Reference and evidence

### Upstream references (read-only)

Inspected read-only under `../tuf-control-sources/` (see `../tuf-control-sources/README.md`). Audit notes in `../tuf-control-sources/audit/{asusctl,host}.md` are historical observations, **not** live verification. No upstream code was copied; TUF Control remains MIT.

| Reference | Revision | License | Relevant entry points | Observed behavior & deliberate TUF Control differences |
|---|---|---|---|---|
| `asusctl` | `6.5.0` (`ec09e7629da3e4081d9c342e7f323e30158cccfd`) | MPL-2.0 | `asusd/src/ctrl_platform.rs` (`write_platform_profile`, `reapply_fan_curves`, `reload`, `update_policy_ac_or_bat`, `create_tasks`), `ctrl_fancurves.rs`, `rog-profiles/src/lib.rs` (`write_profile_curve_to_platform`), `fan_curve_set.rs` | Disabling automatic profile switching and linked EPP in `/etc/asusd/asusd.ron` does **not** make `asusd` passive: startup, AC/DC transitions, wake, and shutdown still restore charge threshold, firmware settings, fan curves (even disabled curves write hardware), and `nvidia-powerd`. Platform writes invalidate active fan curves; activation errors are logged without propagation. TUF Control excludes `asusd.service` and `asus-shutdown.service` via `nix/central.nix` conflicts/masks, verifies both fans on every transition, and refuses silent fallback. |
| `RyzenAdj` / `ryzen_smu` | `v0.19.0` (`ea71739b4a3e1a0a624dfd1c9c268a31cb2a4182`) / `d2983668300dd2a598e5a7dc40e71ce0678cc270` | LGPLv3 (`main.c` GPL-2.0) / GPL-2.0 | `lib/api.c`, `main.c`, `drv.c` | `managedCpu` uses explicit SMU transactions with same-boot restore and remains intentionally excluded from manual Desk workload activation (`crates/core/src/automation/activation.rs`) until cross-domain rollback exists. |
| Host legacy timer observation | `../tuf-control-sources/audit/host.md` | N/A (read-only audit note) | `nix/module.nix` (`tuf-power.timer`, `tuf-restore.service`) | Legacy restart-based 4 s timer hit `start-limit-hit` under ACAD/UCSI udev bursts. Central mode replaces it with `nix/central.nix` → `tuf-controld power-event` → `power.sock` coalesced in `crates/daemon/src/server.rs::wait_for_power`. |

### Internal implementation paths traced

- `nix/central.nix`: Production udev rule (`ACTION=="add|change|remove", SUBSYSTEM=="power_supply", KERNEL=="ACAD|ucsi-source-psy-*", RUN+="${cfg.package}/bin/tuf-controld power-event"`), `tuf-resample.service` (`resume-event`), `tuf-controld.service` unit sandboxing (`StateDirectory = "tuf-control-central"`, `ProtectKernelTunables = !managed`, `StartLimitIntervalSec = 60`, `StartLimitBurst = 3`), and 9 conflicted/excluded writers (`asusd`, `asus-shutdown`, `tlp`, `lactd`, `power-profiles-daemon`, `auto-cpufreq`, `tuned`, `tuf-restore`, `tuf-initialize`).
- `crates/daemon/src/server.rs`: `notify(resumed)` (2 s send timeout for `resume`, best-effort non-blocking for `power`), `wait_for_power` (100 ms burst coalescing up to 32 datagrams, preserving `resume` anywhere in a burst), and `sample` loop (5 s fallback timeout; 1 s when `powerd` trial enabled).
- `crates/daemon/src/controller/automation.rs` and `crates/daemon/src/controller/automation/restore.rs`: `State::eligibility`, `activation()`, `Controller::activate()` (rechecks legacy markers, refreshes, validates full proposal under writer and process locks, executes `thermal_locked`, records one volatile `WorkloadRestore` only when `changed == true`), `Controller::restore_workload()` (verifies `wake_generation`, confirmed AC, revision, `cooling.json` stage `verified`, observed target; consumes offer before writing), and `State::check_restore()`.
- `crates/daemon/src/controller/thermal.rs`: `Paths::isolated()` (all 9 writers masked to `/dev/null`), `session()` (same-boot drift check vs. cross-boot factory-only admission, refusal of interrupted/drifted journals and unowned custom curves), and `apply_thermal()` (cross-boot restore refusal via `last.boot != session.boot`).

### Exact proof missing after the real Observe cycle

Cross-referencing `docs/evidence/{automation,controller,cpu,cooling,milestones}.md` against generation 66 (legacy host) and the 2026-12-22 Observe trial (`af86639`):

| Lifecycle area | Strongest existing physical evidence | Exact proof still missing on the FA507UI laptop |
|---|---|---|
| **Central udev `ACAD` delivery** | 2026-12-22 standalone observer (`2788d63`) and transient Observe daemon (`af86639`) saw ACAD offline (immediate battery) and returning AC (+5,089 ms confirmation). | **Generation 66 still routed udev events to the masked legacy `tuf-power.timer`.** Both transitions were observed via the 5 s fallback poll in `server.rs`, **not** via `nix/central.nix` → `tuf-controld power-event` → `power.sock`. Real udev rule matching, `< 5 s` delivery, and burst coalescing without `start-limit-hit` remain VM-only (`nix/test.nix`, `nix/test-managed-acceptance.nix`). |
| **Saved Desk workload apply & one-use restore on AC (M5/M9)** | 2026-12-19 temporary Managed M5 trial verified direct `tufctl cooling` transitions and factory return (34/34 fan attributes). | **Never executed through `tufctl workload activate` / `tufctl workload restore` on hardware.** Factory-baseline and custom-curve-baseline Desk apply, duplicate no-op `restore_id` preservation, release-without-restore, and explicit one-use restore + replay refusal are offline/VM-only. |
| **Source-loss invalidation of active selection & `restore_id` (M2/M5/M9)** | 2026-12-19 M2 trial verified one-time 100% charge unplug restoration to 80%; 2026-12-22 Observe cycle had no saved policy, no `nativeCooling`, and no `restore_id`. | Never proven on hardware that a barrel unplug/replug invalidates an active Desk selection and `restore_id` without automatically rewriting `platform_profile` or fan curves, and blocks reactivation until >= 4,000 ms AC confirmation. |
| **Wake invalidation via `resume-event` (M3/M5/M9)** | 2026-12-19 M5 `s2idle` resume on AC verified `cooling.json` stayed `verified` and 34/34 attributes restored cleanly, **before `resume-event` existed**. | Never proven on hardware that `tuf-resample.service` (`tuf-controld resume-event`) invalidates a pre-sleep Desk selection and `restore_id` on matching AC, holds hardware steady (no blind replay), and requires >= 4,000 ms post-wake AC confirmation. Also, the ~60 s delayed RPM settling (6700 → 2700 RPM after factory restore) from 2026-12-19 remains unexplained. |
| **Daemon restart & orderly shutdown / cold-boot boundary (M2/M3/M5)** | 2026-12-19 temporary Managed trials verified `tuf-controld` restart for battery and cooling journals on the same boot, without cold boot or `policy.json` persistence. | Never proven on one integrated Managed build (without temporary runtime masks) that daemon restart drops volatile selection/`restore_id` without touching hardware, and that orderly shutdown + cold boot changes `boot_id`, preserves `policy.json`, refuses cross-boot `restore_id` and blind replay of prior-boot `cooling.json`, and returns cleanly to a known-good generation. |
| **CPU domain exclusion & M6 open gates** | 2026-12-19 manual AC Balanced & planned-reduction trials verified 4 limits + 115 sysfs attributes on same-boot restore. | CPU remains intentionally excluded from manual workload activation; M6 fault recovery, wake, power transitions, sustained load, and negative CO remain outside this acceptance sequence. |

## Verification

All checks ran locally in this isolated worktree (`review/06-managed-acceptance`, based on `d98a554`) using `target/assignment/heavy`. Evidence is strictly separated by tier below.

### Offline & static checks

- `python3 .github/check-source.py`: passed (`Longest Rust function: 99 lines`).
- `nix develop -c cargo fmt --all -- --check`: passed (exit 0).
- `nix develop -c cargo clippy --locked --workspace --all-targets -- -D warnings`: passed (`Finished `dev` profile [unoptimized] target(s) in 1m 48s`, 0 warnings).
- `nix develop -c cargo test --locked --workspace`: passed — **307 passed; 0 failed; 0 ignored** across all workspace crates:
  - `tuf-control`: `test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tuf-controld`: `test result: ok. 95 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 9.12s`
  - `tuf-core`: `test result: ok. 86 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s`
  - `tuf-hardware`: `test result: ok. 43 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s`
  - `tuf-protocol`: `test result: ok. 28 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tuf-recover`: `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tuf-render`: `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.15s`
  - `tuf-session`: `test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tufctl`: `test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
- `nix develop -c cargo build --release --locked --workspace`: passed (`Finished `release` profile [optimized] target(s) in 6m 46s`).
- `nix flake check --print-build-logs`: passed (`all checks passed!`, including `checks.x86_64-linux.{module,package,recovery}` and evaluation of `packages.x86_64-linux.test-managed-acceptance`).
- `nix build --no-link --print-out-paths .#tuf-control .#tufctl .#tuf-controld`: passed (`/nix/store/i2qj2df3qfnh7xhw3jx5vdka3955f2v5-tuf-control-0.1.0`).

### Sandboxed NixOS VM integration rehearsal

- `nix build --no-link -L .#test-managed-acceptance`: **passed** (`test script finished in 37.79s`).
  - Exercised the packaged `tufctl` client, `tuf-controld` (`mode = "managed"`, `nativeCooling = true`), production `nix/central.nix` udev rule (`ACPI0003` `ACAD`), and `tuf-resample.service` across: socket permissions & writer exclusion (`asusd.service` masked), saved Desk workload apply/duplicate/stale/lock/full-once/release/one-use restore on both factory and custom-curve baselines, production `ACAD` udev source loss & 4 s AC confirmation, `tuf-resample.service` wake invalidation on matching AC, `systemctl restart tuf-controld.service`, full `machine.reboot()` cross-boot blind-replay refusal & post-boot explicit reactivation, and interrupted (`pending`) cooling journal refusal.
- Existing VM tests (`nix/test.nix`, `nix/test-cpu.nix`, `nix/test-cooling.nix`) were left unmodified and not weakened; they were not re-executed because neither production Rust code nor those VM definitions changed.

### Physical laptop evidence

- **None executed in this lane.** All FA507UI physical operations remain **PROPOSED / NOT RUN** in the Physical verification queue below. A passing VM rehearsal is not hardware validation.

## Physical verification queue

All physical proposals below are **PROPOSED / NOT RUN**. Nothing in this branch authorizes live execution, host switches, charging changes, tuning, sleep, or reboot. Proposals are consolidated into the smallest sequence that closes the post-Observe runtime lifecycle gaps without repeating passive unplug trials.

### PVQ-06-A — Managed Desk workload apply, stale/duplicate checks, and explicit one-use restore on AC

- **Status:** `PROPOSED / NOT RUN`
- **Priority:** P1 (first physical Managed runtime acceptance step)
- **Prerequisite lane(s):** `06-managed-acceptance` (this lane); temporary or clean Managed deployment with `nativeCooling = true` and `managedCpu = false` (`10-central-deployment` for permanent clean image, or separately approved bounded temporary Managed activation).
- **Owner / excluded writers:** Sole owner `tuf-controld` (`mode = "managed"`, `nativeCooling = true`). Excluded/masked writers (all 9): `asusd.service`, `asus-shutdown.service`, `tlp.service`, `lactd.service`, `power-profiles-daemon.service`, `auto-cpufreq.service`, `tuned.service`, `tuf-restore.service`, `tuf-initialize.service`. No `xyz.ljones.Asusd` D-Bus owner; `tuf-power.timer` inactive/absent.
- **Exact scope & operating conditions:** FA507UI on conventional barrel AC (`ACAD/online == 1`, both UCSI ports offline), idle desktop or console, Dedicated GPU mode, BAT1 threshold 80% with no active `full_once` override, starting from factory `balanced` (`pwm{1,2}_enable == 2`). Save v2 policy containing `desk` (`platform: quiet`, `cooling: factory`, `cpu`/`gpu`/`display_hz`: `unmanaged`). Exercise: preview-only checks (`automation preview select desk`, `workload activate desk <rev>`), stale revision refusal (`rev+1`), `workload activate desk <rev> --apply` (`balanced` → `quiet`), duplicate `workload activate desk <rev> --apply` (`changed: false`, `restore_id` preserved), `automation preview release` (no automatic restore), stale `workload restore` ID refusal, explicit `workload restore <id> --apply` (`quiet` → `balanced`), and one-use replay refusal. Optionally repeat once from a verified custom-curve baseline only if explicitly included in the approval. No CPU, GPU, charge, unplug, sleep, or reboot operations.
- **Prior evidence:** Offline `crates/daemon/src/server/tests/activation.rs`; VM `nix/test-cpu.nix` and `nix/test-managed-acceptance.nix`; prior physical M5 direct `tufctl cooling` trial (2026-12-19). No prior physical `workload activate` / `workload restore` run.
- **Required separate approval and hands-on participation:** Explicit user approval for temporary Managed activation (if not already on a clean Managed boot) and for writing ACPI `platform_profile` (`balanced` → `quiet` → `balanced`) and saving `/var/lib/tuf-control-central/policy.json`. No physical cable or lid action required.
- **Baseline / private backup:** Before any write, capture a private backup of `/var/lib/tuf-control-central/` (if present), `/etc/asusd/` (read-only), current boot ID, active systemd unit/mask list, `platform_profile`, `platform_profile_choices`, all 34 `asus_custom_fan_curve` attributes, CPU/GPU fan RPMs, `ACAD`/`ucsi-source-psy-*`/`BAT1` state, and WMI MUX/dGPU flags.
- **Independent readback:** Direct sysfs reads of `/sys/firmware/acpi/platform_profile`, `/sys/class/hwmon/<asus_custom_fan_curve>/pwm{1,2}_enable` and all 16 `auto_point{1..8}_{temp,pwm}` files, plus `fan{1,2}_input` RPMs, compared against `tufctl cooling status --json` and `tufctl explain --json` before apply, after apply, after release, and after restore.
- **Success and abort criteria:**
  - *Success:* Preview writes nothing; stale revision/ID and replay are refused; apply changes `platform_profile` to `quiet` with `cooling_verified: true`, `automatic_restore: false`, and valid `restore_id`; duplicate apply returns `changed: false` and keeps `restore_id`; release leaves `quiet` untouched; explicit restore returns `platform_profile` to `balanced` and all 34 fan attributes to baseline; replay fails.
  - *Abort:* Any unexpected writer active, `cooling.writable != true`, `cooling.json` enters `drifted`/`incomplete`/`factory_fallback`, fan RPM drops to 0 unexpectedly under load, or independent sysfs readback disagrees with daemon receipt. Stop immediately, preserve journals, do not delete markers.
- **Recovery and restoration checks:** If restore fails or aborts, inspect `/var/lib/tuf-control-central/cooling.json` without editing/replaying it; use `tufctl cooling factory balanced --apply` if writable, or boot `tuf-recovery` specialisation and run `tuf-recover safe` if blocked. Confirm final state matches baseline (`balanced`, `pwm{1,2}_enable == 2`, all 34 attributes, 80% charge threshold) and return to previous generation if temporary.
- **What can be grouped and what must stay isolated:** May be grouped sequentially with **PVQ-06-B** and **PVQ-06-C** inside one approved Managed AC session (ending with explicit return to `balanced`). Must stay isolated from CPU/GPU tuning, negative CO, benchmarks, and reboot (**PVQ-06-D**).

### PVQ-06-B — Central udev `ACAD` delivery, source-loss invalidation, and 4 s AC confirmation

- **Status:** `PROPOSED / NOT RUN`
- **Priority:** P1 (closes the exact udev delivery gap left open by the 2026-12-22 Observe cycle)
- **Prerequisite lane(s):** `06-managed-acceptance` (this lane); **PVQ-06-A** passing in the same Managed session (so `desk` policy and `nativeCooling` ownership are already verified).
- **Owner / excluded writers:** Same as PVQ-06-A, plus active `nix/central.nix` udev rule matching `KERNEL=="ACAD|ucsi-source-psy-*"` calling `tuf-controld power-event` (legacy `tuf-power.timer` and `tuf-restore.service` absent/masked).
- **Exact scope & operating conditions:** Single deliberate barrel-adapter unplug and replug on FA507UI (Dedicated, BAT1 >= 50% and threshold 80%, no `full_once` override) while `desk` is selected and applied (`quiet`, valid `restore_id` active). Observe `udevadm monitor --kernel --udev --subsystem-match=power_supply` alongside timestamped `tufctl explain --json` samples (nominal 250 ms) and `systemctl status tuf-controld`. No USB-C charger connection, no battery drain test, no repeated unplugs.
- **Prior evidence:** 2026-12-22 Observe cycle (`docs/evidence/automation.md#temporary-observe-daemon-on-the-laptop`) proved fallback polling only; VM `nix/test.nix` and `nix/test-managed-acceptance.nix` proved production udev delivery in QEMU.
- **Required separate approval and hands-on participation:** Explicit user approval and hands-on participation to unplug the barrel adapter once, wait ~10–15 s for confirmed battery observation and refusal check, and replug the barrel adapter once.
- **Baseline / private backup:** Reuse verified PVQ-06-A baseline archive; additionally record `udevadm info` for `ACAD` and `tuf-controld` PID/uptime before unplug.
- **Independent readback:** Direct reads of `/sys/class/power_supply/ACAD/online`, both `ucsi-source-psy-*` online attributes, `BAT1/status` and `charge_control_end_threshold`, `/sys/firmware/acpi/platform_profile`, and `pwm{1,2}_enable` before unplug, on battery, immediately after replug, and after >= 4,000 ms AC confirmation.
- **Success and abort criteria:**
  - *Success:* Unplug transitions `explain` to `source: "battery"`, `source_confirmed: true`, `manual_lifetime: null`, `workload_restore: null` in `< 5 s` (faster than fallback poll, corroborated by `udevadm monitor`), with no `start-limit-hit` or daemon restart; `platform_profile` remains `quiet` (no automatic rewrite); old `restore_id` and `workload activate` fail. Replug reports `source: "ac"`, `source_confirmed: false` in `< 5 s`, refuses Desk activation while unconfirmed, and confirms AC >= 4,000 ms later without resurrecting the old `restore_id` or applying any workload. Explicit `tufctl cooling factory balanced --apply` then restores `balanced`.
  - *Abort:* Daemon exits/restarts, `platform_profile` or fan curves change automatically on unplug/replug, `BAT1` threshold drifts from 80%, or udev fails to deliver within fallback window (record journal logs and abort without retrying repeated unplugs).
- **Recovery and restoration checks:** Explicitly run `tufctl cooling factory balanced --apply` on confirmed AC and verify all 34 fan attributes, `balanced`, `ACAD/online == 1`, and `BAT1` threshold 80% match baseline.
- **What can be grouped and what must stay isolated:** Groupable immediately after **PVQ-06-A** in the same Managed session (avoids any extra barrel cycle). Do not combine with `battery full-once` or USB-C testing in the same cycle.

### PVQ-06-C — `tuf-resample.service` (`resume-event`) wake invalidation on AC `s2idle`

- **Status:** `PROPOSED / NOT RUN`
- **Priority:** P2
- **Prerequisite lane(s):** `06-managed-acceptance` (this lane); **PVQ-06-A** passing (and ideally **PVQ-06-B**).
- **Owner / excluded writers:** Same as PVQ-06-A, plus `tuf-resample.service` enabled on `suspend.target` calling `tuf-controld resume-event`.
- **Exact scope & operating conditions:** Single short `s2idle` suspend/resume (~20–30 s sleep) on conventional barrel AC (`ACAD/online == 1` throughout) while `desk` is selected and applied (`quiet`, valid `restore_id` active). Record `systemctl status tuf-resample.service`, `journalctl` for `tuf-resample` and `tuf-controld`, and timestamped `tufctl explain --json` + `fan{1,2}_input` RPM samples after wake.
- **Prior evidence:** 2026-12-19 M5 `s2idle` trial (`docs/evidence/cooling.md#active-custom-cooling-resume-on-ac--2026-12-19`) predated `resume-event` and did not test Desk selection/`restore_id` invalidation; VM `nix/test.nix` and `nix/test-managed-acceptance.nix` proved `tuf-resample.service` wake invalidation in QEMU.
- **Required separate approval and hands-on participation:** Explicit user approval to trigger one `s2idle` suspend and wake the laptop (power button/keyboard or RTC wake).
- **Baseline / private backup:** Reuse verified PVQ-06-A baseline archive; record `/sys/power/suspend_stats/success` before sleep.
- **Independent readback:** Direct reads of `/sys/power/suspend_stats/{success,fail}`, `/sys/firmware/acpi/platform_profile`, all 34 `asus_custom_fan_curve` attributes, `fan{1,2}_input` RPMs (also logging settling time after final restore to `balanced`), and `ACAD/online` before sleep, immediately after wake, after AC confirmation, and after explicit restore.
- **Success and abort criteria:**
  - *Success:* `suspend_stats/success` increments by 1 (`fail` unchanged); `tuf-resample.service` exits 0; `tuf-controld` stays running with same PID; `explain` drops pre-sleep `manual_lifetime` and `workload_restore` and reports `source_confirmed: false` on AC immediately after wake; `platform_profile` remains `quiet` (no blind replay); old `restore_id` and unconfirmed activation are refused; AC confirms >= 4,000 ms later without automatic reapplication; explicit `tufctl cooling factory balanced --apply` returns all 34 attributes to baseline.
  - *Abort:* Suspend/resume error, `tuf-resample.service` failure, `tuf-controld` restart/crash, `cooling.json` marked `drifted`, or hardware profile/curves changed during sleep. Preserve journals and recover manually before any further test.
- **Recovery and restoration checks:** Explicitly run `tufctl cooling factory balanced --apply`, verify 34/34 fan attributes and `balanced` match baseline, and note RPM settling duration (without treating delayed RPM settling as a software failure unless RPM stays 0 or diverges).
- **What can be grouped and what must stay isolated:** Can run after **PVQ-06-B** in the same Managed AC session, or standalone. Must stay isolated from battery-only sleep, hibernate, GPU MUX switching, and CPU tuning.

### PVQ-06-D — Daemon restart, orderly shutdown / cold-boot boundary, and cross-boot blind-replay refusal

- **Status:** `PROPOSED / NOT RUN`
- **Priority:** P2 (required before M3/M12 Managed deployment sign-off)
- **Prerequisite lane(s):** `06-managed-acceptance` (this lane) AND `10-central-deployment` (clean bootable Managed generation/specialisation without temporary runtime masks).
- **Owner / excluded writers:** Clean Managed NixOS generation (`mode = "managed"`, `nativeCooling = true`) with all 9 competing writers disabled at boot (no manual `systemctl mask --runtime` workarounds) and a known-good fallback boot generation (e.g., generation 66 or verified rollback entry) plus `tuf-recovery` specialisation present in the boot menu.
- **Exact scope & operating conditions:** On conventional AC:
  1. Apply `desk` (`balanced` → `quiet`, valid `restore_id_1`), then run `systemctl restart tuf-controld.service`. Verify volatile selection and `restore_id_1` are dropped, `cooling.json` remains `verified`, `platform_profile` stays `quiet`, and `workload restore <restore_id_1> --apply` fails.
  2. Re-verify `cooling.json` records current `boot_id`, then perform one orderly reboot into the same Managed generation (so firmware resets `platform_profile` to boot default while `/var/lib/tuf-control-central/{policy,cooling}.json` persist).
  3. After boot, verify `boot_id` changed, `tuf-controld` did **not** blindly replay `quiet` from the previous boot's `cooling.json`, `restore_id_1` is refused, persisted `policy.json` is intact, and one fresh explicit `desk` select → apply → restore cycle succeeds on the new boot.
  4. Reboot back to the operator's chosen known-good default generation if this was a trial boot.
- **Prior evidence:** VM `nix/test-managed-acceptance.nix` (full `machine.reboot()` + daemon restart + interrupted journal refusal) and `nix/test.nix` (battery reboot). No prior physical Managed cold-boot lifecycle trial.
- **Required separate approval and hands-on participation:** Separate explicit user approval for boot generation selection, daemon restart, and two orderly reboots (into Managed test entry and back to default generation if temporary), with operator present at the console/boot menu.
- **Baseline / private backup:** Full private backup of `/var/lib/tuf-control-central/`, current NixOS default boot entry, `boot_id`, and all baseline sysfs/hardware readings before reboot.
- **Independent readback:** Compare `/proc/sys/kernel/random/boot_id`, `/sys/firmware/acpi/platform_profile`, all 34 fan attributes, `BAT1/charge_control_end_threshold`, WMI MUX/dGPU flags, and `systemctl --failed` before restart, after restart, immediately after reboot, and after returning to the default generation.
- **Success and abort criteria:**
  - *Success:* Zero failed units; restart drops volatile offers without touching hardware; reboot changes `boot_id`, performs zero cross-boot blind replay, refuses prior-boot `restore_id`, keeps `policy.json`, allows clean fresh explicit Desk apply+restore, and returns cleanly to baseline/default generation.
  - *Abort:* Any unexpected writer starts at boot, `tuf-controld` hits `StartLimitBurst`, hardware comes up with unowned custom curves (`unverified custom cooling after boot`), or any journal enters `incomplete`/`drifted`. Boot the known-good generation or `tuf-recovery` specialisation immediately and preserve `/var/lib/tuf-control-central/` for inspection.
- **Recovery and restoration checks:** Boot menu fallback to known-good generation; `tuf-recovery` specialisation + `tuf-recover safe` available if hardware state needs offline conservative reset. Verify baseline sysfs and zero stray runtime masks after return.
- **What can be grouped and what must stay isolated:** **Must stay isolated** from non-reboot sessions (**PVQ-06-A/B/C**) because it requires a clean bootable Managed generation from lane `10-central-deployment` and an explicit reboot window.

## Integration and review

### Dependencies

- **Upstream / sibling lanes:**
  - `10-central-deployment`: required before executing **PVQ-06-D** on a clean Managed boot without temporary runtime masks.
  - `02-coordinated-apply`: future multi-domain workload activation (adding `managedCpu` with cross-domain rollback) will extend the acceptance matrix; this lane intentionally keeps CPU unmanaged for Desk activation as currently enforced by `crates/core/src/automation/activation.rs`.
  - `03-interruption-recovery`: any expanded recovery/revalidation flows for interrupted transactions will integrate alongside the Phase 8 interrupted-journal refusal check in `nix/test-managed-acceptance.nix`.
  - `04-auto-lifecycle`: any future automatic rule execution or automatic restore policy is separate from this manual-activation-only acceptance rehearsal.
- **No unreviewed sibling dependencies:** This branch depends only on base `d98a554`.

### Interfaces touched

- `nix/test-managed-acceptance.nix` (new standalone NixOS VM test; reuses patterns from `nix/test.nix`, `nix/test-cooling.nix`, and `nix/test-cpu.nix` without modifying them).
- `flake.nix` (single-line isolated package registration `test-managed-acceptance` under `packages.${system}`; `checks.${system}`, `nixosModules.default`, `nix/module.nix`, `nix/central.nix`, and `.github/workflows/ci.yml` are unchanged).
- `docs/review/06-managed-acceptance.md` (this reviewable lane handoff and pooled physical verification queue).

### Review risks

- **CI wiring:** `test-managed-acceptance` is registered in `flake.nix` as an isolated package and is **not** added to `.github/workflows/ci.yml` per lane rules ("do not change production module or existing CI job semantics"). During human integration, reviewers should decide whether to add `.#test-managed-acceptance` to the `vm` job in `.github/workflows/ci.yml`.
- **Delayed physical RPM settling (M5):** The 2026-12-19 physical cooling resume trial observed ~60 s RPM settling after returning to factory Balanced even though all 34 driver attributes matched immediately. The synthetic VM fixture cannot model EC fan inertia; **PVQ-06-C** explicitly records RPM settling time without conflating it with driver-attribute readback.
- **Physical udev timing vs. VM udev timing:** QEMU `ACPI0003` + `udevadm trigger` proves production udev rule matching, binary invocation, and socket delivery before the 5 s fallback, but does **not** prove FA507UI EC/ACPI event timing or UCSI interaction; **PVQ-06-B** closes that gap on hardware.
- **Scope discipline:** No production Rust code, NixOS module semantics, or live host state were altered.
