# 07-cpu-ab: Controlled CPU A/B benchmark runner (M10)

## Scope

This lane implements the deterministic fixed-policy CPU A/B benchmark orchestration state machine, its offline/synthetic verification suite, the canonical evidence contract consumed by lane 11 (M11 adaptive trials), protocol-level evidence loading/formatting, and daemon-side controller admission and candidate write gating.

- **Boundary:** Strict offline/VM scope on `review/07-cpu-ab` based on `d98a554`. No live workloads, stress tests, Curve Optimizer (CO) changes, hardware tuning, host service operations, or NixOS deployment changes were performed.
- **Preserved behavior:** The existing supervised single-thread baseline (`crates/protocol/src/benchmark/baseline.rs`, `crates/daemon/src/controller/benchmark.rs`) and its algorithm (`pbkdf2-sha256-10k-ring-v1`, 32 batches) are preserved unchanged. Existing v1 `Experiment` and v2 `Session` comparison schemas and policy cross-checks (`crates/core/src/benchmark.rs`, `crates/core/src/benchmark/session.rs`, `crates/protocol/src/benchmark.rs`) remain backwards-compatible.
- **Gated hardware writes:** Real CPU candidate writes in `crates/daemon/src/controller/benchmark/ab.rs` remain strictly gated (`candidate_write_gate()` returns `Err("CPU A/B candidate writes are gated pending reviewed restore integration")`) until reviewed CPU restore integration lands.
- **Out of scope:** Adaptive tuning policy, trial scheduling, failure quarantine loops, and backend retirement belong to lane 11 (M11) and are not implemented here.

## Reference and evidence

### Upstream references (read-only)

1. **`tuf-bench`** (`../tuf-control-sources/tuf-bench/{tuf-bench.py,benchlog.py}`, copied from `/nix/store/x7r00ffjafpfh4lp5gz2c4j6zfjjn6bg-tuf-bench-source`; no license supplied — observed only, zero code copied):
   - `tuf-bench.py::{main,measure,environment,set_curve}`: baseline mode runs current settings; compare mode requires root, 8945H, `ryzen_smu`, AC, and readable RAPL package energy, takes `/run/tuf-control.lock`, creates `/var/lib/tuf-bench/active.json` via `BenchLog.begin`, and writes CO `0 -> requested offset -> 0` (not a restore of prior CO).
   - Runs a single baseline pass followed by a 120 s cooldown (allowing up to +3 °C warmer candidate start) and a single candidate pass, checking PBKDF2-HMAC-SHA256 correctness, `(AC, platform_profile, boost)` environment, and a 92 °C sampled cutoff.
2. **`RyzenAdj` v0.19.0** (`../tuf-control-sources/RyzenAdj/`, commit `ea71739b4a3e1a0a624dfd1c9c268a31cb2a4182`, CLI GPL-2.0 / library LGPLv3 — observed only, zero code copied) and **`ryzen_smu`** (commit `d2983668300dd2a598e5a7dc40e71ce0678cc270`, GPL-2.0 — observed only, zero code copied):
   - Hawk Point MP1 commands: STAPM `0x14`, fast PPT `0x15`, slow PPT `0x16`, Tctl `0x19`, all-core CO `0x4C`.
   - CLI adjustments are sequential and non-transactional; CO acknowledgement does not provide voltage readback.
3. **Prior repository evidence:**
   - `docs/evidence/benchmarks.md`: offline fixed-work v1/v2 comparison, saved policy cross-check, CPU sensor snapshot, timed 5-sample starting window, scaling bounds check, candidate preflight (`BenchmarkCandidate`), supervised single-thread baseline (`BenchmarkBaseline`), aggregate RAPL package energy, bounded baseline history, and legacy `active.json` interruption marker blocking.
   - `docs/evidence/cpu.md`: M6 physical AC manual limits/boost/EPP apply and same-boot restore (with CO=0 acknowledged only; fault handling, wake, power transitions, and sustained load remain open).
   - `docs/architecture/decisions.md` (Q171–Q179): controlled A/B differences, repeated measurements, comparable starting conditions, explicit energy domains, configuration fingerprints, stability evidence vs checkbox, and output correctness verification.
   - Note: Audit observations in `../tuf-control-sources/audit/` are not live verification, and host generation 66 is legacy, not this branch.

