# 05-capability-map: Capability and ownership reporting accuracy (M11, M12)

Branch: `review/05-capability-map` (based on `d98a554`, strict offline/VM scope; current laptop generation 66 is legacy and not this branch).

## Scope

- **Defect fixed:** `crates/daemon/src/controller/control_map.rs` previously emitted blanket strings for `gpu_switching` (`unmanaged · supergfxd · no central switching`) and `automation` (`preview · TUF Control · no automatic activation`), even when guarded MUX staging (`services.tuf-control.graphicsSwitch = true` / `TUF_GRAPHICS_SWITCH`) or manual AC platform-and-cooling workload activation (`nativeCooling = true`) was configured, blocked, interrupted, active with a one-use restore, or unknown. In addition, `Controller::overview` projected `control_map` before evaluating passive `automation` state, and the dashboard hid `control_map` on stale snapshots instead of showing the same stale notice as `tufctl`.
- **Boundary:** Passive projection and formatting only. No switching or activation behavior was added or unlocked. No new hardware probes, D-Bus calls, service wakeups, lock creations, or writes occur during `Status`, `Capabilities`, or `Inspect`.
- **Changed files:**
  - `crates/daemon/src/controller/graphics/switch.rs`, `crates/daemon/src/controller/graphics.rs`: expose existing `JOURNAL` path constant (`MUX_JOURNAL`) to `controller`.
  - `crates/daemon/src/controller.rs`: add `Paths::mux_journal` (defaulting to `/var/lib/tuf-mux/unresolved.json`), expose passive `graphics_switch` config/journal metadata in `Paths::snapshot` (only checking `mux_journal.try_exists()` when `managed && graphics_switch.is_some()`), and evaluate passive `self.explain(&data, None, None)` before `control_map::report(&data)` in `Controller::overview` so `Status`, `Capabilities`, and `Inspect` return identical `control_map` objects without adding `automation` to `Capabilities`/`Inspect`.
  - `crates/daemon/src/controller/control_map.rs`: distinguish configured capability, current passive admission, and actual evidence for `gpu_switching` (`unmanaged`, `unavailable`, `unknown`, `review`, `blocked`, `guarded_staging`) and `automation` (`unknown`, `preview`, `blocked`, `manual`, `session`, `review`). Unknown and unreadable states stay `unknown`.
  - `crates/protocol/src/control_map.rs`: add `lines_with_age` so GUI and CLI share identical age-based staleness handling, normalize blank/non-string fields to `unknown`, and preserve safe handling of older/partial payloads without synthesizing missing domains.
  - `crates/gui/src/battery.rs`, `crates/gui/src/status.rs`: render `control_map` via `lines_with_age` using `snapshot.age()`, and add regression coverage proving `control_map` presentation never authorizes `WorkloadActivate`, `WorkloadRestore`, or `GpuSwitch`.
  - `crates/daemon/src/server/tests.rs`, `crates/daemon/src/server/tests/capability_map.rs`: offline socket integration tests for all `gpu_switching` and `automation` states, parity across `Status`/`Capabilities`/`Inspect`, and no lock/file creation.
  - `nix/test-cpu.nix`, `nix/test-supergfx-switch.nix`: packaged-path VM assertions verifying `automation` states (`preview`, `blocked`, `manual`, `session`, `review`), `gpu_switching` states (`unmanaged`, `guarded_staging`, `review`), CLI/status parity, and that passive `status`/`capabilities` never wakes `supergfxd.service`.

## Reference and evidence

Upstream references inspected read-only from `../tuf-control-sources/` (original TUF Control code remains MIT; no MPL-2.0 code copied; audit notes are historical observations, not live verification):

