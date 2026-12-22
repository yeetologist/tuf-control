# 08-gpu-evidence: GPU completion, V/F and remaining graphics evidence (M8 / M10)

## Scope

This lane closes offline graphics evidence and failure-diagnostic gaps for M8 and M10 on the ASUS TUF A15 FA507UI (Ryzen 9 8945H, RTX 4070 Laptop AD106M `10de:2860`, AMD Radeon 780M `1002:1900`, BIOS `FA507UI.313`) without claiming physical support or relaxing any hardware guard.

**In scope (strictly offline / VM):**
- Trace the physical integrated render telemetry abort (sequence 3), missing completion receipt, V/F ownership/readback limits, and dGPU/MUX recovery limitations against `docs/evidence/{graphics,m8-rounds}.md`, workspace crates, and read-only upstream references.
- Preserve both original telemetry/load abort causes and cleanup failures when Dynamic Boost / render restoration fails (`crates/daemon/src/controller/powerd.rs`, `crates/daemon/src/controller/powerd/render.rs`).
- Enforce a strict client completion-receipt gate (`crates/render/src/lib.rs::finalize`) so a failed, aborted, unloaded, or unverified render never produces a score and never masks failed cleanup (`stage == "unverified"`).
- Require verified post-apply independent readback before V/F session promotion (`crates/core/src/vf/session.rs::TuningSession::confirm_with_readback`), rejecting mismatched or stale bindings, `ZeroAmbiguous`, `Cached`, `Missing`, and mismatched offsets while keeping `on_restart` blocked.
- Add offline regression coverage verifying that a missing or partial NVIDIA PCI pair stays blocked across recovery inspection and MUX return (`crates/core/src/graphics/recovery/console_tests.rs`).
- Record the pooled, isolated physical verification queue for GPU render, V/F readback/audit, NVIDIA audio playback, and reviewed MUX transitions.

**Explicitly out of scope:**
- No host modifications, `pkexec`/`sudo`, live controller requests, hardware writes, NVML probes, service starts, FurMark launches, MUX changes, live PCI retries, or NixOS deployment.
- No relaxation of telemetry stops, clock-event strictness, or V/F write blocks (`write_readiness.eligible` remains `false`).
- No changes to passive control map (`crates/protocol/src/control_map.rs`) or backend retirement defaults.
- Current host generation 66 is legacy and not this branch.

## Reference and evidence

### Upstream references inspected (read-only)

| Reference | Revision | License | Relevant entry points | Observed behavior & differences |
|---|---|---|---|---|
| **LACT** (`../tuf-control-sources/LACT`) | `v0.10.1` (`30dc182391e2c002f6f7c988e76aa477a4772aa2`) | MIT | `lact-daemon/src/server/gpu_controller/nvidia.rs` (`apply_vf_curve`, `build_curve_control`, `get_clocks_info`), `server/handler.rs`, `suspend.rs` | Applies settings at startup, GPU rediscovery and resume; resets clocks before applying; omits exclusive write lease and scoped confirmation; uses undocumented NVAPI for V/F points. TUF Control remains read-only (`write_readiness.eligible == false`) and requires independent NVML readback and a durable session journal before any future write route. |
| **NVIDIA open-gpu-kernel-modules** (`../tuf-control-sources/open-gpu-kernel-modules`) | `615.78.08` (`1a82fbfda8f321b056eb3568850f9316c5e465c5`) | MIT (combined modules MIT/GPLv2) | `src/common/sdk/nvidia/inc/ctrl/ctrl0000/ctrl0000system.h`, `src/nvidia/src/kernel/gpu/subdevice/subdevice.c` | Companion kernel sources establish BIOS TPP/TGP queries and platform policy structures; `nvidia-powerd` itself is proprietary and not supplied. Dynamic Boost allocation remains observed, not directly owned. |
| **NVIDIA nvidia-settings** (`../tuf-control-sources/nvidia-settings`) | `615.78.08` (`ac85dc0b7dc4b6dd4fdcd734ccf8146581b3a160`) | GPLv2 | `src/libXNVCtrlAttributes/NvCtrlAttributesNvml.c`, `src/parse.c` | Exposes NVML P0 offsets and Dynamic Boost support flag (not direct control). No GPL code reused; TUF Control uses independent MIT Rust (`nvml-wrapper` strict clock-event queries). |
| **supergfxctl** (`../tuf-control-sources/supergfxctl`) | `5.2.7` (`a86383e1b2f32d4f87f8dd47f0d6b06690877c64`) | MPL-2.0 | `src/special_asus.rs` (`asus_gpu_toggle`), `src/actions.rs` (`rescan_pci`), `src/pci_device.rs` (`rescan_pci_bus`), `src/controller.rs` | `asus_gpu_toggle` acknowledges one WMI write without guaranteeing immediate target readback; stock `rescan_pci_bus` performs a global PCI rescan. TUF Control uses independent MIT Rust, pinned staging with deferred readback handling, scoped bus rescan only in recovery trials, and never auto-retries a failed live return. |

