# 11-adaptive-trials: Experimental adaptive tuning gate and bounded trial model (M11)

**Status:** Offline implementation and synthetic verification only. **No live tuning, hardware backend, undervolt/boost writes, demand escalation, stress tests or policy default changes.** On current FA507UI physical evidence (generation 66 legacy host; M5, M6, M10 and M12 live gates open), the adaptive evidence gate explicitly returns `Unavailable`.

## Scope

- **Branch:** `review/11-adaptive-trials` (based on `d98a554`).
- **Objective:** Provide an isolated, offline M11 evidence gate, bounded adaptive trial state machine, failure quarantine and synthetic fault/replay tests that consume existing fixed-policy benchmark report types without modifying the benchmark execution contract owned by Lane 07 (`review/07-cpu-ab`).
- **Delivered modules and fixtures:**
  - `crates/core/src/lib.rs`: exports `pub mod adaptive;`.
  - `crates/core/docs/adaptive.md`: module documentation included via `#[doc = include_str!(...)]`.
  - `crates/core/src/adaptive.rs`: shared constants, `TrialControl`, `Prerequisite`, `PrerequisiteStatus`, `ObservedContext`, `TrialBounds`, `TrialSpec`, `GateBlocker`, `VerifiedBaseline`, `GateVerdict`.
  - `crates/core/src/adaptive/gate.rs`: `EvidenceInput`, `EvidenceBundle`, `GateRequest`, `evaluate_gate` consuming `tuf_core::benchmark::{Session, Experiment, Comparison}` and `tuf_core::policy::PolicyStore`.
  - `crates/core/src/adaptive/trial.rs`: `QuarantineKey`, `QuarantineRecord`, `ReviewRecord`, `QuarantineStore`, `FaultKind`, `StopReason`, `CoolingHealth`, `WriterStatus`, `SensorSample`, `TrialEvent`, `TrialAction`, `TrialState`, `TrialSession`.
  - `crates/core/src/adaptive/replay.rs`: `AdaptiveReplay`, `ReplayStep`, `ReplayOutcome` for deterministic offline scenario replay.
  - `crates/core/src/adaptive/gate_tests.rs` and `crates/core/src/adaptive/trial_tests.rs`: focused offline unit and replay tests.
  - `docs/examples/adaptive-trial-replay.json` and `crates/core/src/adaptive/fixtures/{adaptive-trial-replay,benchmark-session,benchmark}.json`: concrete synthetic regression fixtures (non-identifying `FA507UI-8945H-synthetic` data; in-crate copies keep `nix/package.nix` source filtering intact).
- **Explicit non-goals (preserved):**
  - No edits to `crates/daemon`, `crates/hardware`, `crates/cli`, `crates/gui`, `crates/protocol`, `crates/core/src/benchmark.rs` or `nix/`.
  - No live routing, daemon endpoints, hardware writes, CO/boost writes, demand escalation, stress runners or policy default changes.
  - No edits to shared `HANDOFF.md`, `README.md`, `CONTROL_MAP.md`, `docs/architecture/roadmap.md` or `docs/evidence/milestones.md`.

## Reference and evidence

### Pinned upstream references (read-only)

Inspected `../tuf-control-sources/README.md`, `../tuf-control-sources/audit/RyzenAdj.md` and the pinned `tuf-bench` snapshot read-only. Audit notes are observations only, not live verification. No upstream code was copied; all new code in this repository is original MIT-licensed Rust.

- **`RyzenAdj` v0.19.0 (`ea71739b4a3e1a0a624dfd1c9c268a31cb2a4182`; CLI GPL-2.0, library LGPL / bundled LGPLv3) and `ryzen_smu` (`d2983668300dd2a598e5a7dc40e71ce0678cc270`; GPL-2.0)** via `audit/RyzenAdj.md`:
  - Relevant observations: `RyzenAdj/examples/readjust.py:57–70` reapplies limits every 3 s without bounds, verification or quarantine; `ryzen_smu/drv.c` exposes shared global mailbox state where separate clients can interleave transactions; `ryzen_smu/smu.c:200–244` can fall through non-OK responses when retries remain.
  - Design impact: TUF Control enforces minimum step cooldown (`>= 5_000 ms`), bounded step budget (`<= 12`), bounded duration (`<= 300_000 ms`), writer-conflict quarantine (`WriterStatus::Conflict`), readback-mismatch quarantine (`FaultKind::ReadbackMismatch`) and never retries quarantined configurations automatically.

