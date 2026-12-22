# 02-coordinated-apply: Coordinated platform, cooling and CPU execution (M4 M5 M6 M9)

Branch: `review/02-coordinated-apply` (based on `d98a554`).
Execution scope: **strictly offline / simulated**. No live hardware writes, host deployment, service changes, `pkexec`/`sudo`, stress tests, benchmarks or MUX operations were executed.

## Scope

This lane implements and verifies the ordered **platform → paired cooling → CPU** execution path for a resolved, saved conventional AC workload, while keeping live combined writes structurally unreachable on the laptop until Lane 03 (`03-interruption-recovery`) durable recovery and physical acceptance gates are reviewed:

- **Core policy, eligibility and handoff contract** (`crates/core/src/coordinated.rs`, `crates/core/src/coordinated/tests.rs`, `crates/core/docs/coordinated.md`):
  - `Proposal::from_simulation` validates a saved (`store_revision > 0`), source-scoped manual conventional AC selection (`Decision::Manual` with `Lifetime::UntilSourceChange(PowerSource::Ac)`), refusing rules, defaults, commands, pins, timed previews, non-AC sources, expired selections, missing platform profile, missing explicit cooling (`Preserve`/`Unmanaged`), zero-duty or invalid curves, unmanaged/missing CPU, negative Curve Optimizer (`curve_optimizer_steps != 0`), resolution warnings (such as clamped CO), Dynamic Boost trials, managed GPU or display controls, extra required domains, incompatible CPU frequency policies and unrestorable baseline limits.
  - `Proposal::stale` detects revision or resolved-definition drift against a `PolicyStore`.
  - `Stage`, `StageStatus`, `StageRecord`, `ExecutionMode`, `Outcome`, `Mutations`, `Verification` and `Receipt` (`CONTRACT_VERSION = 1`, `#[serde(deny_unknown_fields)]`) define the exact stage trace and handoff contract for Lane 03, with `Receipt::invariants_hold` enforcing monotonic stage order, no false partial success (`workload_applied == (outcome == Outcome::Applied)`), `co_readback == None`, zero-only `co_acknowledged`, `cooling_verified_before_cpu` before any CPU mutation, and `recovery_required == (outcome == Outcome::HaltedAfterWrite)`.
  - `tuf_core::automation::Simulation::activation` (`crates/core/src/automation/activation.rs`) is **unchanged**: live manual activation remains platform-and-cooling-only and continues to refuse CPU-managed workloads.
- **Fail-closed daemon coordinator** (`crates/daemon/src/controller/coordinated.rs`, `crates/daemon/src/controller/coordinated/tests.rs`, declared under `#[cfg(test)] mod coordinated;` in `crates/daemon/src/controller.rs`):
  - Compiled behind `#[cfg(test)]` with an explicit `Boundary::{Live, Simulated}` gate so combined writes are unreachable from the production `tuf-controld` binary and socket protocol. `Boundary::Live` unconditionally refuses at `Stage::Preflight` with `ExecutionMode::LiveBlocked`, `Outcome::Refused`, `writes_issued = false`, and zero backend calls.
  - Orchestrates the exact ordered sequence:
    `Preflight` → `Platform` → `CoolingPair` → `CoolingGate` → `CpuDisableBoost` → `CpuClearCo` → `CpuPreferences` → `CpuLimits` → `CpuBoost` → `FinalRecheck`.
  - Uses a `Backend` trait matching existing native cooling (`tuf_hardware::cooling::Device`, `tuf_hardware::cooling::rpm`) and CPU (`tuf_hardware::cpu::{frequency, boost, set_epp, Ryzen}`) interfaces, exercised against both in-memory fault-injecting doubles and a temporary synthetic FA507UI sysfs tree + fake `ryzenadj` executable.
  - Does **not** duplicate combined durable recovery (owned independently by Lane 03). On any failure after a write, the coordinator halts immediately without issuing further writes or claiming partial success, returning `Outcome::HaltedAfterWrite` with `recovery_required: true`, pre-write baselines and best-effort post-halt observations.

Out of scope by design: negative Curve Optimizer, Dynamic Boost, GPU/display actions, unattended/automatic activation, new defaults, live controller socket exposure, and combined durable recovery execution.

## Reference and evidence