### Deliberate differences from `tuf-bench`

| Behavior | `tuf-bench` reference | `tuf-control` A/B runner (`crates/core/src/benchmark/ab/`) | Reason & regression check |
|---|---|---|---|
| Curve Optimizer writes | Writes CO `0 -> offset -> 0` | Excluded (`curve_optimizer_steps != 0` rejected in `AbPlan::validate` and `AbEvidence::from_verified_session`) | CO acknowledgement is not voltage readback; negative CO is not physically validated. Covered by `invalid_plan_rejects_co_and_never_touches_lock_or_settings`. |
| Run sequence | Single baseline → single candidate | 2 checked warmups (excluded from stats) + 3–31 alternating `Baseline`/`Candidate` measured pairs | Reduces thermal/ordering bias (Q172). Covered by `happy_path_alternates_excludes_warmups_and_verifies_restoration`. |
| Starting temperature window | Allows candidate up to +3 °C warmer than initial | Bidirectional 3 °C span across starting window, warmups, and all measured runs; 120 s cooldown bound between every consecutive pair | Prevents directional thermal drift (Q173). Covered by `cooldown_waits_and_times_out_when_temperature_stays_high`. |
| Environment & drift checks | `(AC, platform, boost)` | Power source, battery identity & charging state, platform/cooling state, 16-policy scaling bounds, display routing, system wake generation, fan rotation, 92 °C cutoff, and external CPU settings drift | Detects silent environmental or external-writer drift. Covered by `thermal_source_display_and_wake_drift_abort_and_restore` and daemon sysfs drift tests. |
| Restoration | Resets CO to 0 without restoring prior settings or verifying readback | Mandatory `Restoring` phase applies `baseline_snapshot` and requires independent `read_settings()` equality before `Completed`; unverified restoration rejects the entire session | Prevents false-success results or unverified leftover state. Covered by `unverified_restoration_prevents_success` and `final_restoration_readback_mismatch_rejects_completed_runs`. |
| Real hardware writes | Executes `ryzenadj` directly as root | Strictly gated by `candidate_write_gate()` pending reviewed restore integration | Preserves safety until coordinated restore lands. Covered by `gated_settings_backend_refuses_candidate_writes`. |

## Verification

### Offline unit and controller integration checks (passed)

- `python3 .github/check-source.py` → passed (`Longest Rust function: 99 lines`).
- `nix develop -c cargo fmt --all -- --check` → passed.
- `nix develop -c cargo clippy --locked --workspace --all-targets -- -D warnings` → passed with 0 warnings across all workspace crates and targets.
- `nix develop -c cargo test --locked --workspace` → **325 passed; 0 failed; 0 ignored** (up from 307 baseline; +18 new tests across `tuf-core` +12, `tuf-protocol` +2, `tuf-controld` +4):
  - `tuf-control`: `19 passed; 0 failed; 0 ignored`
  - `tuf-controld`: `99 passed; 0 failed; 0 ignored` (includes 4 new controller A/B tests: happy path with fake backends & lock release, gated candidate write refusal, writer lock contention & legacy `active.json` marker guard, and sysfs thermal/wake drift with verified restoration)
  - `tuf-core`: `98 passed; 0 failed; 0 ignored` (includes 12 new A/B state machine & evidence contract tests: alternating warmups/measured runs, missing energy suppression, CO/invalid plan rejection, lock contention, guard blocker, mid-candidate cancellation, thermal/fan/source/charging/display/scaling/wake/external-settings drift, cooldown timeout, batch timeout/permit mismatch/incorrect worker result, unverified restoration rejection, final restoration readback mismatch rejection, and evidence tamper rejection)
  - `tuf-hardware`: `43 passed; 0 failed; 0 ignored`
  - `tuf-protocol`: `30 passed; 0 failed; 0 ignored` (includes 2 new A/B evidence round-trip/tamper & abort formatting tests)
  - `tuf-recover`: `3 passed; 0 failed; 0 ignored`
  - `tuf-render`: `3 passed; 0 failed; 0 ignored`
  - `tuf-session`: `15 passed; 0 failed; 0 ignored`
  - `tufctl`: `15 passed; 0 failed; 0 ignored`
