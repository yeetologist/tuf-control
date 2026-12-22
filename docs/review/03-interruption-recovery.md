# 03-interruption-recovery: Multi-domain interruption recovery and rollback (M1 M9)

Branch: `review/03-interruption-recovery` (based on `d98a554`, strictly offline/VM scope; no host changes, no live hardware writes, no combined writer enabled).

## Scope

This lane delivers durable multi-domain interruption recovery records, a pure failure-matrix and reverse-order compensation decision engine, a pluggable reverse-order recovery executor, and durable daemon-side persistence with offline restart regression tests for planned **platform + paired cooling + CPU** transactions, independently of lane `02-coordinated-apply` and lane `04-auto-lifecycle`.

- **Ordered forward stages (handoff to `02-coordinated-apply`):**
  1. `Baseline` — validated baseline snapshots captured before any hardware write.
  2. `Platform` — ACPI platform profile write (which can clear firmware fan-curve activation).
  3. `Cooling` — paired CPU/GPU fan-curve staging and activation.
  4. `Cpu` — boost off, CO 0 clear, EPP staging, RyzenAdj limits, boost, optional negative CO.
  5. `Verification` — cross-domain readback verification and durable receipt persistence.
- **Reverse-order compensation (`Cpu -> Cooling -> Platform`):**
  - Never blindly replay boot markers across a reboot (`Blocker::RebootMismatch` -> `RecoveryVerdict::Blocked`, `lock_co: true`).
  - Never raise CPU power limits automatically (`would_raise_power` refuses any STAPM, slow PPT, fast PPT, or Tctl increase and selects conservative `CpuAction::ReduceDemand`).
  - Never restore unknown Curve Optimizer offsets (`co_steps < 0` or any fault/drift locks CO and only requests CO 0 with no voltage readback claim).
  - Never roll past unresolved controls: an `Incomplete` or `Blocked` CPU control blocks Cooling and Platform rollback; an `Incomplete` or `Blocked` Cooling control blocks Platform rollback.
  - Honest outcome distinction: `FullyVerified`, `RolledBack`, `Reduced`, `Partial`, `Blocked`, and `Incomplete`.
  - Idempotent re-evaluation and execution: already-resolved or blocked records never double-write, never unlock `co_locked`, and never escalate from `Reduced` to `RolledBack`.
- **Single-domain path and defaults preserved:** current manual platform/cooling and CPU paths, defaults, and NixOS assertions remain intact. No combined writer is enabled.

### Minimal handoff to `02-coordinated-apply` and `04-auto-lifecycle`

- **`crates/core/src/recovery.rs` (`tuf_core::recovery`)**:
  - `ORDERED_STAGES` / `TransactionStage::{Baseline, Platform, Cooling, Cpu, Verification}`
  - `TransactionRecord` (`planned`, `begin_stage`, `verify_stage`, `persist_verified_receipt`, `validate`, `blocks_automation`)
  - `DomainBaseline`, `DomainTarget`, `DeviceIdentity`, `DomainOutcomes`, `RecordPhase`, `RecoveryStep`, `StepOutcome`
  - `CoolingJournalSummary`, `CpuJournalSummary`, `RecoveryContext`, `RecoveryPlan`, `RecoveryVerdict`, `Blocker`
  - `plan_recovery(&TransactionRecord, &RecoveryContext) -> RecoveryPlan`
  - `would_raise_power(observed: cpu::Limits, target: cpu::Limits) -> bool`
  - `TransactionStore`, `RecoveryBackend`, `execute_recovery`
- **`crates/daemon/src/controller/recovery.rs`**:
  - Durable atomic file: `transaction.json` beside `battery.json`, `cooling.json`, and `cpu.json`.
  - `Paths::read_transaction`, `Paths::save_transaction` (and `impl TransactionStore for Paths`), `Paths::cooling_journal_summary`, `Paths::cpu_journal_summary`, `Paths::transaction_blocks_automation`, `Paths::reconcile_transaction`, and passive `Paths::multi_recovery_status` (omitted from status JSON when `transaction.json` is absent).
  - `Paths::legacy_clear` refuses writes when an unresolved or invalid `transaction.json` is present.

## Reference and evidence

Read-only upstream sources under `../tuf-control-sources/` (no code copied; TUF Control remains MIT):

