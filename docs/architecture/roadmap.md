# TUF Control migration roadmap

Plan for the ASUS TUF A15 FA507UI (Ryzen 9 8945H) on x86_64 NixOS. Milestones describe intended work, not implementation status or verified hardware support. Use the [glossary](../../GLOSSARY.md) for terminology.

## Gates for every milestone

- **Ownership:** Keep policy in `core`, device access in `hardware`, privileged coordination in `daemon` and the wire contract in `protocol`. Identify every writer, including startup and resume restores. If ownership is uncertain, report shared or unmanaged state; never fight drift with repeated writes.
- **GUI/CLI parity:** Exercise the same requests through the unprivileged GUI and `tufctl`. Compare availability, previews, confirmations, configured and requested values, timestamped observations, errors and recovery actions. Neither client may bypass policy.
- **Offline first:** Use synthetic inputs, fake backends and isolated state. Test the real client-to-daemon path. VM tests establish deployment behavior, not hardware support. Record skipped checks and unresolved differences.
- **Live only with explicit approval:** Check the deployed revision, verify a private backup and plan recovery. Record a baseline, change one control, read back independently, restore and verify restoration. Mark missing evidence unverified. Never bypass firmware protections.
- **Retirement:** Keep the working backend available for rollback, not as a concurrent writer. Require reference parity or documented intentional differences, verified ownership, lifecycle tests and demonstrated recovery before removal.

## Phase 0 — Preserve decisions and establish the baseline

- Record accepted behavior, safety opt-ins and remaining gaps by capability. Trace pinned upstream revisions and licenses, defaults, callers and writers through boot, power changes, resume, shutdown and recovery.
- Map `nix/module.nix`, `daemon::handle` and `automatic`, `hardware::execute` and `power::transaction` to user workflows. Capture matched inputs and expected outcomes before replacing any path.
- **Gate:** For each migration, name the defect, required feature, measured cost or dependency. Link reference and Rust symbols, regression cases and rollback steps. Separate historical observations from approved measurements.

## M1 — Persistent observation controller and recovery journal

- Build one long-running controller that starts in observation mode, serializes changes, coalesces events and refreshes stale capabilities and readings. Report drift without automatically claiming ownership.
- Journal intent before writes, then stage results, verification, failure and rollback. Keep boot snapshots and interruption markers out of portable settings. Distinguish safe recovery, snapshot restore and stock behavior.
- **Offline gate:** Replay duplicate, reordered and missed events. Interrupt every change stage and restart. Require a visible failure reason, blocked unsafe replay, preserved undervolt locks and no writes during observation.

## M2 — Native battery vertical slice

- Carry battery discovery, charge limit, one-time full charge and capacity retention through the controller, protocol and both clients. Keep the normal limit separate from the temporary override.
- **Offline gate:** Simulate missing attributes, invalid percentages, mismatched readback, override expiry, restart and a competing `asusd` restore. Refuse conflicting writes and preserve the normal limit.
- **Live gate:** Verify threshold changes and restoration across power events against the reference. Distinguish threshold readback from observed charging behavior.

## M3 — NixOS deployment and recovery

- Package the persistent service with restricted socket access, private state and least privilege. Coordinate boot, power, sleep and shutdown events without overlapping legacy restore jobs. Document emergency masking and generation rollback.
- **VM gate:** Boot with fake devices. Check authorized and denied requests, service ordering, duplicate triggers, interrupted writes, clean and unclean restarts, recovery with automation disabled and rollback without replaying boot markers.
- **Live gate:** Separately approve deployment and reboot tests. Verify single ownership, resume and a return to the previous working generation before making the service the default.

## M4 — Typed workloads and policy engine

- Migrate legacy profiles and positional limits to versioned workloads, templates, shared presets and power-source variants. Back up before migration; keep imports from enabling automation or undervolting.
- Resolve Set, Inherit and Preserve into a preview and ordered plan. Freeze the active snapshot on apply; applying a draft must not save it. Identify required components and rollback boundaries.
- **Offline gate:** Round-trip legacy fixtures, reject stale edits and compare selection, preview and execution across sources. Prove failed prerequisites block dependent changes and preset edits do not rewrite active snapshots.

## M5 — Native ASUS platform and cooling

- Discover platform profiles and fan controls through kernel interfaces. Coordinate profile transitions, factory cooling and independent CPU/GPU curves. Require verified cooling before dependent power increases.
- **Offline gate:** Model profile resets, absent fans, invalid curves and partial writes. Verify the plan stops safely on a mismatch and reports any incomplete rollback.
- **Live gate:** Compare profile, curve points and enable states with the ASUS reference across transitions and resume. Check fan response separately from duty requests and demonstrate return to factory cooling.