| Reference | Revision | License | Relevant entry points | Expected behavior vs TUF Control passive map |
|---|---|---|---|---|
| `supergfxctl` | `5.2.7` (`a86383e1b2f32d4f87f8dd47f0d6b06690877c64`) | MPL-2.0 | `src/special_asus.rs` (`ASUS_GPU_MUX_PATH`, `asus_boot_safety_check`), `src/controller.rs` (`set_gfx_mode`), `src/zbus_iface.rs` (`mode`, `set_mode`) | Stock `supergfxd` reconciles firmware/drivers on startup, accepts async mode changes, and can reverse `asusd` queued writes. TUF Control's `nix/central.nix` rejects stock `supergfxd`, pins the FA507UI staging-only build (`nix/supergfxctl/default.nix`) behind `TUF_GRAPHICS_SWITCH`, requires live `GpuStatus` (`crates/daemon/src/controller/graphics.rs`) + `switch_clear()` + zero graphical sessions + dual firmware views + reboot + root-only `tufctl gpu review-mux` (`crates/daemon/src/controller/graphics/switch/review.rs`). Therefore the passive map never claims `ready` or `managed`; when configured and locally unblocked it reports `guarded staging · pinned supergfxd · live gpu status required; post-reboot review`, `review` if `/var/lib/tuf-mux/unresolved.json` exists, `blocked` on known passive transaction conflicts, and `unknown` if journal status is unreadable or omitted. |
| `asusctl` / `asusd` | `6.5.0` (`ec09e7629da3e4081d9c342e7f323e30158cccfd`) | MPL-2.0 | `asusd/src/ctrl_platform.rs` (`restore_charge_limit`, `write_platform_profile`, `reapply_fan_curves`), `asusd/src/ctrl_fancurves.rs` (`set_fan_curve`), `asusd/src/asus_armoury.rs`, `asus-shutdown/src/main.rs` | `asusd` restores charge limits, platform profiles, and fan curves on startup/power events and queues deferred MUX/dGPU writes for `asus-shutdown`. `nix/central.nix` conflicts/masks `asusd`, `asus-shutdown`, and other thermal writers when `nativeCooling` is enabled. TUF Control's manual workload activation (`crates/daemon/src/controller/automation.rs`, `automation/restore.rs`) executes **platform and cooling only** on confirmed AC for a saved, source-scoped manual selection with unmanaged CPU/GPU/display and no automatic switching. Therefore the passive map reports `TUF Control (platform/cooling)` only when Managed + `nativeCooling` is active, distinguishing `preview` (configured, no eligible selection), `manual` (AC proposal eligible, thermal readback), `session` (verified thermal apply with volatile one-use restore), `blocked`, `review`, and `unknown`, while always preserving `no automatic activation`. |

Prior evidence reviewed:
- `docs/evidence/milestones.md` (Finding 3: passive map accuracy)
- `docs/evidence/automation.md` (`Manual platform and cooling activation`, `Manual activation explanations`, `Session conflicts before selection`, `One-use workload restore`)
- `docs/evidence/graphics.md` (`Reviewed MUX return`, `Deferred MUX readback`)
- `CONTROL_MAP.md` (`Passive control map`)

Intentional differences from legacy/upstream:
- Passive `status`/`capabilities`/`inspect` intentionally does **not** connect to D-Bus `org.supergfxctl.Daemon`, `org.freedesktop.login1`, or `asus-nb-wmi` MUX sysfs so passive polling cannot wake `supergfxd.service` or alter GPU runtime power state. Live admission for MUX switching remains exclusively in `GpuStatus`/`GpuSwitch`.
- `control_map` is strictly informational; `crates/gui/src/status.rs::Controller::permits` never reads `control_map` to authorize any action.

## Verification

All checks ran strictly offline or inside Nix sandboxed VMs on this worktree; no live host commands, service changes, or physical hardware operations were run.

### Offline (unit, formatting, source policy, lint, release build)