Audit notes in `../tuf-control-sources/audit/{LACT,supergfxctl}.md` were inspected as read-only historical observations, not live verification.

### Workspace trace and prior physical evidence

1. **Integrated render telemetry abort and missing completion receipt** (`docs/evidence/graphics.md#integrated-load-and-telemetry-abort--2026-12-20`):
   - **Prior physical evidence (2026-12-20, sequence 3):** Measured 100% GPU busy (13 controller samples / 19 independent `nvidia-smi` polls) and 89.9–95.68 W draw under temporary `tuf-powerd@`, then aborted when busy fell to 9% with a collapsed telemetry error; client exited 1 with `os error 11; restoration uncertain` while the supervisor independently verified 55 W restoration (`client_completed: false`). No FPS score or completion receipt was produced.
   - **Gaps closed offline in this lane:**
     - `crates/daemon/src/controller/powerd.rs::Record::unverified` previously overwrote `self.reason` with the cleanup error, erasing the original telemetry/load abort reason from the persisted journal when restoration also failed. It now preserves both (`"{prior}; cleanup failed: {detail}"`).
     - `crates/daemon/src/controller/powerd/render.rs::Controller::render_pulse` and `crates/daemon/src/controller/powerd.rs::Controller::begin_trial` previously propagated `self.restore_trial(...)?`, masking the original pulse/start error when cleanup failed. Both now return `"{e}; cleanup failed: {cleanup}"`.
     - `crates/render/src/lib.rs::finalize` now gates score publication on `restored(&end, id)`, `end["raised_ceiling_observed"] == true`, and full `tuf_core::render::Render` validation (`client_completed && valid()`, which enforces `loaded()`). `crates/render/src/lib.rs::failure` explicitly reports `restoration unverified` when `stage == "unverified"` rather than masking failed cleanup as restored or merely uncertain.
   - **Remaining difference:** Offline tests use synthetic `Render` samples and journal shapes; a live five-second integrated render with the revised diagnostics and completion receipt has not been physically re-run.

2. **V/F ownership, readback, and promotion refusal** (`docs/evidence/graphics.md#exclusive-vf-session-and-rollback-state-machine`, `#durable-vf-session-journal-and-write-readiness-guard`):
   - **Prior evidence:** Offline V/F draft editor, LACT range/rollback review, private LACT + NVML audit (`test-lact-audit`), and durable journal fail-closed check are offline/VM verified. `write_readiness` unconditionally reports `eligible: false` because LACT 0.10.1 lacks an exclusive write lease and scoped confirmation. No physical V/F writes or real curve rollback have been run.
   - **Gap closed offline in this lane:** `crates/core/src/vf/session.rs::TuningSession::confirm` previously promoted `AppliedPendingConfirm -> Confirmed` without verifying independent post-apply readback. Added `TuningSession::confirm_with_readback` and `SessionError::ReadbackMismatch`, which refuse promotion on stale/mismatched `Binding` (revision, boot ID, backend PID/invocation, socket dev/ino, adapter ID, client PID, expiry) AND on `Readback::ZeroAmbiguous`, `Readback::Cached`, `Readback::Missing`, or mismatched observed MHz, leaving the session unpromoted (`AppliedPendingConfirm`) so `TuningSession::on_restart` continues returning `RestartOutcome::BlockedRequiresReview`.
   - **Remaining difference:** No production journal writer, LACT write lease, or physical V/F write endpoint exists or is enabled.

