# 04-auto-lifecycle — Automatic workload activation and end-of-override restoration (M9)

## Scope

This review branch (`review/04-auto-lifecycle`, based on `d98a554`) implements the missing opt-in automatic workload activation and end-of-override restoration lifecycle as a pure core state machine and a deterministic synthetic shadow execution harness, strictly offline and distinct from lanes `02-coordinated-apply` and `03-interruption-recovery`.

- **Added modules:**
  - `crates/core/src/automation/lifecycle.rs` (`LifecycleEngine`, `LifecycleConfig`, `LifecycleInput`, `LifecycleIntent`, `StepOutput`, `AdmissionGates`, `WriteAuthorization`, `WriteDenial`, `ConflictState`, `OverrideSnapshot`, `RestoreBlocked`, `BlockReason`, `NoOpReason`, `QuarantineEntry`, `FailureSeverity`, `EvidenceTrust`, `ExecutionMode::ShadowOnly`, `MonitorPolicy::DisabledByDefault`).
  - `crates/core/src/automation/shadow.rs` (`ShadowHarness`, `ShadowStep`, `ShadowEffect`).
  - `crates/core/src/automation/lifecycle_tests.rs` (14 focused regression tests covering all required lifecycle transitions and safety invariants).
  - `crates/core/docs/lifecycle.md` and `crates/core/docs/shadow.md`.
- **Unchanged boundaries:**
  - Manual activation (`crates/core/src/automation/activation.rs`) and daemon manual restore (`crates/daemon/src/controller/automation/restore.rs`) semantics are preserved verbatim.
  - Real hardware writes are **opt-out by construction**: `ExecutionMode` has only `ShadowOnly`, `WriteAuthorization` only produces `Denied`, and `MonitorPolicy` is `DisabledByDefault` (no monitors started by default).
  - No host changes, no live controller requests, no NixOS deployment changes, no shared documentation edits (`HANDOFF.md`, `README.md`, `CONTROL_MAP.md`, `roadmap.md`, `milestones.md` untouched).

## Reference and evidence

### Upstream and legacy references inspected (read-only)

1. **Niri (`niri` / `niri-ipc`)** — `../tuf-control-sources/niri` at `v26.04` (`8ed0da44d974c32c6877d2f4630c314da0717ecb`), license `GPL-3.0-or-later`.
   - Entry points: `niri-ipc/src/lib.rs` (`Request::Windows`, `Event::WindowsChanged`, `Event::WindowOpenedOrChanged`, `Event::WindowClosed`, `Event::WindowFocusChanged`).
   - Clean-room boundary: no GPL code copied; original TUF Control code remains MIT. `crates/session/src/{events.rs,watch.rs}` already implements a clean-room user-scoped event watcher for preview only.
   - Expected behavior & difference: Niri window events are user-session observations and can churn rapidly during focus switching. Unlike a live compositor trigger, `04-auto-lifecycle` treats client-submitted `Applications` as `EvidenceTrust::UntrustedClient` by default and blocks any automatic activation derived from untrusted client window evidence. Even for trusted observations, rapid focus churn is damped by `rule_activate_delay_ms` / `rule_release_delay_ms` (Q152), while power-loss reductions bypass delays immediately.
2. **Legacy restore and automatic switching** — `crates/daemon/src/main.rs::automatic` and `nix/module.nix` (`tuf-restore.service`, udev power rules).
   - Entry points: `crates/daemon/src/main.rs::automatic`, `recover`, `restore`; `crates/core/src/lib.rs::Config::select`.
   - Observed legacy behavior: legacy `automatic` drops active records on any source change (even pins), enters `safe()` when automation is disabled on source change, and pauses automatic restore after fallback via a `ROLLED_BACK` marker.
   - Deliberate differences in central M9 lifecycle (per Q138–Q160, Q194):
     - Pins preserve workload **identity** across source changes and re-resolve the target variant for the new source (Q154), instead of dropping the pin or carrying over AC settings onto battery.
     - Pausing automation suspends ordinary rules/defaults without resetting hardware or emitting a restore (Q156).
     - Sleep/wake increments `wake_generation`, invalidates pre-wake restore snapshots, requires power-source re-confirmation, and reconciles against fresh observed hardware state rather than blindly replaying the pre-sleep workload (Q157).
     - Repeated failures on one rule/workload use bounded retry backoff and selective per-key quarantine without disabling unrelated rules, while safety-critical failures escalate to a global `SafetyCriticalHalted` state (Q160).