- **`tuf-bench` snapshot** (`/nix/store/x7r00ffjafpfh4lp5gz2c4j6zfjjn6bg-tuf-bench-source`, not a Git checkout; no license file supplied in snapshot — observed only, zero code copied):
  - Entry points: `tuf-bench.py::{main, measure, environment, temperature, set_curve}` and `benchlog.py::BenchLog::{begin, event, finish}`.
  - Observed reference behavior: enforces 92 °C thermal cutoff (`temp() >= 92`), checks AC/platform/boost invariance during batches, uses an exclusive lock and `active.json` interruption marker (`BenchLog.begin`) that refuses subsequent runs until explicit manual reset.
  - Deliberate differences in TUF Control's offline M11 model:
    - `tuf-bench.py` compares CO offsets with sudo and writes `0 → offset → 0` rather than restoring prior state. TUF Control's M11 gate **forbids** `CurveOptimizer`, `CpuBoost`, `DynamicBoost`, `GpuVoltageFrequency`, `FanCurve`, `MuxSwitch` and `PlatformProfile` controls, and forbids any CO != 0 in baseline/candidate evidence.
    - `tuf-bench.py` logs flat `runs.jsonl` without verified policy cross-checks or restoration proofs. TUF Control's `adaptive::gate::evaluate_gate` requires a completed v2 ordered `tuf_core::benchmark::Session` with `restoration == "verified"`, matching `PolicyStore` cross-checks via `Comparison::check_policies`, fresh evidence timestamps, and matching hardware/source/environment context.
    - `tuf-bench.py` has no bounded adaptive trial loop, stale-sensor freshness window or per-workload-revision quarantine. `adaptive::trial` models bounded duration, bounded step budget, minimum dwell cooldown, 92 °C thermal cutoff, both-fans-rotating check (matching `crates/core/src/benchmark/window.rs`), stale-sensor refusal, `(workload, revision)`-scoped quarantine (Q202), no automatic retry and explicit reviewed recovery requiring `restoration_verified: true`.

### Architecture and prior evidence checked

- `docs/architecture/decisions.md`:
  - **Q78 (Adaptive tuning as a separate feature):** explicitly enabled, bounded, explainable, reversible; must not continuously rewrite settings against firmware or override safety mechanisms; comes only after deterministic static policies, verification, measurements and recovery.
  - **Q202 (Failed workload quarantine):** quarantine the affected `(workload, revision)` rather than every workload on the laptop; changed revisions require fresh verification rather than inheriting old stability evidence.
  - **Q203 (Daemon watchdog and operation deadlines):** bounded deadlines; interruptions leave durable evidence that hardware state may be uncertain.
- `docs/architecture/roadmap.md` (M10 and M11 gates): adaptive tuning remains experimental, opt-in, bounded by validated ranges, with stop action, failure quarantine, no automatic retry of quarantined settings, and M10 fixed-policy comparison before expanding scope.
- `docs/evidence/milestones.md`, `docs/evidence/benchmarks.md`, `docs/evidence/cpu.md`, `docs/evidence/cooling.md`:
  - Current host generation 66 is legacy, not this branch.
  - Open physical prerequisites that keep `PrerequisiteStatus::current_fa507ui()` strictly `Unavailable`:
    1. `FixedPolicyAbVerified` (M10 / Lane 07): no matched physical alternating fixed-policy A/B comparison with verified restoration yet.
    2. `CpuFaultRecoveryVerified` (M6): physical evidence covers clean planned reduction on AC only; actual fault recovery, sustained load and power-source transitions remain open.
    3. `CoolingSettlingVerified` (M5): delayed fan RPM settling after returning from custom cooling on AC remains unexplained.
    4. `ExclusiveOwnershipVerified` (M12): no clean integrated Managed deployment proving single-writer ownership across boot, power events, sleep/resume and recovery without temporary masks.

### What evidence unlocks review for any future live adaptive trial