3. **dGPU / MUX recovery and missing PCI return** (`docs/evidence/m8-rounds.md#round-4b--live-disable-observed-pci-return-failed-safe-recovery-next`, `docs/evidence/graphics.md#clear-disable-flag-with-no-nvidia-pair`, `#deferred-mux-readback`):
   - **Prior physical evidence (Round 4B / Round 5, 2026-12-21):** Live `dgpu_disable` transitioned `0 -> 1 -> 0`, bridge remained present with Link Down / No link, and neither NVIDIA function (`0000:01:00.0`, `0000:01:00.1`) returned on scoped bus rescan (`empty_flag_clear`, `empty_observed`, `incomplete_pci_pair`). Supervised SAFE reboot restored both functions and drivers; live cycle remained failed with no retry. Both MUX directions (Dedicated → Hybrid → Dedicated) were physically traversed in Rounds 1–8; revised deferred MUX readback (`Controller::stage_switch`, `Controller::review_mux`) is VM-verified only and not yet physically retested.
   - **Coverage added offline in this lane:** `crates/core/src/graphics/recovery/console_tests.rs::missing_pci_pair_stays_blocked_for_recovery_and_mux_return` replays the recorded Round 4B clear-flag / empty-branch / absent-pair shape and partial-pair shapes (display-only, audio-only, unbound display/audio) against `DgpuReturn::observe`, `AmdConsole::observe`, and `mux_returned`, proving all stay blocked (`IncompletePciPair`, never `PairObserved`, and `mux_returned == false` for both `Hybrid` and `AsusMuxDgpu`).
   - **Remaining difference:** Root cause of the physical PCIe link-down after live `dgpu_disable=0` is not established; live Eco-to-Hybrid return remains unsupported and unretried.

## Verification

All checks ran strictly offline or inside Nix sandboxed VMs via `target/assignment/heavy`. **No live hardware checks, host modifications, or service operations were executed.** A passing build or VM suite is not physical hardware validation.

### Offline Rust & source checks

- `python3 .github/check-source.py` — passed (`Longest Rust function: 99 lines`).
- `target/assignment/heavy nix develop -c cargo fmt --all -- --check` — passed (no formatting diffs).
- `target/assignment/heavy nix develop -c cargo clippy --locked --workspace --all-targets -- -D warnings` — passed (`Finished 'dev' profile [unoptimized] target(s) in 9.07s`, zero warnings).
- `target/assignment/heavy nix develop -c cargo test --locked --workspace` — **311 passed; 0 failed; 0 ignored** across all workspace crates (`tuf-control`: 19, `tuf-controld`: 96, `tuf-core`: 88, `tuf-hardware`: 43, `tuf-protocol`: 28, `tuf-recover`: 3, `tuf-render`: 4, `tuf-session`: 15, `tufctl`: 15; doc-tests: 0).
  - `controller::powerd::failed_cleanup_preserves_prior_abort_reason_without_duplication ... ok`
  - `aborted_or_unverified_render_never_produces_a_score_or_masks_cleanup ... ok`
  - `vf::session::tests::mismatched_or_stale_vf_refuses_promotion_and_keeps_restart_blocked ... ok`
  - `graphics::recovery::console_tests::missing_pci_pair_stays_blocked_for_recovery_and_mux_return ... ok`
- `target/assignment/heavy nix develop -c cargo build --release --locked --workspace` — passed (`Finished 'release' profile [optimized] target(s) in 28.81s`).

### Nix flake, package builds & sandboxed VM integration tests

- `target/assignment/heavy nix flake check --print-build-logs` — passed (`all checks passed!`).
- `target/assignment/heavy nix build --no-link .#tuf-control .#tufctl .#tuf-controld` — passed (exit 0).
- `target/assignment/heavy nix build --no-link .#test-render .#test-lact-audit .#test-pair .#test-recovery` — all four packaged NixOS VM suites passed (exit 0):
  - `.#test-render`: supervised render faults (`HW_SLOWDOWN`, failed event query, unknown bit `0x10000000000`), crash/milestone hints, heartbeat expiry, and verified 55 W restoration.
  - `.#test-lact-audit`: private LACT + NVML audit, clean `write_readiness.eligible == false`, and fail-closed `unresolved_session: true` detection.
  - `.#test-pair`: clear disable flag with absent NVIDIA pair (`flag_clear_pair_absent`, `retry_allowed: false`, `fallback: supervised_safe_reboot`), replay refusal, and reboot-only return.
  - `.#test-recovery`: standalone recovery inspection advisory across absent, partial, disabled, and returned states.