3. **Existing central automation and prior evidence** — `crates/core/src/automation{.rs,/session.rs,/replay.rs,/activation.rs}`, `crates/daemon/src/controller/automation{.rs,/restore.rs}`, `crates/session/src/{events,watch}.rs`, `docs/evidence/automation.md`.
   - Prior offline/VM evidence: deterministic simulation, offline event replay, FA507UI barrel-adapter burst replay, scoped Niri preview watch (`test-session`), manual AC platform+cooling activation and explicit one-use rollback (`test-controller`, `test-cpu`, `test-cooling`, `test-automation`).
   - Prior physical evidence (2026-12-22, generation 66, read-only): passive release observer and temporary Observe daemon confirmed battery on first sample and returning barrel AC after 4,009 ms (standalone) / +5,089 ms (Observe service) across 3 ACAD notifications each way, with zero hardware writes. No live automatic workload activation or automatic end-of-override restoration has ever been executed on the laptop.

### Intended independent checks

- Pure core deterministic unit and shadow-harness tests (`crates/core/src/automation/lifecycle_tests.rs`) exercising all 14 lifecycle regression tests offline with synthetic `cooling::State`, `PolicyStore`, and `Session` fixtures.
- Full workspace CI gate (source policy, formatting, strict Clippy, workspace tests, release build, flake check, production package builds, and offline automation VM check if feasible).

## Verification

All checks ran strictly offline inside this worktree (`/home/bam/Documents/Github/tuf-control-04-auto-lifecycle`) via `target/assignment/heavy`. Zero live controller requests, zero hardware writes, zero host changes, and zero physical trials were executed.

### Offline Rust & source checks

- `python3 .github/check-source.py`: passed (`Longest Rust function: 99 lines`).
- `cargo fmt --all -- --check`: passed (exit 0).
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: passed (`Finished `dev` profile [unoptimized] target(s) in 3.89s`, 0 warnings).
- `cargo test --locked --workspace`: passed — **321 passed; 0 failed; 0 ignored** across all 9 workspace crates (14 new tests in `tuf_core::automation::lifecycle_tests`):
  - `tuf-control`: `test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tuf-controld`: `test result: ok. 95 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 9.08s`
  - `tuf-core`: `test result: ok. 100 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s`
  - `tuf-hardware`: `test result: ok. 43 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s`
  - `tuf-protocol`: `test result: ok. 28 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tuf-recover`: `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tuf-render`: `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.15s`
  - `tuf-session`: `test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tufctl`: `test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
- `cargo build --release --locked --workspace`: passed (`Finished `release` profile [optimized] target(s) in 0.29s`).

### Nix flake, package & sandboxed VM checks

- `nix flake check --print-build-logs`: passed (`all checks passed!`).
- `nix build --no-link .#tuf-control .#tufctl .#tuf-controld`: passed.
- `nix build --no-link .#test-automation`: passed (`vm-test-run-tuf-automation.drv` succeeded in sandboxed NixOS VM, verifying packaged CLI + GUI offline automation simulation and replay remain intact).
- Other VM suites (`test-controller`, `test-session`, `test-cooling`, `test-cpu`, etc.) were not rerun because this lane adds pure `tuf-core` lifecycle/shadow modules without altering daemon, session, cooling, CPU, or NixOS module code.
- Live hardware verification: **none run** (strictly deferred to the pooled Physical verification queue below). Logs saved in ignored `target/assignment/rust-ci.log` and `target/assignment/nix-ci.log`.

## Physical verification queue

All items below are **PROPOSED / NOT RUN**. No live hardware writes, service changes, host NixOS deployments or physical trials were executed in this lane.

### Proposal 1: Shadow-mode automatic lifecycle observation on barrel AC cycle (PROPOSED / NOT RUN)