- **asusctl 6.5.0** (`ec09e7629da3e4081d9c342e7f323e30158cccfd`, MPL-2.0):
  - `asusd/src/ctrl_platform.rs::{write_platform_profile, reapply_fan_curves, apply_fan_curves_and_ppt}`: writing an ACPI platform profile can reset active custom fan curves and is coupled to PPT ordering; therefore `Platform` must precede `Cooling`, and compensation after a `Platform` write must treat cooling curves as potentially invalidated.
  - `rog-profiles/src/lib.rs::write_profile_curve_to_platform`, `fan_curve_set.rs::CurveData::write_to_device`: disabling one fan curve can reset all curves, and activation write errors are swallowed upstream; TUF Control checks both fans explicitly and treats activation failure as `Incomplete` rather than rolling past it.
- **RyzenAdj v0.19.0** (`ea71739b4a3e1a0a624dfd1c9c268a31cb2a4182`, CLI GPL-2.0, library LGPLv3) and **ryzen_smu** (`d2983668300dd2a598e5a7dc40e71ce0678cc270`, GPL-2.0):
  - `RyzenAdj/main.c`, `lib/api.c::{set_stapm_limit, set_fast_limit, set_slow_limit, set_tctl_temp, set_coall}` (Hawk Point MP1 `0x14`/`0x15`/`0x16`/`0x19`, all-core CO `0x4C`): commands are sequential and non-transactional with no atomic rollback and no voltage/CO readback. `ryzen_smu/smu.c` can interleave global mailbox state across competing clients.
  - Consequently, CPU compensation never restores unknown CO (only requests CO 0 and sets `co_locked = true`), never raises power limits automatically, and blocks downstream cooling/platform rollback whenever CPU recovery is `Incomplete`.
- **Prior repository evidence (not live verification of this branch):**
  - `docs/evidence/cooling.md`: M5 single-domain AC platform + paired cooling transaction, factory release, and s2idle wake on an earlier build; delayed RPM settling remains open.
  - `docs/evidence/cpu.md`: M6 manual AC zero-CO CPU trial, planned reduction with retained snapshot, and same-boot restore on an earlier build; fault recovery, negative CO, battery/USB-C transitions, and cold boot remain unverified on hardware.
  - `docs/evidence/automation.md`: M9 one-use volatile platform+cooling workload restore and barrel-adapter confirmation; combined multi-domain execution is intentionally not yet enabled.
  - `docs/architecture/decisions.md` (Q185, Q194): unified durable interruption recovery and per-domain rollback boundaries.

## Verification

All checks below ran offline in this worktree (`review/03-interruption-recovery`) on commits `45be336` and `b65f246`. No live hardware writes, host deployment, or VM guest runs were executed.

- **Source policy (`python3 .github/check-source.py`):** passed (`Longest Rust function: 99 lines`).
- **Formatting (`nix develop -c cargo fmt --all -- --check`):** passed (clean diff).
- **Strict Clippy (`nix develop -c cargo clippy --locked --workspace --all-targets -- -D warnings`):** passed (`Finished \`dev\` profile [unoptimized] target(s) in 9.54s`, zero warnings/errors; pre-existing transitive `proc-macro-error2 v2.0.1` future-incompat note unchanged).
- **Workspace unit & offline restart tests (`nix develop -c cargo test --locked --workspace`):** **323 passed; 0 failed; 0 ignored** (+16 new tests over the `d98a554` 307-test baseline):
  - `tuf-core`: `97 passed; 0 failed` (includes 11 new `recovery::tests::*` covering ordered stage progression, reboot mismatch, AC->battery source mismatch, power-increase refusal, unknown CO refusal, never rolling past unresolved CPU/cooling controls, stopped-controller write-vs-receipt reconciliation, device/wake/session/invalid snapshot handling, interrupted recovery resume, idempotence, clean same-session reverse-order rollback, and validation/hard blockers)
  - `tuf-controld`: `100 passed; 0 failed` (includes 5 new `controller::recovery::tests::*` offline durable disk restart regressions using `transaction.json`, `cooling.json`, `cpu.json`, and `boot_id` files)
  - `tuf-hardware`: `43 passed; 0 failed`
  - `tuf-protocol`: `28 passed; 0 failed`
  - `tuf-control` (GUI): `19 passed; 0 failed`
  - `tuf-session`: `15 passed; 0 failed`
  - `tufctl` (CLI): `15 passed; 0 failed`
  - `tuf-recover`: `3 passed; 0 failed`
  - `tuf-render`: `3 passed; 0 failed`