### Skipped / deferred checks

- Other unrelated NixOS VM suites (`test-controller`, `test-cooling`, `test-cpu`, `test-automation`, `test-session`, `test-accessories`, `test-upower`, `test-supergfx*`) were not rerun because their code paths were untouched.
- **Live physical hardware checks:** none executed (strictly offline/VM scope; see Physical verification queue below). Logs from this lane are stored in ignored `target/assignment/{rust-verify,nix-verify}.log`.

## Physical verification queue

All proposals below are **PROPOSED / NOT RUN**. No live operations, hardware writes, service changes, or reboots were executed in this lane.

### 1. Supervised five-second integrated FurMark Vulkan render and completion receipt (M8 / M10)

- **Status:** PROPOSED / NOT RUN
- **Priority:** High (closes the M8/M10 integrated render completion receipt and post-sequence-3 clock-event diagnostic gap)
- **Prerequisite lane(s):** `08-gpu-evidence`, `10-central-deployment` (matching Managed build with `renderTrial`, `dynamicBoostTrial`, `nvmlProbe`, `nativeCooling`)
- **Owner / excluded writers:** Central `tuf-controld` (Managed mode) owns the file lease and pinned `tuf-powerd@<id>.service`; normal desktop user owns Bubblewrap FurMark launcher. Excluded/masked: stock `nvidia-powerd.service`, `asusd.service`, `asus-shutdown.service`, `lactd.service`, `tuf-controld.socket`, `tuf-controld@.service`, `tuf-initialize.service`, `tuf-restore.service`, `tuf-power.timer`.
- **Exact scope & operating conditions:** One explicit `tufctl gpu render --apply --confirm-stress --json` (800×600, 5 s `furmark-vk`, GPU index 0) on conventional AC, Dedicated MUX (`0/0`), Balanced profile, factory fans, idle GPU at 55 W baseline, CPU Tctl < 72 °C, spinning fans (1001–7999 RPM), NVIDIA driver 615.78.08. No retry on abort.
- **Prior evidence:** Sequence 3 (2026-12-20) verified 100% GPU busy and 90–95 W draw with guarded 55 W restoration, but aborted with the old collapsed telemetry error and `client_completed: false`. Offline `test-render` VM and unit tests verify the revised clock-event diagnostics and `finalize` completion-receipt gate.
- **Required separate approval and hands-on participation:** Explicit user approval for one live Managed render run and temporary Managed activation; user observes display for visual artifacts and confirms exit.
- **Baseline / private backup:** Checksummed private snapshot of `/var/lib/tuf-control*`, CPU 113 attributes, Niri outputs, EFI/boot state, and `powerd.json` before activation.
- **Independent readback:** Concurrent unprivileged `nvidia-smi` polling (draw, enforced limit, clocks, throttle reasons, temp) and post-run `tufctl gpu powerd status --json` + `systemctl status` confirming `tuf-powerd@` inactive and 55 W enforced limit.
- **Success and abort criteria:** Success requires exit 0, valid FurMark 5000–5250 ms summary, `client_completed: true`, `raised_ceiling_observed: true`, `restoration_verified: true`, 55 W readback, and no Xid/AER/reset in kernel journal. Abort immediately on any `HW_SLOWDOWN`, unknown clock-event mask, NVML query error, Tctl >= 86 °C, fan loss, AC loss, or lease expiry; never retry.
- **Recovery and restoration checks:** Confirm `powerd.json` stage `restored` (or retain `unverified` for review if cleanup failed), 55 W enforced ceiling, zero lingering `furmark`/`bwrap`/`tuf-powerd@` processes, and exact return to generation 66 six-mask desktop.
- **Grouping / isolation:** Must stay **isolated** from V/F tuning, MUX switching, and CPU tuning. May share the Managed Dedicated session setup with read-only NVML probe baseline only if sequenced strictly before render.

### 2. Private LACT + NVML read-only V/F recovery audit on live FA507UI (M8)