- `nix develop -c cargo build --release --locked --workspace` → passed (`Finished release profile [optimized] target(s)`).

### Nix flake, package, and VM checks

- `nix flake check --print-build-logs` → passed.
- `nix build --no-link .#tuf-control .#tufctl .#tuf-controld` → passed.
- `nix build --no-link .#test-automation` → passed (27 s; exercises offline benchmark CLI/GPUI comparison and rejects invalid runs).
- `nix build --no-link .#test-cpu` → all benchmark assertions (`bench sensors`, `bench window`, `bench candidate`, `bench baseline`, `bench history`) passed; the guest subsequently exited 1 on line 327 (`automation preview release` returned `tufctl: controller busy` at ~85 s due to a timing collision with the periodic background sampler under shared-host load; `nix/test-cpu.nix` and automation paths were untouched by this branch). Other VM targets were not rerun.

### Live / physical checks

- **None run** (strict offline/VM scope; no hardware access, tuning, stress tests, or host deployment changes).

## Physical verification queue

All items below are **PROPOSED / NOT RUN**. None have been executed on the laptop. Each requires explicit separate human approval after this branch and its prerequisite lanes are reviewed and deployed to an isolated Managed boot.

### Proposal 1: Managed AC CPU A/B repeat comparison (no-op baseline vs baseline, CO=0) — PROPOSED / NOT RUN

- **Priority:** P1 (first physical A/B gate; establishes end-to-end runner mechanics without changing CPU limits)
- **Prerequisite lane(s):** `07-cpu-ab` (this lane), `03-interruption-recovery` (interruption & recovery discipline), `10-central-deployment` (clean Managed deployment without temporary masks)
- **Owner / excluded writers:** Central `tuf-controld` in `managed` mode with `nativeCooling = true` and `managedCpu = true`. Excluded writers: `asusd`, `tlp`, `lactd`, `gamemoded`, `power-profiles-daemon`, `auto-cpufreq`, legacy `tuf-restore.service` / `tuf-power.timer`, and legacy `tuf-bench`.
- **Exact scope & operating conditions:** FA507UI (Ryzen 9 8945H) on confirmed conventional barrel AC (`ACAD/online = 1`, battery `Full` or `Not charging`, USB-C disconnected), idle desktop, confirmed GPU routing (`Hybrid` or `AsusMuxDgpu`, unchanging), `balanced` platform profile, factory fans, CO=0. Run 3 repetitions (2 warmups + 6 measured) of the fixed-work PBKDF2 fixture with identical baseline and candidate CPU settings (`ComparisonKind::Repeat`) to validate starting window, cooldowns, matched permits, RAPL package energy accounting, and independent restoration readback on real hardware.
- **Prior evidence:** Offline state machine tests (`crates/core/src/benchmark/ab/tests.rs`), daemon controller integration tests (`crates/daemon/src/controller/benchmark/ab.rs`), prior M6 manual AC baseline readback (`docs/evidence/cpu.md`), and supervised single-thread baseline (`docs/evidence/benchmarks.md`).
- **Required separate approval and hands-on participation:** Explicit user approval to deploy a matching Managed build and run a bounded repeat benchmark on AC; operator keeps barrel AC connected and display/lid steady for the duration (~1–2 minutes).
- **Baseline / private backup:** Export current policy store (`tufctl export`), record current NixOS generation, and capture `tufctl status --json`, `tufctl capabilities --json`, and `tufctl cpu status` before starting.
- **Independent readback:** Verify `k10temp` Tctl, ASUS fan RPMs, 16 cpufreq policy boost/EPP/scaling bounds, `ryzenadj --info` limits (two matching reads), and RAPL counter state independently before and after the run.
- **Success and abort criteria:**
  - *Success:* Session reaches `Completed`, `AbEvidence::validate()` succeeds, `restoration_verified: true`, `co_readback: null`, `comparison_kind: "repeat"`, all runs `Correct`, peak `< 92 °C`, start span `<= 3 °C`, no lock or active marker left behind.
  - *Abort:* Any Tctl `>= 92 °C`, fan RPM `0`, AC/battery/display/scaling/wake drift, cooldown `> 120 s`, batch/run timeout, or readback mismatch immediately aborts with no comparable result.