- **Release build (`nix develop -c cargo build --release --locked --workspace`):** passed.
- **Flake checks (`nix flake check --print-build-logs`):** passed.
- **Package builds (`nix build --no-link .#tuf-control .#tufctl .#tuf-controld`):** passed (`/nix/store/nqslb5296gz25rf9lxsjd9mh7kkx861k-tuf-control-0.1.0`).
- **Skipped checks:** NixOS VM suites (`test-controller`, `test-cooling`, `test-cpu`, `test-recovery`, etc.) were not rerun because no NixOS module, service, or single-domain execution path changed; all live physical trials are deferred to the Physical verification queue below. Log preserved in ignored `target/assignment/verify-release-nix.log`.

## Physical verification queue

All proposals below are **PROPOSED / NOT RUN**. No live operations, host changes, or hardware writes were performed on this branch.

### Proposal 1: Multi-domain interrupted-apply conservative reduction on conventional AC (PROPOSED / NOT RUN)

- **Status:** PROPOSED / NOT RUN
- **Priority:** High (required before enabling any combined platform + cooling + CPU writer in Managed mode)
- **Prerequisite lane(s):** `02-coordinated-apply`, `03-interruption-recovery`, `04-auto-lifecycle`, `05-capability-map`
- **Owner / excluded writers:** `tuf-controld` in isolated Managed mode (`nativeCooling = true`, `managedCpu = true`); `asusd`, `asus-shutdown`, `tlp`, `lactd`, `power-profiles-daemon`, `auto-cpufreq`, `tuned`, `tuf-restore`, `tuf-initialize` masked and inactive; `xyz.ljones.Asusd` bus name absent; UPower charge control excluded.
- **Exact scope & operating conditions:** FA507UI (Ryzen 9 8945H), conventional barrel AC online, both UCSI inputs offline, zero-CO only (`co_steps = 0`), clean Managed boot generation (not legacy generation 66), no active benchmark or Dynamic Boost trial. Exercise one bounded synthetic interruption after `Cooling` / during `Cpu` staging via an approved test build, restart `tuf-controld`, and verify read-only reconciliation followed by explicit operator-triggered conservative reduction (`Cpu -> Cooling` factory release, no automatic power increase).
- **Prior evidence:** Offline unit and durable restart regression tests on this branch; prior single-domain M5/M6 AC trials in `docs/evidence/cooling.md` and `docs/evidence/cpu.md` (earlier builds, not combined).
- **Required separate approval and hands-on participation:** Explicit user approval for temporary Managed test boot, controlled service restart during transaction, and recovery command execution; hands-on presence to confirm console/reboot fallback if needed.
- **Baseline / private backup:** Verify private backup of `/var/lib/tuf-control-central/` and `/etc/asusd/` before starting; record boot ID, ACPI platform profile (`asus-wmi` and `amd-pmf`), all 34 fan attributes, both RPMs, global + 16 CPU policy boost/EPP/governor/scaling limits, and `ryzenadj --info` limits.
- **Independent readback:** Separate sysfs reads of `/sys/firmware/acpi/platform_profile`, `asus_custom_fan_curve` hwmon tables/enables/RPM, `/sys/devices/system/cpu/cpufreq/boost` + all 16 policies, and separate `ryzenadj --info` invocation; confirm `transaction.json` phase is `reduced` with `co_locked: true` and `receipt_persisted: true`.
- **Success and abort criteria:** Success: boost disabled globally and across all 16 policies, CO 0 acknowledged (no voltage readback claimed), custom fans released to factory (`enabled = 2`), no limit increase above observed pre-recovery limits, automation remains blocked until explicit review. Abort immediately on any unexpected power-source change, temperature spike, stuck boost flag, or competing writer; fall back to `tuf-recovery` specialisation and `sudo tuf-recover safe`.
- **Recovery and restoration checks:** Verify `transaction.json` blocks subsequent automatic or manual applies until reviewed; verify explicit operator return to baseline generation and independent readback matching initial baseline; never replay archived journals.
- **Grouping / isolation:** Must stay isolated from negative-CO trials, GPU/MUX switching, Dynamic Boost trials, and battery/USB-C unplug tests. Can be grouped in the same approved Managed AC session as a clean zero-CO `02-coordinated-apply` baseline rehearsal only if baseline and private backups are re-verified between legs.

### Proposal 2: Cross-boot unresolved multi-domain marker refusal check (PROPOSED / NOT RUN)