- **Status:** PROPOSED / NOT RUN
- **Priority:** Medium (required before any future V/F write lease or LACT ownership decision)
- **Prerequisite lane(s):** `08-gpu-evidence`, `09-backend-retirement` (coordination on LACT boundary), `10-central-deployment`
- **Owner / excluded writers:** Read-only inspection via `tuf-controld` with opt-in `privateLactAudit` + `nvmlProbe` against an explicitly started, unmodified `lactd.service` (no writes). Excluded: `asusd.service`, `nvidia-powerd.service`, `tuf-powerd@`, `nativeCooling` (mutually exclusive with LACT).
- **Exact scope & operating conditions:** On-demand read-only `tufctl gpu curve --audit --json` on conventional AC, Dedicated MUX (`0/0`), idle RTX 4070 Laptop (`10de:2860`), checking P0 graphics/memory offset agreement between LACT config, LACT clocks reply, and direct NVML readback, plus `write_readiness` blockers. **Zero V/F or LACT writes.**
- **Prior evidence:** `test-lact-audit` VM and unit tests verify private socket transport, NVML PCI identity binding, offset range warnings, and `write_readiness.eligible == false`. Historical audit (`audit/LACT.md`) showed non-stock `/etc/lact/config.yaml` active on the host, not verified on this branch.
- **Required separate approval and hands-on participation:** Explicit user approval required because `privateLactAudit` changes LACT socket access and restarts an explicitly enabled `lactd.service` on deployment, and NVML probing wakes/queries the GPU.
- **Baseline / private backup:** Private checksummed copy of `/etc/lact/config.yaml` (never committed to Git) and pre-audit `nvidia-smi` P-state/clock/power snapshot.
- **Independent readback:** Independent `nvidia-smi -q` and `lact cli` readback confirming unchanged `/etc/lact/config.yaml` hash, unchanged clocks/power cap, and no unintended LACT profile switch.
- **Success and abort criteria:** Success produces a complete redacted audit report classifying P0 offsets (`nonzero` vs `zero_ambiguous`), range checks, and `write_readiness.eligible == false` without modifying LACT config or GPU state. Abort if `lactd` restarts unexpectedly, a graphics service job is pending, or NVML PCI identity disagrees.
- **Recovery and restoration checks:** Verify `/etc/lact/config.yaml` SHA-256 unchanged, restore six-mask desktop (`lactd` masked) if activated temporarily, and verify no `vf-tuning-session.json` created.
- **Grouping / isolation:** Must stay **isolated** from `nativeCooling`, `dynamicBoostTrial`, `renderTrial`, and MUX transitions.

### 3. Isolated NVIDIA HDMI/DP audio playback and post-rebind audibility check (M8)

- **Status:** PROPOSED / NOT RUN
- **Priority:** Medium (closes the gap between ALSA PCM registration `[3,7,8,9]` and actual audio playback after driver detach/rebind or MUX switch)
- **Prerequisite lane(s):** `08-gpu-evidence`
- **Owner / excluded writers:** Normal desktop PipeWire/WirePlumber session for playback verification after a reviewed console/MUX transition; during any console detach/rebind stage, all 18 audio units remain masked and inactive.
- **Exact scope & operating conditions:** On conventional AC with an HDMI/DP audio-capable external display connected to the NVIDIA USB-C/DP port, play a short known test tone through the NVIDIA HDA sink (`0000:01:00.1`, `10de:22bd`, `snd_hda_intel`, PCM 3/7/8/9) both before and after a reviewed MUX round trip (or after a reviewed HDA rebind), verifying audible output and clean stream release.
- **Prior evidence:** 2026-12-21 physical HDA detach/rebind verified PCM `[3,7,8,9]` re-registration and logged kernel warning `GPU sound probed, but not operational` during `azx_free` teardown, but opened no audio stream and performed no audibility check.
- **Required separate approval and hands-on participation:** Explicit user approval and hands-on human listening confirmation (audibility cannot be verified in software alone) plus cable/sink selection.
- **Baseline / private backup:** Record `wpctl status`, `aplay -l`, `tuf-recover inspect` (`nvidia_audio_endpoints`, `nvidia_audio_clients`), and PCI runtime PM policy (`auto`) before testing.
- **Independent readback:** `aplay -l`, `pactl list sinks short`, `dmesg` check for `snd_hda_intel` / `azx` errors, and confirming `nvidia_audio_clients` returns to `none_observed` when desktop audio services are stopped.
- **Success and abort criteria:** Success requires audible playback on the expected NVIDIA HDMI/DP sink without distortion, hang, or kernel HDA error, followed by clean idle/suspend. Abort if audio stream hangs, sink disappears, or kernel logs repeated HDA reset/timeout errors.
- **Recovery and restoration checks:** Restore default audio sink, verify PipeWire/WirePlumber healthy and `0000:01:00.1` returns to `snd_hda_intel` runtime `suspended` when idle.
- **Grouping / isolation:** Can be grouped **only as a post-desktop check** after a reviewed MUX round trip (Proposal 4); must stay **isolated** from headless console recovery stages where all 18 audio units are masked.