To move from `Unavailable` to reviewable for a single supervised physical trial, all four open `Prerequisite` items above must be closed with dated physical evidence on the FA507UI / Ryzen 9 8945H, producing:
1. A completed, policy-cross-checked v2 `Session` report (`restoration == "verified"`) captured on the same FA507UI machine/BIOS/kernel/GPU driver/AC/platform/GPU mode/cooling configuration within the freshness window.
2. Verified M6 fault-recovery and sustained-load evidence on AC.
3. Resolved M5 delayed fan RPM settling under Managed cooling.
4. Verified M12 exclusive writer ownership without legacy daemons or temporary masks.

## Verification

All checks below are **offline / sandboxed only** (zero live hardware operations, host changes or VM mutations).

- `python3 .github/check-source.py` — **PASS** (`Longest Rust function: 99 lines`).
- `nix develop -c cargo fmt --all -- --check` — **PASS**.
- `nix develop -c cargo clippy --locked --workspace --all-targets -- -D warnings` — **PASS** (0 warnings).
- Isolated `tuf-core` check (`CARGO_TARGET_DIR=$PWD/target/assignment/cargo-core`, avoiding cross-worktree shared target cache staleness):
  - `nix develop -c cargo clippy --locked -p tuf-core --all-targets -- -D warnings` — **PASS** (`Finished dev profile [unoptimized] target(s) in 10.35s`, 0 warnings).
  - `nix develop -c cargo test --locked -p tuf-core` — **PASS** (`test result: ok. 96 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s`, including all 10 new `adaptive::gate_tests` and `adaptive::trial_tests` cases and replay of `docs/examples/adaptive-trial-replay.json`).
- `nix develop -c cargo test --locked --workspace` — **PASS** across all remaining workspace crates (`tuf-control`: 19 passed; `tuf-controld`: 95 passed; `tuf-hardware`: 43 passed; `tuf-protocol`: 28 passed; `tuf-recover`: 3 passed; `tuf-render`: 3 passed; `tuf-session`: 15 passed; `tufctl`: 15 passed; plus isolated `tuf-core`: 96 passed = **317 total workspace tests passed, 0 failed**).
- `nix develop -c cargo build --release --locked --workspace` — **PASS** (`Finished release profile [optimized] target(s) in 6m 50s`).
- `nix flake check --print-build-logs` — **PASS** (`all checks passed!`; Nix sandbox `checkPhase` ran all **317** workspace unit tests (`19 + 95 + 96 + 43 + 28 + 3 + 3 + 15 + 15`, 0 failed) plus `tuf-recover` release tests (`3 passed; 0 failed`) and `tuf-module-check`).
- `nix build --no-link --print-out-paths .#tuf-control .#tufctl .#tuf-controld` — **PASS** (`/nix/store/ib961vhx8kmrqq2884fg72dcvn50g2xm-tuf-control-0.1.0`).
- **Skipped checks:** NixOS guest VM suites (no daemon, hardware, CLI, GUI or NixOS module files were modified on this branch) and all physical/live hardware trials (strictly prohibited by offline scope and blocked by open FA507UI prerequisites).

## Physical verification queue

All proposals below are **PROPOSED / NOT RUN**. None are authorized by this branch. Do not execute any physical trial until all prerequisite lanes are reviewed, integrated and physically verified, and separate explicit human approval is granted.

### Proposal 1: Supervised single-step non-escalating sustained power trial with manual stop (PROPOSED / NOT RUN)

- **Priority:** Low (strictly after M5, M6, M10/Lane 07 and M12 physical acceptance).
- **Prerequisite lane(s):**
  - Lane 07 (`review/07-cpu-ab`) — physical matched fixed-policy v2 A/B `Session` baseline with verified restoration.
  - Lane 03 (`review/03-interruption-recovery`) — verified interruption/fault recovery and safe restore.
  - Lane 06 (`review/06-managed-acceptance`) and Lane 10 (`review/10-central-deployment`) — clean Managed deployment with exclusive writer ownership and verified M5 cooling settling.
- **Owner / excluded writers:**
  - Owner: central `tuf-controld` in Managed mode (`nativeCooling` + `managedCpu` + dedicated future opt-in adaptive flag, default off).
  - Excluded writers: `asusd`, `power-profiles-daemon`, `tlp`, `auto-cpufreq`, legacy `tuf-restore.service`, `nvidia-powerd`, manual `ryzenadj` invocations, legacy `tuf-bench`.