Read-only upstream references under `../tuf-control-sources/` were inspected for behavioral ordering and safety constraints only; no upstream code was copied and all new TUF Control code remains MIT.

| Reference | Revision & License | Entry points traced | Upstream behavior | Deliberate TUF Control differences & checks |
|---|---|---|---|---|
| `asusctl` (`../tuf-control-sources/asusctl`) | `6.5.0`, `ec09e7629da3e4081d9c342e7f323e30158cccfd`, **MPL-2.0** | `asusd/src/ctrl_platform.rs::{write_platform_profile, reapply_fan_curves, apply_fan_curves_and_ppt}`, `rog-profiles/src/lib.rs::write_profile_curve_to_platform` | Writes ACPI platform profile before curves because profile transitions clear custom curve activation; applies fan curves before PPT writes. However, `reapply_fan_curves` logs and swallows errors (`.map_err(...).ok()`) and still proceeds to PPT writes. | Never swallow cooling errors. `CoolingPair` releases active curves, stages CPU then GPU 8-point tables, verifies both inactive tables, activates CPU then GPU, and reads back both fans twice. Mandatory `CoolingGate` independently re-verifies AC power, writer isolation, exact paired fan state, nonzero CPU+GPU tachometers and unchanged CPU baseline before any CPU write. |
| `RyzenAdj` (`../tuf-control-sources/RyzenAdj`) | `v0.19.0`, `ea71739b4a3e1a0a624dfd1c9c268a31cb2a4182`, **LGPL-3.0** (`main.c` GPL-2.0) | `main.c` (`Successfully set ...` macro), `lib/api.c::{set_stapm_limit, set_fast_limit, set_slow_limit, set_tctl_temp, set_coall}` | Issues separate SMU commands per parameter and prints acknowledgement lines; `--info` reads SMU power/thermal table. | Uses existing `tuf_hardware::cpu::Ryzen` adapter (`--info` keyed parsing + exact single-line acknowledgement check). Disables boost and requests CO zero (`--set-coall=0`) before EPP/limits; rechecks baseline limits immediately before `set_limits`; polls `[400, 200, 400, 600]` ms (max 4 reads) with frequency/AC checks on both sides; rechecks limits after boost and in `FinalRecheck`. `co_readback` is always `None`; negative CO is refused. |
| Existing TUF Control paths | `d98a554`, **MIT** | `crates/core/src/{policy/plan,automation/activation,cooling,cpu}.rs`, `crates/daemon/src/controller/{automation,thermal,cpu}.rs`, `docs/evidence/{automation,cooling,cpu}.md` | M4 plans multi-domain workloads; M5 executes platform+cooling transactions; M6 executes manual CPU transactions (requiring verified cooling and nonzero fan RPM); M9 `Simulation::activation` restricts live manual activation to platform+cooling (`cpu: Unmanaged`). | Preserves `Simulation::activation` and all existing M5/M6/M9 gates untouched. Adds `tuf_core::coordinated` and test-only `controller::coordinated` to close the ordered platform → paired cooling → CPU execution gap behind a fail-closed boundary pending Lane 03 recovery. |

Prior physical evidence (from `docs/evidence/{automation,cooling,cpu}.md`, **not** rerun here; legacy system generation 66 is not this branch):
- M5 (2026-12-19): AC platform profiles, paired 34-attribute custom curves, factory release and s2idle resume verified in isolation; delayed RPM settling observed and still open.
- M6 (2026-12-19): AC zero-CO RyzenAdj limits, boost, EPP, planned reduction and explicit same-boot restore verified in isolation; CO zero acknowledged only (no voltage readback); fault recovery, wake, power transitions and sustained load remain open.
- M9 (2026-12-22): Passive barrel AC → battery → AC transitions verified; automatic workload switching and combined cross-domain apply/restore remain unverified on hardware.

## Verification

All checks below ran offline in this worktree or inside the Nix build sandbox (`target/assignment/heavy`). No VM suite or physical hardware trial was run on this branch.