### 4. Reviewed Managed MUX transitions (Dedicated ↔ Hybrid) with deferred readback (M8)

- **Status:** PROPOSED / NOT RUN
- **Priority:** High (required to physically validate the revised deferred MUX readback and `tufctl gpu review-mux` archival path before advertising Managed MUX support)
- **Prerequisite lane(s):** `08-gpu-evidence`, `10-central-deployment`
- **Owner / excluded writers:** Central `tuf-controld` (Managed mode, `graphicsSwitch = true`) with pinned staged `supergfxd` on isolated text consoles (`nix/mux-console.nix`), zero graphical sessions. Excluded/masked: stock `supergfxd.service`, `asusd.service`, `asus-shutdown.service`, `lactd.service`, `nvidia-powerd.service`, legacy `tuf-controld*`.
- **Exact scope & operating conditions:** One supervised Dedicated → Hybrid → Dedicated round trip on conventional AC, BIOS `FA507UI.313`, using `tufctl gpu switch` (expecting `write_acknowledged: true`, `reboot_required: true`, `target_readback: false` or `true`), supervised reboot into SAFE/Managed console, independent route verification, and root-only `tufctl gpu review-mux hybrid|dedicated <ORIGIN_BOOT> --confirm` archival. External monitor disconnected during Hybrid stages and reconnected only after Dedicated restoration.
- **Prior evidence:** Physical Rounds 1–8 (2026-12-21) verified both MUX directions via firmware/BIOS/staging, where immediate WMI/Armoury readback still showed source until reboot. The revised deferred-readback staging and `review_mux` path passed `test-supergfx-switch`, `test-mux-hybrid`, and `test-mux-dedicated` VMs, but has not been physically retested.
- **Required separate approval and hands-on participation:** Explicit per-round user approval before arming temporary boot entries, staging each MUX write, rebooting, running `review-mux`, disconnecting/reconnecting the external DP monitor, and running cleanup.
- **Baseline / private backup:** Verified private backup of EFI loader entries, loader hashes, generation 66 SAFE fallback, PCI 45-row inventory, DRM connector state, and `tuf-recover inspect` output before Round 1.
- **Independent readback:** At every boot: `bootctl list`, WMI + Armoury `gpu_mux_mode`/`dgpu_disable`, `fb0` device symlink, DRM `eDP`/`DP` connector status, 45 PCI rows, `nvidia`/`amdgpu`/`snd_hda_intel` bindings, and kernel log check for Xid/AER/reset.
- **Success and abort criteria:** Success requires each direction to publish a pending receipt (`target_readback` reported honestly without failing on unchanged source), observe the target route after one reboot, archive the journal via `review-mux` (`observed_after_reboot: true`), and return cleanly to generation 66 Dedicated desktop. Abort immediately on firmware disagreement, unexpected driver/PCI loss, journal mismatch, or failed staging; never retry a MUX write.
- **Recovery and restoration checks:** Retain SAFE generation 66 as EFI default throughout; after Round 8/9 cleanup, verify no one-shot boot entry, all temporary entries/GC roots removed, original loader hashes match backup, and both reviewed MUX journals archived.
- **Grouping / isolation:** Must stay **isolated** from live Eco/dGPU-disable trials, V/F tuning, and FurMark stress runs. Post-desktop audio check (Proposal 3) may follow after returning to the desktop.

### 5. Live Eco (`dgpu_disable=1 -> 0`) return root-cause / persistence — DEFERRED (NOT PROPOSED FOR LIVE RETRY)