- **Priority:** P1 (first physical check after lane integration)
- **Prerequisite lane(s):** `04-auto-lifecycle` merged and reviewed; `10-central-deployment` (clean Managed/Observe deployment build on the target revision, not generation 66)
- **Owner / excluded writers:** Central `tuf-controld` in `observe` (or `managed` with automatic execution still disabled / shadow-only); exclude `asusd`, `tlp`, `lactd`, `power-profiles-daemon`, `auto-cpufreq`, `tuned`, `tuf-restore.service`, `tuf-initialize.service` in `managed`
- **Exact scope & operating conditions:** Single FA507UI laptop on conventional barrel AC (≥50% battery, idle desktop, no active benchmark or GPU trial). Verify udev `ACAD` delivery into the shadow lifecycle engine across one AC → Battery → AC cycle: confirm 3-notification bursts deduplicate to 1 shadow intent, battery transition is immediate (`protective = true`), and returning AC waits for the 4,000 ms confirmation window with zero real writes.
- **Prior evidence:** Offline replay and `lifecycle_tests::one_decision_emits_one_intent_and_deduplicates_barrel_burst`; 2026-12-22 passive physical barrel cycle (4,009 ms confirmation); `test-controller` VM udev delivery.
- **Required separate approval and hands-on participation:** Explicit user approval to run the reviewed build on the host; user physically unplugs and replugs the barrel adapter.
- **Baseline / private backup:** Record `tufctl status --json`, `tufctl capabilities --json`, sysfs `platform_profile`, fan curves, and battery threshold into an ignored private log before starting; export policy with `tufctl export`.
- **Independent readback:** Compare sysfs `platform_profile`, hwmon fan enables/PWM, and `tufctl status --json` before and after the cycle to confirm zero hardware mutations during shadow observation.
- **Success and abort criteria:** Success = exact 1-to-1 shadow intent deduplication, immediate battery protective intent, 4,000 ms AC confirmation, zero hardware writes. Abort immediately if any unexpected hardware write, competing writer, or thermal anomaly occurs.
- **Recovery and restoration checks:** No writes expected; if any state drifted, stop the temporary test service and verify sysfs matches baseline.
- **Grouping / isolation:** Can be grouped with central udev `ACAD` verification from `10-central-deployment`; must stay isolated from live CPU/GPU tuning or MUX switching.

### Proposal 2: Opt-in automatic platform-and-cooling end-of-override restoration on AC (PROPOSED / NOT RUN)

- **Priority:** P2
- **Prerequisite lane(s):** `02-coordinated-apply` (verified coordinated apply path), `03-interruption-recovery` (verified journal & recovery gate), `04-auto-lifecycle`, and Proposal 1 passed
- **Owner / excluded writers:** `tuf-controld` in `managed` mode with `nativeCooling = true`; `managedCpu`, Dynamic Boost trials, and LACT excluded; `asusd`, `tlp`, `lactd`, `power-profiles-daemon`, `auto-cpufreq`, `tuned`, `tuf-restore.service` disabled
- **Exact scope & operating conditions:** Conventional AC, idle desktop, platform-and-cooling-only saved workload (`Desk`), explicit timed override (1 min) and command-scoped override exit. Verify pre-override snapshot capture, one-use restoration upon override expiry/exit, and refusal of a second replay.
- **Prior evidence:** Offline `lifecycle_tests::timed_override_expires_and_restores_pre_override_snapshot`, `command_exit_restores_eligible_snapshot`, `restoration_rejects_lost_drifted_stale_rebooted_and_unsafe_snapshots`; prior M5 physical AC cooling restore (34 attributes matched).
- **Required separate approval and hands-on participation:** Explicit user approval for live Managed platform+cooling writes and temporary test-boot activation.
- **Baseline / private backup:** Export v2 policy, record sysfs `platform_profile` and all 34 hwmon fan attributes before trial; ensure `tuf-recovery` specialisation is available.
- **Independent readback:** Read back `platform_profile` and all hwmon fan enable/temp/PWM sysfs nodes after activation and after automatic end-of-override restore; verify exact match to baseline.
- **Success and abort criteria:** Success = single activation intent, verified target readback, single restore intent on expiry/exit, exact baseline match, snapshot marked consumed. Abort on any readback mismatch, pending journal, unexpected fan stop, or external drift; do not retry automatically.
- **Recovery and restoration checks:** If restore is skipped or fails, verify safety halt / quarantine engages without retry; restore via `tufctl cooling factory balanced --apply` or `tuf-recover safe` in `tuf-recovery` boot and re-verify sysfs.
- **Grouping / isolation:** Must stay isolated from CPU undervolting, GPU/MUX trials, and suspend/wake trials until single-session AC restore passes.

### Proposal 3: Suspend/resume (s2idle) wake reconciliation and snapshot invalidation (PROPOSED / NOT RUN)

