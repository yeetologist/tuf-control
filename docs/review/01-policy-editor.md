# 01-policy-editor: Central v2 workload editor and policy administration parity (M4, M12)

Branch: `review/01-policy-editor` (based on `d98a554`) · Scope: strictly offline / VM. No host modifications, live controller requests, hardware writes, deployment changes, or merges were performed.

## Scope

Closed the central v2 workload editing and policy administration gap in the GPUI client (`crates/gui`) using only the existing central `tuf_protocol::Request::Policy*` wire contract, without changing activation semantics, policy schema, or adding hardware operations, while keeping Legacy (`Controller::Legacy`) completely separate.

### Comparison: Legacy profile inputs vs central v2 saved policy

| Aspect | Legacy (`crates/gui/src/views.rs`, `tuf_core::Config`) | Central v2 (`crates/gui/src/policy/`, `tuf_core::policy::PolicyStore`) |
|---|---|---|
| Storage & revisions | `Request::Save { config }` with v1 `Config`, single flat profile map | `Request::PolicySave { store, note }` with v2 `PolicyStore`, revision-checked persistence, bounded history (`MAX_HISTORY = 20`) |
| CPU limits | Positional `Limits([STAPM, slow, fast, Tctl, CO, boost])` + string `epp` | Named bounded `CpuSettings` (`sustained_power_w`, `slow_ppt_w`, `fast_ppt_w`, `temperature_limit_c`, `curve_optimizer_steps`, `boost`, `epp`) + `CpuPolicy::{Inline, Preset, Stock, Preserve, Unmanaged, Inherit}` |
| Power-source overrides | None per profile (only global 3-slot `mapping`) | Shallow `base` + per-source `variants` (`ac`, `usb_c`, `battery`) + `source_defaults` |
| Cooling | `"factory"`, `"unchanged"`, or named fan preset | `CoolingPolicy::{Factory, Preset, Inline, Preserve, Unmanaged, Inherit}` + shared preset impact query (`PolicyPresetUsers`) |
| GPU & display | `gpu: Option<String>`, `hz: Option<u16>` | `GpuPolicy::{Preserve, Preset, Stock, Unmanaged, Inherit}`, `Control<u16>` (`Preserve`, `Set(60\|165)`, `Stock`, `Unmanaged`, `Inherit`) |
| Draft preview | Applying a draft directly sends `Request::Apply` to hardware | `Request::PolicyPlan { id, draft: Some(..), source }` previews ordered steps, blockers and carryover warnings without saving or writing hardware |
| History & restore | None | `Request::PolicyHistory` + guarded `Request::PolicyRestoreRevision` that clamps revoked opt-ins (`allow_undervolt`, `allow_auto_undervolt`, `automatic_switching`) |
| Transfer & migration | CLI-only export/import | `PolicyExport` (copy JSON), sanitized `PolicyImport` (local preview + guarded apply), `PolicyMigrate` (dry-run preview + guarded apply with `policy-v1-backup.json`) |

### Implemented changes

- **`crates/gui/src/policy/state.rs`**: Pure Rust state machine (`State`) for v2 policy inspection, draft editing (workloads, base + power-source variants, duplicate/delete guards, bounded CPU fields, platform/cooling/GPU/display modes, source defaults, permission toggles), local validation, stale-revision detection against controller status, request builders, clipboard JSON staging/parsing, and CLI-matching plan and write-receipt formatting.
- **`crates/gui/src/policy/editor.rs`**: GPUI cards for workload selection, duplicate/delete, base and `AC`/`USB-C`/`Battery` variant switching, layer controls, named bounded CPU inline editing, shared preset user inspection (`PolicyPresetUsers`), source defaults, and guarded permission toggles.
- **`crates/gui/src/policy/admin.rs`**: GPUI cards for read-only draft/saved plan preview (`PolicyPlan`), guarded persistence (`PolicySave`) with stale-revision and read-only gating, revision history and guarded restore (`PolicyRestoreRevision`), workload export (`PolicyExport` + clipboard copy), sanitized v2 import (`PolicyImport`), and dry-run/backed-up legacy v1 migration (`PolicyMigrate`).
- **`crates/gui/src/policy.rs`**: Async `tuf_protocol::call` dispatch wired to `Controller::permits`, preserving user drafts on stale-revision refusal and refreshing policy status/history after writes.
- **`crates/gui/src/main.rs`, `crates/gui/src/battery.rs`, `crates/gui/src/status.rs`**: Added a central-only `Dashboard` / `Policy Editor (v2)` view switch (`central_page`), added `Controller::permits_policy` denying all `Policy*` requests in `Controller::Legacy`, permitting read-only policy requests in `observe`/`baseline`/`managed`, and restricting writable policy requests to fresh `managed` snapshots with locally valid payloads.
- **`crates/gui/src/policy/tests.rs` & `crates/daemon/src/server/tests/policy_editor.rs`**: Scoped unit and end-to-end controller tests covering malformed drafts, stale revision refusal, dry-run vs persistence, read-only Observe/Baseline with zero disk writes, revoked opt-in clamping, zero device writes, Legacy separation, and CLI/GUI decision parity.