- **Source policy (`python3 .github/check-source.py`):** passed (`Longest Rust function: 99 lines`).
- **Formatting (`nix develop -c cargo fmt --all -- --check`):** passed.
- **Strict Clippy (`nix develop -c cargo clippy --locked --workspace --all-targets -- -D warnings`):** passed (`Finished dev profile [unoptimized] target(s) in 9.80s`; zero warnings; transitive `proc-macro-error2 v2.0.1` future-incompatibility notice unchanged).
- **Workspace unit & synthetic integration tests (`nix develop -c cargo test --locked --workspace`):** **321 passed; 0 failed; 0 ignored** (up from 307 at `d98a554`; +14 new tests):
  - `tuf-core`: 92 passed (including 6 new tests in `coordinated::tests`: saved manual AC resolution and non-relaxation of `Simulation::activation`, non-manual/timed/pinned/non-AC/unsaved refusals, missing cooling and negative/clamped CO refusals, Dynamic Boost/GPU/display refusals, zero-duty custom curve and unrestorable baseline refusals, and `Receipt::invariants_hold` + JSON round-trip).
  - `tuf-controld`: 103 passed (including 8 new tests in `controller::coordinated::tests`: fail-closed `Boundary::Live` zero-call refusal, preflight refusal on stale revision/AC loss/writer drift/zero RPM/RyzenAdj failure with zero writes, ordered platform → paired cooling → CPU demand increase trace with 4-read convergence, `CoolingGate` halt before any CPU write on stopped fan, mid-execution AC loss halt with no false partial success, pre-write limit drift / non-convergence / post-boost drift halts, unchanged platform/cooling still running `CoolingGate` and `FinalRecheck`, and end-to-end synthetic FA507UI sysfs + fake `ryzenadj` execution using real `tuf_hardware::cooling` and `tuf_hardware::cpu` interfaces).
  - `tuf-hardware`: 43 passed; `tuf-protocol`: 28 passed; `tuf-control`: 19 passed; `tuf-session`: 15 passed; `tufctl`: 15 passed; `tuf-recover`: 3 passed; `tuf-render`: 3 passed; doc-tests: 0 failed.
- **Release build (`nix develop -c cargo build --release --locked --workspace`):** passed (`Finished release profile [optimized] target(s) in 27.52s`).
- **Nix flake check (`nix flake check --print-build-logs`):** passed (`all checks passed!`, including sandboxed release build and `cargoCheckHook` execution of all workspace tests and `tuf-recover`).
- **Production package builds (`nix build --no-link .#tuf-control .#tufctl .#tuf-controld`):** passed.
- **Skipped checks:** NixOS QEMU VM suites (`test-*`) were not rerun because this lane intentionally leaves all live daemon request handlers, NixOS modules, CLI/GUI commands and `Simulation::activation` unchanged; live hardware trials are prohibited under offline/VM scope and deferred to the physical verification queue below.

## Physical verification queue

All items below are **PROPOSED / NOT RUN**. No live hardware action is authorized by this branch.

### Proposal 1: Coordinated AC platform + paired cooling + zero-CO CPU apply and explicit rollback (PROPOSED / NOT RUN)