- **Exact scope & operating conditions:**
  - Machine: ASUS TUF A15 FA507UI (Ryzen 9 8945H), conventional barrel AC adapter online, both UCSI inputs offline, battery not actively charging (matching the v2 fixed-policy baseline).
  - Platform profile: `Balanced`, verified `factory` or matched Managed cooling, Hybrid or Dedicated mode matching the v2 baseline, zero Curve Optimizer (`0`), boost unchanged, no GPU/display/MUX changes.
  - Control: `SustainedPowerLimit` (`stapm_w`) only, bounded strictly within `[15, baseline_sustained_w]` (no demand escalation above the verified fixed-policy baseline), `step_w <= 2 W`, `max_duration_ms <= 60_000`, `cooldown_between_steps_ms >= 10_000`, `sensor_max_age_ms <= 1_000`.
  - Action: start one opt-in trial from a fresh v2 baseline, observe at most one downward step under light fixed work, then invoke explicit operator stop before expiry.
- **Prior evidence:**
  - Offline: `crates/core/src/adaptive` gate + trial + replay tests on this branch (`docs/examples/adaptive-trial-replay.json`).
  - Physical: M6 planned reduction on AC (2026-12-19, `docs/evidence/cpu.md`) verified STAPM/slow/fast/Tctl and 115/115 sysfs attributes restored; no physical adaptive trial has ever been run.
- **Required separate approval and hands-on participation:**
  - Explicit human approval naming exact NixOS generation/package, exact workload revision, and exact power/time bounds.
  - Operator physically present at the laptop to monitor temperatures/fans, trigger manual stop, and cut power or switch to recovery specialisation if needed.
- **Baseline / private backup:**
  - Capture private backup of `/var/lib/tuf-control-central/` journals, current NixOS generation number, `ryzenadj --info`, all 16 cpufreq policy attributes, all 34 fan attributes, `ACAD`/`ucsi-*` states and active systemd units before starting.
- **Independent readback:**
  - Separate read-only `ryzenadj --info` check (same SMU backend, noted as non-independent sensor), `k10temp` hwmon `temp1_input`, ASUS hwmon fan RPMs, `cpufreq` boost/EPP across all 16 policies, ACPI `platform_profile`.
- **Success and abort criteria:**
  - **Success:** Gate accepts only the fresh matched v2 baseline; step stays strictly within `[min_power_w, baseline_sustained_w]`; operator stop immediately restores `baseline_sustained_w`; independent readback matches baseline STAPM/slow/fast/Tctl and all 115 CPU + 34 fan attributes.
  - **Abort:** Any `tctl >= 88 °C` (hard cutoff `92 °C`), either fan RPM drops to 0 or missing, sensor read stalls > 1 s, AC power lost, unexpected writer detected, or readback mismatch.
- **Recovery and restoration checks:**
  - Verify journal reports restored baseline state, CO lock untouched/zero, and no lingering active trial marker. If restore fails, run explicit `tuf-recover` / recovery specialisation and verify return to the pre-trial NixOS generation.
- **Grouping / isolation:**
  - **Must stay isolated** from GPU/MUX/LACT/Dynamic Boost trials, negative CO tests, battery/USB-C transitions and suspend/resume tests. May be grouped only with reading back the immediately preceding Lane 07 fixed-policy v2 baseline capture on the same boot and supply.

### Proposal 2: Supervised expiry, quarantine refusal and explicit reviewed recovery rehearsal (PROPOSED / NOT RUN)

- **Priority:** Low (strictly after Proposal 1 passes).
- **Prerequisite lane(s):** Proposal 1 plus Lanes 03, 06, 07, 10.
- **Owner / excluded writers:** Same as Proposal 1.
- **Exact scope & operating conditions:**
  - Same FA507UI conventional AC conditions as Proposal 1, using a dedicated non-default experimental workload revision.
  - Sub-case A: allow a 30 s bounded trial to reach expiry with zero manual intervention and verify automatic restoration to baseline.
  - Sub-case B: trigger a controlled non-destructive abort (e.g., simulated stale sensor or explicit cancellation/fault path in a test-only harness, never thermal abuse) and verify the affected `(workload, revision)` enters quarantine, automatic retry is refused, unrelated workloads remain unaffected, and quarantine clears only after explicit reviewed recovery with verified baseline readback.