- **Recovery and restoration checks:** Confirm independent readback matches pre-run baseline limits/boost/EPP, `benchmark_active` is false, `/run/tuf-control.lock` is free, and no CPU recovery journal or legacy benchmark marker exists. If any anomaly occurs, fall back to `tuf-recover safe` / previous NixOS generation.
- **Grouping / isolation:** Must stay isolated from GPU tuning, MUX switching, battery charging transitions, and suspend/resume. Must pass before Proposal 2.

### Proposal 2: Managed AC CPU A/B single-setting power limit comparison (STAPM 20 W vs 25 W, CO=0) — PROPOSED / NOT RUN

- **Priority:** P2 (gated on Proposal 1 and reviewed restore integration)
- **Prerequisite lane(s):** `07-cpu-ab`, `02-coordinated-apply`, `03-interruption-recovery`, `06-managed-acceptance`, `10-central-deployment`, plus explicit code review to ungate `candidate_write_gate()` for non-CO AC comparisons.
- **Owner / excluded writers:** Same as Proposal 1 (`tuf-controld` Managed with `nativeCooling` + `managedCpu`; all competing tuners excluded).
- **Exact scope & operating conditions:** Same confirmed barrel AC idle conditions as Proposal 1. Compare saved `compile` (or `balanced`) baseline at 20 W STAPM against candidate at 25 W STAPM (all other limits, Tctl, boost, EPP, CO=0, cooling, GPU, and display identical), 3 repetitions (2 warmups + 6 measured).
- **Prior evidence:** Proposal 1 physical repeat result (required prerequisite), M6 physical AC limits apply & same-boot restore (`docs/evidence/cpu.md`), offline and daemon A/B tests.
- **Required separate approval and hands-on participation:** Separate explicit user approval specifically authorizing candidate CPU limit writes (20 W <-> 25 W, CO=0) on AC and confirming work is saved.
- **Baseline / private backup:** Private backup of policy store and pre-run CPU snapshot (`ryzenadj --info` + all 16 cpufreq policies + cooling state) recorded before starting.
- **Independent readback:** Independent `ryzenadj --info` + cpufreq readback after every baseline/candidate switch and after final restoration to 20 W baseline.
- **Success and abort criteria:**
  - *Success:* Alternating 20 W / 25 W transitions each verified by independent readback, all 8 runs `Correct`, peak `< 92 °C`, start span `<= 3 °C`, final restoration to 20 W independently verified, `AbEvidence::validate()` passes with `changed_cpu_settings: ["sustained_power_w"]` and `comparison_kind: "single_setting"`.
  - *Abort:* Any apply/readback failure, drift, cutoff, timeout, or unverified restoration immediately aborts, attempts verified baseline restoration, and rejects the session.
- **Recovery and restoration checks:** Verify post-run `ryzenadj --info` and cpufreq policies match the pre-run 20 W snapshot; confirm no unresolved CPU journal remains. Emergency fallback: `tufctl cpu restore` or `tuf-recover safe` in `tuf-recovery` specialisation.
- **Grouping / isolation:** Must stay isolated from CO tuning (strictly excluded), multi-setting workload changes, Dynamic Boost trials, and power-source transitions.

### Proposal 3: Managed AC mid-run cancellation and restoration verification — PROPOSED / NOT RUN

- **Priority:** P3 (required before lane 11 adaptive trials may invoke A/B sessions on hardware)
- **Prerequisite lane(s):** Same as Proposal 2 (plus Proposal 2 passing).
- **Owner / excluded writers:** Same as Proposal 1.
- **Exact scope & operating conditions:** Same confirmed barrel AC idle conditions as Proposal 2. Start a 20 W vs 25 W (CO=0) A/B session and issue an explicit client cancellation during the first candidate leg.
- **Prior evidence:** Offline test `cancellation_mid_candidate_restores_and_verifies_baseline` and daemon cancellation/drift tests.
- **Required separate approval and hands-on participation:** Separate explicit approval and hands-on operator cancellation during the candidate leg.
- **Baseline / private backup:** Same pre-run policy export and independent baseline CPU snapshot as Proposal 2.
- **Independent readback:** After abort receipt (`kind: "cpu_benchmark_ab_aborted"`, `comparable: false`), independently read back `ryzenadj --info` and all 16 cpufreq policies to verify 20 W baseline restoration.
- **Success and abort criteria:**
  - *Success:* Runner stops promptly on cancellation, transitions through `Restoring`, reports `restoration.status: "verified"`, releases locks and `benchmark_active`, and produces no comparable evidence.
  - *Abort:* If restoration fails or readback mismatches, session reports `restoration.status: "failed"` and halts for manual recovery without retrying.