- **Priority:** P3
- **Prerequisite lane(s):** Proposal 2 passed; `03-interruption-recovery` wake/journal verification
- **Owner / excluded writers:** Same Managed `nativeCooling`-only ownership boundary as Proposal 2; all legacy restore services and competing tuning daemons excluded
- **Exact scope & operating conditions:** Conventional AC, active override before s2idle suspend, wake on AC (and separately wake on Battery). Verify `wake_generation` increments, pre-wake restore snapshot is invalidated (`InvalidatedByWake`), returning AC re-confirms before any action, and reconciliation checks observed sysfs before deciding whether a write is needed.
- **Prior evidence:** Offline `lifecycle_tests::sleep_wake_invalidates_snapshot_and_reconciles_observed_state`; prior M5 physical s2idle cooling wake observation.
- **Required separate approval and hands-on participation:** Explicit user approval; user triggers suspend and wake (and unplugs during sleep for the wake-on-battery sub-case).
- **Baseline / private backup:** Capture full sysfs cooling and power baseline and policy export before suspend; keep `tuf-recovery` boot intact.
- **Independent readback:** Inspect `journalctl`, `tufctl status --json`, `tufctl explain --json`, and sysfs `platform_profile` + hwmon attributes immediately after wake and after AC confirmation.
- **Success and abort criteria:** Success = pre-wake snapshot never replayed, zero writes while AC unconfirmed, `ReconcileMatched` when hardware still matches, single reconcile intent only if hardware drifted. Abort if blind replay or unconfirmed AC write occurs.
- **Recovery and restoration checks:** Verify clean return to baseline settings and confirm no stuck recovery marker or leaked journal.
- **Grouping / isolation:** Must be isolated from Proposal 2 and from GPU/MUX or CPU trials.

## Integration and review

### Exact integration conditions for Lanes 02 and 03

`LifecycleEngine` exposes `AdmissionGates` and `ConflictState` as the explicit contract that must be satisfied before any future reviewed lane may introduce a non-shadow `ExecutionMode`:

1. **Lane `02-coordinated-apply` (`AdmissionGates::coordinated_apply`):**
   - Must verify single-transaction coordinated apply across all enabled domains (no partial success left unreported, independent readback verified, stale revision rejected before write).
   - Must feed verified post-apply observed state back into `LifecycleEngine::mark_active` (and `capture_override_snapshot` when entering an override) or report failures with `FailureSeverity` into `LifecycleEngine::record_failure`.
   - Must never pass unverified client `Applications` as `EvidenceTrust::DaemonObserved`.
2. **Lane `03-interruption-recovery` (`AdmissionGates::recovery_verified` and `journal_clean`):**
   - Must guarantee that any pending/interrupted journal sets `ConflictState::journal = JournalState::Pending` (and `AdmissionGates::journal_clean = GateStatus::Unverified`), blocking both automatic activation and automatic restoration.
   - Must guarantee that any unresolved recovery state sets `ConflictState::recovery = RecoveryState::Required`, taking strict precedence over exclusive sessions and overrides.
   - Must ensure `SafetyCritical` execution or rollback failures trigger `LifecycleEngine::record_failure(..., FailureSeverity::SafetyCritical, ...)` so automation halts globally until explicit recovery.
3. **Human live gate (`AdmissionGates::live_gate_reviewed`):**
   - Must remain `GateStatus::Unverified` and `ExecutionMode::ShadowOnly` until the pooled physical verification queue above is reviewed and explicitly authorized.

### Dependencies, interfaces and review risks

- **Dependencies:** Depends only on existing `tuf_core::{automation, cooling, policy}` types from base `d98a554`. Zero dependencies on unreviewed sibling worktrees.
- **Public interfaces added:** `tuf_core::automation::{LifecycleEngine, LifecycleConfig, LifecycleInput, LifecycleIntent, StepOutput, AdmissionGates, WriteAuthorization, WriteDenial, ConflictState, OverrideSnapshot, RestoreBlocked, BlockReason, NoOpReason, QuarantineEntry, FailureSeverity, EvidenceTrust, ExecutionMode, MonitorPolicy, ShadowHarness, ShadowStep, ShadowEffect}` (plus `Clone` derived on `Decision`).
- **Review risks:**
  - `LifecycleEngine` currently models observed cooling state (`cooling::State`) for snapshot drift and wake reconciliation; when Lane 02 expands coordinated workloads beyond platform+cooling (e.g., managed CPU), `OverrideSnapshot` and `matches_observed` will need a multi-domain observed snapshot type rather than inferring multi-domain safety from cooling alone.
  - Application-rule trust (`EvidenceTrust::DaemonObserved`) is intentionally unavailable to unprivileged clients; a future trusted compositor-bridge design must establish peer/session authenticity before ever setting `DaemonObserved` for window rules.
  - Real hardware writes remain structurally impossible in this branch (`ExecutionMode::ShadowOnly` is the sole variant); reviewers should verify that no daemon code path wires `LifecycleEngine` to `Paths::apply_thermal` or starts any background window monitor by default.