- **Prior evidence:** Offline replay and unit tests in `crates/core/src/adaptive/trial_tests.rs` and `docs/examples/adaptive-trial-replay.json`. No physical run.
- **Required separate approval and hands-on participation:** Separate explicit human approval after reviewing Proposal 1 logs; operator present throughout.
- **Baseline / private backup:** Fresh private archive of controller state and hardware baseline before starting.
- **Independent readback:** Same as Proposal 1 before start, after expiry, during quarantine, and after reviewed recovery.
- **Success and abort criteria:**
  - **Success:** Expiry restores baseline within deadline; quarantined `(workload, revision)` refuses retry until explicit review with `restoration_verified: true`; unrelated workloads are not quarantined; final state matches pre-trial baseline byte-for-byte.
  - **Abort:** Same thermal/fan/power/writer abort triggers as Proposal 1; any unexpected automatic retry or failure to restore baseline aborts immediately.
- **Recovery and restoration checks:** Confirm baseline restoration independently, archive post-trial journals, and confirm return to the pre-trial system generation with no experimental flag left enabled.
- **Grouping / isolation:** **Must stay isolated** from Proposal 1 (separate approved window after Proposal 1 review) and from all GPU, CO, battery and suspend tests.

## Integration and review

### Dependencies

- **Upstream on this branch (read-only consumption):**
  - `crates/core/src/benchmark.rs` (`Session`, `Experiment`, `Comparison`, `Comparison::check_policies`) — consumed without altering its public API or serialization contract.
  - `crates/core/src/policy.rs` (`PolicyStore`, `CpuSettings`, `PlatformProfile`, `PowerSource`, `Resolved`).
  - `crates/core/src/graphics.rs` (`Mode`).
- **Downstream / future integration dependencies (not implemented on this branch):**
  - **Lane 07 (`review/07-cpu-ab`):** owns the alternating fixed-policy A/B runner that will eventually produce real v2 `Session` reports.
  - **Lane 03 (`review/03-interruption-recovery`):** owns durable interruption/recovery journals that any future live adaptive executor would need to integrate with.
  - **Lane 06 & Lane 10 (`review/06-managed-acceptance`, `review/10-central-deployment`):** own exclusive writer ownership and clean Managed deployment.

### Interfaces

- `tuf_core::adaptive::gate::evaluate_gate(GateRequest<'_>) -> GateVerdict`
  - Returns `GateVerdict::Unavailable { blockers }` or `GateVerdict::Eligible { baseline }`.
  - `PrerequisiteStatus::current_fa507ui()` accurately models current open physical gates and forces `Unavailable`.
- `tuf_core::adaptive::trial::{TrialSession, QuarantineStore}`
  - `TrialSession::start(VerifiedBaseline, &QuarantineStore, started_at_ms)` refuses quarantined `(workload, revision)`.
  - `TrialSession::apply(TrialEvent, &mut QuarantineStore) -> Result<TrialAction, &'static str>` enforces monotonic time, expiry, stop, stale sensor refusal, thermal cutoff, fan rotation, writer/environment invariance, quarantine, no automatic retry and explicit reviewed recovery.
- `tuf_core::adaptive::replay::AdaptiveReplay::run(self, VerifiedBaseline, &mut QuarantineStore)`
  - Deterministic offline replay of JSON scenario fixtures such as `docs/examples/adaptive-trial-replay.json`.

### Review risks

- **Zero live surface risk:** No daemon, hardware, CLI, GUI or NixOS module code was modified; live routing cannot reach `tuf_core::adaptive`.
- **Serialization coupling to `benchmark::Comparison`:** To avoid editing `crates/core/src/benchmark.rs` (owned by Lane 07), `adaptive::gate` reads `Comparison`'s `baseline`/`candidate` fields via `serde_json::to_value(&comparison)` (matching `crates/protocol/src/benchmark.rs`). If Lane 07 renames fields in `Comparison` or `Configuration`, `gate_tests` will fail immediately at test time; after Lane 07 merges, a follow-up can optionally replace that extraction with a `pub(crate)` getter on `Comparison`.
- **Offline model vs. real hardware behavior:** Passing synthetic replay tests does **not** validate real SMU response, delayed fan settling, or sustained-load thermal margins. All physical trials remain blocked behind `PrerequisiteStatus` and the pooled human review queue above.