## M6 — CPU management, RyzenAdj first

- Retain RyzenAdj for supported limits and Curve Optimizer (CO). Coordinate EPP, boost, STAPM, slow/fast PPT and temperature limits. Preserve separate opt-ins for negative CO and automatic restoration.
- **Offline gate:** Exercise delayed readback, supply or profile changes, unexpected boost and interrupted undervolting. Verify limits again after boost before negative CO; test fallback and the unclean-boot lock.
- **Live gate:** Compare readable limits and policy settings under matched conditions. Verify conservative recovery and eligible same-boot, same-supply restoration. CO acknowledgement is not voltage readback.

## M7 — Niri session, display, lighting and ASUS retirement

- Use an unprivileged Niri session client to discover active outputs, modes and VRR. Handle panel overdrive separately. Expose supported keyboard brightness, colors and effects through lighting presets.
- **Offline gate:** Replay missing sessions, hotplug, unsupported modes and partial lighting support. Never report a disconnected session's request as applied.
- **Live retirement gate:** Verify display and lighting changes and restoration. Retire `asusctl`/`asusd` only after M2, M5 and remaining ASUS functions pass ownership, boot, power, resume and rollback checks without them.

## M8 — NVIDIA, Radeon and graphics switching

- Discover NVIDIA capabilities through NVML and Radeon capabilities through driver interfaces. Separate power draw, manual caps, effective ceilings and Dynamic Boost. Retain LACT for voltage/frequency (V/F) profiles until independently verified.
- Preview graphics transitions through the retained switching backend. Show blockers, pending mode and logout or reboot requirements. Never terminate applications or silently switch the MUX.
- **Offline gate:** Model sleeping or absent GPUs, rejected limits, busy sessions and cancelled transitions. Preserve untouched settings and distinguish pending from observed mode.
- **Live gate:** Verify each GPU and mode separately, including power-state impact, explicit switching and return to the original mode. Require V/F readback and recovery evidence before replacing LACT.

## M9 — Automation and quick settings

- Add opt-in prioritized rules, manual overrides, pins, pause and command-scoped workloads. Expose quick actions and explain the winning rule, expiry and blocked actions in both clients.
- **Offline gate:** Replay ties, power-source changes, resume, command exit and failure. Select one workload, resolve the applicable variant again and keep safety restrictions effective during overrides and pauses.
- **Live gate:** Check event sequences for missed or duplicate applies, unintended wakeups and restoration after an override ends.

## M10 — Benchmarks and stability evidence

- Provide exclusive benchmark sessions with safety checks, cancellation and restoration. Record workload, supply, platform profile, GPU mode, settings, duration, correctness, performance, energy domain and failures.
- **Offline gate:** Inject cancellation, crashes and changing conditions. Reject incomparable results, release exclusivity and retain recovery evidence.
- **Live gate:** Repeat matched baseline and candidate runs. Report variation, regressions and tested conditions; never generalize a passing run into a stability guarantee.

## M11 — Advanced backend retirement and adaptive tuning

- Revisit retained backends individually only for a demonstrated need. Keep adaptive tuning experimental, opt-in and bounded by validated ranges. Provide a stop action, failure quarantine and a known recovery path.
- **Offline gate:** Replay recorded scenarios with synthetic faults, stale sensors and interrupted trials. Require bounded actions, no automatic retry of quarantined settings and a working backend rollback.
- **Live gate:** Apply the retirement criteria per capability. For adaptive trials, use M10 comparisons against fixed policy and verify stop and recovery before expanding scope. Keep experiments separate from defaults.

## M12 — Central command and deployment acceptance

- **One decision-maker, not zero dependencies.** Audit each advertised capability against the [control map](../../CONTROL_MAP.md). Document the policy owner, executor, other writers, verification and rollback. Retain justified executors, not independent policy. Mark shared, unavailable or unverified domains honestly; never enable them through automation.
- **Integration gate:** Verify that the GUI and CLI use the same controller, settings and safety checks. Exercise startup, power changes, suspend/resume, shutdown, interrupted operations and rollback. No legacy workload scripts, independent restores or temporary boot masks may be required by the final NixOS deployment.
- **Live gate:** Close or explicitly exclude remaining capability gates, including M8 graphics switching, before advertising support. Verify a clean installation, exclusive ownership, independent readback and recovery to a known working generation with explicit authorization. Do not retire a backend merely to close a milestone.

M9 and M10 can progress while earlier live gates remain open. M11 retirement is per capability; M12 is the integrated acceptance gate, not permission to skip those checks.