### Remaining parity tasks (explicitly documented)

1. **Inline/shared v2 cooling curve point editing and named preset creation**: The central v2 editor selects `Factory`, existing named presets (such as `turbo_rust`, with `PolicyPresetUsers` impact inspection), or `Inline(CoolingPreset::default())`. Per-point 8-step CPU/GPU curve editing and creating/renaming named CPU/cooling/GPU presets inside the v2 editor remain follow-up work (currently handled via JSON import/export or `tufctl policy save`).
2. **Free-text workload metadata and automation rule authoring**: Because the GPUI client does not currently include a text-input widget, duplicated workloads receive deterministic names (`Custom N`) and custom `description` / `rules` edits remain handled via JSON import/export or `tufctl policy save`.
3. **Native file-picker dialogs**: Export, import, and v1 migration use GPUI's native clipboard JSON workflow (consistent with `--vf-draft` and `--automation-simulate`) to avoid adding desktop portal dependencies.
4. **Visual GPUI rendering check**: Offline tests exercise the state machine, permission gates, and daemon wire round-trips; interactive Wayland/X11 layout rendering is deferred to the physical verification queue below.

## Reference and evidence

- **In-repo references traced**:
  - `crates/cli/src/policy.rs` (`request`, `parse_plan`, `format`) — CLI v2 policy subcommands and interactive output format.
  - `crates/daemon/src/controller/policy.rs` (`policy_read`, `policy_plan`, `policy_write`, `persist_policy`, `apply_migration`) — revision checks, bounded history, permission clamping on restore, v1 backup creation, and zero hardware writes.
  - `crates/daemon/src/controller.rs` (`handle`, `policy_change`) — mode gating (`observe`/`baseline` read-only vs `managed` writable) and writer serialization.
  - `crates/core/src/policy.rs`, `crates/core/src/policy/plan.rs`, `crates/core/src/policy/migrate.rs` — v2 schema validation, resolution, planning, `migrate_legacy`, and `sanitize_import`.
  - `crates/protocol/src/lib.rs` — `Request::Policy*` wire variants (unchanged).
  - `crates/gui/src/{main,status,views,automation,battery,graphics}.rs` — Legacy vs Central GUI routing, `Controller::permits`, and async GPUI background call patterns.
  - `docs/evidence/controller.md#typed-workloads-migration-and-execution-planner-m4` — prior offline and VM evidence for M4 policy engine and daemon endpoints.
- **Upstream reference inventory (read-only)**:
  - Inspected `../tuf-control-sources/README.md` (`asusctl` 6.5.0 `ec09e7629da3e4081d9c342e7f323e30158cccfd`, MPL-2.0; `LACT` v0.10.1 `30dc182391e2c002f6f7c988e76aa477a4772aa2`, MIT; `niri` v26.04 `8ed0da44d974c314da0717ecb`; `supergfxctl` 5.2.7 `a86383e1b2f32d4f87f8dd47f0d6b06690877c64`).
  - No upstream code was copied or reused; all new code in this lane is original MIT Rust for TUF Control's v2 policy contract.
  - Current host generation 66 is legacy, not this branch. Prior audit notes are not live verification.

## Verification

All checks below ran strictly offline or inside Nix sandboxed VMs. No live host commands, hardware writes, or CI polling were performed.