- **Status:** PROPOSED / NOT RUN (explicitly blocked pending offline/firmware investigation; **no live retry proposed**)
- **Priority:** Low / Deferred (do not block M8 Hybrid/Dedicated MUX acceptance on live Eco hot-return)
- **Prerequisite lane(s):** `08-gpu-evidence` (and future kernel/ACPI PCIe hotplug investigation)
- **Owner / excluded writers:** Isolated AMD-only recovery console (`tuf-recover`), 16 hardware writers and 18 audio units masked.
- **Exact scope & operating conditions:** Not eligible for live re-execution until the Round 4B PCIe Link Down / No link after `dgpu_disable=0` is understood. Any future attempt would require a separate, explicitly reviewed kernel/firmware diagnostic plan rather than repeating `trial-firmware` or adding a global PCI rescan.
- **Prior evidence:** Round 4B (2026-12-21) observed `dgpu_disable` `0 -> 1 -> 0` with bridge Link Down and neither NVIDIA function returning; Round 5 SAFE reboot restored both functions. `test-pair` and `test-recovery` VMs verify `flag_clear_pair_absent`, `retry_allowed: false`, and `fallback: supervised_safe_reboot`.
- **Required separate approval and hands-on participation:** Requires fresh root-cause design review and separate explicit human approval before any future physical session.
- **Baseline / private backup:** Same isolated six-stage boundary and SAFE fallback requirements as `docs/evidence/graphics.md#one-six-stage-session-boundary`.
- **Independent readback:** Both firmware views, PCIe link status, bridge/bus topology, and `tuf-recover inspect`.
- **Success and abort criteria:** Any live disable that fails to return both functions remains a hard stop with no retry and supervised SAFE reboot.
- **Recovery and restoration checks:** Supervised SAFE reboot to verify both NVIDIA functions return; retain `/var/lib/tuf-recover-pair` intent records until reviewed.
- **Grouping / isolation:** Must remain strictly isolated from all other physical proposals.

## Integration and review

### Dependencies

- **Upstream / sibling lanes:** No code dependency on any unreviewed sibling `review/*` branch. Built directly on `d98a554`.
- **Downstream consumers:**
  - `10-central-deployment` inherits the stricter render completion receipt, preserved cleanup failure diagnostics, and V/F readback promotion gate without any NixOS module option or socket schema change.
  - `09-backend-retirement` retains the unchanged passive control map and LACT/supergfxd retirement defaults; V/F writes remain blocked (`eligible: false`).

### Interfaces

- **Unchanged wire contracts:** `Request::RenderStart`, `Request::RenderPulse`, `Request::RenderFinish`, `Request::PowerdRevert`, `Request::PowerdStatus`, `tuf_protocol::graphics::rows`, and `tuf-recover inspect` JSON schemas are unchanged.
- **Additive core API:** `tuf_core::vf::session::SessionError::ReadbackMismatch` and `tuf_core::vf::session::TuningSession::confirm_with_readback(...)`. Existing `TuningSession::confirm(...)` signature is preserved.
- **Client/daemon diagnostics:**
  - `crates/daemon/src/controller/powerd.rs::Record::unverified` preserves prior abort cause alongside cleanup failure (`"{prior}; cleanup failed: {detail}"`).
  - `crates/daemon/src/controller/powerd/render.rs::Controller::render_pulse` and `begin_trial` return both original error and cleanup error if restoration fails.
  - `crates/render/src/lib.rs::finalize` enforces full `Render` completion and `raised_ceiling_observed` receipt before returning a score, and `failure` distinguishes `stage == "unverified"` (`restoration unverified`) from unknown/stopping journals (`restoration uncertain`).

### Review risks

- **Error string expectations in external callers:** `crates/render/src/lib.rs::failure` now emits `restoration unverified` specifically when `entry["stage"] == "unverified"`, while keeping `restoration uncertain` for missing/mismatched/stopping journals or non-55 W `restored` entries. Verified against `crates/render/src/lib.rs` unit tests and `nix/test-render.nix` VM assertions.
- **No false hardware claims:** All changes in this branch are offline/VM verified only. Physical integrated render completion, live LACT recovery audit, NVIDIA HDMI/DP audio playback, and revised deferred MUX readback remain unverified on hardware and are queued for separate human-approved physical sessions above.