- **Status:** PROPOSED / NOT RUN
- **Priority:** Medium (required before M12 deployment sign-off for combined workloads)
- **Prerequisite lane(s):** `03-interruption-recovery`, `04-auto-lifecycle`, `10-central-deployment`
- **Owner / excluded writers:** `tuf-controld` in isolated Managed mode with the same nine excluded services masked and inactive.
- **Exact scope & operating conditions:** FA507UI on conventional AC, following Proposal 1 or a clean Managed boot with a controlled unresolved `transaction.json` from a prior boot ID. Reboot into the same Managed test boot and verify passive startup reconciliation reports `Blocked` (`RebootMismatch`) without issuing any ACPI profile, hwmon fan, cpufreq, or RyzenAdj writes.
- **Prior evidence:** Offline restart and boot-ID-change regression tests in `crates/daemon/src/controller/recovery/tests.rs`.
- **Required separate approval and hands-on participation:** Explicit user approval for a reboot into the Managed test generation and return to the original default generation.
- **Baseline / private backup:** Verify private backup of state directory and boot-default generation before reboot; capture post-boot hardware baseline independently before starting or inspecting `tuf-controld`.
- **Independent readback:** Compare pre-daemon and post-daemon-start sysfs/RyzenAdj readings (must be 100% unchanged); inspect `tufctl status --json` and `journalctl -b -u tuf-controld` to confirm zero hardware writes and `RebootMismatch` block.
- **Success and abort criteria:** Success: zero hardware writes across reboot, `co_locked` preserved, automation and new applies refused. Abort if any automatic write occurs on boot; boot `tuf-recovery` or previous NixOS generation immediately.
- **Recovery and restoration checks:** Return to default generation and verify all hardware attributes match clean boot baseline.
- **Grouping / isolation:** Must stay isolated from MUX/graphics switching and power-source transitions; can follow Proposal 1 as a separate reboot-gated leg once Proposal 1 cleanup is complete.

## Integration and review

### Dependencies

- **Depends on:** `d98a554` (`tuf_core::{cooling, cpu, policy}`, `tuf_controld` atomic `crate::write` and existing `cooling.json`/`cpu.json` schemas). No dependencies on unreviewed sibling lanes.
- **Consumed by:**
  - `02-coordinated-apply`: uses `TransactionStage` (`Baseline`, `Platform`, `Cooling`, `Cpu`, `Verification`), `TransactionRecord`, `TransactionStore`, `RecoveryBackend`, and `execute_recovery` to persist durable intent/stages and execute reverse-order compensation on failure.
  - `04-auto-lifecycle`: uses `Paths::transaction_blocks_automation` and `Paths::reconcile_transaction` on daemon startup, wake, and power transitions to block unsafe automation and surface unresolved multi-domain state.

### Interfaces

- `crates/core/src/recovery.rs` (`tuf_core::recovery`): pure policy types, validation, `plan_recovery`, `would_raise_power`, `TransactionStore`, `RecoveryBackend`, `execute_recovery`.
- `crates/daemon/src/controller/recovery.rs`: `transaction.json` atomic persistence, `cooling.json`/`cpu.json` disk summaries, `reconcile_transaction`, `transaction_blocks_automation`, passive `multi_recovery_status`.
- `crates/daemon/src/controller.rs`: wires `mod recovery;`, includes `multi_recovery` in `snapshot()` only when `transaction.json` exists, and checks `transaction_blocks_automation()` in `legacy_clear()`.

### Review risks

- **Schema alignment with `cooling.json` and `cpu.json`:** `CoolingDiskJournal` and `CpuDiskJournal` mirror the private `Journal` structs in `thermal.rs` and `cpu.rs` with `#[serde(deny_unknown_fields)]` to avoid editing those files and creating merge conflicts. If a sibling lane adds fields to `cooling.json` or `cpu.json`, the summary structs in `controller/recovery.rs` must be updated in lockstep during integration.
- **Conservative reduction vs. full rollback policy:** When any mismatch, drift, interruption, negative CO, or potential power increase is present, `plan_recovery` intentionally chooses conservative reduction (`ReduceDemand` + `ReleaseFactory`) or `Blocked` rather than attempting snapshot replay. Reviewers should verify this matches Q185/Q194 before wiring `02-coordinated-apply`.
- **Offline scope:** All verification on this branch is offline (unit tests, durable disk restart regressions, workspace build/clippy/flake checks). No physical hardware behavior is claimed.