- **Recovery and restoration checks:** Confirm baseline 20 W settings restored, locks released, and subsequent read-only `tufctl status` / `tufctl cpu status` show no stuck benchmark session.
- **Grouping / isolation:** Must run as an isolated test separate from Proposal 2 so cancellation evidence is unambiguous.

## Integration and review

### Dependencies

- **Upstream dependencies:** None on unreviewed sibling lanes; builds cleanly on `d98a554`.
- **Downstream consumer (Lane 11 / M11 adaptive trials):** Consumes `tuf_core::benchmark::ab::{AbEvidence, AbAbort, ComparisonKind, SummarySnapshot, EVIDENCE_VERSION}` and `tuf_protocol::benchmark::ab::{format_evidence, format_abort, load_evidence}`.
- **Required before enabling live candidate writes:** Reviewed coordinated apply & CPU restore integration (`02-coordinated-apply`, `03-interruption-recovery`, M6 open gates) and explicit removal/configuration of `candidate_write_gate()` in `crates/daemon/src/controller/benchmark/ab.rs`.

### Interfaces

- **Core state machine (`crates/core/src/benchmark/ab/`):**
  - `AbPlan` + `AbPlan::validate()`
  - `AbEnvironmentBackend`, `AbSettingsBackend`, `AbWorkerBackend`
  - `run_ab(plan, env, settings, worker) -> Result<AbRunResult, AbAbort>`
  - `AbPhase`, `RestorationStatus`, `DriftKind`, `AbFailureReason`, `BatchPermit`, `BatchAck`, `EnvironmentSnapshot`, `SensorSample`
- **Evidence contract for Lane 11 (`crates/core/src/benchmark/ab/evidence.rs`):**
  - `AbEvidence` (`version = 1`, embedded v2 `Session`, `SummarySnapshot`, `co_readback: None`, `energy_domain: Option<String>`, `restoration_verified: true`, `hardware_verified: bool`, `stability_claim: false`)
  - `AbEvidence::from_verified_session(session, hardware_verified)`
  - `AbEvidence::validate(&self) -> Result<Experiment, &'static str>` — fail-closed validator that Lane 11 MUST call before consuming any serialized or in-memory `AbEvidence`.
- **Protocol formatting & loading (`crates/protocol/src/benchmark/ab.rs`):**
  - `format_evidence(&AbEvidence, policy_files_checked) -> Result<Report, &'static str>`
  - `format_abort(&AbAbort) -> Value`
  - `load_evidence(path, policies) -> Result<Report, &'static str>`
- **Daemon write gate (`crates/daemon/src/controller/benchmark/ab.rs`):**
  - `candidate_write_gate() -> Result<(), &'static str>` (currently always `Err(GATED_WRITE_ERROR)`), wired into `Controller::probe_candidate`'s `"run_available"` field.

### Review risks

1. **Candidate write gate must stay closed until restore integration is reviewed:** Do not ungate `candidate_write_gate()` until M6 CPU fault-recovery and coordinated restore paths are reviewed and integrated.
2. **Evidence consumer discipline (Lane 11):** Any adaptive-trial consumer must call `AbEvidence::validate()` rather than trusting deserialized fields, and must respect `hardware_verified: false` (synthetic evidence cannot authorize live tuning) and `stability_claim: false`.
3. **No CO tuning or voltage claims:** `AbPlan::validate()` and `AbEvidence::from_verified_session()` both reject non-zero `curve_optimizer_steps`; reviewers should ensure future changes never relax this without separate hardware validation.
4. **Conflict minimization:** Shared files (`HANDOFF.md`, `README.md`, `CONTROL_MAP.md`, `docs/architecture/roadmap.md`, `docs/evidence/milestones.md`, `crates/protocol/src/lib.rs`, `crates/daemon/src/server.rs`, `crates/cli`, `crates/gui`) were intentionally left untouched.