### Offline Rust & source checks

- `python3 .github/check-source.py`: **passed** (`Longest Rust function: 99 lines`; zero code comments or lint overrides).
- `nix develop -c cargo fmt --all -- --check`: **passed**.
- `nix develop -c cargo clippy --locked --workspace --all-targets -- -D warnings`: **passed** (`Finished \`dev\` profile [unoptimized] target(s) in 9.25s`; transitive future-incompatibility warning on `proc-macro-error2 v2.0.1` only).
- `nix develop -c cargo test --locked --workspace`: **passed — 319 passed, 0 failed, 0 ignored** (up from 307 baseline on `d98a554`; +7 new GUI tests in `crates/gui/src/policy/tests.rs` and `crates/gui/src/status.rs`, +4 new end-to-end daemon tests in `crates/daemon/src/server/tests/policy_editor.rs`):
  - `tuf-control`: `test result: ok. 26 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tuf-controld`: `test result: ok. 99 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 9.15s`
  - `tuf-core`: `test result: ok. 86 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s`
  - `tuf-hardware`: `test result: ok. 43 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s`
  - `tuf-protocol`: `test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tuf-recover`: `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tuf-render`: `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.15s`
  - `tuf-session`: `test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - `tufctl`: `test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
  - Doc-tests (`tuf_core`, `tuf_hardware`, `tuf_protocol`, `tuf_render`): `0 passed; 0 failed; 0 ignored` each.
- `nix develop -c cargo build --release --locked --workspace`: **passed** (`Finished \`release\` profile [optimized] target(s) in 31.86s`).

### Packaging & sandboxed VM integration checks

- `nix flake check --print-build-logs`: **passed**.
- `nix build --no-link .#tuf-control .#tufctl .#tuf-controld`: **passed** (all three production packages built cleanly).
- `nix build --no-link .#test-controller`: **passed** (`vm-test-run-tuf-observation.drv` exercising packaged `tuf-controld` and `tufctl` across `observe` and `managed` VMs, including read-only policy inspection with zero disk writes in `observe` and dry-run/backed-up v1 migration, export, planning, and save in `managed`). Log stored in ignored `target/assignment/nix-verify.log`.

### Skipped checks & non-claims

- Other unrelated VM suites (`test-supergfx*`, `test-pci*`, `test-hda*`, `test-powerd*`, `test-render*`, `test-cpu`, `test-cooling`, `test-accessories`, `test-session`, etc.) were not rerun because neither daemon hardware backends, protocol schema, nor NixOS modules changed.
- Live hardware and interactive Wayland/X11 desktop GPUI checks were **not run** (deferred to the physical verification queue below). A passing build and offline/VM tests are not hardware validation.

## Physical verification queue

### Interactive GPUI central v2 policy editor parity check (no hardware writes) — PROPOSED / NOT RUN