- **Status:** `PROPOSED / NOT RUN`
- **Priority:** High (blocks enabling live combined platform → cooling → CPU activation in M12)
- **Prerequisite lane(s):** `02-coordinated-apply` (this lane), `03-interruption-recovery` (combined durable journal and cross-domain rollback), `04-auto-lifecycle` (ACAD/wake/restart lifecycle verification), `10-central-deployment` (clean Managed deployment without legacy masks)
- **Owner / excluded writers:** Owner: `tuf-controld` in Managed mode with `nativeCooling` and `managedCpu` enabled. Excluded writers (must be masked/absent): `asusd`, `asus-shutdown`, `tlp`, `lactd`, `power-profiles-daemon`, `auto-cpufreq`, `tuned`, `tuf-restore`, `tuf-initialize`, legacy `tuf-control` daemon and any `tuf-bench` process.
- **Exact scope & operating conditions:** ASUS TUF A15 FA507UI (Ryzen 9 8945H), unambiguous conventional barrel AC (100% or stable AC, USB-C power disconnected), idle desktop with no GPU tuning, no Dynamic Boost trial, no negative CO (`curve_optimizer_steps = 0`), single saved AC workload transitioning Quiet/factory → Balanced or Performance + paired custom curve + bounded zero-CO CPU limits (within 10–45/50/55 W, 70–95 °C) and explicit boost/EPP.
- **Prior evidence:** Separate M5 (2026-12-19) and M6 (2026-12-19) isolated AC trials on earlier temporary builds; offline `FakeBackend` and synthetic sysfs + fake `ryzenadj` tests in this lane. No combined physical apply has ever run.
- **Required separate approval and hands-on participation:** Explicit user approval for live Managed deployment and one bounded hardware write trial; hands-on presence at the laptop to observe fan rotation, temperatures, and trigger `tuf-recovery` if needed.
- **Baseline / private backup:** Record deployed NixOS generation, private backup of `/var/lib/tuf-control-central/` and policy store, baseline ACPI `platform_profile`, all 34 `asus_custom_fan_curve` attributes, `cpu_fan`/`gpu_fan` RPM, `cpufreq/boost` + all 16 policy `boost`/`energy_performance_preference`, and `ryzenadj --info` limits before any write.
- **Independent readback:** After apply, independently read `/sys/firmware/acpi/platform_profile`, all 34 hwmon curve/enable files, `fan1_input`/`fan2_input` RPM, all 16 `cpufreq/policy*` files, and `ryzenadj --info` outside the coordinator receipt; verify CO is zero-acknowledged only (no voltage claim).
- **Success and abort criteria:** Success requires exact match of platform profile, both fan tables and enable flags, nonzero RPM on both fans, all 16 frequency policies, all 4 RyzenAdj limits, `workload_applied = true`, and clean receipt. Abort immediately on any preflight refusal, fan stop (`RPM == 0`), profile/curve mismatch, AC drop, limit non-convergence, or unexpected thermal spike (`Tctl >= 90 °C` idle).
- **Recovery and restoration checks:** Execute Lane 03 combined explicit restore back to recorded baseline; independently verify all 34 fan attributes, platform profile, 16 cpufreq policies, and 4 RyzenAdj limits match pre-trial baseline. Verify `tuf-recover` / `tuf-recovery` specialisation remains intact as independent fallback.
- **Grouping / isolation:** Must stay isolated from negative CO, Dynamic Boost, GPU/display changes, USB-C power, suspend/resume, and benchmarks. May only be grouped with Proposal 2 if baseline is fully restored and verified between trials.

### Proposal 2: Coordinated apply refusal on AC loss and zero-RPM / delayed-RPM cooling gate (PROPOSED / NOT RUN)

- **Status:** `PROPOSED / NOT RUN`
- **Priority:** Medium (required before trusting CPU demand increases after cooling transitions)
- **Prerequisite lane(s):** Proposal 1 passing on the same deployed build, `03-interruption-recovery`, `04-auto-lifecycle`
- **Owner / excluded writers:** Same as Proposal 1.
- **Exact scope & operating conditions:** FA507UI on barrel AC with a saved AC workload that increases CPU demand; test (a) refusal before write when barrel AC is unplugged or pending confirmation, and (b) observation of physical fan RPM settling latency after platform/curve change before CPU limits are raised (addressing the M5 delayed RPM settling open gate).
- **Prior evidence:** M5 (2026-12-19) noted delayed RPM settling; M9 (2026-12-22) confirmed barrel AC pending/confirming timing (~4–5 s); offline tests prove `CoolingGate` halts before any CPU write on `RPM == 0` or AC loss.
- **Required separate approval and hands-on participation:** Separate explicit approval; hands-on barrel AC unplug/replug during refusal check.
- **Baseline / private backup:** Same baseline capture and private backup as Proposal 1.
- **Independent readback:** Confirm zero writes (unchanged platform, 34 fan attributes, 16 cpufreq policies, and 4 RyzenAdj limits) on refusal; log timestamped RPM settling curve after cooling change.
- **Success and abort criteria:** Refusal leaves hardware state byte-for-byte unchanged (`writes_issued = false`, `workload_applied = false`). Abort if any CPU write occurs while AC is unconfirmed or either fan reports `0 RPM`.
- **Recovery and restoration checks:** Verify clean return to baseline state and no latched false-applied record; verify Lane 03 journal remains clean after `Outcome::Refused`.
- **Grouping / isolation:** Must stay isolated from negative CO, Dynamic Boost, GPU switching, and stress workloads; do not combine with Proposal 1 until Proposal 1 baseline restore succeeds.

## Integration and review

### Exact stage and receipt handoff contract for Lane 03 (`03-interruption-recovery`)