- `python3 .github/check-source.py` -> PASS (`Longest Rust function: 99 lines`)
- `target/assignment/heavy nix develop -c cargo fmt --all -- --check` -> PASS
- `target/assignment/heavy nix develop -c cargo clippy --locked --workspace --all-targets -- -D warnings` -> PASS (`Finished \`dev\` profile [unoptimized] target(s) in 9.86s`, 0 warnings)
- `target/assignment/heavy nix develop -c cargo test --locked --workspace` -> PASS (**313 passed; 0 failed; 0 ignored** across all workspace crates):
  - `tuf-control`: `test result: ok. 20 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` (includes `status::tests::control_map_presentation_never_authorizes_actions_and_matches_stale_formatting`)
  - `tuf-controld`: `test result: ok. 99 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` (includes `controller::control_map::gpu_switching_distinguishes_configuration_admission_and_evidence`, `controller::control_map::automation_distinguishes_preview_manual_eligibility_session_and_blockers`, and the two socket integration tests below)
  - `tuf-core`: `test result: ok. 86 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`
  - `tuf-hardware`: `test result: ok. 43 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`
  - `tuf-protocol`: `test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` (includes `control_map::older_and_stale_snapshots_never_imply_current_control` and `control_map::partial_older_and_blank_entries_stay_honest_without_synthesizing_domains`)
  - `tuf-recover`: `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`
  - `tuf-render`: `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`
  - `tuf-session`: `test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`
  - `tufctl`: `test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`
  - Doc-tests (`tuf_core`, `tuf_hardware`, `tuf_protocol`, `tuf_render`): `0 passed; 0 failed`
- `target/assignment/heavy nix develop -c cargo build --release --locked --workspace` -> PASS (`Finished \`release\` profile [optimized] target(s) in 0.26s`)

### Integration (daemon Unix socket round-trip on synthetic fixtures)

- `server::tests::capability_map::passive_gpu_switching_map_tracks_config_interruption_blockers_and_unknown_without_writes` -> PASS (verified `unmanaged`, `guarded_staging`, `review` on unresolved MUX journal, `unknown` on unreadable journal path, `blocked` during active full-charge session, `Status`/`Capabilities`/`Inspect` parity, and no lock or journal creation)
- `server::tests::capability_map::passive_automation_map_distinguishes_preview_manual_session_blocked_review_and_unknown` -> PASS (verified `preview`, `blocked`, `manual`, `session` after verified thermal apply, `review` on benchmark marker, `blocked` after wake, `unknown` on bad power source, `Status`/`Capabilities`/`Inspect` parity, and no lock creation)

### VM / Packaged-path (Nix sandboxed guests)

- `target/assignment/heavy nix flake check --print-build-logs` -> PASS
- `target/assignment/heavy nix build --no-link .#tuf-control .#tufctl .#tuf-controld` -> PASS
- `target/assignment/heavy nix build --no-link .#test-cpu` -> PASS (verified packaged `tufctl capabilities --json` `control_map.automation` transitions `preview -> blocked -> manual -> session -> preview -> blocked -> review` and `control_map.gpu_switching == unmanaged`)
- `target/assignment/heavy nix build --no-link .#test-supergfx-switch` -> PASS (verified packaged `tufctl capabilities/status/inspect --json` parity, `control_map.gpu_switching == guarded_staging` with `pinned supergfxd` before `supergfxd` starts without waking `supergfxd.service`, `review` after staged switch reboot before `review-mux`, and return to `guarded_staging` after `review-mux`)

### Live hardware

- **Not run** (strict offline/VM scope; laptop generation 66 is legacy and not this branch).

## Physical verification queue

No physical hardware write test is required by this lane because it only changes passive projection and formatting. One read-only physical observation item is queued so it can be grouped into the existing separately approved Managed deployment and MUX review runs:

### Passive control map accuracy on Managed hardware (PROPOSED / NOT RUN)