- **Status**: `PROPOSED / NOT RUN`
- **Priority**: Medium (M4 / M12 desktop client parity; no hardware tuning or backend retirement depends on it)
- **Prerequisite lane(s)**: `01-policy-editor` reviewed and merged; `10-central-deployment` (or an approved temporary `tuf-managed` test boot) providing a live unprivileged central `tuf-controld` socket and matching `tuf-control` / `tufctl` build.
- **Owner / excluded writers**: Central `tuf-controld` owns `/var/lib/tuf-control-central/policy.json` and `policy-history.json` only. No hardware writers are invoked. Legacy `tuf-controld`, `asusd`, `tlp`, and `lactd` remain excluded in `tuf-managed` (and untouched in `observe`).
- **Exact scope & operating conditions**: Unprivileged Wayland/Niri desktop session on FA507UI (Ryzen 9 8945H) running the matching branch build in `observe` first (confirming read-only inspection, draft `PolicyPlan`, `PolicyExport`, and dry-run `PolicyMigrate` with zero state files created), then in a separately approved `tuf-managed` session (confirming draft edit, `PolicyPlan` dry-run vs `PolicySave`, concurrent `tufctl policy save` stale-revision refusal in GUI, guarded `PolicyRestoreRevision` with revoked opt-in clamping, and visual layout readability). Zero workload activations, zero CPU/fan/battery/GPU/MUX writes.
- **Prior evidence**: Offline Rust unit tests (`crates/gui/src/policy/tests.rs`, `crates/gui/src/status.rs`), end-to-end daemon fixture tests (`crates/daemon/src/server/tests/policy_editor.rs`), and sandboxed NixOS VM `test-controller` (CLI policy endpoints in `observe` and `managed`). No interactive GPUI desktop run on hardware yet.
- **Required separate approval and hands-on participation**: Explicit user approval for launching a temporary `tuf-managed` session and hands-on desktop clicks in the GPUI window to verify layout, clipboard export/import/migration, and stale-revision UX.
- **Baseline / private backup**: Record `tufctl status --json`, `tufctl policy status --json`, `/sys/class/power_supply/BAT1/charge_control_end_threshold`, `/sys/firmware/acpi/platform_profile`, and `/sys/devices/system/cpu/cpufreq/boost`; back up any existing `/var/lib/tuf-control-central/policy*.json` outside Git before the Managed trial.
- **Independent readback**: Compare `tufctl policy status --json`, `tufctl policy history --json`, and `tufctl policy plan <workload> --json` against the GPUI display after each save/restore; independently verify battery threshold, platform profile, boost, and fan curve attributes remain unchanged.
- **Success and abort criteria**:
  - Success: GUI and `tufctl` report identical revisions, workloads, plans, and history; stale concurrent edits are refused without losing the GUI draft; revoked permissions remain locked on restore; zero hardware attributes change; `observe` creates zero files.
  - Abort: Any unexpected hardware attribute change, unhandled panic/freeze in GPUI, or policy state mismatch between GUI and `tufctl`.
- **Recovery and restoration checks**: Restore backed-up `policy*.json` (or remove temporary test `policy*.json` if none existed), confirm `tufctl policy status --json` matches baseline, and return to the normal boot generation if a test specialisation was used.
- **Grouping vs isolation**: Can be grouped with other read-only / policy-only M4/M12 central desktop checks on a `tuf-managed` session. Must stay isolated from hardware tuning trials (M5/M6), Dynamic Boost / render stress trials (M8/M10), and MUX switching sessions.

## Integration and review

### Dependencies

- Depends only on existing `tuf_core::policy` (`PolicyStore`, `Workload`, `Layer`, `ExecutionPlan`, `migrate_legacy`, `sanitize_import`), `tuf_protocol::Request::Policy*`, and existing `crates/daemon/src/controller/policy.rs` endpoints already present on `d98a554`.
- Zero dependencies on any sibling `review/*` branch.
- Zero new crate dependencies added to `Cargo.toml` or `crates/gui/Cargo.toml`.

### Interfaces

- Wire protocol (`crates/protocol/src/lib.rs`), policy schema (`crates/core/src/policy.rs`), activation eligibility (`crates/core/src/automation/activation.rs`), and daemon policy storage (`crates/daemon/src/controller/policy.rs`) are **unchanged**.
- Internal GUI additions:
  - `crates/gui/src/policy.rs`, `crates/gui/src/policy/{state,editor,admin,tests}.rs`
  - `Panel::central_page` and `Panel::policy` in `crates/gui/src/main.rs`
  - `Controller::permits_policy` in `crates/gui/src/status.rs`
  - Central view tab switcher (`Dashboard` / `Policy Editor (v2)`) in `crates/gui/src/battery.rs`

### Review risks

- **Merge surface**: Touches only 3 existing GUI files (`main.rs`, `status.rs`, `battery.rs`) and `crates/daemon/src/server/tests.rs` with small additive patches; all new logic lives in `crates/gui/src/policy/` and `crates/daemon/src/server/tests/policy_editor.rs`.
- **Stale-revision UX**: `State::is_stale` checks both explicit daemon conflict responses and `status_data["automation"]["revision"]`. If `automation` is absent in a future minimal status payload, the daemon still enforces revision equality on `PolicySave` and the GUI preserves the draft on refusal.
- **No hardware-write path**: `PolicySave`, `PolicyRestoreRevision`, `PolicyImport`, and `PolicyMigrate` never invoke hardware writers (`applied: false`). Workload activation remains strictly gated in Quick Settings (`automation.rs`) and unchanged by this branch.