Lane 03 owns combined durable journaling and cross-domain rollback. This lane provides the versioned, serializable contract in `tuf_core::coordinated` (`CONTRACT_VERSION = 1`, all structs `#[serde(deny_unknown_fields)]`):

1. **Canonical stage order (`tuf_core::coordinated::Stage::ORDER`):**
   `preflight` → `platform` → `cooling_pair` → `cooling_gate` → `cpu_disable_boost` → `cpu_clear_co` → `cpu_preferences` → `cpu_limits` → `cpu_boost` → `final_recheck`.
2. **Stage record (`StageRecord`):** `{ stage, status (passed | skipped_unchanged | failed), writes_issued, recheck_passed, detail }`. `CoolingGate` and `FinalRecheck` are never skipped.
3. **Receipt (`Receipt`):**
   - `contract_version: 1`, `execution_mode: simulated | live_blocked`, `workload`, `revision`, `source: ac`
   - `outcome`:
     - `applied`: `workload_applied == true`, `recovery_required == false`, `cooling_verified_before_cpu == true`, `FinalRecheck` passed.
     - `refused`: `workload_applied == false`, `recovery_required == false`, `writes_issued == false`, `cooling_mutated == false`, `cpu_mutated == false`, `failed_stage == Some(Preflight)`.
     - `halted_after_write`: `workload_applied == false`, `recovery_required == true`, `writes_issued == true`, `failed_stage == Some(...)`, `failure_reason == Some(...)`. Coordinator stops immediately without issuing rollback writes so Lane 03 can execute durable recovery.
   - `mutations: { writes_issued, cooling_mutated, cpu_mutated }` and `verification: { cooling_verified_before_cpu, increases_cpu_demand, recovery_required }` identify which domains were written before halt (invariant: `mutations.cpu_mutated => verification.cooling_verified_before_cpu`).
   - `before_cooling`, `target_cooling`, `observed_cooling` and `before_cpu`, `target_cpu`, `observed_cpu` supply the exact pre-write restore snapshots and best-effort post-halt observations.
   - `co_acknowledged` is `None` or `Some(0)`; `co_readback` is always `None`.
   - `Receipt::invariants_hold(&self)` validates every contract invariant in pure Rust.

### Dependencies

- **Upstream dependencies of this lane:** None on other unreviewed sibling lanes. Built strictly on `d98a554` (`tuf-core`, `tuf-hardware`, `tuf-controld`).
- **Downstream consumers:**
  - `03-interruption-recovery`: consumes `tuf_core::coordinated::{Proposal, Stage, StageRecord, Outcome, Mutations, Verification, Receipt}` to persist pre-stage intent, record stage transitions, and drive combined rollback on `Outcome::HaltedAfterWrite` or unclean restart.
  - `04-auto-lifecycle` / `06-managed-acceptance`: must verify ACAD/wake/restart behavior and physical acceptance before lifting the fail-closed `Boundary::Live` gate or relaxing `Simulation::activation`.

### Interfaces

- **Added public library module:** `tuf_core::coordinated` (`crates/core/src/coordinated.rs`), exported from `crates/core/src/lib.rs`.
- **Added test-only daemon module:** `controller::coordinated` (`crates/daemon/src/controller/coordinated.rs`), compiled under `#[cfg(test)]` in `crates/daemon/src/controller.rs`.
- **Unchanged interfaces:** `crates/protocol`, `crates/cli`, `crates/gui`, `crates/daemon/src/server.rs`, `crates/core/src/automation/activation.rs`, `nix/module.nix`, and all live daemon request handlers remain untouched.

### Review risks

- **Simulated vs. physical gap:** Passing `FakeBackend` and synthetic sysfs + fake `ryzenadj` tests proves ordering, gating and refusal logic, **not** physical EC fan-curve settling, firmware thermal throttling, or SMU behavior under load.
- **No durable journal in Lane 02:** Because Lane 03 owns combined durable recovery, `controller::coordinated` deliberately does not write a combined journal file or attempt rollback on halt. Reviewers must ensure `Boundary::Live` is **never** lifted until Lane 03's durable journal and rollback path are reviewed and integrated.
- **Delayed RPM settling (open M5 gate):** `CoolingGate` verifies nonzero fan tachometers (`RPM > 0`), which proves rotation at sample time, not that fans have spun up to the new curve's target RPM before CPU demand increases. Proposal 2 in the physical verification queue explicitly tracks this gate.