- **Status:** PROPOSED / NOT RUN
- **Priority:** Low (read-only verification; does not block offline/VM integration)
- **Prerequisite lane(s):** `05-capability-map`, `10-central-deployment` (and `08-gpu-evidence` for the `graphicsSwitch` boot)
- **Owner / excluded writers:** `tuf-controld` (Managed mode) owns passive reporting; stock `supergfxd`, `asusd`, `asus-shutdown`, `tlp`, `lactd`, `power-profiles-daemon`, `auto-cpufreq`, `tuned`, `tuf-restore`, and `tuf-initialize` excluded per `nix/central.nix` assertions.
- **Exact scope & operating conditions:** On FA507UI (Ryzen 9 8945H) booted into a separately approved Managed test specialisation (both a `nativeCooling = true, graphicsSwitch = false` profile and a `graphicsSwitch = true` profile), run read-only `tufctl status`, `tufctl capabilities --json`, and open the dashboard Status view while `supergfxd.service` is stopped.
- **Prior evidence:** Offline unit/socket tests and NixOS VM tests (`test-cpu`, `test-supergfx-switch`) on synthetic sysfs/D-Bus fixtures only. Laptop generation 66 is legacy and does not run this branch.
- **Required separate approval and hands-on participation:** Separate human approval for booting the Managed test specialisation (no approval needed for read-only `tufctl` queries once booted, but booting/switching generations requires explicit approval and hands-on participation).
- **Baseline / private backup:** Record current NixOS generation (`nixos-rebuild list-generations`) and `systemctl status supergfxd tuf-controld` before and after; no configuration files or firmware settings are written by this check.
- **Independent readback:**
  - Verify `systemctl is-active supergfxd` remains `inactive` before and after `tufctl status`, `tufctl capabilities --json`, and dashboard refresh.
  - Verify `tufctl capabilities --json` `control_map.gpu_switching` reports `unmanaged` when `graphicsSwitch = false`, `guarded_staging` when `graphicsSwitch = true` and `/var/lib/tuf-mux/unresolved.json` is absent, and `review` if an unresolved attempt journal is present.
  - Verify `control_map.automation` matches `tufctl explain --json` (`preview`, `blocked`, `manual`, `session`, `review`) and dashboard lines match `tufctl status` lines.
  - Verify no `/run/tuf-control.lock` or journal file is created by passive reads.
- **Success and abort criteria:** Success: all `control_map` states match observed deployment config and `explain` output, GUI and CLI lines match, and `supergfxd.service` is never woken. Abort: any unexpected service wakeup, write/lock creation, or discrepancy between `control_map` and actual admission state.
- **Recovery and restoration checks:** None required for the read-only queries themselves; return to the previous working NixOS generation as part of the host Managed boot trial's cleanup.
- **Grouping vs isolation:** Can be grouped directly into the `10-central-deployment` Managed boot verification and the `08-gpu-evidence` guarded MUX staging rehearsal; does not require an isolated boot of its own.

## Integration and review

- **Dependencies:** None on other unreviewed sibling lanes; based strictly on `d98a554`.
- **Interfaces:**
  - Wire contract (`crates/protocol/src/control_map.rs`): backwards-compatible JSON schema (`control_map.<domain>.{state, backend, verification}`); adds `lines_with_age(&Value, Option<u64>) -> Vec<String>` while keeping `lines(&Value) -> Vec<String>` intact.
  - Snapshot payload (`crates/daemon/src/controller.rs`): adds passive `graphics_switch` object (`configured`, `enabled`, and `interrupted` or `error` when Managed+configured) to `status`/`capabilities`/`inspect` replies. Existing consumers ignore unknown top-level keys; older daemon payloads without `graphics_switch` or `control_map` are handled gracefully.
  - New `control_map` states: `gpu_switching` can now emit `guarded_staging`, `blocked`, `review`, `unavailable`, `unknown`, `unmanaged`; `automation` can now emit `preview`, `manual`, `session`, `blocked`, `review`, `unknown`.
- **Review risks:**
  - Sibling lanes that modify `crates/daemon/src/controller.rs` (`Paths` or `overview`), `nix/test-cpu.nix`, or `nix/test-supergfx-switch.nix` may have minor merge context around those lines; edits were kept minimal and localized to minimize conflicts.
  - `Controller::overview` now runs passive `self.explain(&data, None, None)` for `Capabilities` and `Inspect` in addition to `Status`; `explain` performs only in-memory evaluation and read-only policy/file checks, never taking the writer or transaction lock.
  - `CONTROL_MAP.md` was intentionally left untouched per lane rules to avoid shared-doc conflicts; during integration review, update `CONTROL_MAP.md`'s "Passive control map" prose to document `guarded_staging` and the expanded `automation` states.
