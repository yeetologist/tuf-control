# TUF Control

[![CI](https://github.com/yeetologist/tuf-control/actions/workflows/ci.yml/badge.svg)](https://github.com/yeetologist/tuf-control/actions/workflows/ci.yml)

Experimental native Rust/GPUI workload manager targeting the ASUS TUF A15 FA507UI with Ryzen 9 8945H on x86_64 NixOS. Not affiliated with ASUS. Other hardware is unsupported. Not a replacement for firmware thermal protection. Test changes individually and save work first: unstable settings can freeze the machine or cause data loss.

## Central controller (development branch)

Read [the control map](CONTROL_MAP.md) before deploying. This is an incremental migration, **not a complete replacement for the legacy workload manager**. The central GUI and CLI currently expose passive observations, a managed charge limit and separately opt-in platform, fan, CPU, Niri display and ASUS accessory controls. No central mode starts the legacy tuning stack, edits vendor settings, applies a workload or resets hardware on boot.

Pin the desired revision and import `inputs.tuf-control.nixosModules.default`. For a new observation-only install:

```nix
services.tuf-control = {
  enable = true;
  mode = "observe";
  users = [ "your-user" ];
};
```

Log in again for group membership. Run `tuf-control` unprivileged, or use `tufctl status --json`, `tufctl capabilities`, `tufctl battery status`. Readbacks are cached; check `age_ms`. [Snapshot age and GUI trial preview deadlines](docs/evidence/automation.md#suspend-inclusive-freshness) include time asleep. `inspect` in central modes reads the same passive snapshot, not the legacy SMU/LACT probes. Unsupported or missing values are not zero. Multiple online inputs do not prove charger wattage.

**Who controls what?** The central dashboard and `tufctl capabilities` show a [passive control map](CONTROL_MAP.md#passive-control-map). For the structured view use `tufctl capabilities --json | jq '{age_ms, control_map}'`. Backend names describe roles, not running services. Each entry separates control state from the verification method; none authorizes a write.

| `mode` | Behavior |
|---|---|
| `observe` | Default when `takeOwnership` is false. Read-only, other host services may still tune hardware. |
| `baseline` | Read-only with assertions against known competing services. Does not reset firmware or prove a stock machine. |
| `managed` | Experimental battery threshold plus optional `nativeCooling`, `managedCpu`, `niriSession` and `nativeAccessories`; requires asusd and TLP disabled and no other charge writers. One-time full charge and unconfirmed display trials have guarded rollback. |
| `recovery` | Console boot (`multi-user.target`) with `tuf_control.recovery=1`, all tuning daemons masked and only the standalone `tuf-recover` tool installed. |
| `legacy` | Existing workload stack below. Selected implicitly by `takeOwnership = true` for compatibility. |

Set `services.tuf-control.testBoots = true` to build three opt-in NixOS specialisations: `tuf-baseline`, `tuf-managed` and `tuf-recovery`. Baseline and Managed exclude asusd, TLP, LACT, GameMode, power-profiles-daemon, auto-cpufreq and the legacy TUF initialization, timer and restore services while inheriting the parent graphics setup. `tuf-recovery` boots to `multi-user.target` with `tuf_control.recovery=1`, masks all TUF and competing tuning services (including supergfxd and `nvidia-powerd`), omits `tuf-controld` and the GUI, and provides only the standalone `tuf-recover` executable (`tuf-recover inspect`, or `sudo tuf-recover safe` in the recovery boot to disable CPU boost and release custom fan curves without editing saved state or recovery markers). This option does **not** change the parent mode. Review the [evidence and procedures](docs/evidence/controller.md) before using any boot.

**UPower coordination:** On FA507UI boards, `managed`, `baseline` and `recovery` with UPower enabled remove the `CHARGE_LIMIT` udev property for system batteries after the hardware database imports it. This leaves UPower installed for telemetry and critical battery handling. No UPower preference is edited. `observe` and `legacy` do not install this rule. UPower caches capabilities: switching a running system may not be enough. Prefer a fresh isolated boot and check `tufctl battery status --json` before trusting the handoff.

The daemon queries the matching battery on the system bus, without activating UPower, on each sample and before set or restore. See `upower.state`:

| State | Meaning |
|---|---|
| `competing` | UPower advertises charge control. Even if currently off, it could be re-enabled. Owner is `shared`; native writes blocked. |
| `unavailable` | UPower is expected but not running, the bus failed, or the battery could not be matched. Owner is `unknown` unless another writer is known; native writes blocked. |
| `no_control` | UPower reports no threshold support. `saved_enabled` is a saved preference, not physical control. |
| `absent` | UPower is neither running nor D-Bus activatable and is not expected by the module. |

Only the last two states allow a managed transaction, subject to the other checks. [ASUS charge ownership](docs/evidence/controller.md#asus-charge-ownership) is checked separately: `asusd_bus_owned` must be false. A bus owner means shared control; an inconclusive check also blocks changes. A pending full-charge restore retains its unplug or timeout reason. This is a preflight check, not a lock on all other programs. Resolve ownership before retrying a blocked restore; do not delete the journal. Returning to the ordinary boot may restore UPower’s previous policy. See [evidence](docs/evidence/controller.md#upower-coordination).

**Upgrade:** Set `mode = "legacy"` explicitly if you used the old workload stack without `takeOwnership`. Remove `takeOwnership = true` before selecting a central mode. Changing generations can stop or start host services: back up settings first. Use matching clients and daemon; don't run both controllers. The central service listens at `/run/tuf-control/control.sock` (trusted group only); clients fall back to the legacy socket only when the new path is absent.

In an approved, isolated **managed** session, `tufctl battery set 80` (alias `tufctl charge 80`) changes hardware. Allowed range: 40–100%. `tufctl battery restore` requests the previous threshold only for a matching device name, boot and observed value. Readback verifies the threshold, not charging current. Lowering the threshold does not force discharge. A successful no-op preserves the previous restore point. Do not assume reboot resets a threshold.

### Conservation and one-time full charging

Saving is not applying. Select a percentage and use **Save as normal** in the battery panel, then **Apply** to change hardware. The CLI uses the same operations:

```sh
tufctl battery save 80       # store preference only
tufctl battery set 80        # change hardware now
tufctl battery full-once 120 # up to two hours on external power
tufctl battery status --json
tufctl battery cancel        # end an active override early
```

`full-once` defaults to 240 minutes (the GUI choice), range 1–1440. It requires known external power and a saved limit below 100% matching the observed threshold. It changes the threshold to 100%, not the battery’s state of charge. The controller preserves the normal preference and refuses edits during the override. Disconnecting all detected external sources, expiry or cancellation requests restoration. A controller restart does not extend the deadline. Time asleep counts, but the controller cannot act while asleep or stopped. It only reacts to observed changes; a brief disconnect between observations can be missed.

`normal_percent` is stored separately in `/var/lib/tuf-control-central/conservation.json`. No saved value is inferred from a preset, UPower or previous test. `threshold_percent` is the observed limit. `full_once.remaining_seconds` describes the current override; a non-null `full_once.end` means restoration is due, not necessarily complete. If ownership is unavailable, resolve the conflict and verify the hardware and journal. If the boot or device changed, `expired_session` requests manual review rather than replaying a stale write. A saved preference alone never changes hardware on startup.

If the normal threshold has already returned during an override, the controller confirms it twice and closes the session without another hardware write. A different unexpected threshold stops automatic recovery and records `drifted`. The controller reports unknown ownership and blocks battery changes for that device and boot even after a daemon restart. Inspect the journal and other writers; do not delete the journal or repeatedly try to apply a limit.

The controller journals the last battery transaction under `/var/lib/tuf-control-central/battery.json`, separate from legacy settings. Failed writes attempt bounded rollback; ambiguous values, invalid records and interrupted transactions block further changes. Check `tufctl battery status --json` and `journalctl -b -u tuf-controld`. If a pending transaction cannot be restored, preserve the journal and investigate independently before any further tuning. No cross-boot replay. `tuf-recover safe` in `tuf-recovery` currently verifies only CPU boost disablement and release of both custom fan curves, reporting `recovery_incomplete` (exit code 2) because Curve Optimizer, CPU limits, GPU tuning and physical fan motion are unverified. Typed workload policies, shared presets, power-source variants, dry-run/backed-up legacy v1 migration, bounded revision history and read-only execution previews are available via `tufctl policy`:

```sh
tufctl policy status
tufctl policy plan gaming ac          # preview without changing hardware
tufctl policy migrate legacy.json     # dry-run migration report
tufctl policy migrate legacy.json --apply
tufctl policy export gaming
tufctl policy preset-users cooling turbo_rust
tufctl policy history
tufctl policy restore 0
```

Saving, migrating, importing or restoring a policy revision never writes to hardware. Review permissions before saving a policy store. Only [manual platform and cooling workloads](#apply-a-platform-and-cooling-workload-once) can run as a complete workload. No automatic CPU restoration or GPU tuning through workload selection.

### Central automation preview

```sh
tufctl explain --json
tufctl automation preview select compile       # until observed supply changes
tufctl automation preview select render 30     # 30 minutes
tufctl automation preview pin gaming
tufctl automation preview pause
tufctl automation preview release
tufctl automation preview resume
```

**No workload is applied.** `explain` reads the central decision; Managed also offers shared preview controls in **Quick settings → Automation preview**. Select a workload and then its duration. `pause` holds back ordinary rules and defaults, not overrides; `release` drops the override. A controller restart clears the preview. These requests never fall back to the legacy socket. See [saved rules and limitations](docs/evidence/automation.md#central-preview).

After a change to AC or USB-C or a [system wake notification](docs/evidence/automation.md#system-wake), ordinary automatic previews [wait for a confirming sample](docs/evidence/automation.md#external-power-confirmation) at least four seconds later. The first battery sample takes effect immediately, but the [cached source can lag a plug change](docs/evidence/automation.md#temporary-observe-daemon-on-the-laptop). In `explain --json`, `source_confirmed` refers to that sample; check `age_ms` too. Refreshing the dashboard does not count as another power observation. Wake ends an **Until source change** selection even if the same adapter is present. Select again after power is confirmed. This does not undo already applied settings.

`tufctl explain` and Quick settings show [required blockers and unavailable optional actions](docs/evidence/automation.md#cached-domain-coverage) for the selected workload. These use cached observations. An empty blocker list does **not** mean a workload was applied or can be activated automatically. When recovery or an exclusive session prevents selection, `session_blocker` and the [benchmark and session details](docs/evidence/automation.md#session-conflicts-before-selection) identify the conflict. If the selected workload cannot be applied manually, look for **Manual activation blocked** (`coverage.activation_blocker` in JSON). For example, pinned and timed previews cannot be applied. [How the activation checks differ](docs/evidence/automation.md#manual-activation-explanations).

With `niriSession` enabled and saved `running` or `focused` conditions, use `tufctl explain --apps` or **Check Niri windows once**. Plain status and explanations never request window lists. The sample reports window matches, not headless processes. Clicking the button or running a terminal command can itself move focus. To test another window, use `tufctl explain --apps --stable` or **Check twice after 3 s**, switch to the target within three seconds and leave it focused. The [two-sample preview](docs/evidence/automation.md#delayed-window-check) also checks a brief local Niri event stream for changes between samples. Neither check keeps monitoring after the result.

For a continuous preview, choose **Watch Niri windows** in Quick Settings or use `tufctl explain --apps --watch` (`--json` emits one record per line). It follows configured window and focus changes while open, without recording an activity log or applying anything. Stop with Ctrl+C or **Stop window check**. A compositor disconnect, changed policy or display trial ends the [watch](docs/evidence/automation.md#opt-in-niri-window-watch); restart it explicitly.

### Apply a platform and cooling workload once

Experimental, **Managed + `nativeCooling`, conventional AC only**. This is a separate hardware action, not a side effect of selecting, saving or releasing a preview. It accepts a saved workload whose current variant sets a platform profile and factory or validated custom cooling, with CPU, GPU and display explicitly `unmanaged`. Built-in workloads request CPU changes and are intentionally ineligible. See the [Desk example and admission checks](docs/evidence/automation.md#manual-platform-and-cooling-activation).

1. In Quick settings choose the saved workload and **Until source change**, or use `tufctl automation preview select desk`. Check `tufctl explain --json` for `manual_activation` and the revision.
2. Review the profile and both fan targets. `tufctl workload activate desk 3` is a preview only; substitute the actual ID and revision. Save work before applying.
3. **Apply selection once → Confirm hardware change** or append `--apply` to that command to change hardware. Verify the receipt and `tufctl cooling status --json`. An error or lost reply is not permission to retry.

**No automatic restore.** The source change ends the selection, not the settings. Release, restart and pause do not revert the transaction. To change back, preview the previous known-good workload or the previous factory profile through the cooling controls and confirm separately. Preserve the journal and investigate if verification fails. No rule, pin, timed selection, application or command can initiate this action.

After a changed manual platform and cooling workload, `tufctl explain` may offer a [one-use restore](docs/evidence/automation.md#one-use-workload-restore). Preview with `tufctl workload restore RESTORE_ID` using the displayed ID. Review the previous profile and both fans; only explicit `--apply` or a second Quick Settings confirmation requests the write. This is not a factory reset. A wake, daemon restart, source change or drift can invalidate the offer.

### Run a command with a workload preview

```sh
tufctl run --preview-workload compile -- tufctl explain --json
```

**The program really runs, but no workload is applied.** In Managed, the CLI requests a shared preview, then launches the program as the calling user. Do not use sudo. `tufctl explain` and Quick settings show the command selection while the wrapper is connected. The example prints its own preview. Plain `run ID -- ...` is not available. See [lifetime and limitations](docs/evidence/automation.md#command-lifetime).

### Automation simulator (offline)

```sh
tufctl automation simulate docs/examples/automation.json --json
tuf-control --automation-simulate docs/examples/automation.json
```

Both clients use templates unless you append `--policy STORE.json` with a standalone v2 policy store (not a workload export). No daemon, application scan, command execution or hardware change. The GUI lets you compare sources, toggle Automatic or Paused (`P`), and copy the same JSON (`Ctrl+C`). Each change is an independent what-if, not an event history. See [scenario fields and precedence](docs/evidence/automation.md). Legacy `automation enable`, `disable` and `map` are separate and **not** simulation commands.

### Replay automation events (offline)

```sh
tufctl automation replay docs/examples/automation-replay.json --json
tuf-control --automation-replay docs/examples/automation-replay.json
```

Unlike a single simulation, [replay](docs/evidence/automation.md#offline-event-replay) follows one preview session across power changes, system wake (`"wake": true`), override deadlines, command exit or failure and safety blocks. Append `--policy STORE.json` for a local v2 store. Ctrl+C copies the GUI timeline as JSON lines in an array. No program runs and no controller, compositor or hardware is contacted by the resolver.

### Native GPU benchmark (Managed, factory power by default)

Choose a preset under **GPU BENCHMARK / NATIVE**, review the duration and confirm. CLI commands below only preview; append `--confirm-stress` to start the selected load. Save work, connect the barrel adapter, clear the vents and supervise. Cancel in the GUI or use Ctrl-C. Never use sudo.

| Purpose | Preview | Duration |
|---|---|---|
| Quick verification | `tufctl bench gpu` | 5 seconds |
| Quick + temporary Dynamic Boost | `tufctl bench gpu boost-quick` | 5 seconds |
| Standard FPS | `tufctl bench gpu standard` | 60 seconds |
| Sustained GPU load | `tufctl bench gpu stress 15` | 5, 15, 30 or 60 **minutes** |

[Filaments v1](docs/evidence/benchmarks.md#native-gpu-baseline) renders offscreen at 1280×720. Compare only matched runs of the same preset. Standard and Stress show live FPS, clocks, temperatures, draw, utilization and fan speeds. Compare the first and last five seconds for performance loss. The result counts high-load and power-limited samples; neither a single hot sample nor a completed run proves sustained load or stability. `--json` or redirected stdout produces a single final report, not progress lines.

Both Quick modes stop at GPU 76 °C or CPU Tctl 86 °C. Standard and Stress allow the GPU to reach its observed 87 °C target, stopping at GPU 88 °C or Tctl 93 °C. All modes count ordinary NVIDIA software power capping, but stop for explicit thermal slowdown, hardware slowdown, power brake, missing supervision or AC loss. See [test boundaries](docs/evidence/benchmarks.md#sustained-gpu-tests).

Install the matching GUI, CLI, worker and daemon together. Requires Managed `managedCpu`, `nativeCooling` and `nvmlProbe` with no active or unresolved Dynamic Boost trial, confirmed Dedicated routing to the active FA507UI RTX 4070 Laptop, stock 55 W enforcement, both fans spinning, thermal headroom and no competing transaction. Older deployments do not support this request. [Boosted Quick](docs/evidence/benchmarks.md#boosted-quick) additionally requires `dynamicBoostTrial` without a manual sequence restriction, Balanced, factory fans and CPU boost enabled. Only this native preset starts a temporary NVIDIA service. It requires evidence of boosted load and a verified return to 55 W before reporting FPS. After cancellation or failure, check `tufctl gpu powerd status --json` before retrying. `gpu render` is a separate FurMark trial. Neither enables everyday Dynamic Boost.

### CPU benchmark sensors (Managed, on demand)

With `managedCpu` enabled, use `tufctl bench sensors --json` or **CPU → Check benchmark sensors** for a [single observation](docs/evidence/benchmarks.md#cpu-sensor-snapshot). Reports supply, profile, boost, Tctl, fan speeds and whether the controller can read the CPU package energy meter. No CPU benchmark, SMU command or settings change. A readable meter does not establish accuracy or readiness to run.

For a [short observation window](docs/evidence/benchmarks.md#cpu-starting-conditions), use `tufctl bench window --json` or **CPU → Check CPU conditions · 1 s**. This requires conventional AC and both fans turning. It checks five samples, including temperature range and minimum fan speeds, while excluding other controller transactions. The window and supervised baseline check [all 16 CPU scaling limits](docs/evidence/benchmarks.md#cpu-scaling-bounds) throughout sampling and compare [GPU and display observations](docs/evidence/benchmarks.md#display-changes-during-cpu-measurements) at their boundaries. A detected change, [observed system wake](docs/evidence/benchmarks.md#wake-during-supervision) or incomplete window gives no result. Unconfirmed routing is not evidence of a matching graphics configuration. No settings change, load, automatic retry or permission to run a benchmark.

### Compare a saved CPU target with current limits

In Managed with `managedCpu`, use `tufctl bench candidate ID REVISION --probe --json` with a saved workload ID and its current store revision. In the CPU dashboard choose **Preview** for that workload, then **Compare CPU target · Probe SMU only**. This is separate from **Confirm CPU settings**, which writes hardware.

The [candidate check](docs/evidence/benchmarks.md#cpu-candidate-preflight) requires conventional AC, matching cooling, confirmed GPU routing and a zero-CO target. It actively reads SMU limits twice and reports `observed` separately from `requested`. Check `changed_cpu_settings` and `changed_epp_policies`: a workload comparison changes multiple settings and cannot isolate one effect. It does not start a load, apply settings, verify rollback or grant permission to run a comparison. Current CO is unknown.

### Supervised CPU baseline (Managed, explicit CPU load)

With `managedCpu` enabled, **CPU → CPU baseline… → Confirm CPU stress** or `tufctl bench baseline --confirm-stress --json` starts a [single-thread CPU baseline](docs/evidence/benchmarks.md#supervised-cpu-baseline). This runs real work, unlike `bench window`. Save work, stay on conventional AC, keep vents clear and supervise. Never use sudo. Cancel in the dashboard or interrupt the CLI with Ctrl+C. An interrupted run has no result; do not automatically retry.

The controller checks a new starting window, then authorizes 32 small batches individually. The client verifies every answer. `work_us` covers the computation and result checks; `elapsed_ms` includes supervision. [CPU package energy](docs/evidence/benchmarks.md#aggregate-cpu-package-energy) includes all activity during supervision. `package_mj: null` means unavailable, not zero. No SMU command, settings change, CO reset or restoration. This is neither a stability verdict nor a comparison file.

### Review recent CPU baselines

Use `tufctl bench history --json` or **CPU → CPU baseline history** in Managed mode with `managedCpu`. This reads the [last 16 supervision attempts](docs/evidence/benchmarks.md#cpu-baseline-history), newest first. It does not run a benchmark. Match `sequence` to your client receipt. **Rechecked** means the controller checked the environment, not that it verified the client's computation. **Stopped** or **unfinished** means no result. Investigate an interruption before starting another run; nothing is retried or restored from history.

### Compare saved CPU benchmark results (offline)

```sh
tufctl bench compare docs/examples/benchmark.json --json
tuf-control --bench-compare docs/examples/benchmark.json
```

The [synthetic example](docs/examples/benchmark.json) trades lower median time for higher CPU package energy. Both clients show the settings that changed and the variation across repeated runs. Ctrl+C in the comparison window copies the displayed lines as JSON; Escape closes it. [Input requirements and limitations](docs/evidence/benchmarks.md): unmatched conditions or any failed run invalidate the comparison. No controller, sudo, hardware access, stress test or settings change. This is separate from legacy `benchmark`.

For a session with warm-ups, try `tufctl bench compare docs/examples/benchmark-session.json --json` or open the same file with `tuf-control --bench-compare`. [Ordered reports](docs/evidence/benchmarks.md#ordered-session-reports) require a complete alternating sequence and reported restoration. The clients check the file, not the laptop. Grouped reports remain readable but cannot establish run order or restoration.

If you saved the standalone v2 policy stores for both runs, append `--policies BASELINE.json CANDIDATE.json` to either comparison command. This [cross-checks the workload IDs, revisions, CPU settings and platform](docs/evidence/benchmarks.md#saved-policy-cross-check) and rejects differences in the two policies’ cooling, GPU or display targets. Without both files, the report is labelled unchecked. A match does not prove the settings were applied or restored.

An [active or interrupted privileged legacy benchmark](docs/evidence/benchmarks.md#interrupted-legacy-benchmark) blocks Managed tuning and command previews even after the process exits. Check `tufctl explain` in Managed. In legacy mode, `tufctl status --json` reports `benchmark_blocker`; automatic profile restore, manual apply and `recover restore` are blocked too. Safe mode does not clear benchmark state. Preserve the recovery marker. Do not delete it or assume a reboot restored the previous settings.

### Manual platform and cooling (experimental)

`services.tuf-control.nativeCooling = true;` opts **managed** deployments into manual control of the ACPI platform profile and both ASUS fan curves. Off by default, including in test specialisations. Disable competing tuners (including tuned and GameMode) and inspect running services before use. The module masks known conflicting units; this is not a lock against other privileged writers. Native cooling, CPU tuning and accessory writes also [check for active and queued services](docs/evidence/cooling.md#runtime-writer-admission). If a legacy unit is still active or ownership cannot be checked, inspect the deployment instead of retrying the write. A fresh isolated boot is preferable. Do not run the legacy stack alongside it.

```sh
tufctl cooling status --json
tufctl cooling factory quiet             # preview a profile and firmware cooling
tufctl cooling workload gaming           # preview only this workload’s platform and cooling
tufctl cooling custom balanced pair.json # preview independent CPU/GPU curves
```

Append `--apply` to one of the three previews to **change hardware**. Each invocation resolves a fresh request; compare the current preview first. `tufctl cooling factory --apply` keeps the current profile, releases both custom curves and restores their original inactive point tables. It does not reset firmware, restore a previous profile or discover factory defaults. Check both flags, all points and RPM separately. Driver readback alone cannot prove cooling performance. `tufctl cooling status` reports RPM separately from raw PWM (0–255); missing telemetry is not zero.

`pair.json` has `cpu` and `gpu`, each with `temp_c` and `duty_percent` arrays of eight integers. Temperatures must strictly increase within 20–90 °C. Duty must be nondecreasing, 1–100%, at least 50% at each point from 75 °C and 100% at the last point. Do not assume presets are tested for your workload. In the GUI, choose Factory, Custom or a workload preview. Editing a point creates an unsaved independent draft. **Confirm & apply** only changes the platform and cooling. No profile or curve is reapplied at startup, power change or resume.

**Older M5 deployments:** A service restart can change the private sysfs mount number without changing the controller. If status explicitly offers `factory_review`, first check isolation and compare both disabled fan tables and the platform profile with your independent backup. `tufctl cooling revalidate` previews this limited same-boot review. `--apply` or confirmation in the GUI records the reviewed identity without writing hardware. This is not a general drift reset and cannot clear interrupted transactions.

If a transaction fails, inspect `tufctl cooling status` and `journalctl -b -u tuf-controld`. The daemon attempts bounded rollback, then factory release if possible. `factory_fallback`, `incomplete`, interruption and drift require manual investigation. Preserve `/var/lib/tuf-control-central/cooling.json`; do not delete it or retry writes against another owner. If cooling is uncertain, stop heavy work and use the separate recovery boot. See [M5 evidence and limitations](docs/evidence/cooling.md).

### Manual CPU control (experimental, limited AC verification)

`services.tuf-control.managedCpu = true;` is off by default. It requires Managed, `nativeCooling = true;`, `powerManagement.cpuFreqGovernor = null;` and exclusive control. The module adds `ryzen_smu` and configures RyzenAdj. This path is for the FA507UI on conventional AC with matching platform and cooling, both fans rotating, and 16 active AMD P-State policies already using `powersave` and static EPP. A read-only plan does not establish that the SMU will accept a setting. Zero-CO application, planned reduction and explicit same-boot restore were verified on AC. Recovery after an actual fault remains unverified on hardware.

```sh
tufctl cpu status --json          # passive, including frequency policies and journal
tufctl cpu workload balanced      # preview CPU only, using the saved workload
tufctl cpu restore                # preview eligible same-boot snapshot, not factory defaults
tufctl cpu reduce                 # preview boost off and CO zero; drops restore eligibility
tufctl cpu reduce --keep-snapshot # planned reduction only; retain a guarded manual restore
```

`tufctl cpu probe` is an **active SMU operation**, not part of status or the previews. It reads limits and can record drift. Append `--apply` to a workload, restore or reduce command to **change hardware**. Each invocation builds a fresh request. The GUI uses the same requests and confirmations. Application coordinates boost, per-policy EPP, STAPM, slow/fast PPT and Tctl, requesting CO zero first. Negative Curve Optimizer additionally requires manual policy permission and `--confirm-co` or separate GUI confirmation. **Acknowledgement is not voltage readback or evidence of stability.**

Restore can raise limits. [A second limit check after EPP staging](docs/evidence/cpu.md#limit-drift-during-staging) guards against overwriting a changed limit on apply or restore. Restore requires the original boot, AC, matching cooling, current policies and limit readback, and never restores a negative CO offset. Restore before changing cooling or disconnecting AC. Interruption or drift can block replay. Both reduction modes lock negative CO and leave limits and EPP unchanged by design. **Neither is a full restore.**

- `cpu reduce --apply` is the ordinary recovery action. On success it releases the cooling interlock and drops the restore option. It does not depend on a matching power source or working cooling telemetry.
- `cpu reduce --keep-snapshot --apply` is for a planned reduction from a verified, unchanged zero-CO session on AC. It checks limits and policies before and after, and keeps conflicting CPU and cooling changes blocked. Inspect `cpu restore` again before separately requesting `cpu restore --apply`. The negative CO lock persists after restoration. If the snapshot is no longer eligible, do not force a restore.

Preserve `/var/lib/tuf-control-central/cpu.json`; stop demanding work and inspect recovery status rather than retrying. See [M6 evidence, limitations and recovery](docs/evidence/cpu.md) before use.

### Niri display and ASUS accessories (experimental)

Both options default to off. In Managed mode, `services.tuf-control.niriSession` adds `tuf-session` under the graphical user, not root. `tufctl display status` lists exact modes. Preview with `tufctl display refresh 60`, `tufctl display vrr on` or `tufctl display workload ID`. Append `--apply` to start a 15-second internal-panel trial; use `tufctl display keep ID` or `tufctl display revert ID` with its trial ID. This does not apply other workload settings. A timeout is **not** proof that nothing changed: check `tufctl display status` and `niri msg -j outputs` before any further action. VRR changes replace on-demand behavior. If a [benchmark blocks display policy](docs/evidence/display.md#benchmark-admission), status remains available. New trials and Keep are blocked; Revert and timeout recovery still check the desktop. See [display evidence](docs/evidence/display.md).

`services.tuf-control.nativeAccessories` also requires `nativeCooling = true` and isolated writers. In GPUI, select a setting under **Keyboard & panel**, review the preview and apply it explicitly. CLI examples below only read or preview; append `--apply` to a change to write it. Always use a matching client and daemon: earlier experimental accessory clients wrote immediately.

```sh
tufctl accessories status
tufctl accessories brightness 1
tufctl accessories brightness restore
tufctl accessories overdrive off
tufctl accessories overdrive restore
tufctl accessories rgb static '#70E4BE'
tufctl accessories rgb breathe '#70E4BE' slow
tufctl accessories rgb pulse '#70E4BE' medium
tufctl accessories rgb rainbow-cycle fast
tufctl accessories rgb rainbow-wave medium
tufctl accessories rgb preset desk
```

Brightness is the **keyboard** level (0–3), not screen brightness. A restore is available only for a matching last numeric change on the same boot and device. The saved policy's optional `presets.lighting` map accepts entries like `"desk": {"effect":"static","rgb":[112,228,190]}`. Use the full current policy with `tufctl policy save FILE` to store a preset without applying it. RGB commands are temporary, have no color readback and cannot restore an unknown previous effect. No power-state commands or automatic lighting writes. See [accessory evidence](docs/evidence/accessories.md).

### Graphics diagnostics (experimental, limited AC verification)

In central modes, **Graphics → Read status** or `tufctl gpu status --json` requests PCI runtime state, active Radeon sensors, service and available LACT profile metadata, and supergfxd transition previews. It does not initialize NVML, change GPU modes, start a tuning backend or apply a profile. Reported mode is not proof of display routing. The regular dashboard poll never requests a graphics sample.

The standalone `tuf-recover inspect` reports [FA507UI PCI branch membership](docs/evidence/graphics.md#fa507ui-branch-readback) separately from [dGPU return evidence](docs/evidence/graphics.md#dgpu-return-evidence) without starting a backend. `amd_console` distinguishes [PCI absence from the firmware disable flag](docs/evidence/graphics.md#amd-console-checkpoints) on an isolated AMD display boot. `nvidia_audio_runtime_link` reports the [kernel power dependency](docs/evidence/graphics.md#nvidia-audio-runtime-power-link), not whether the GPU is off. `hybrid_bindings_observed` requires the AMD panel and both expected NVIDIA drivers. It does not mean the GPU was power-cycled, the external monitor is working or it is safe to switch.

[NVIDIA audio](docs/evidence/graphics.md#nvidia-audio-during-recovery) is listed separately from PCI display adapters in both clients and `tuf-recover inspect`. A missing display adapter does not prove its audio function is gone. Standalone inspection also reports [visible NVIDIA audio clients](docs/evidence/graphics.md#visible-nvidia-audio-clients). A suspended device may still be open. [Playback and capture endpoints](docs/evidence/graphics.md#nvidia-audio-endpoint-readback) are separate from the PCI driver binding and do not prove that audio works. Neither PCI absence nor a suspended driver proves the GPU is powered off.

If a live return failed and `dgpu_recovery.state` is [`flag_clear_pair_absent`](docs/evidence/graphics.md#clear-disable-flag-with-no-nvidia-pair), both firmware views are clear but neither NVIDIA function is present. Preserve the journal. Do not retry enable or rescan. A supervised SAFE reboot restored the pair in the recorded trial; verify the boot path and obtain explicit approval first.

[ASUS graphics readback](docs/evidence/graphics.md#asus-mux-and-dgpu-readback) shows the MUX and dGPU-disable settings separately from supergfxd. Optimus alone does not distinguish Hybrid from Integrated. Missing or conflicting readings block action predictions, NVIDIA inspection, LACT clock reads and Dynamic Boost trials. A firmware setting is not proof of display routing.

[Switch tracking and panel evidence](docs/evidence/graphics.md#pending-transitions-and-panel-evidence): repeat **Read status** to compare the last pending target observed by this controller with current supergfxd reports. `last_transition` is in memory only. If supergfxd reports an [action without a known target](docs/evidence/graphics.md#actions-without-a-pending-target), it shows `action_pending` with `target: null`. A cleared request is not proof of cancellation or rollback. Do not resend it or request the opposite mode to cancel. `devices[].edp` and [`devices[].external`](docs/evidence/graphics.md#external-display-evidence-after-a-switch-or-reboot) show cached internal, DisplayPort and HDMI-A connector and encoder state per active adapter. A sleeping GPU has unavailable evidence, not a confirmed disconnect. No central mode or cancellation writes.

**[Compare two saved graphics snapshots](docs/evidence/graphics.md#offline-graphics-comparison)** without contacting the controller. Use two private files from `tufctl gpu status --json`, not a V/F draft. The first is the original observation; the second is the later observation.

```text
tufctl gpu compare before.json after.json
tuf-control --gpu-compare before.json after.json
```

The CLI and GUI compare idle mode, PCI identities, runtime power states, cached display connectors and service states separately. For example, a matching NVIDIA adapter can go from `active` to `suspended` while its connector comparison is `incomplete`. A missing adapter is not evidence of suspension. Even five `same` results do not prove restoration. No `--apply` option.

[Switch previews](docs/evidence/graphics.md#switch-ownership-checks) flag potential conflicts with ASUS shutdown settings, LACT reapplication, NVIDIA power services and pending systemd jobs. An [unexpected supergfxd dGPU vendor](docs/evidence/graphics.md#discrete-gpu-vendor-conflict) also blocks mode changes. On the FA507UI, the backend can report AMD as the discrete GPU while the RTX 4070 Laptop drives both displays. A clear preview is not permission to switch or proof of a safe return route.

An [Integrated preview](docs/evidence/graphics.md#integrated-and-nvidia-external-displays) flags an enabled external display on NVIDIA that may lose its signal. Hybrid → Integrated also requires [one connected, enabled internal panel on active AMD graphics](docs/evidence/graphics.md#hybrid-panel-before-integrated). This does not clear the external display or driver-removal blockers. Missing connector data does not mean switching is safe.

Even with zero graphical sessions, an [Integrated → Hybrid failure](docs/evidence/graphics.md#hybrid-switch-fallback) can make supergfxd attempt the reverse switch and forcibly terminate GPU clients. The preview flags this as a blocker. TUF Control does not request the switch.

[Configured dGPU hotplug](docs/evidence/graphics.md#configured-dgpu-hotplug-policy) is supergfxd’s policy, not the GPU’s power state. Previews distinguish PCI slot power (`Std`), ASUS firmware (`Asus`) and no hotplug step (`None`). `None` does not rule out driver changes or PCI removal.

When [reported and configured modes disagree](docs/evidence/graphics.md#conflicting-mode-previews), preview actions are **Unavailable**, not `Nothing`. The backend’s current pending action is still shown separately.

In the opt-in FA507UI switching console, an [acknowledged MUX write](docs/evidence/graphics.md#deferred-mux-readback) requires reboot and independent review. Both firmware views may still show the original mode. Even immediate target readback does not verify display routing. Do not repeat the request or remove the attempt journal.

A [MUX preview marked Reboot](docs/evidence/graphics.md#mux-actions-before-reboot) does not mean switching waits for reboot or logout. On an external request, supergfxd can change the MUX immediately and may start `nvidia-powerd` when entering dedicated mode. [After leaving dedicated mode](docs/evidence/graphics.md#startup-after-leaving-dedicated-graphics), Hybrid startup can restart the NVIDIA power service; Integrated startup can terminate GPU clients and remove PCI devices. Reading the preview performs none of these actions.

**[NVIDIA voltage/frequency inspection](docs/evidence/graphics.md#lact-nvidia-curve-inspection)** is separate from `gpu probe`. In a Managed deployment with `services.tuf-control.lactCurve = true`, native cooling off and LACT 0.10.1 already running, use **Graphics → Read status → Read LACT V/F** or `tufctl gpu curve --json`. This explicit read can affect GPU power. The plot and table compare LACT's reported curve with the current profile's point settings; base values do not prove stock operation. [Pending graphics service jobs](docs/evidence/graphics.md#queued-graphics-service-jobs) block both curve inspection and recovery audits, even when the service still says inactive. No live edits or resets. The option neither starts LACT nor removes isolation masks. Do not start LACT just to populate the view: it can reapply tuning.

`services.tuf-control.nvmlProbe` defaults off. In Managed mode it enables an isolated one-shot helper for **Probe NVIDIA** / `tufctl gpu probe --json` on a supported, already active GPU. This explicit request can affect runtime power. Draw, driver limit, enforced ceiling, default and reported range are separate readings. The [clock limits row](docs/evidence/graphics.md#clock-event-reporting-in-both-clients) distinguishes a hardware or thermal slowdown from a failed query or unknown event mask. Running `nvidia-powerd` does not prove Dynamic Boost allocation. No central GPU writes or automatic wake requests. See [M8 evidence and limitations](docs/evidence/graphics.md).

### Private LACT recovery audit (disabled)

`services.tuf-control.privateLactAudit` is a separate, default-off deployment option. It requires explicitly enabled LACT 0.10.1, `lactCurve`, `nvmlProbe`, no native cooling and no stock Dynamic Boost service. It creates a private LACT socket and allows `tufctl gpu audit --json` to compare selected LACT settings with direct NVML observations. The [private audit](docs/evidence/graphics.md#binding-an-inspection-to-the-observed-state) requires the packaged LACT unit and its generated NixOS override; extra drop-ins or a pending reload make it unavailable. [Offset warnings](docs/evidence/graphics.md#p-state-offset-range-warnings) flag configured or reported offsets outside each source’s range even when readings agree. The audit may affect dGPU runtime power. It is evidence only: no writes, resets, confirmations or restoration claim. It remains unverified on the physical machine and should not be enabled merely to inspect a curve.

### Offline NVIDIA curve drafts

Try the [synthetic example](docs/examples/synthetic-vf.json) from this checkout without a running controller or LACT:

```sh
nix run .#tuf-control -- --vf-draft docs/examples/synthetic-vf.json
```

Or choose **Edit offline copy** after an explicit curve read. The editor opens in a separate window. Click a blue draft point or table row to set the anchor; Shift-click a second point to extend the selection. Use **All** for a whole-curve shift. Adjust by 1 or 15 MHz, flatten to the anchor, or restore selected points to the reported snapshot. Ctrl+Z undoes, Ctrl+Shift+Z redoes. Escape [cancels a close warning](docs/evidence/graphics.md#cancelling-an-editor-close) without losing your selection. Otherwise it collapses the selection to the cursor. **Copy JSON** exports the draft to the clipboard; paste it into a file before closing. Open it later with `tuf-control --vf-draft FILE`.

To import **V/F offsets from a saved LACT YAML file** into a separate offline draft, pair it with an existing `gpu curve --json` or `gpu audit --json` capture from this laptop. Do not start LACT, run the editor as root or change permissions to obtain inputs. Use distinct, private files:

```sh
tuf-control --vf-import-lact capture.json config.yaml
tufctl gpu import-lact capture.json config.yaml > imported.json
tufctl gpu review imported.json --json
```

The [YAML importer](docs/evidence/graphics.md#offline-lact-yaml-import) selects `current_profile` or the default GPU entry, not an automatically predicted profile. It imports only NVIDIA V/F point offsets as one undoable edit, preserving the capture's reported and configured columns. A standalone YAML file has no measured clock baseline. No memory overclock, PowerMizer, hook, automatic switching rule or power cap is imported or applied.

**Use LACT offsets** (L) copies the captured configured V/F offsets into the selected draft range in one undoable edit. This is not Restore: Restore returns to the reported points. A configured point with missing or mismatched voltage, no reported point, unsupported index or invalid arithmetic rejects the selection. Unconfigured points retain existing edits. Review the result before saving. This button uses the captured settings, not the separate YAML file.

The CLI accepts an existing `gpu curve --json` file or a draft. Use a [regular file of at most 256 KiB](docs/evidence/graphics.md#draft-file-identity-and-size), not a symlink or pipe. Both clients [reject duplicate JSON keys](docs/evidence/graphics.md#ambiguous-json-and-invalid-audit-settings) rather than choosing one of the values. The CLI prints a new draft to stdout. Use distinct output files; shell redirection to the input file would truncate it.

```sh
tufctl gpu draft docs/examples/synthetic-vf.json 4 12 shift 15 > shifted.json
tufctl gpu draft shifted.json 4 12 configured > configured.json
tufctl gpu draft shifted.json 4 12 flatten 4 > flat.json
tufctl gpu review flat.json --json
tufctl gpu draft flat.json 4 12 restore > restored.json
```

**[Review](docs/evidence/graphics.md#offline-lact-review)** (V, Ctrl+↑/↓ to scroll) or `tufctl gpu review FILE` checks the captured configuration separately from the edits. It flags missing points, voltage and offset mismatches, graphics P0 range violations and values LACT would clamp. A sample without captured limits, including the older synthetic example, shows **unknown**, not a guessed range. The report cannot verify exclusive control or rollback. LACT may reset unrelated settings even for a curve-only change, and its confirmation is shared across clients.

These [offline edits](docs/evidence/graphics.md#offline-vf-draft-editor) never change hardware or saved profiles. They are not driver settings, stability results or rollback files. No `--apply` option.

### Dynamic Boost trial (experimental, limited AC verification)

[One supervised idle AC trial](docs/evidence/graphics.md#physical-managed-dynamic-boost-trial--2026-12-20) verified 55 → 80 → 55 W enforced ceiling, automatic expiry and return to the previous deployment. A [single-sequence GUI trial](docs/evidence/graphics.md#physical-manual-gui-revert--2026-12-20) verified **Revert now** before expiry and a 55 → 83.465 → 55 W ceiling. These are enforced ceilings, not measured power draw or gaming results.

`services.tuf-control.dynamicBoostTrial` defaults off. It requires Managed mode, `nativeCooling` and `nvmlProbe`, with `hardware.nvidia.dynamicBoost.enable` **off**. `managedCpu` can be enabled in the same boot. CPU tuning and Dynamic Boost are [mutually exclusive sessions](docs/evidence/graphics.md#managed-cpu-and-trial-coexistence), not simultaneous power writers. Enabling the trial does not raise the daily power limit: it masks the normal NVIDIA service so supergfxd cannot start it. Do not activate it over a running or enabled service without a reviewed handoff and recovery plan. The controller never enables or disables the stock unit at runtime. [Rollback rehearsal](docs/evidence/graphics.md#managed-deployment-handoff-rehearsal--2026-12-20) showed that returning to a previous generation can start a previously stopped service. Conversely, [a previously running service](docs/evidence/graphics.md#initially-active-stock-powerd--vm-return-check) left stopped is not a complete return. Check runtime state separately from enablement.

```text
tufctl gpu powerd status --json
tufctl gpu powerd trial                     # preview, no NVML
tufctl gpu powerd workload balanced         # only if explicitly opted in
tufctl gpu powerd trial --apply             # supervised, temporary service only
tufctl gpu powerd revert TRIAL_ID
```

For a **single supervised service trial**, restrict only the temporary Managed child with `services.tuf-control.dynamicBoostManualSequence` set to the exact next powerd journal sequence (1 for a confirmed empty history, otherwise the last verified restored sequence plus one). The default `null` leaves ordinary trial behavior unchanged. With the restriction set, workloads, rendering and subsequent starts are blocked; status and a matching **Revert now** remain available. Check `manual_only`, the journal and any `start_blocker` in `tufctl gpu powerd status --json`. [Scope and limitations](docs/evidence/graphics.md#supervised-manual-sequence). Do not delete or rewind the journal to rearm a trial.

In GPUI use **Dynamic Boost → Preview trial → Confirm 15 s trial** and **Revert now**. Confirmation probes NVML, may raise GPU power, and starts a time-limited instance of NVIDIA's daemon only after checking the baseline. No benchmark, manual cap, CPU policy, MUX or LACT operation. A matching [Revert now request](docs/evidence/graphics.md#revert-priority-during-a-dashboard-refresh) takes priority over a passive dashboard refresh. The trial ends automatically; check `journal.stage` and `restoration_verified`, not just the countdown. If a reply is lost, inspect status instead of resending.

A [pending systemd job](docs/evidence/graphics.md#queued-writers-during-dynamic-boost-trials) on a tracked service can block a trial or end it early, even when that service still shows `inactive`. The controller does not cancel the other job. Recheck ownership before starting a new trial.

A workload can set `dynamic_boost_trial: true` in its base or AC variant. An omitted variant inherits; `false` opts out. `workload ID --apply` runs only the trial, not the rest of the workload. Built-ins, migration and automatic execution never start it. See [trial guards and recovery](docs/evidence/graphics.md#managed-dynamic-boost-trial).

**After reboot:** rediscover the actual running controller, socket, boot masks and service state. A legacy socket or shutdown hook is a competing owner, even if automatic restore is disabled. Do not activate Managed while a legacy request, interruption or undervolt marker remains unresolved. [Legacy handoff rehearsal](docs/evidence/graphics.md#legacy-boot-and-render-handoff) explains the additional checks and rollback limits.

### Supervised Dynamic Boost session

`services.tuf-control.dynamicBoostSession = true;` additionally requires `managedCpu`, `dynamicBoostTrial` and no `dynamicBoostManualSequence`. Default off. This exposes a manual **Preview 1 h session** action alongside the unchanged 15-second trial. The [session](docs/evidence/graphics.md#supervised-dynamic-boost-session) is for an external application, not a benchmark or an automatic power profile. Start at idle on confirmed barrel AC, Dedicated, Balanced, CPU boost enabled and factory cooling. No CPU tuning session may be active.

```text
tufctl gpu powerd session                  # preview only
tufctl gpu powerd session --apply          # starts NVIDIA's service for up to one hour
tufctl gpu powerd status --json            # inspect session, id and sampled ceiling
tufctl gpu powerd revert SESSION_ID        # stop early and verify restoration
```

The session continues if the client closes. Stop it with **Revert now** or the matching ID. It can end early on AC loss, sleep, failed telemetry, a changed context, a safety stop or controller interruption. Reconnection, wake and restart do not reapply it. Verify `restoration_verified` before another transaction. This is not a permanent change to the 55 W default or a guarantee of any particular allocation. Native benchmarks require the session to end first; boosted Quick owns its own shorter transaction.

### Supervised GPU verification (experimental, completion unverified)

**[Integrated load test](docs/evidence/graphics.md#integrated-load-and-telemetry-abort--2026-12-20):** the GPU reached 100% busy at a variable 90.075–95 W ceiling. A telemetry safety check aborted the run. The 55 W baseline and original deployment were independently verified, but there is no valid FPS report. The client now rechecks a matching cleanup in progress and distinguishes unavailable clock-event readings from reported slowdown. Do not retry automatically.

**[First integrated physical attempt](docs/evidence/graphics.md#physical-renderer-failure-and-recovery--2026-12-20): FurMark exited 139 before verified load.** TUF Control rejected the run, restored the 55 W ceiling and returned to the original deployment under supervision. No valid FPS result. Do not repeat as a routine test; the renderer crash is unresolved. [Software-only checks](docs/evidence/graphics.md#isolated-renderer-startup-checks--2026-12-20) found a separate startup failure on X servers without resources. After confirmation, the launcher checks for a readable, nonempty X11 `RESOURCE_MANAGER` string before requesting Dynamic Boost. It never modifies the display. A failure hint names a logged milestone, not the cause. A separate [two-frame stock-power diagnostic](docs/evidence/graphics.md#physical-two-frame-diagnostic--2026-12-20) passed with both displays connected. It did not test the five-second Dynamic Boost workload.

`services.tuf-control.renderTrial` defaults off. It requires the isolated Managed Dynamic Boost deployment above and [FurMark](https://www.geeks3d.com/furmark/) 2.10.2 from Nixpkgs (separate proprietary freeware; not bundled with the app). This is a **GPU stress test**. Use the normal desktop account, never sudo. Requires a local XWayland socket and NVIDIA Vulkan. Save work, use the original AC adapter, keep vents clear and supervise the screen. Do not activate over another owner or rely on a previous trial's baseline.

```text
tufctl gpu render --json                            # preview only, no NVML or benchmark
tufctl gpu render --apply --confirm-stress --json   # one 5 s windowed Vulkan render + temporary Dynamic Boost
tufctl gpu powerd status --json                     # inspect stage and restoration
```

GPUI: **GPU verification → Preview supervised render → Confirm GPU stress + Dynamic Boost**. Use **Cancel render and restore** or Ctrl-C in the terminal. A separate client can request `tufctl gpu powerd revert TRIAL_ID`. After interruption, inspect the journal and wait for verified restoration before any further change. Never replay an uncertain start. The [supervised render protocol](docs/evidence/graphics.md#supervised-render-verification) requires both a credible renderer report and measured load; it does not check pixels, stability or efficiency. The legacy `benchmark` command is unchanged.

## Legacy installation

Add `inputs.tuf-control.url = "github:yeetologist/tuf-control";` and `inputs.tuf-control.inputs.nixpkgs.follows = "nixpkgs";` to your flake, pass inputs to your module and pin `flake.lock`.

```nix
{ inputs, ... }: {
  imports = [ inputs.tuf-control.nixosModules.default ];
  services.power-profiles-daemon.enable = false;
  services.tuf-control = {
    enable = true;
    users = [ "your-user" ]; # trusted users only
    mode = "legacy";
    takeOwnership = true;
  };
}
```

Back up `/etc/asusd`, `/etc/lact` and `/var/lib/tuf-control` first. Ownership disables ASUS automatic platform changes and linked EPP in an existing asusd.ron on startup. Start with ASUS power tuning and LACT automatic switching disabled. A reboot or service restart may be needed for asusd to pick up changes. Do not run multiple power managers. The module installs RyzenAdj, ryzen_smu, asusd, supergfxd, LACT, the CLI and GUI. GPU drivers, desktop and Niri are host responsibilities. Group membership takes effect at login. Trusted group members can change system-wide hardware settings, including negative CO. Never run the GUI as root.

## Legacy workloads

**GPU mode changes:** the legacy CLI and GUI now refuse a mode request unless `supergfxctl --vendor` reports `Nvidia`. This [vendor check](docs/evidence/graphics.md#legacy-vendor-refusal) is not a switch preview or a safe-return guarantee. Older deployments lack this protection. Do not issue a mode request to test it. The separate [FA507UI backend experiment](docs/evidence/graphics.md#fa507ui-backend-identity-experiment) is not enabled by the module. Only the separate `.#supergfx-identify-fa507ui` helper-only package is intended for live read-only checks; it contains no daemon, CLI or service files.

**Upgrade note:** [Legacy restore ordering with LACT](docs/evidence/controller.md#legacy-restore-ordering-with-lact--2026-12-20) now lets a previously skipped boot or power-event restore run after the multi-user target and LACT. Review saved automation and active requests before deployment. An inactive or failed timer is not a safety lock.

Run `tuf-control` or `tufctl --help`. Silent, Balanced, Compile, Gaming, Render and AI are **starting points**, not verified stable tuning. Preview a slot, adjust the draft, then save or apply. Simple power changes all three limits. Advanced exposes STAPM, slow PPT and fast PPT individually. Factory fans disable custom curves for that mode. Shared fan presets affect all referencing workloads on next apply. A GPU setting of null means leave LACT alone, not stock. Create and verify named GPU profiles in LACT; refresh Monitor to discover names. Display changes require a Niri desktop client. GPU mode changes may require logout or reboot.

```sh
tufctl status --json
tufctl inspect
tufctl profile duplicate gaming gaming-cpu
tufctl profile show gaming-cpu > draft.json
# Edit cpu: [STAPM W, slow W, fast W, Tctl Celsius, CO steps, boost 0/1]
tufctl profile put gaming-cpu draft.json
tufctl export > backup.json
```

`profile apply ID` changes hardware. `automation map silent balanced balanced` maps battery, online UCSI and other AC; `automation enable` opts in for future events. UCSI does not measure charger wattage. Same-source resumes reuse the active request; a new source drops the manual selection. Settings are stored atomically in `/var/lib/tuf-control/config.json`. Export before upgrading; imports never enable automation or undervolting. `status` reports requests, `inspect` reports separate hardware readbacks. CO acknowledgement **cannot** verify voltage. CO is locked by default and automatic negative offsets require separate opt-in. No automatic MUX changes. `benchmark` delegates to a separately installed host `tuf-bench` and requires sudo.

## Legacy recovery

The daemon writes the CPU limits once and checks them up to four times, waiting 400, 200, 400 and 600 ms before successive reads. It aborts on a power source or platform change, unexpected boost, or a read error. A second verification after setting boost must pass before a negative CO request. The Monitor values are snapshots, not a continuous guarantee.

A successful fallback leaves boost off, requests CO 0 and pauses automatic restore until a successful manual apply or recovery. Review the failure in the GUI or `tufctl status --json` before retrying. A failed fallback or interruption still requires recovery. Older daemons only stored a generic interruption marker; use the journal for the original failure.

`tufctl recover safe` disables profile automation, requests CO 0 and boost off, and disables custom fans for the current mode. `tufctl recover restore` also attempts to restore the first CPU snapshot of this boot on the original supply. Neither resets all firmware settings or undoes LACT settings. Rollback is best effort. Interrupted transactions block automatic reapplication. After an unclean shutdown with a pending undervolt marker, negative CO is locked. For emergency boot mask `tuf-restore.service` via `systemd.mask=tuf-restore.service`; mask `lactd.service` separately if necessary. Use the previous NixOS generation if needed. Inspect `journalctl -b -u 'tuf-controld@*' -u tuf-restore`.

## Development

Run `nix build --no-link .#test-controller .#test-supergfx .#test-supergfx-return .#test-legacy-order .#test-upower .#test-recovery .#test-pci-return .#test-guarded-pci .#test-hda-return .#test-audio-isolation .#test-cooling .#test-cpu .#test-session .#test-accessories .#test-graphics .#test-powerd .#test-powerd-replacement .#test-powerd-handoff .#test-gui-handoff .#test-partial-boot .#test-render .#test-render-handoff` for the isolated NixOS VM tests (KVM required). `nix develop`, then `cargo test --locked --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `nix flake check`. Tests use no hardware writes. The GUI launcher prefers Radeon Vulkan on Wayland; `TUF_RENDERER=software` selects lavapipe when available. Release archives are dynamic Linux binaries, not standalone installers. MIT for original code; dependencies retain their own licenses. The compatibility crate re-exports modern xattr for GPUI.
