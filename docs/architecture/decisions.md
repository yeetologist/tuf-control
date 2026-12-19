# Accepted design register

These are design commitments, not claims about the current build. IDs trace the 16 design rounds. The [roadmap](roadmap.md) sequences delivery; [CONTROL_MAP.md](../../CONTROL_MAP.md) records evidence. Examples and candidate values are not validated tuning.

## Ownership and ambition

### Q1 · Single authority

Should TUF Control be the only software allowed to make performance, power, cooling and battery policy decisions?

That means no independent profile switching, power management or tuning decisions from ASUS, LACT, NVIDIA utilities or desktop environments within the domains we manage.

**Decision:** TUF Control decides what should happen. Everything underneath executes those decisions. Firmware safety mechanisms remain authoritative.

### Q2 · Replace or orchestrate

Should we aim to eventually eliminate unnecessary third-party management daemons, rather than permanently wrapping them?

There are three possible architectures:

| Approach | Description |
|---|---|
| A. Unified frontend | One interface controlling existing applications |
| B. Central policy engine | TUF owns all settings and decisions, retaining useful hardware backends |
| C. Native hardware controller | TUF implements hardware access itself wherever practical |

**Decision:** Start with central policy and move progressively to native backends. Replace dependencies when native access is reliable and maintainable. Don't reinvent drivers or hardware protocols merely to reduce the dependency count.

### Q3 · Scope

Should TUF Control eventually own the entire laptop hardware-management experience, not just performance tuning?

I'm proposing these domains:

- CPU power, temperature, boost, undervolt and scheduling preferences
- GPU power, clocks, voltage tuning and Dynamic Boost
- GPU switching and MUX
- CPU and GPU cooling
- Battery charging and battery conservation
- Platform and firmware-exposed settings
- Display refresh rate and power behavior
- Keyboard backlighting and ASUS-specific hardware features
- Workload detection and automation
- Monitoring, diagnostics, benchmarking and stability testing

**Decision:** Make this the laptop's hardware control center, while keeping unrelated desktop preferences outside its scope.

### Q4 · Configuration ownership

Should users be able to configure everything from TUF Control without ever opening another hardware-management application or editing its configuration files?

For example, instead of a Gaming workload referencing a LACT profile named `gaming`, the workload would contain the actual GPU tuning settings.

**Decision:** A TUF Control configuration export should eventually contain everything needed to reproduce your tuning on the same hardware. No hidden dependency on manually created external profiles.

### Q5 · Continuous control

Should TUF Control become a persistent background controller rather than primarily applying settings and exiting?

Currently, the daemon is socket-activated and applies settings in transactions. Hardware or other services can subsequently change those settings.

A persistent controller could detect:

- Power-source changes
- Sleep and resume
- Hardware settings drifting from requested values
- Other software overriding settings
- Thermal and power conditions
- Application and workload changes

**Decision:** Maintain a continuous understanding of requested versus actual hardware state. Correct unexpected changes where safe, and report conflicts rather than blindly fighting another controller.

### Q6 · Hardware specificity

Should we continue optimizing exclusively for your FA507UI and its actual hardware, rather than designing a generic Linux laptop manager?

**Decision:** Build the best possible controller for this machine first. Keep internal boundaries clean enough to support other hardware later, but don't compromise functionality for hypothetical compatibility.

### Q7 · NixOS ownership

Should enabling TUF Control through NixOS eventually be sufficient to configure the entire management stack, including dependencies, service conflicts, permissions and hardware interfaces?

Ideally, your host configuration would become something like:

```nix
services.tuf-control = {
  enable = true;
  users = [ "user" ];
};
```

No separate manual ASUS configuration. No LACT setup. No scattered power-management scripts. No guessing which services must be disabled.

**Decision:** NixOS owns deployment and system integration. TUF Control owns runtime hardware policy. The user should not have to reconcile the two manually.

### Q8 · Safety versus control

Should TUF Control expose advanced hardware capabilities even when they can cause instability, provided they have explicit safeguards?

This includes undervolting, custom power limits, manual fan curves, GPU tuning and potentially experimental hardware controls.

**Decision:** Give the owner control, not arbitrary restrictions. Separate normal, advanced and experimental controls, with explicit acknowledgement, hardware-specific validation, recovery paths and no bypassing firmware thermal protection.

## Backends and migration

### Q9 · Remove asusd

Should our long-term goal be to completely remove `asusd` from the required management stack, replacing its supported laptop controls with native Rust implementations?

Your machine already exposes platform profiles, two eight-point fan curves, battery charge limits and keyboard brightness directly through Linux.

**Decision:** Make asusd the first major daemon we target for retirement. Keep it during migration until we have verified feature parity for the capabilities we need, including resume and recovery behavior.

### Q10 · Native Ryzen control

Should we eventually eliminate RyzenAdj as a runtime dependency and implement our own narrowly scoped AMD SMU backend?

The alternative is to permanently retain RyzenAdj as a subprocess or link its library.

**Decision:** Keep RyzenAdj temporarily as the known reference implementation. Develop native SMU support separately, retain the kernel module, prohibit raw-memory fallback, and require verified behavior before switching.

### Q11 · Native GPU tuning

Should we aim to remove LACT entirely, including its configuration and daemon, while preserving advanced GPU tuning capabilities inside TUF Control?

This includes:

- Power limits
- Core offsets
- Memory offsets
- Voltage/frequency curves
- Performance states
- PowerMizer
- Monitoring
- Reset and recovery

**Decision:** Start with supported NVML functionality. Retain LACT as the exclusive tuning backend until we have a reliable alternative for the V/F curve and other necessary capabilities.

### Q12 · Dynamic Boost ownership

Should we retain NVIDIA's proprietary `nvidia-powerd`, but make TUF Control the single authority deciding when it should run?

This is distinct from implementing NVIDIA's internal CPU/GPU power redistribution algorithm ourselves.

**Decision:** Retain NVIDIA's implementation. Own its lifecycle and policy, removing independent ASUS and graphics-manager lifecycle decisions as their respective responsibilities are migrated. Verify actual behavior rather than assuming a running service means Dynamic Boost is active.

### Q13 · GPU switching ownership

Should we eventually replace supergfxd, but keep it as an exclusive backend until we can safely reproduce its switching lifecycle?

The audit found that switching involves much more than writing the MUX attribute. It can involve terminating GPU clients, logging out, unloading drivers, changing module configuration, PCI device removal and reboot coordination.

**Decision:** Retain supergfxd for now. Replace the CLI calls with structured D-Bus communication, expose pending transitions, and prevent simultaneous switching through ASUS interfaces.

Never silently kill applications or automatically switch the MUX.

### Q14 · Desktop integration

Should we introduce a dedicated, unprivileged TUF Control session agent alongside the privileged system controller?

```text
tuf-controld          System service
    └── Hardware, power policy, recovery

tuf-session           User service
    └── Niri, display, desktop events, notifications

tuf-control           GUI
    └── Configuration and monitoring

tufctl                CLI
    └── Configuration and scripting
```

Currently, automatic workload changes cannot reliably apply display settings without a desktop client participating.

**Decision:** The system controller owns the desired display policy. The user-session agent applies it through Niri and reports the actual result. Neither requires the GUI to remain open.

### Q15 · Benchmark integration

Should we retire the external `tuf-bench` script and build benchmarking and stability testing directly into TUF Control?

The existing script has useful safeguards, but its CO comparison resets CO to zero rather than restoring the previous request. It also has its own separate persistence and interruption handling.

**Decision:** Reimplement its functionality within our control and recovery architecture. Benchmarking should be an exclusive, temporary hardware session, not another independent hardware manager.

### Q16 · Existing tuning migration

Should we import your current effective configuration rather than discard everything and start from stock?

That includes your:

- LACT GPU tuning
- ASUS configuration
- Fan settings
- Battery threshold
- Graphics mode
- Display preferences
- Existing TUF workloads

**Decision:** Capture and preserve everything we can identify before ownership changes. Distinguish configured values, observed values and unknown values. Imported overclocks and undervolts should require explicit approval before becoming automatically applicable.

We should also preserve an independently accessible stock-oriented recovery configuration.

### Q17 · Exclusive ownership per capability

Should we enforce a strict rule that every managed hardware capability has exactly one active software writer?

For example, during migration:

```text
CPU power limits      → RyzenAdj backend
CPU boost             → Native backend
Fan curves            → asusd backend
GPU voltage curve     → LACT backend
Display refresh rate  → TUF session agent via Niri
```

Later:

```text
CPU power limits      → Native SMU backend
CPU boost             → Native backend
Fan curves            → Native ASUS backend
GPU voltage curve     → Native GPU backend
Display refresh rate  → TUF session agent via Niri
```

Where a backend cannot prevent independent writes, we explicitly classify that capability as shared or unmanaged until migration resolves it.

**Decision:** Ownership should be tracked per capability, not merely per daemon. Refuse conflicting managed configurations rather than allowing silent interference.

### Q18 · Source reuse and licensing

Should we preserve TUF Control's MIT licensing and independently implement interfaces rather than wholesale copying upstream projects?

The audit found a mixture of licenses:

| Source | License |
|---|---|
| TUF Control | MIT |
| LACT | MIT |
| asusctl | MPL-2.0 |
| supergfxctl | MPL-2.0 |
| RyzenAdj | GPL/LGPL components |
| ryzen_smu | GPL-2.0 |
| Niri | GPL-3.0-or-later |
| NVIDIA Settings | GPL components |
| NVIDIA open kernel modules | Mostly MIT, with exceptions |
| tuf-bench | No explicit license found in installed source |

**Decision:** Preserve MIT for our original implementation. Reuse compatible code with appropriate notices, respect file-level and library obligations, and implement independent clients for external interfaces where appropriate.

The cloned projects should serve as reference material, not automatically become vendored dependencies.

### Q19 · Migration strategy

Should we prioritize building the central ownership and safety infrastructure before replacing any individual backend?

My proposed sequence:

| Phase | Objective |
|---|---|
| 0 | Inventory, configuration snapshots and recovery preparation |
| 1 | Persistent controller, event handling and ownership tracking |
| 2 | Unified configuration, capability discovery and verification |
| 3 | Native ASUS platform, cooling and battery controls |
| 4 | Native NVIDIA monitoring and supported tuning |
| 5 | Native Ryzen SMU backend |
| 6 | Advanced GPU tuning and remaining backend retirement |
| 7 | Integrated benchmarking, validation and automation |

Each phase must leave the laptop usable and include a way back to the previous configuration.

**Decision:** Build the replacement authority before removing existing authorities. No big-bang cutover.

## Clean baseline

### Q20 · Definition of default

Should our baseline be the laptop operating under its normal firmware, kernel and driver defaults, without any third-party performance tuning?

This would mean:

| Domain | Proposed baseline |
|---|---|
| CPU power limits | Firmware-selected |
| CPU boost | Normal firmware/driver behavior |
| Curve Optimizer | Zero requested |
| Platform | Balanced |
| Fans | Factory curves |
| GPU clocks | NVIDIA defaults |
| GPU voltage curve | Stock |
| GPU memory offset | Zero |
| GPU power limit | Driver default |
| Dynamic Boost | Normal supported NVIDIA behavior |
| Battery | Factory charge threshold |
| TUF workloads | None applied |
| Automatic tuning | Disabled |

**Decision:** Establish a reproducible, untuned reference state. Don't arbitrarily assume a particular wattage is the hardware default; measure what the machine selects.

### Q21 · Preserve unrelated preferences

Should we reset performance-related settings while preserving unrelated usability preferences?

For example:

- Keep your keyboard lighting preferences.
- Keep your desktop configuration.
- Keep your display resolution.
- Keep your current dedicated GPU mode.
- Avoid resetting BIOS settings, Secure Boot, storage settings or unrelated firmware options.

**Decision:** We want a clean performance baseline, not a factory reset of your entire laptop. Changing the MUX would also invalidate direct performance comparisons.

### Q22 · Disable external writers during testing

Should we temporarily prevent third-party tuning software from automatically restoring its previous settings?

This includes controlling:

- LACT automatic restoration
- ASUS power and fan restoration
- Existing TUF startup writes
- TUF workload automation
- Any other identified tuning scripts

**Decision:** Keep necessary drivers and hardware functionality available, but prevent old tuning from contaminating our baseline. Make every change reversible through NixOS.

### Q23 · Clean reboot verification

Should we require a clean reboot before accepting the baseline?

Some SMU and GPU settings persist independently of the application that originally applied them. Simply stopping a daemon doesn't necessarily undo its writes.

**Decision:** Save the configuration, prepare the untuned environment, reboot, then inspect the hardware before applying any TUF workload. If necessary, perform a full shutdown rather than relying on a warm reboot.

### Q24 · Evidence-based validation

Should we require TUF Control to demonstrate that every supported control actually changes hardware?

For every feature, we would perform something like:

```text
1. Capture baseline
2. Apply one controlled change
3. Read hardware independently
4. Compare requested vs observed
5. Restore baseline
6. Verify restoration
7. Record the result
```

Example:

| Test | Before | Requested | Observed | Result |
|---|---:|---:|---:|---|
| CPU STAPM | Measured | 35 W | 35 W | Pass |
| CPU boost | Enabled | Disabled | Disabled | Pass |
| Charge threshold | 100% | 80% | 80% | Pass |
| CO | Unknown | −5 | No readback | Unverified |

These are illustrative results, not tests performed yet.

**Decision:** A successful API call is not proof of hardware control. Each capability must have an honest verification status.

### Q25 · Permanent baseline profile

Should we make this clean baseline a permanent first-class feature of TUF Control?

Something like:

```text
System
├── Stock / Firmware
├── Silent
├── Balanced
├── Compile
├── Gaming
├── Render
├── AI
└── Custom
```

With an important distinction:

- **Stock** relinquishes tuning to firmware and drivers.
- **Balanced** is an actively managed TUF workload.
- **Recovery** is a conservative emergency state.
- **Restore previous** returns to a previously captured configuration where possible.

**Decision:** These are four fundamentally different operations and should never be conflated. Stock should be available independently of user-created workloads.

## Validation strategy

### Q26 · Independent hardware verification

Should we build a dedicated hardware verification facility into TUF Control, separate from its normal workload application logic?

For example:

```bash
tufctl verify cpu
tufctl verify fans
tufctl verify battery
tufctl verify gpu
tufctl verify display
tufctl verify all
```

It would distinguish:

```text
SUPPORTED
UNSUPPORTED
AVAILABLE
BLOCKED
APPLIED
VERIFIED
UNVERIFIED
OVERRIDDEN
FAILED
```

**Decision:** TUF Control should be able to demonstrate its capabilities rather than merely expose controls. Verification should be read-only by default, with hardware-changing tests requiring explicit authorization.

### Q27 · Native controls first

Should we use this isolated environment to implement and validate native hardware controls before bringing back any management daemon?

I propose starting with:

| Order | Capability | Interface |
|---:|---|---|
| 1 | Hardware discovery | sysfs |
| 2 | Battery charge limit | power_supply |
| 3 | Platform profile | ACPI |
| 4 | CPU boost | cpufreq |
| 5 | CPU EPP | amd-pstate |
| 6 | CPU and GPU fan curves | hwmon |
| 7 | CPU limits | Existing RyzenAdj backend |
| 8 | NVIDIA monitoring | NVML |
| 9 | GPU power and clocks | Supported NVIDIA interfaces |
| 10 | Advanced GPU tuning | Further investigation |

**Decision:** Use the current isolation to prove which features genuinely need asusd and LACT. Avoid reintroducing those dependencies just to make existing code pass.

### Q28 · Persistent baseline environment

Should we turn this temporary test boot into a permanent, selectable NixOS specialisation for development?

Your boot menu could eventually contain:

```text
NixOS
├── Normal
├── TUF Control — Baseline
└── TUF Control — Managed
```

- **Normal:** Existing environment and previous management stack.
- **Baseline:** No automatic performance tuning.
- **Managed:** TUF Control owns the supported capabilities.

**Decision:** This gives us repeatable A/B testing, straightforward recovery, and a way to prove that TUF Control is responsible for observed changes without repeatedly modifying the primary system.

### Q29 · Conservative test workloads

Should we introduce dedicated validation workloads that never use undervolting, overclocking or aggressive thermal settings?

For example, a CPU verification workload could temporarily reduce power limits below the measured baseline, verify the result, and restore them.

**Decision:** Test control authority independently from performance tuning. We first prove that we can reliably change and restore a setting. Only afterward do we investigate optimization and stability.

### Q30 · Capture firmware defaults dynamically

Should TUF Control discover and record firmware-selected values for each supported platform and power-source combination instead of hardcoding today's measurements?

```text
                       Battery     USB-C     Barrel AC
Quiet                    ?           ?           ?
Balanced                 ?           ?       65/70/80
Performance              ?           ?           ?
```

Today's results only establish one combination: Balanced on your current AC source, with dedicated graphics.

**Decision:** Capture the BIOS version, kernel, graphics mode, supply, platform and service state alongside each measurement. Invalidate or revalidate baselines when those conditions change.

### Q31 · Hardware capability matrix

Should we maintain a machine-specific capability matrix in the repository, backed by sanitized test evidence?

For example:

| Capability | Read | Write | Verify | Restore | Native |
|---|---|---|---|---|---|
| Battery threshold | ✅ | ✅ | ✅ | Pending | Feasible |
| CPU boost | ✅ | Pending | Pending | Pending | Yes |
| CPU power limits | ✅ | Pending | Pending | Pending | Partial |
| CPU CO | No | Acknowledged | Unavailable | Unverified | Partial |
| GPU P0 offsets | ✅ | Pending | Pending | Pending | Feasible |
| Fan curves | ✅ | Pending | Pending | Pending | Feasible |

**Decision:** This becomes our equivalent of the migration project's port map. No claiming a capability is fully supported until its relevant verification and restoration requirements are satisfied.

## Runtime architecture

### Q32 · One persistent controller

Should we replace the socket-activated, per-request daemon with one long-running systemd service?

Current:

```text
Request → Spawn daemon → Lock → Execute → Exit
```

Proposed:

```text
Boot → Start daemon → Discover hardware
                    → Observe events
                    → Accept requests
                    → Reconcile state
                    → Remain available
```

**Decision:** One persistent `tuf-controld`, one authoritative runtime state, one hardware transaction executor. The GUI and CLI remain disposable clients. Preserve systemd supervision and automatic restart with crash-loop protection.

### Q33 · Desired state versus observed state

Should every managed capability explicitly track both its requested and observed values?

For example:

```yaml
cpu.stapm:
  desired: 35 W
  observed: 45 W
  owner: tuf-control
  backend: ryzenadj
  status: drifted
  last_verified: 2s ago
```

Or:

```yaml
cpu.curve_optimizer:
  desired: -10
  observed: unknown
  owner: tuf-control
  backend: ryzenadj
  status: acknowledged
  verification: unavailable
```

**Decision:** Never present a requested value as a measured value. Include observation freshness, ownership, verification capability and the last successful operation.

### Q34 · Declarative operation

Should workloads describe the resulting hardware state rather than a sequence of commands?

Instead of:

```text
Run asusctl
Run ryzenadj
Run lact
Run niri
```

A workload declares:

```yaml
cpu:
  stapm_w: 35
  slow_ppt_w: 40
  fast_ppt_w: 50
  boost: true

platform: balanced

cooling:
  mode: factory

display:
  refresh_hz: 165
```

The controller determines how to reach that state.

**Decision:** Workloads should not know which executable, sysfs attribute or D-Bus interface implements their settings. Replacing a backend should not require rewriting user workloads.

### Q35 · Plan before execution

Should every hardware-changing operation produce an execution plan before performing writes?

For example:

```text
Applying Compile

1. Confirm AC power and supported hardware
2. Capture recoverable current state
3. Temporarily disable boost
4. Clear existing CO request
5. Apply platform and cooling requirements
6. Apply CPU limits
7. Verify CPU limits
8. Restore requested boost behavior
9. Verify final state

Unchanged:
  GPU tuning
  Battery threshold
  Display

Unavailable:
  None
```

The same plan could be inspected through:

```bash
tufctl profile plan compile
```

**Decision:** Share the planner between preview and execution, revalidate its assumptions immediately before writing, and avoid unnecessary writes. A preview must not itself change tuning.

### Q36 · Serialized hardware transactions

Should all hardware changes be serialized through a single transaction executor, while permitting concurrent status and monitoring requests?

Currently, even a status request can receive:

```text
busy: transaction or benchmark in progress
```

In the new model:

```text
Hardware writes  → Serialized
Status requests  → Concurrent cached snapshots
Monitoring       → Coordinated observations
Configuration    → Revision-checked updates
Benchmarking     → Exclusive hardware session
```

**Decision:** Keep one writer, but allow clients to observe progress. Preserve cross-process hardware locking for external benchmarks and any remaining privileged helpers. Never allow concurrent SMU operations simply because both appear to be reads.

### Q37 · Event-driven control

Should we replace the current collection of boot, udev, timer and resume scripts with an event-driven controller?

Events would include:

- Boot initialization
- AC connection and removal
- USB-C power changes
- Suspend preparation
- Resume
- Platform changes
- GPU availability changes
- Session startup and termination
- Configuration changes
- Explicit user requests

**Decision:** Use appropriate kernel and system service notifications, with event coalescing, bounded debounce and periodic fallback checks. Don't restart a systemd timer for every power event.

This directly addresses the `start-limit-hit` failure we observed.

### Q38 · Automatic drift correction

Should TUF Control automatically correct settings that unexpectedly change?

For example, the firmware resets a CPU power limit after a power transition.

There are three possible approaches:

| Policy | Behavior |
|---|---|
| Observe | Report the mismatch without changing anything |
| Reconcile | Correct known, safe deviations |
| Enforce | Continuously rewrite requested values |

**Decision:** **Yes to reconciliation, not unconditional enforcement.** Automatically correct eligible settings when the cause is understood and conditions are safe. Limit retries, apply backoff, and stop when another controller or firmware repeatedly overrides us.

Never fight thermal protection, emergency firmware behavior or physical power constraints.

### Q39 · External modification detection

Should the controller explicitly identify when another program or firmware changes a managed setting?

Example:

```text
CPU power limit changed unexpectedly

Requested:      35 W
Observed:       65 W
Possible cause: Platform profile transition
Action:         Reapplied once
Result:         Verified
```

Or:

```text
GPU power ceiling changed

Previous:       55 W
Current:        95 W
Context:        NVIDIA Dynamic Boost
Action:         Accepted dynamic behavior
```

**Decision:** Distinguish expected dynamic behavior, legitimate firmware changes, unexpected drift and ownership conflicts. Report suspected causes as suspected unless we can prove attribution.

Not every changing value is a conflict.

### Q40 · Monitoring overhead

Should telemetry run at different rates depending on what the user is doing?

For example, initial targets to validate:

| Situation | Monitoring behavior |
|---|---|
| GUI closed, battery | Minimal, event-driven |
| GUI closed, AC | Low-frequency health checks |
| Dashboard visible | Approximately 1-second updates |
| Dedicated monitoring view | Faster selected measurements |
| Benchmarking | Higher-frequency targeted sampling |
| Hardware verification | Short, bounded verification intervals |

**Decision:** The controller should not waste battery or keep a sleeping dGPU awake merely to populate an invisible dashboard. Establish measurable idle CPU, memory and battery overhead budgets before choosing final polling intervals.

### Q41 · Communication protocol

Should we retain our Unix socket architecture while extending it to support asynchronous jobs and event subscriptions?

Existing operations:

```text
Status
Inspect
Save
Apply
Safe
Restore
ResetCo
```

Potential additions:

```text
Capabilities
Plan
Verify
Subscribe
JobStatus
Cancel
History
Ownership
Baseline
```

**Decision:** Keep local Unix socket communication, explicit protocol versions, bounded messages and authenticated local access. Preserve existing CLI compatibility where practical. Avoid introducing an HTTP server, network listener or unnecessary database service.

Long-running operations should have job identifiers instead of keeping clients blocked indefinitely.

### Q42 · Privilege separation

Should hardware access remain strictly separated from the GUI, desktop integration and ordinary application logic?

Proposed boundaries:

| Component | Privilege |
|---|---|
| GUI | Normal user |
| CLI | Normal user |
| Session agent | Normal user |
| Policy calculations | No direct hardware access |
| Hardware executor | Restricted privileged access |
| Firmware and drivers | Existing kernel boundaries |

**Decision:** Preserve the existing sandbox wherever possible, expose only typed hardware operations, and grant additional device access narrowly when a backend genuinely needs it.

In particular, native NVML access may require adjustments to our current `PrivateDevices` sandbox. We should not remove all sandboxing merely to make GPU access convenient.

### Q43 · Persistent configuration versus runtime state

Should we clearly separate permanent configuration, boot-specific state, historical evidence and recovery information?

Proposed layout:

```text
/var/lib/tuf-control/
├── config.json
├── baselines/
├── recovery/
├── history/
└── migrations/

/run/tuf-control/
├── control.sock
├── hardware.lock
├── active.json
└── transactions/
```

With the distinction that interruption markers needed across unexpected shutdowns remain durable.

**Decision:** Continue using atomic, revision-checked, versioned configuration. Keep user-editable policy separate from runtime observations and recovery markers. Preserve JSON for portable configuration; introduce another storage format only if measured needs justify it.

Imports must not silently enable undervolting or automation.

### Q44 · Partial availability

Should TUF Control continue functioning when one backend is unavailable?

This is particularly relevant right now because asusd and LACT are masked.

For example:

```text
CPU controls       Available
Battery            Available
Fan curves         Backend unavailable
GPU monitoring     Available
GPU V/F curve      Backend unavailable
Display            Available
```

**Decision:** An unavailable GPU backend must not prevent monitoring CPU temperatures or changing an independent battery threshold.

However, if a workload depends on a missing safety-critical component, such as required cooling, reject the dependent operation before making changes. Never silently substitute a different policy.

### Q45 · Restart and crash behavior

Should a restarted controller observe hardware first rather than immediately reapplying its last requested workload?

Imagine the controller crashes halfway through changing CPU limits.

On restart, it could:

1. Inspect durable transaction markers.
2. Rediscover available hardware.
3. Compare actual settings with the intended transaction.
4. Determine whether recovery is necessary.
5. Resume normal management only when safe.

**Decision:** A daemon restart must not be mistaken for a clean boot or permission to repeat an interrupted operation. Preserve the existing undervolt lockout and interruption protections, and extend equivalent protections to other advanced controls.

### Q46 · Operational history

Should the controller retain a bounded history of hardware transactions and significant policy decisions?

For example:

```text
16:50:50  NVIDIA power service started
16:50:53  GPU ceiling observed: 55 W → 95 W
16:51:03  CPU power limits verified unchanged
16:52:10  AC source changed
16:52:12  Battery workload selected
16:52:13  CPU limits applied successfully
```

This would allow the GUI to answer questions like:

- Why did my fans change?
- Why is boost disabled?
- What changed my GPU power limit?
- Why was a workload rejected?
- When did this undervolt last fail?

**Decision:** Keep a bounded, local, privacy-conscious event history with timestamps, triggers, requested changes, observations, outcomes and recovery results. Avoid continuously persisting high-frequency telemetry or application activity by default.

## Workloads and configuration

### Q47 · Workload as the primary unit

Should a workload be the primary user-facing unit for controlling the laptop, rather than requiring users to independently select CPU, GPU, fan and display profiles?

For example, selecting Gaming could establish:

```yaml
name: Gaming

platform: performance

cpu:
  preset: gaming-efficient

gpu:
  preset: gaming-optimized

cooling:
  preset: gaming

display:
  refresh_hz: 165

lighting:
  preset: gaming
```

**Decision:** One workload selection should coordinate all participating hardware domains. Advanced users can still manipulate individual controls without creating a workload.

### Q48 · Reusable presets

Should we generalize the existing shared fan preset system to other hardware domains?

For example:

```text
CPU presets
├── Battery Efficient
├── Quiet
├── Balanced
├── Sustained Compute
└── Gaming Efficient

GPU presets
├── Stock
├── Power Efficient
├── Gaming Optimized
└── Compute Optimized

Cooling presets
├── Factory
├── Quiet
├── Balanced
└── Aggressive
```

Multiple workloads could reference the same preset.

**Decision:** Support reusable domain-specific presets, but also allow inline settings for one-off configurations. Users shouldn't have to maintain a preset library just to change one value.

### Q49 · Named, typed settings

Should we completely replace positional configuration arrays with descriptive, explicitly typed fields?

Current:

```json
"cpu": [35, 40, 50, 85, -10, 1]
```

Proposed illustrative representation:

```yaml
cpu:
  sustained_power_w: 35
  slow_ppt_w: 40
  fast_ppt_w: 50
  temperature_limit_c: 85
  curve_optimizer_steps: -10
  boost: true
  epp: balance_performance
```

**Decision:** Every setting should communicate its meaning and unit. Use hardware-appropriate types and validated ranges internally, while retaining a portable, human-readable configuration format.

The above values are illustrative, not recommended tuning.

### Q50 · Explicit control semantics

Should every configurable capability support explicit instructions instead of relying on ambiguous missing values?

Consider these different intentions:

| Instruction | Meaning |
|---|---|
| Set | Request a specific value |
| Inherit | Use the next applicable policy layer |
| Stock | Return control to firmware or driver defaults |
| Preserve | Leave the existing hardware state unchanged |
| Unmanaged | Exclude this capability from TUF Control's authority |

These distinctions matter because preserving an existing overclock is not the same as returning to stock.

**Decision:** Make these intentions explicit wherever applicable. Display the resulting behavior in the execution preview, especially when an inherited or preserved setting could retain previous tuning.

### Q51 · Prevent accidental carryover

Should switching workloads normally remove tuning from the previous workload when the new workload doesn't request it?

Example:

```text
Gaming
  GPU memory offset: +500
  GPU voltage curve: Custom

Switch to Silent
  GPU settings: Not specified
```

Should Silent silently inherit the Gaming overclock?

**Decision:** **Yes to preventing carryover.** Resolve omitted settings against the applicable defaults, not accidental previous hardware state. If TUF Control applied a temporary tuning value and the next workload relinquishes it, restore the appropriate default where supported.

Explicit Preserve remains available.

If restoration is impossible, report it rather than pretending the transition is complete.

### Q52 · Global settings versus workload settings

Should certain settings normally belong to the machine rather than individual workloads?

My proposed separation:

| Setting | Default scope |
|---|---|
| CPU power limits | Workload |
| CPU boost | Workload |
| CPU EPP | Workload |
| CPU Curve Optimizer | Workload, permission-gated |
| GPU clocks and power | Workload |
| Cooling | Workload |
| Display refresh rate | Workload |
| Keyboard lighting | Global, optionally workload-controlled |
| Battery charge threshold | Global |
| Graphics MUX mode | Global, manual |
| Monitoring preferences | Global |
| Undervolt authorization | Global safety setting |
| Recovery configuration | Global safety setting |
| Hardware ownership | Machine |

**Decision:** Keep persistent device preferences separate from performance workloads. Prevent ordinary workload changes from unexpectedly changing battery conservation, experimental permissions or reboot-requiring graphics modes.

### Q53 · Power-source variants

Should a single workload support different settings depending on its power source?

Instead of maintaining three entirely separate Gaming workloads:

```text
Gaming AC
Gaming USB-C
Gaming Battery
```

We could express:

```yaml
name: Gaming

base:
  display:
    refresh_hz: 165

on_ac:
  cpu:
    preset: gaming-ac

on_usb_c:
  cpu:
    preset: gaming-limited

on_battery:
  cpu:
    preset: gaming-battery
  display:
    refresh_hz: 60
```

**Decision:** Support a base workload with optional power-source overrides, while retaining the ability to select different workloads automatically.

Keep the inheritance shallow and transparent. Never assume USB-C charger wattage from UCSI presence alone.

### Q54 · Built-in workloads as templates

Should the six existing workloads become editable user-owned configurations created from built-in templates?

For example:

| Template | Intended purpose |
|---|---|
| Silent | Low noise and consumption |
| Balanced | General desktop use |
| Compile | Sustained CPU-intensive builds |
| Gaming | GPU-heavy interactive workloads |
| Render | Sustained rendering workloads |
| AI | GPU compute and inference |

**Decision:** Provide useful starting templates without permanently reserving those six slots. Users should be able to rename, duplicate, replace and delete them.

Keep the original templates available for recreation. Updates must not silently overwrite customized workloads.

Stock and Recovery remain independent of the template system.

### Q55 · Unlimited custom workloads

Should users be able to create arbitrary workloads instead of being limited to predefined categories?

For example:

```text
Development
Rust Compilation
Battery Coding
Night Browsing
Minecraft
Cyberpunk
Local LLM
Stable Diffusion
Video Encoding
External Monitor
Travel
```

**Decision:** Support arbitrary workloads with reasonable configuration size limits, stable internal identities, user-defined names, optional descriptions, favorites and ordering. Renaming should not break automation references.

### Q56 · Save versus Apply

Should saving a configuration and applying it remain strictly separate operations?

I propose these explicit actions:

| Action | Result |
|---|---|
| Preview | Show resulting changes |
| Save | Persist configuration only |
| Apply | Apply the current draft without saving |
| Save & Apply | Persist and activate |
| Revert | Discard unsaved edits |
| Duplicate | Create an independent workload |
| Restore template | Recreate original template values |

**Decision:** Never change hardware simply because the user moved a slider or saved a workload.

An explicitly enabled live-preview mode could be considered separately for appropriate controls.

### Q57 · Immutable active snapshot

Should applying a workload create a complete snapshot of its resolved settings, independent of subsequent configuration edits?

Example:

```text
Gaming applied
└── Cooling preset: Aggressive revision 3

Later:
└── Aggressive edited to revision 4
```

Should the running workload immediately change? Should resume unexpectedly use revision 4?

**Decision:** **Yes to an immutable snapshot.** The active workload should retain revision 3 until deliberately reapplied or replaced by a new policy decision.

The interface should indicate:

```text
Gaming — Active
Saved configuration has changed.
[View differences] [Apply updates]
```

Safety constraints and changed physical conditions must still be respected.

### Q58 · Shared preset editing

Should editing a shared preset clearly identify every workload affected before saving?

For example:

```text
Editing: Performance Cooling

Referenced by:
  • Gaming
  • Render
  • AI

[Update shared preset]
[Create independent copy]
[Cancel]
```

**Decision:** Make shared ownership visible. Allow cloning and detaching a preset, and never silently modify the active hardware state merely because a shared preset was edited.

### Q59 · Configuration history and undo

Should TUF Control keep a bounded revision history for user configuration changes?

For example:

```text
Revision 18 — Changed Gaming GPU settings
Revision 17 — Adjusted Silent cooling curve
Revision 16 — Imported previous configuration
Revision 15 — Original configuration
```

**Decision:** Support comparing versions and restoring previous configurations. Restoring a configuration revision must not automatically apply it or reactivate revoked experimental permissions.

Keep this distinct from hardware transaction history and emergency recovery.

### Q60 · Portable exports

Should we support exporting individual workloads, reusable presets and complete machine configurations?

For example:

```bash
tufctl export workload gaming
tufctl export preset cpu sustained-compute
tufctl export all
```

A workload export should include its referenced presets so it can be imported without missing dependencies.

**Decision:** Make exports self-contained with schema and compatibility metadata. Exclude credentials, transient hardware state, machine-specific recovery markers and automatically granted experimental permissions.

Imports should provide a preview, conflict resolution and compatibility validation.

### Q61 · Configuration migration

Should we automatically migrate the current version 1 configuration into the new model rather than requiring users to recreate everything?

The existing configuration is particularly useful as a migration test case because it contains custom CPU settings, shared cooling presets and enabled experimental permissions.

**Decision:** Provide a versioned, repeatable migration with a dry-run report and retained original backup.

Preserve tuning values as configuration data, but require renewed approval before activating experimental settings. Never silently reinterpret an existing `null` GPU setting as a stock reset.

Use sanitized synthetic equivalents for repository regression tests.

### Q62 · Single writable configuration authority

Should the daemon be the only component permitted to modify live TUF Control configuration?

That means:

```text
GUI ───────────┐
CLI ───────────┤
Import ────────┼──► Daemon validation ──► Configuration
Automation ────┤
Migration ─────┘
```

Instead of multiple applications independently writing the same file.

**Decision:** Every modification goes through the same validation, revision checks, history and persistence logic. Keep configuration exportable and human-readable, with an explicit offline recovery and import mechanism.

NixOS should establish deployment and provisioning defaults without continuously overwriting runtime user changes.

## CPU and GPU policy

### Q63 · Complete CPU control surface

Should we expose every meaningful CPU tuning capability supported and validated on your 8945H, rather than limiting ourselves to the existing six parameters?

Proposed scope:

| Control | Purpose |
|---|---|
| STAPM | Sustained power management |
| Slow PPT | Longer-duration package power |
| Fast PPT | Short-duration package power |
| STAPM time constant | Sustained power response |
| Slow PPT time constant | Longer-duration power response |
| Tctl temperature target | Thermal management |
| Boost | Frequency boosting |
| EPP | Performance versus efficiency preference |
| Scaling governor | CPU frequency policy |
| Minimum frequency | Lower operating boundary |
| Maximum frequency | Upper operating boundary |
| All-core Curve Optimizer | Voltage/frequency adjustment |
| Per-core Curve Optimizer | Individual core tuning, if supported |
| Additional current limits | Advanced electrical constraints, if supported |

**Decision:** Build a comprehensive capability-driven CPU backend. Only expose writable controls after verifying support and understanding their restoration behavior. Discoverable but unsupported capabilities should not become misleading sliders.

### Q64 · Simple and advanced power controls

Should we retain a simple CPU power control while making it more intelligent than our current implementation?

Currently, choosing 25 W in simple mode sets all three limits to 25 W.

That removes the distinction between sustained and burst power.

Possible alternative:

```text
CPU Power

Sustained power       25 W ─────────●────────
Burst behavior        Balanced
Temperature target    85°C
Boost                 Enabled

Resolved limits
  STAPM               25 W
  Slow PPT            30 W
  Fast PPT            40 W
```

These are illustrative values.

**Decision:** Simple mode should combine a sustained power target with an explicit burst policy. Advanced mode should expose the individual limits and applicable time constants. Always show the resolved values.

### Q65 · Hardware-aware tuning boundaries

Should we replace our current hardcoded CPU limits with a layered, machine-specific validation model?

```text
Hardware-reported capabilities
             │
Firmware-observed operating values
             │
Validated manual operating range
             │
Recommended tuning range
             │
Experimental controls
```

**Decision:** Preserve the existing conservative manual bounds until wider ranges are validated. Allow firmware-selected values to be observed and represented without automatically granting permission to request those values manually.

A measured default is evidence of firmware behavior, not a blanket authorization for arbitrary tuning.

### Q66 · CPU performance policy

Should boost, EPP, governor and frequency constraints be independently configurable rather than implicitly tied to a platform profile?

For example:

```text
Platform:      Balanced
Boost:         Enabled
EPP:           Balance power
Governor:      Powersave
Max frequency: 4.2 GHz
```

This would permit configurations such as efficient compilation with boost enabled but constrained peak frequency.

**Decision:** Treat them as separate controls with compatibility validation. Respect AMD P-State behavior and show which combinations are actually meaningful on the running kernel.

Do not silently change the governor simply because the user changes EPP, as the current implementation does.

### Q67 · Curve Optimizer as a separate tuning domain

Should CPU undervolting be treated as a separately authorized tuning capability rather than an ordinary power setting?

For example:

```text
CPU Voltage Optimization
─────────────────────────────────
Mode                 All cores
Requested offset     -10 steps
Hardware readback    Unavailable
Stability            Not validated
Automatic restore    Disabled
```

**Decision:** Preserve manual and automatic authorization separately. Associate stability evidence with the exact tuning configuration, and never describe a successful SMU acknowledgement as verified voltage.

Changing power limits should not silently introduce an undervolt.

### Q68 · Complete GPU control surface

Should the GPU management experience eventually replace the functionality you currently use in LACT, including advanced tuning?

Proposed scope:

| Control | Target |
|---|---|
| GPU utilization | Monitoring |
| GPU temperature | Monitoring |
| Memory utilization | Monitoring |
| GPU power draw | Monitoring |
| Current power ceiling | Monitoring |
| Default power limit | Monitoring |
| Core frequency | Monitoring |
| Memory frequency | Monitoring |
| Performance state | Monitoring |
| Throttle reasons | Monitoring |
| Power limit | Tuning where supported |
| Core offset | Tuning |
| Memory offset | Tuning |
| Voltage/frequency curve | Advanced tuning |
| PowerMizer behavior | Performance policy |
| Dynamic Boost | Platform coordination |
| Temperature target | Where supported |
| Reset to stock | Recovery |

**Decision:** Make TUF Control capable of managing the complete supported GPU configuration, including your existing voltage/frequency tuning, without requiring another GUI.

Keep backend-specific limitations explicit.

### Q69 · Native voltage/frequency curve editor

Should TUF Control eventually include a graphical GPU voltage/frequency curve editor rather than reducing GPU tuning to simple offset sliders?

Your current LACT configuration already uses a custom curve, so a basic offset-only replacement would lose functionality.

Proposed features:

- Stock reference curve.
- Current configured curve.
- Draft curve.
- Voltage and frequency axes.
- Individual point editing.
- Multiple-point selection.
- Whole-curve offsets.
- Flattening or limiting selected regions.
- Undo and redo.
- Import and export.
- Reset to driver defaults.
- Stability testing integration.

**Decision:** Treat the curve editor as a first-class advanced feature. Keep LACT as the exclusive tuning backend until we can reproduce its necessary functionality reliably.

Do not silently approximate a custom curve with a single offset.

### Q70 · Separate GPU power concepts

Should we explicitly distinguish the different types of GPU power values throughout the controller?

Our baseline already demonstrated why.

```text
GPU Power
────────────────────────────────────
Current draw                12 W
Driver default limit        55 W
Observed power ceiling      95 W
Reported maximum           140 W
Manual requested cap        None
Dynamic Boost service       Running
```

**Decision:** Treat power draw, configured limits, firmware allowances, observed ceilings, hardware-reported ranges and dynamic allocation as distinct values.

A single generic `GPU Power: 95 W` label is insufficient.

### Q71 · GPU operation without waking the dGPU

Should TUF Control prioritize allowing the NVIDIA GPU to remain asleep when it isn't needed?

This matters particularly if you later switch from dedicated graphics to Hybrid mode.

Some monitoring interfaces can wake the dGPU merely by querying it.

**Decision:** Detect runtime power state before querying expensive NVIDIA interfaces. Display sleeping or unavailable instead of waking the device merely to obtain telemetry.

Allow explicit wake-and-inspect operations when the user requests them.

### Q72 · iGPU management

Should we also support management and telemetry for the Radeon 780M instead of treating the NVIDIA GPU as the only graphics device?

Potential capabilities:

- iGPU utilization.
- Frequency.
- Temperature.
- Shared memory usage.
- Available performance policies.
- Runtime power state.
- Display ownership.
- Supported frequency or power controls.

**Decision:** Include the Radeon 780M in the hardware model and monitoring interface. Expose tuning only where the platform supports meaningful independent control, accounting for shared APU power limits.

Avoid pretending that CPU package power and iGPU power are always independent budgets.

### Q73 · Coordinated CPU/GPU policy

Should TUF Control manage CPU and GPU tuning as parts of a coordinated system rather than two unrelated collections of settings?

For example, Gaming might deliberately restrain CPU package power to leave more thermal and electrical headroom for the GPU.

Compilation might favor CPU throughput while avoiding unnecessary GPU wakeups.

**Decision:** Introduce workload-level power priorities, validated combinations and shared thermal awareness.

Continue allowing independent expert settings, but explain their interactions and reject known incompatible combinations.

### Q74 · Use NVIDIA Dynamic Boost rather than competing with it

Should we treat NVIDIA Dynamic Boost as the preferred automatic GPU power-allocation mechanism when available?

Our baseline showed the reported GPU ceiling increasing from 55 W to 95 W when its service started.

Possible operating modes:

| Mode | Behavior |
|---|---|
| Firmware / NVIDIA | Allow the supported dynamic allocation mechanism |
| Constrained | Apply compatible limits while retaining dynamic allocation |
| Manual | Explicit supported power policy with conflicting mechanisms excluded |
| Preserve | Leave current GPU power behavior untouched |

**Decision:** Prefer supported NVIDIA dynamic allocation initially. Do not build a competing high-frequency CPU/GPU power controller without measurements demonstrating the need and reliable hardware support.

Verify compatibility before combining manual caps with Dynamic Boost.

### Q75 · Power-source awareness

Should the controller evaluate available power conditions before allowing performance-oriented workloads?

For example:

```text
Gaming workload requested

Power source: USB-C
Negotiated power: Unknown
Battery: 34%
Requested policy: High performance

Result:
  Full-power configuration unavailable.
  Battery-safe variant available.
```

**Decision:** Distinguish battery, USB-C, conventional AC and ambiguous supply states. Use negotiated power information only when reliably available.

Never treat USB-C presence as proof of a particular charger capacity.

### Q76 · Battery discharge while plugged in

Should TUF Control detect when the laptop is drawing from the battery despite being connected to an external power source?

This can indicate that the current workload demands more power than the external source is supplying, although other charging policies can also affect observations.

**Decision:** Monitor sustained battery discharge under external power, distinguish it from intentional charging limits and transient measurements, and explain the likely contributing conditions.

Offer a conservative response rather than silently allowing prolonged battery drain or assuming a single cause.

### Q77 · Efficiency-oriented workloads

Should TUF Control optimize for useful work per unit of energy as well as maximum performance?

For example, our benchmark results could eventually look like:

| CPU limit | Compile time | Energy | Performance per Wh |
|---|---:|---:|---:|
| 20 W | 120 s | 0.67 Wh | High |
| 30 W | 95 s | 0.79 Wh | Medium |
| 45 W | 85 s | 1.06 Wh | Lower |

*Illustrative data, not measurements from your machine.*

A 45 W configuration could be faster while being substantially less efficient.

**Decision:** Make efficiency a first-class objective alongside throughput, temperature, noise and responsiveness.

For your machine, we should be able to discover an efficient sustained compilation point through benchmarking rather than assuming the maximum power limit is optimal.

### Q78 · Adaptive tuning as a separate feature

Should we eventually support optional adaptive workloads that adjust their operating targets according to measured conditions?

For example:

```text
Adaptive Compile

Objective:
  Maximize sustained compilation throughput

Constraints:
  Respect validated CPU power range
  Stay below the configured thermal target
  Respect cooling policy
  Avoid sustained battery discharge
```

This differs from a static workload that always requests a particular wattage.

**Decision:** **Yes, but as a later feature.** Start with deterministic static policies, verification, measurements and recovery.

Adaptive tuning should be explicitly enabled, bounded, explainable and reversible. It must not continuously rewrite settings against firmware or override safety mechanisms.

### Q79 · Expose ASUS-specific power limits separately

Should we model ASUS firmware power controls separately from AMD SMU controls, even when their names or purposes appear similar?

Your machine exposes:

```text
ppt_pl1_spl
ppt_pl2_sppt
ppt_pl3_fppt
nv_base_tgp
nv_tgp
nv_dynamic_boost
nv_temp_target
```

Several returned `ENODEV` during our inspection.

Meanwhile, RyzenAdj successfully reported CPU limits through the AMD SMU.

**Decision:** Treat firmware and SMU controls as different hardware interfaces until we establish their actual relationship on your machine.

Do not write both simply because two controls appear to represent the same concept. Determine effective ownership, precedence and invalidation behavior experimentally.

### Q80 · Separate hardware calibration from user tuning

Should we maintain a machine-specific record of validated CPU and GPU behavior independent of the user's workload configuration?

For example:

```yaml
machine:
  model: FA507UI
  bios: "313"
  cpu: Ryzen 9 8945H
  gpu: RTX 4070 Laptop

observations:
  balanced_ac:
    stapm_w: 65
    slow_ppt_w: 70
    fast_ppt_w: 80
    temperature_target_c: 93

capabilities:
  gpu_clock_offsets:
    read: verified
    write: untested

  cpu_curve_optimizer:
    request: acknowledged
    readback: unavailable
```

**Decision:** Separate capability evidence, measured firmware baselines, validated operating ranges and workload preferences.

A BIOS update or driver change should trigger relevant revalidation without deleting user workloads.

## Cooling and thermal management

### Q81 · Independent CPU and GPU curves

Should we completely replace the current shared temperature-axis model with independent eight-point CPU and GPU curves?

For example:

```yaml
cooling:
  cpu:
    temperatures_c: [...]
    duty_percent: [...]

  gpu:
    temperatures_c: [...]
    duty_percent: [...]
```

Users could optionally synchronize the temperature axes when desired.

**Decision:** Represent the hardware accurately. Allow independent curves by default, with optional linking for convenience. Preserve existing shared-temperature presets through migration.

### Q82 · Firmware-managed fan execution

Should we use the laptop's embedded controller to execute fan curves rather than continuously controlling fan speeds from userspace?

There are two fundamentally different approaches:

| Firmware-executed curves | Software-executed fan control |
|---|---|
| Upload curve once | Continuously sample temperatures |
| Firmware responds to temperature | Daemon calculates desired PWM |
| Does not require continuous daemon execution | Requires a reliable control loop |
| Lower software overhead | Greater customization potential |
| Limited to supported curve format | More freedom but greater failure exposure |

**Decision:** Prefer native firmware-executed fan curves. The daemon should configure, observe and verify them, not become a critical dependency for keeping the laptop cool.

Do not implement continuous direct PWM control unless there is a separately established need and a proven independent fallback.

### Q83 · Distinct cooling modes

Should we offer several explicit cooling modes instead of treating fan management as simply enabled or disabled?

Proposed modes:

| Mode | Behavior |
|---|---|
| Factory | Relinquish fan behavior to firmware |
| Preset | Apply a reusable custom curve |
| Custom | Apply workload-specific curves |
| Preserve | Leave existing cooling configuration untouched |
| Unmanaged | Exclude cooling from controller ownership |

**Decision:** Make Factory the default during initial migration. Preserve should still be subject to workload cooling requirements; it cannot be used to bypass safety validation.

### Q84 · Capture firmware cooling references

Should we carefully record available firmware cooling data separately for each platform profile?

```text
Cooling references
├── Quiet
│   ├── CPU
│   └── GPU
├── Balanced
│   ├── CPU
│   └── GPU
└── Performance
    ├── CPU
    └── GPU
```

This would let us compare custom cooling behavior against firmware behavior.

**Decision:** Record the raw registers, enable flags, observed temperatures and RPM behavior.

Distinguish firmware reference data from a proven effective factory curve. Never silently cycle platform profiles or issue a firmware reset merely to discover defaults.

### Q85 · Fan curve validation

Should TUF Control enforce validated safety boundaries on custom curves while preserving the ability to inspect any firmware-provided data?

Our current validation requires:

- Eight temperature points.
- Strictly increasing temperatures.
- Nondecreasing fan duty.
- Temperatures between 20°C and 90°C.
- At least 50% duty at points of 75°C or higher.
- A final point of 100% duty.

These are application-defined restrictions, not necessarily the firmware's own curve format.

**Decision:** Retain conservative custom-curve restrictions initially and refine them only with hardware evidence. Keep firmware reference data separate from user-editable custom curves so that observing firmware behavior doesn't require weakening manual validation.

### Q86 · Fan-stop behavior

Should zero-RPM cooling be treated as a special hardware capability rather than simply allowing a user to drag a fan curve to zero?

Some laptops allow fans to stop under low temperatures, but the relationship between requested PWM, firmware behavior, startup thresholds and actual RPM isn't necessarily straightforward.

**Decision:** Allow firmware-managed fan stop where supported. Custom zero-duty behavior should remain unavailable until we establish reliable restart behavior and thermal safeguards.

A 0% request must not be presented as a guaranteed 0 RPM result.

### Q87 · Cooling preset library

Should we provide a dedicated cooling library independent of the main workload library?

Potential starting categories:

| Cooling preset | Objective |
|---|---|
| Factory | Firmware behavior |
| Quiet | Reduced acoustic disturbance |
| Balanced | General-purpose cooling |
| Sustained | Long-running CPU workloads |
| Gaming | Mixed CPU/GPU workloads |
| GPU Compute | Sustained GPU workloads |
| Maximum cooling | Temporary high-airflow configuration |

**Decision:** Develop these as measured templates rather than inventing arbitrary percentages. Only ship custom defaults after validating them on the target machine.

### Q88 · Graphical curve editor

Should cooling have a full graphical editor, comparable in capability to dedicated fan-management applications?

Proposed interface:

```text
CPU FAN                                 GPU FAN
100% ┤                     ●           100% ┤                  ●
 80% ┤                ●                 80% ┤              ●
 60% ┤            ●                     60% ┤          ●
 40% ┤        ●                         40% ┤       ●
 20% ┤    ●                             20% ┤   ●
  0% ┼──────────────────────             0% ┼───────────────────
     20   40   60   80   90°C              20  40  60  80  90°C
```

Features:

- Draggable control points.
- Precise numeric editing.
- Independent CPU and GPU curves.
- Optional linked editing.
- Firmware reference overlay.
- Current temperature markers.
- Actual fan RPM.
- Validation indicators.
- Copy CPU curve to GPU and vice versa.
- Undo, redo and comparison.
- Explicit preview and apply.

**Decision:** Provide both graphical and numeric editing. The graph should represent the actual supported control points rather than presenting arbitrary smooth curves that firmware cannot reproduce.

### Q89 · Noise-oriented controls

Should we provide a simplified cooling interface for users who care more about laptop noise than PWM values?

For example:

```text
Cooling preference

Quieter ◄────────────●────────────► Cooler

CPU cooling       Balanced
GPU cooling       Balanced
```

**Decision:** Resolve simplified controls into validated cooling presets or curves, with the resulting settings visible in advanced mode.

Never present a guessed acoustic level as measured decibels. RPM and noise are related but not equivalent.

### Q90 · Temporary maximum cooling

Should we provide an explicit temporary cooling action for situations such as finishing a heavy workload or rapidly cooling the laptop afterward?

Example:

```text
Maximum Cooling

Duration:
  1 minute
  3 minutes
  5 minutes
  Custom

[Start]
```

**Decision:** **Yes, subject to hardware validation.** Prefer a validated high-airflow firmware curve rather than raw manual fan control. Require an explicit timeout, visible active state and verified restoration of the previous cooling policy.

Do not assume firmware will produce an exact maximum RPM.

### Q91 · Unified thermal monitoring

Should cooling decisions and diagnostics consider all relevant available temperature sensors instead of only CPU and GPU temperatures?

Potential sensors:

| Sensor | Purpose |
|---|---|
| CPU Tctl | CPU thermal management |
| CPU die temperature | Processor thermal observation |
| NVIDIA GPU temperature | GPU cooling |
| NVIDIA hotspot | Additional GPU thermal observation, if available |
| GPU memory temperature | Memory cooling, if available |
| Radeon iGPU temperature | Integrated graphics monitoring |
| NVMe temperatures | Storage thermal conditions |
| Battery temperature | Charging and battery diagnostics |
| ACPI thermal zones | Additional platform observations |
| Fan RPM | Cooling response verification |

**Decision:** Discover supported sensors dynamically, identify their source and report their availability.

Avoid treating unrelated or duplicate sensor readings as independent thermal constraints without understanding their meaning.

### Q92 · Thermal and power coordination

Should TUF Control understand that cooling and power configuration are dependent capabilities?

For example:

```text
Requested workload
  CPU: High sustained power
  GPU: High performance
  Cooling: Quiet

Validation:
  This combination has not been validated.
```

**Decision:** Evaluate cooling requirements as part of workload planning. If a requested power policy requires a particular cooling capability, verify it before applying the dependent settings.

If the cooling backend fails, don't blindly continue increasing power.

### Q93 · Shared thermal system awareness

Should we model CPU and GPU cooling as a shared physical system even though their fan curves are separately editable?

Increasing CPU power can affect GPU temperatures, and vice versa. A cooling configuration should therefore be validated against combined workloads, not only isolated CPU or GPU tests.

**Decision:** Treat both fans and processors as cooperating parts of the laptop's thermal system. Validate CPU-only, GPU-only and combined-load behavior before recommending a performance-oriented cooling preset.

### Q94 · Thermal protection hierarchy

Should we establish distinct levels of thermal response rather than relying on a single temperature threshold?

Conceptually:

```text
Normal
  └── Operate requested workload

Elevated
  └── Increase observation and report trend

Constrained
  └── Reduce eligible performance demands

Emergency
  └── Enter conservative recovery

Firmware protection
  └── Always authoritative
```

**Decision:** Use hardware-specific, validated thresholds, persistence windows and hysteresis. Respect firmware protection at all times.

The application should act conservatively before a critical condition where possible, but never claim to replace firmware-level thermal protection.

### Q95 · Cooling versus performance preference

Should users be able to specify whether a workload prioritizes quieter operation or sustained performance when approaching thermal constraints?

For example:

| Preference | Intended response |
|---|---|
| Quiet | Reduce performance demand earlier |
| Balanced | Balance cooling and performance |
| Performance | Permit more airflow within validated constraints |
| Efficiency | Favor throughput per unit of energy |

**Decision:** Make the preference influence eligible policy decisions without allowing it to override safety requirements.

A Quiet workload should generally reduce heat generation rather than simply suppressing airflow while maintaining the same power demand.

### Q96 · Thermal diagnostics

Should TUF Control distinguish why performance is constrained?

For example:

```text
CPU performance constrained

Possible contributing factors:
  Thermal limit           Not observed
  Sustained power limit   Active
  Fast PPT limit          Not observed
  External power          Available
  Boost                   Enabled
```

Or:

```text
GPU performance constrained

Reported reason:
  Power limitation

Other observations:
  Dynamic Boost service   Running
  GPU temperature         Normal
  GPU power ceiling       95 W
```

**Decision:** Expose actual throttle reasons when available, alongside relevant measurements.

When direct throttle information isn't available, label inferred explanations as hypotheses rather than proven causes.

### Q97 · Hardware-level fan activation verification

Should a custom cooling operation require verification of every relevant hardware attribute before being considered successful?

For your machine, that means checking:

```text
CPU
  8 temperature points
  8 PWM points
  1 activation flag

GPU
  8 temperature points
  8 PWM points
  1 activation flag
```

That's 34 relevant attributes for a complete custom-curve configuration.

**Decision:** Verify both fans, including activation state, directly through the discovered hardware interface. Account for PWM conversion precision, and independently report whether actual fan rotation has been observed.

Correct register values do not necessarily prove that a physical fan is spinning.

### Q98 · Cooling configuration invalidation

Should the controller automatically recheck cooling whenever another operation might invalidate custom curves?

Relevant events include:

- Platform profile changes.
- Power-source transitions.
- Sleep and resume.
- Firmware or driver reinitialization.
- Backend restarts.
- Unexpected fan-enable changes.

**Decision:** Maintain explicit dependencies between platform and cooling state. Reverify cooling after relevant events, even if the requested cooling preset itself hasn't changed.

Avoid unnecessary platform writes that could invalidate otherwise correct cooling settings.

### Q99 · Fan failure detection

Should TUF Control detect possible stalled fans or abnormal cooling responses?

Examples:

- Sustained elevated processor temperature with unexpected zero RPM.
- Commanded cooling changes without a corresponding observed response.
- A missing fan sensor.
- Repeatedly rejected curve activation.
- An unexpected transition to factory cooling.

**Decision:** Treat these as diagnostic signals requiring context, not automatic proof of mechanical failure.

Distinguish intentional fan-stop behavior, sleeping hardware, unavailable telemetry and possible cooling faults. Reduce dependent performance demands when cooling cannot be trusted.

### Q100 · Transactional cooling recovery

Should cooling changes be recoverable as a coordinated pair instead of independent CPU and GPU operations?

Example:

```text
CPU curve write      Successful
GPU curve write      Failed
```

Rather than leaving the machine with an unintentionally mixed configuration:

```text
1. Stop further dependent changes
2. Restore previously verified cooling if possible
3. Otherwise request factory cooling
4. Verify both fan states
5. Reduce power demand if cooling remains uncertain
6. Record and report the failure
```

**Decision:** Treat cooling as a coordinated transaction, even though the hardware writes occur sequentially. Never claim atomicity that the firmware doesn't provide.

## Battery and charging

### Q101 · Native battery management

Should battery charge management become our first completely native hardware-control feature, removing its dependency on asusd?

We have already demonstrated direct access to:

```text
/sys/class/power_supply/BAT1/charge_control_end_threshold
```

**Decision:** Implement native discovery, validated writes, independent readback, persistence and recovery. This is an excellent first end-to-end test of our future controller architecture.

Unlike the manual baseline experiment, the finished operation must go through TUF Control's own privileged executor.

### Q102 · Battery conservation presets

Should we provide explicit charging presets alongside a custom percentage?

| Preset | Charge limit | Intended use |
|---|---:|---|
| Desk | 60% | Primarily stationary use |
| Conservation | 80% | General plugged-in use |
| Extended mobility | 90% | More frequent portable use |
| Full capacity | 100% | Maximum available runtime |
| Custom | User selected | Individual preference |

**Decision:** Offer convenient presets without presenting any particular percentage as a universal battery-health guarantee.

I recommend preserving your previous **80% conservation preference** when we eventually migrate to managed operation. Keep the current clean baseline separate from that preference.

### Q103 · Charge-to-100% once

Should we implement a temporary charging override for when you're preparing to travel?

For example:

```text
Battery conservation                 80%

[Charge to 100% once]
```

After activation:

```text
Temporary full charge enabled

Normal limit                         80%
Temporary limit                     100%
Restore on                           Unplug
```

The upstream ASUS implementation already has a similar feature.

**Decision:** Preserve the permanent charge limit, temporarily request 100%, and restore the original limit when external power is disconnected, the override expires, or the user cancels it.

Make the override recoverable across daemon restarts and unexpected shutdowns.

### Q104 · Scheduled charging

Should TUF Control eventually support charging for a specific departure time?

Example:

```text
Tomorrow's departure             08:00
Normal charge limit                80%
Requested departure charge        100%

Until charging is required:
  Maintain conservation limit

Before departure:
  Temporarily allow full charging
```

**Decision:** **Yes, as an optional later feature.** Estimate charging time from actual observations and communicate uncertainty. Account for sleep, shutdown, charger availability and the possibility that the machine cannot wake itself to start charging.

Never promise a guaranteed departure percentage.

### Q105 · Charge threshold boundaries

Should we retain the current conservative 40–100% range until we have tested what your hardware actually accepts?

Our current TUF Control interface accepts 40–100%, while upstream ASUS software accepts 20–100%.

**Decision:** Keep 40–100% initially, with single-percentage precision where the hardware supports it. Expand the range only after validating the actual behavior.

Changing a limit below the current battery percentage should be explained as preventing further charging, not automatically discharging the battery.

### Q106 · Avoid simulated battery controls

Should we deliberately avoid presenting unsupported battery features as though they exist?

Examples:

- Independent charge-start threshold.
- Forced battery discharge.
- Direct battery bypass.
- Configurable charging current.
- Battery disconnect.
- Firmware fast-charge selection.

**Decision:** Expose them only when we establish an actual supported hardware interface.

In particular, don't simulate a charge-start threshold by repeatedly toggling the end threshold in a background loop unless we separately validate the need and behavior.

### Q107 · Dedicated battery dashboard

Should battery health receive its own management page instead of being limited to the main monitoring dashboard?

Proposed information:

```text
Battery
──────────────────────────────────────
Charge                         93%
Charge limit                  100%
Status                    Charging
Power source              External

Health
──────────────────────────────────────
Design capacity           5,675 mAh
Full-charge capacity      4,643 mAh
Capacity retention            81.8%
Cycle count             0 (unverified)

Electrical
──────────────────────────────────────
Voltage                        16.98 V
Current                         1.34 A
Estimated charging power       22.69 W
```

The example electrical power is derived from the captured voltage and current, not wall-socket consumption.

**Decision:** Show battery state, charging policy, electrical measurements, capacity estimates and confidence indicators. Clearly distinguish battery-side power from total laptop power consumption.

### Q108 · Long-term battery health history

Should TUF Control retain local historical battery-health observations?

For example:

```text
Capacity retention

100% ┤
 95% ┤
 90% ┤
 85% ┤        ●────●────●
 80% ┤                     ●────●
     └────────────────────────────
       Jan  Mar  May  Jul  Sep  Nov
```

Potential observations:

- Full-charge capacity.
- Design capacity.
- Estimated retention.
- Time spent at high charge.
- Time connected to external power.
- Significant charging sessions.
- Battery discharge rates.
- Battery temperature, if available.

**Decision:** Store low-frequency, bounded local observations separately from high-frequency telemetry. Allow exporting and clearing the history.

Avoid treating short-term changes in reported capacity as irreversible degradation.

### Q109 · Battery runtime estimates

Should we estimate remaining runtime using observed discharge behavior rather than displaying only a percentage?

For example:

```text
Battery                  67%
Current discharge        14.2 W
Recent average           16.8 W
Estimated remaining      2h 55m – 3h 25m
```

**Decision:** Provide smoothed estimates with confidence ranges when sufficient data exists. Reset or adapt estimates following major workload, display or GPU-state changes.

Show insufficient data instead of a misleading countdown while power consumption is changing rapidly.

### Q110 · Battery efficiency diagnostics

Should the application help explain why the laptop might consume more battery than expected?

Potential indicators:

```text
Battery efficiency
────────────────────────────────────
Dedicated GPU active                High impact
Display running at 165 Hz           Possible impact
CPU boost enabled                   Workload dependent
Background GPU activity             Detected
Cooling activity                    Moderate
Current battery discharge           24.1 W
```

**Decision:** Highlight measurable contributors, identify preventable GPU wakeups, and offer relevant actions. Avoid presenting speculative per-component wattage or attributing battery drain to a process without reliable evidence.

### Q111 · Detailed power-source model

Should we replace the existing three numerical source states with a richer representation?

Current:

```text
0 = Battery
1 = USB-C
2 = Other AC
```

Proposed:

```text
Battery
Conventional AC
USB-C PD
USB-C other
Multiple external sources
External source, unidentified
Transitioning
Unknown
```

Each source could carry additional observations:

```yaml
connected: true
external_power_available: true
connector: usb_c
protocol: usb_pd
negotiated_voltage_v: unknown
negotiated_current_a: unknown
available_input_w: unknown
confidence: partial
```

**Decision:** Distinguish physical connection, reported input availability, charging behavior and actual power capability.

Unknown or conflicting source data must remain explicit rather than silently selecting the highest-performance policy.

### Q112 · USB-C power classes

Should workloads eventually support different policies depending on the verified capabilities of the connected USB-C charger?

For example:

| Available input | Potential policy |
|---|---|
| Unknown | Conservative USB-C |
| Limited | Light desktop |
| Moderate | Development |
| Higher capacity | Validated performance policy |

**Decision:** Use validated negotiated input information where available, rather than hardcoding assumptions about the charger.

Do not equate advertised charger capacity with the laptop's available CPU and GPU budget. Account for charging demand and other system consumption.

### Q113 · Simultaneous charger handling

Should we explicitly test and model what happens when conventional AC and USB-C power are connected simultaneously?

Our existing implementation automatically prioritizes USB-C whenever any UCSI source reports online.

That could incorrectly select a constrained USB-C workload even when a conventional charging connection is supplying the laptop.

**Decision:** Detect simultaneous connections and investigate actual firmware behavior. Do not assume either source is authoritative until we have reliable evidence.

If effective source selection cannot be determined, use a conservative policy and explain the ambiguity.

### Q114 · Charging-event stabilization

Should we distinguish immediate power-loss protection from slower performance upgrades when handling charger events?

Example:

```text
AC unplugged
  → Immediately stop assuming AC power availability
  → Enter conservative transition policy
  → Confirm new source
  → Resolve battery workload

AC connected
  → Detect connection
  → Wait for stable source information
  → Verify available input
  → Allow eligible performance workload
```

**Decision:** Performance reductions should not be unnecessarily delayed by a long debounce window. Performance increases should wait until the new source is sufficiently established.

This also addresses the underlying weakness behind our previous systemd timer failure.

### Q115 · Low-battery performance management

Should TUF Control support optional battery-level-based performance restrictions in addition to ordinary power-source workloads?

Illustrative behavior:

| Battery level | Policy |
|---|---|
| Above 40% | Normal battery workload |
| 20–40% | Optional efficiency preference |
| 10–20% | Conservative power policy |
| Below 10% | Emergency conservation |

**Decision:** Make thresholds configurable, use hysteresis, and allow conservative low-battery behavior without silently changing unrelated preferences.

Keep desktop and system-level critical battery actions coordinated with the existing operating system.

### Q116 · Retain UPower

Should we keep UPower and the desktop's normal battery reporting infrastructure rather than attempting to replace every power-related service?

UPower provides battery information to other desktop applications and participates in critical power handling. It is not equivalent to LACT or asusd as a tuning manager.

**Decision:** TUF Control should own battery tuning and performance policy, while retaining compatible system telemetry and critical battery infrastructure.

We should explicitly identify any overlapping charging controls before assuming a service is entirely passive.

### Q117 · Charging policy independent of performance policy

Should the battery charge threshold remain unchanged when switching workloads unless the user explicitly creates a charging rule?

For example:

```text
Current limit: 80%

Gaming       → 80%
Compile      → 80%
Silent       → 80%
Battery      → 80%
Travel       → Temporary 100% only if explicitly configured
```

**Decision:** Battery conservation is primarily a machine preference. It should survive workload switches, daemon restarts and ordinary power-source changes.

This also means that restoring CPU and GPU tuning to stock should not automatically erase an intentional battery conservation preference unless the user selects a comprehensive reset.

## Display, lighting and ASUS controls

### Q118 · Native display management page

Should TUF Control provide a dedicated display page rather than exposing only a 60/165 Hz selection?

Proposed scope:

- Internal panel identification.
- Connected output discovery.
- Supported resolutions.
- Supported refresh rates.
- Current refresh rate.
- Brightness.
- Variable refresh rate.
- Panel overdrive.
- Current display-driving GPU.
- Display power behavior.

**Decision:** Centralize laptop-specific display management while leaving desktop layout, window placement and unrelated compositor preferences to Niri.

### Q119 · Dynamic display discovery

Should we remove hardcoded resolution, connector and refresh-rate assumptions from TUF Control?

Our current implementation directly constructs requests for:

```text
2560x1440@60.000
2560x1440@165.003
```

Although correct for your current internal panel, this is unnecessarily restrictive.

**Decision:** Discover supported modes through Niri IPC, identify the internal panel independently of its connector name, and use the exact advertised refresh rate.

Revalidate display capabilities after GPU switching, hotplug and resume.

### Q120 · Power-aware refresh switching

Should the internal panel support automatic refresh-rate policies independently of other workload settings?

For example:

```text
Conventional AC       165 Hz
USB-C                 Configurable
Battery                60 Hz
Gaming                165 Hz
Video playback        Configurable
```

**Decision:** Allow global power-source defaults and explicit workload overrides. Preserve manual overrides according to the policy rules we establish in the automation round.

Use the session agent so that display switching works without the GUI open.

### Q121 · Variable refresh rate management

Should we integrate Niri's VRR support directly into the workload system?

Your current internal panel reports VRR support, but VRR is disabled.

Potential policies:

| Mode | Behavior |
|---|---|
| Disabled | Fixed refresh behavior |
| Enabled | Request VRR |
| On demand | Let compositor policy determine activation |
| Preserve | Leave existing behavior unchanged |

**Decision:** Expose supported modes through Niri and verify the compositor-reported state.

Keep VRR disabled by default during migration until we've tested behavior with your NVIDIA driver, desktop and games. Don't assume advertised support guarantees a flicker-free experience.

### Q122 · Panel overdrive management

Should we take direct ownership of ASUS panel overdrive?

Your machine exposes:

```text
panel_overdrive/current_value = 1
panel_overdrive/possible_values = 0;1
```

Potential policy:

```text
Gaming          Enabled
Desktop         User preference
Battery         User preference
```

**Decision:** Implement native firmware-attribute access with readback verification. Preserve your existing enabled preference initially, and allow explicit workload overrides.

Do not assume that disabling overdrive meaningfully improves battery life without measurements.

### Q123 · Brightness ownership

Should TUF Control become the authority for automatic brightness policy while retaining compatibility with your existing Noctalia brightness controls?

Your current setup already has a Niri script that discovers the active internal panel and adjusts brightness through Noctalia.

**Decision:** Integrate rather than unnecessarily replace working desktop controls. Manual brightness changes should be respected, not immediately overwritten by a daemon.

Automatic brightness targets should only apply when explicitly configured.

### Q124 · External monitor support

Should TUF Control recognize external displays and allow hardware-policy decisions based on their presence without taking over the entire display layout?

For example:

```text
External monitor connected
  → Allow desktop workload selection
  → Preserve Niri output arrangement
  → Identify which GPU drives each output
  → Avoid unnecessary internal panel changes
```

**Decision:** Support connected-display awareness, output-specific refresh policies and diagnostics. Leave resolution arrangement, scaling and workspace configuration under Niri unless explicitly requested.

Never blindly apply internal-panel settings to an external display.

### Q125 · Display change rollback

Should potentially disruptive display operations include automatic timed rollback?

For example:

```text
Display configuration changed

2560 × 1440 @ 165 Hz

Keep these settings?

[Keep]  [Revert]                     15s
```

**Decision:** Use timed rollback for unverified or potentially disruptive mode changes. Previously validated routine refresh transitions may proceed without repeated confirmation, provided the output remains available and the result can be verified.

Never automatically disable the only working display.

### Q126 · Native ASUS lighting backend

Should we replace asusd's keyboard lighting management with direct Linux LED and ASUS keyboard interfaces?

Your machine already exposes brightness, RGB mode and lighting power-state controls.

**Decision:** Implement a narrow FA507UI-specific native backend, retain your existing lighting configuration during migration, and verify supported commands individually.

This removes another reason to keep asusd running.

### Q127 · Complete RGB editor

Should TUF Control include an integrated lighting editor covering the five effects declared for your keyboard?

Proposed interface:

```text
Keyboard Lighting
────────────────────────────────────
Brightness       Off  Low  Med  High

Effect           Static            ▼

Color            ■ #252525

Speed            Slow  Medium  Fast

[Preview]          [Save]    [Apply]
```

Features:

- RGB color picker.
- Hexadecimal color input.
- Numeric RGB editing.
- Effect selection.
- Supported effect speeds.
- Brightness levels.
- Reusable lighting presets.
- Restore previous lighting.

**Decision:** Implement the effects actually supported by the machine. Don't expose fictional per-key controls, zones or effect parameters.

### Q128 · Lighting power-state controls

Should users independently configure keyboard lighting behavior during each supported machine power state?

```text
Keyboard lighting

Boot              Enabled
Awake             Enabled
Sleep             Disabled
Shutdown          Disabled
```

**Decision:** Expose boot, awake, sleep and shutdown preferences where independently supported.

Upstream code raises questions about independent shutdown control on TUF hardware, so that capability must remain unverified until physically tested.

### Q129 · Workload-specific lighting

Should workloads optionally apply lighting presets?

For example:

| Workload | Lighting |
|---|---|
| Silent | Off |
| Balanced | Dim white |
| Compile | Blue |
| Gaming | Red |
| Render | Orange |
| AI | Purple |

**Decision:** **Yes, optionally.** Preserve the global keyboard preference by default. Users can explicitly associate a lighting preset with a workload.

Lighting should never be required for a performance workload to succeed.

### Q130 · Automatic lighting behavior

Should TUF Control support optional lighting automation based on power source, inactivity and session state?

Examples:

- Reduce keyboard brightness on battery.
- Turn off lighting after configurable inactivity.
- Restore lighting on input.
- Disable sleep lighting.
- Preserve manually selected brightness.

**Decision:** Implement it through the session agent and hardware controller, using existing idle notifications where available.

Avoid raw keyboard monitoring or collecting user input. Don't wake the machine solely to update lighting.

### Q131 · Write-only hardware semantics

Should lighting controls explicitly distinguish between an observed hardware value and the last requested configuration?

For example:

```text
Brightness
  Requested: Medium
  Observed:  Medium
  Status:    Verified

RGB color
  Requested: #252525
  Observed:  Unavailable
  Status:    Command accepted
```

**Decision:** Never present cached RGB values as physical readback.

For capabilities without readback, support explicit visual confirmation during hardware validation and maintain a separate last-known request.

### Q132 · Replace the dedicated Armoury Crate key binding

Should the physical ASUS key become the primary shortcut for opening TUF Control?

Current:

```text
Armoury Crate key
        ↓
ROG Control Center
```

Proposed:

```text
Armoury Crate key
        ↓
TUF Control
```

**Decision:** Replace the existing Niri binding during managed deployment, using proper single-instance activation or window toggling rather than killing processes with `pkill`.

The key should bring TUF Control to the foreground if it is already running.

### Q133 · Native performance-mode hotkey integration

Should the laptop's performance-mode key cycle through configurable TUF workloads instead of independently changing ASUS platform modes?

Possible configuration:

```text
Fn + Performance key

Silent
   ↓
Balanced
   ↓
Gaming
   ↓
Silent
```

Or a user-defined sequence:

```text
Battery Coding → Development → Compile
```

**Decision:** **Yes, where interception is reliable.** First establish whether the firmware itself performs a platform change in addition to emitting a key event.

If it does, reconcile that behavior rather than blindly triggering a second mode change.

### Q134 · Keyboard lighting hotkeys

Should keyboard backlight hotkeys be integrated into TUF Control's state management?

The ASUS WMI input device advertises keyboard illumination up and down events, among other hardware keys.

**Decision:** Preserve native brightness-key responsiveness. Observe firmware-performed changes and update the controller's state rather than applying a duplicate adjustment.

Where a key only generates an event, provide a configurable action through the session agent.

### Q135 · Customizable ASUS key actions

Should users be able to assign supported ASUS-specific keys to TUF Control actions?

Potential actions:

- Open the control center.
- Show quick settings.
- Cycle workloads.
- Toggle refresh rate.
- Cycle lighting presets.
- Toggle battery conservation.
- Start temporary maximum cooling.
- Show the hardware monitor.

**Decision:** Provide a limited set of typed, supported actions.

Leave volume, microphone, touchpad, media playback and ordinary desktop shortcuts under existing desktop control unless the user explicitly remaps them.

Do not turn TUF Control into another general-purpose keyboard remapper.

### Q136 · Dedicated ASUS hardware page

Should TUF Control provide a consolidated page for supported laptop-specific firmware features?

Potential controls include:

| Feature | Current evidence |
|---|---|
| Platform profile | Available |
| Panel overdrive | Available |
| GPU MUX | Available through coordinated backend |
| dGPU disable | Firmware interface present |
| Battery charge threshold | Available |
| Keyboard RGB | Interface present |
| NVIDIA Dynamic Boost attributes | Present, reads previously failed |
| ASUS PPT controls | Present, reads previously failed |
| Boot sound | Not exposed on this machine |

**Decision:** Organize these capabilities by purpose, with an optional advanced hardware inspector.

Expose supported functionality normally, explain unavailable controls, and avoid duplicating dangerous raw firmware switches that should instead be coordinated through a higher-level operation.

### Q137 · Hardware capability diagnostics

Should the application provide an advanced inspector showing exactly how each laptop-specific capability is implemented and verified?

For example:

```text
Panel overdrive
────────────────────────────────────────
Backend           ASUS Armoury
Access            Native
Readable          Yes
Writable          Advertised
Write verified    Not tested
Current value     Enabled
Owner             Unmanaged
```

This could also show:

- Backend version.
- Required permissions.
- Hardware interface.
- Supported values.
- Current ownership.
- Last verification.
- Known conflicts.
- Recovery availability.

**Decision:** Make this available to advanced users and through the CLI, without cluttering the normal control interface.

This will be especially useful when kernel or BIOS updates change ASUS hardware behavior.

## Automation and overrides

### Q138 · Manual control always wins

Should an explicit user selection take precedence over ordinary automation until its defined expiration condition?

Example:

```text
Automatic selection: Gaming
User selects: Silent

Result:
  Silent remains active.
  Automation does not immediately switch back to Gaming.
```

**Decision:** Manual intent takes precedence over ordinary application, schedule and power-source rules.

Hardware safety, unavailable capabilities and physical power constraints remain authoritative. A manual selection cannot force an unsafe configuration.

### Q139 · Explicit operating modes

Should TUF Control provide clearly defined operating modes rather than a single automation checkbox?

| Mode | Behavior |
|---|---|
| Stock | Relinquish performance tuning to firmware and drivers |
| Manual | Apply explicitly selected workloads |
| Automatic | Select workloads through configured rules |
| Pinned | Retain a selected workload until explicitly released |
| Paused | Temporarily suspend ordinary automatic changes |
| Recovery | Restrict operation following a failure |

**Decision:** Define these as explicit behaviors with visible transitions. Internally, distinguish the underlying policy mode from temporary overrides and recovery restrictions so they can coexist without ambiguity.

The dashboard should always communicate what is controlling the machine.

### Q140 · Automation disabled by default

Should a fresh installation initially observe the laptop without automatically managing performance?

Proposed first-run behavior:

```text
Welcome to TUF Control

Hardware discovery          Complete
Current hardware state      Captured
Automatic tuning            Disabled
Existing managers           Detected

[Inspect system]
[Configure ownership]
[Enable management]
```

**Decision:** Installation alone should not silently change CPU boost, power limits, charging preferences, fan curves or GPU tuning.

This explicitly changes the current boot behavior, which disables boost during initialization.

### Q141 · Explain every automatic decision

Should every automatic workload selection include a human-readable explanation?

For example:

```text
Gaming is active

Selected because:
  • Steam game window detected
  • Conventional AC connected
  • No manual override
  • Gaming rule has priority 80

Other matching rules:
  • External monitor — priority 40
  • AC default — priority 10
```

**Decision:** The user should be able to answer “Why is this workload active?” without inspecting journal logs or reading configuration files.

Provide corresponding CLI diagnostics:

```bash
tufctl explain
```

### Q142 · Application-based workload switching

Should users be able to associate applications with workloads?

Examples:

| Application | Workload |
|---|---|
| A particular Steam game | Gaming |
| Blender | Render |
| Local AI frontend | AI |
| Code editor | Development |
| Browser | Balanced |
| Video player | Media |

**Decision:** Support explicit application associations using stable application identifiers where available.

Do not automatically classify every application or assume that opening Steam means a game is running.

### Q143 · Running versus focused applications

Should application rules distinguish between an application being open and being actively focused?

Consider:

```text
Game running
    ↓
Alt-tab to browser
    ↓
Return to game after 10 seconds
```

Immediately switching to Balanced and back would be disruptive.

Proposed conditions:

| Condition | Meaning |
|---|---|
| Running | Matching application exists |
| Focused | Matching application has focus |
| Recently focused | Within a configurable grace period |
| Fullscreen | Matching application occupies a fullscreen context, where detectable |
| Closed | Last matching instance has exited |

**Decision:** Allow the user to choose the appropriate activation condition.

Gaming and long-running applications should generally remain active while running, with configurable grace periods. Focus-only rules should be deliberate.

### Q144 · Headless workload detection

Should TUF Control support activities that don't have their own desktop windows?

For your use cases, examples include:

```text
cargo build
cargo test
nix build
nixos-rebuild
ffmpeg
Blender background rendering
Local LLM inference
```

**Decision:** Support explicit command wrappers, process-group or systemd-scope tracking, and narrowly configured process detection where appropriate.

Prefer explicit execution contexts over guessing from arbitrary process names or collecting full command lines.

### Q145 · Workload-aware command execution

Should the CLI support running a command under a temporary workload?

Examples:

```bash
tufctl run compile -- cargo build --release
```

```bash
tufctl run render -- blender -b project.blend -a
```

```bash
tufctl run ai -- llama-server ...
```

The controller would:

1. Request the temporary workload.
2. Confirm whether it can be applied.
3. Run the supplied command as the calling user.
4. Track its lifetime.
5. Release the temporary policy when it finishes.
6. Reevaluate the appropriate previous policy.

**Decision:** This would provide deterministic automation for development and compute workloads without requiring continuous process scanning.

The privileged daemon must never execute arbitrary user-supplied commands as root.

### Q146 · Steam and gaming integration

Should TUF Control support a dedicated game-launch integration alongside normal application rules?

For example, Steam launch options could eventually use:

```bash
tufctl run gaming -- %command%
```

Or a game-specific workload:

```bash
tufctl run cyberpunk -- %command%
```

**Decision:** Support Steam launch integration through the general workload execution facility, including game-specific associations.

Avoid creating a separate game launcher or requiring Steam-specific automation for ordinary applications.

### Q147 · Resource-utilization triggers

Should automation optionally respond to sustained CPU or GPU utilization rather than only application identity?

Example:

```text
CPU utilization above 85%
For at least 30 seconds
Connected to conventional AC
No manual override
    → Sustained Compute
```

**Decision:** **Yes, as an advanced opt-in trigger.** Require sustained conditions, separate entry and exit thresholds, cooldowns and an explanation of what triggered the change.

Avoid unstable feedback loops where selecting a workload changes utilization enough to immediately invalidate its own rule.

Do not enable utilization-based switching by default.

### Q148 · Environmental triggers

Should automation support conditions beyond application and charger detection?

Potential triggers:

- Battery percentage.
- External display connected.
- Lid open or closed.
- Desktop session locked or unlocked.
- User inactivity.
- Time of day.
- Day of week.
- Sleep and resume.
- GPU availability.
- Manual hardware shortcut.
- Benchmark session.

**Decision:** Implement these as typed, capability-aware conditions. Unsupported conditions should be unavailable or visibly inactive.

Do not independently override the operating system's lid-close, suspend or critical battery behavior.

### Q149 · Composable automation rules

Should users be able to combine multiple conditions into a single rule?

For example:

```yaml
name: Gaming on AC

when:
  all:
    - power_source: conventional_ac
    - application_running: steam-game
    - battery_above: 20

then:
  workload: gaming

priority: 80
```

Or:

```yaml
name: Quiet evenings

when:
  all:
    - time_between: ["22:00", "07:00"]
    - session: active

then:
  workload: silent

priority: 30
```

**Decision:** Support simple visual rules initially, with advanced `all`, `any` and `not` condition groups.

Keep rules declarative and bounded. No arbitrary embedded scripting or shell commands.

### Q150 · Deterministic priority hierarchy

Should the controller use an explicit policy precedence model?

My proposed hierarchy, highest priority first:

```text
1. Firmware protection and physical constraints
2. Emergency recovery and safety restrictions
3. Exclusive hardware validation or benchmark session
4. Explicit manual overrides and pinned selections
5. Explicit command-scoped workload requests
6. Application and other automatic rules
7. Power-source defaults
8. Stock / configured fallback
```

Ordinary automation cannot override a manual selection.

An explicit request that conflicts with an existing exclusive session requires resolution rather than silently stealing control.

**Decision:** Make precedence deterministic, explainable and consistent across GUI, CLI, hardware shortcuts and automation.

Within a priority level, use explicit rule priority and stable ordering rather than whichever event happened most recently.

### Q151 · Single winning workload

When multiple automation rules match simultaneously, should one primary workload win rather than automatically merging unrelated workloads?

Example:

```text
Game running               → Gaming
Background compilation     → Compile
External monitor connected → Desktop
```

Automatically combining their CPU limits, GPU settings and cooling requirements could produce an untested configuration.

**Decision:** Select one primary workload through deterministic priority. Allow explicitly declared, compatible overrides for individual domains, but do not implicitly combine independent performance workloads.

This keeps behavior understandable and validation tractable.

### Q152 · Automation stability and cooldowns

Should rules have configurable activation delays, release delays and minimum active durations?

Illustrative defaults:

| Event | Possible behavior |
|---|---|
| Game launched | Activate after a short confirmation |
| Game loses focus | Retain workload |
| Game exits | Wait briefly before releasing |
| USB-C connected | Wait for stable negotiation |
| External power lost | Immediately apply protective constraints |
| CPU load spike | Ignore short bursts |
| Rapid application switching | Avoid repeated hardware writes |

**Decision:** Use appropriate stabilization for each trigger rather than one universal timer.

Safety-related reductions must not be delayed by ordinary cooldown rules.

### Q153 · Explicit override duration

Should users be able to select how long a manual workload override remains active?

For example:

```text
Apply Gaming

○ Until the next power-source change
○ For 30 minutes
○ For 1 hour
○ Until logout
○ Until reboot
○ Until I change it
```

**Decision:** Make override lifetime explicit and observable.

For ordinary manual workload selection, I recommend defaulting to until the next power-source change, with pinning available for longer-lived intent.

### Q154 · Meaningful workload pinning

Should pinning preserve the selected workload identity across power-source changes while still adapting to the new source?

Example:

```text
Pinned: Gaming
Power source: Conventional AC
    → Gaming AC variant

Charger disconnected
    → Gaming battery variant
```

Rather than applying AC-only tuning on battery or silently abandoning Gaming.

**Decision:** A pin preserves the user's chosen workload, not unsafe hardware values.

If the workload has no valid variant for the new source, suspend the incompatible settings, apply eligible conservative behavior, and explain the restriction.

This gives `--pin` a useful and enforceable meaning.

### Q155 · Individual setting overrides

Should users be able to override a single setting without cloning or modifying the entire active workload?

Examples:

```text
Gaming active

Temporary overrides:
  CPU boost           Disabled
  Display refresh     60 Hz
  Keyboard brightness Low
```

The underlying Gaming workload remains unchanged.

**Decision:** Support explicit, independently expiring overrides with clear provenance.

Allow users to clear them individually, clear all, or deliberately save them into a workload.

Dependent safety requirements must still be evaluated.

### Q156 · Pause automation without resetting hardware

Should pausing automation leave the current eligible hardware configuration in place?

For example:

```text
Pause automation
├── 15 minutes
├── 1 hour
├── Until resume
├── Until reboot
└── Until manually resumed
```

**Decision:** Pausing should suspend ordinary automatic workload selection, not implicitly reset everything to stock.

Continue observing hardware, enforcing essential safety restrictions and reacting conservatively to power loss.

Provide separate actions for Stock, Recovery and stopping active management.

### Q157 · Resume reconciliation

Should waking from sleep trigger a full capability and state reconciliation instead of blindly reapplying the previous workload?

Resume can invalidate:

- CPU power limits.
- Boost.
- EPP.
- Custom fan curves.
- GPU tuning.
- Display settings.
- Power-source identity.
- Hardware availability.

**Decision:** Rediscover relevant hardware, allow dependencies to become ready, resolve current user intent and power conditions, compare actual state, then apply only necessary eligible changes.

Do not automatically reapply experimental settings without their separate authorization.

### Q158 · Automation simulation

Should users be able to test automation rules without changing hardware?

For example:

```bash
tufctl automation simulate \
  --source battery \
  --battery 35 \
  --application blender
```

Expected output:

```text
Matching rules

Render workload             Priority 70
Battery policy              Priority 20

Selected workload           Render
Selected variant            Battery

Restrictions
  AC-only GPU tuning unavailable
  Display refresh limited by policy

Hardware writes             None
```

**Decision:** Use the same policy resolver as the actual controller, with simulated inputs. Support testing complex combinations and explaining conflicts through both the GUI and CLI.

This should also become an important component of our automated regression tests.

### Q159 · Automation privacy

Should application detection and automation operate locally without retaining detailed personal application activity?

**Decision:** Store automation configuration and significant policy decisions, not a continuous history of window titles, command arguments, browsing activity or keyboard input.

Use application identifiers and narrowly scoped matching. Where potentially sensitive matching is explicitly configured, minimize its persistence in logs.

No cloud dependency or external telemetry.

### Q160 · Automation failure handling

Should repeated rule failures automatically suspend the affected rule rather than repeatedly attempting unsuccessful hardware operations?

Example:

```text
Gaming rule suspended

Reason:
  GPU tuning backend unavailable

Attempts: 3
Last successful activation: 14:32

Current action:
  Retaining verified safe configuration

[Inspect] [Retry] [Disable rule]
```

**Decision:** Use bounded retries, backoff, explicit failure states and selective suspension.

An unavailable display session shouldn't disable unrelated battery automation. A failed safety-critical operation, however, may require broader recovery.

## Benchmarks and stability

### Q161 · Integrated benchmark center

Should TUF Control include a dedicated benchmarking and stability-testing workspace instead of treating benchmarking as an external CLI utility?

Proposed sections:

```text
Benchmarks
├── Quick check
├── Performance
├── Efficiency
├── Stability
├── Thermal
├── Workload comparison
├── Experiments
└── Results history
```

**Decision:** Integrate the benchmark lifecycle, configuration, monitoring, cancellation, evidence and recovery into TUF Control. Keep the actual computational workloads isolated from the privileged hardware executor.

### Q162 · Separate benchmark objectives

Should we explicitly distinguish performance benchmarking, efficiency measurement, hardware verification and stability testing?

| Test type | Question answered |
|---|---|
| Verification | Did the hardware accept the setting? |
| Performance | How much useful work was completed? |
| Efficiency | How much energy did that work consume? |
| Stability | Did errors occur under the tested conditions? |
| Thermal | How did temperatures and cooling evolve? |
| Regression | Did behavior change since an earlier result? |

**Decision:** A faster result is not necessarily more efficient. A completed benchmark is not proof of stability. A successful hardware request is not proof of its physical effect.

These should have separate results and evidence.

### Q163 · Exclusive benchmark sessions

Should benchmarks acquire an exclusive management session that temporarily suspends conflicting automation?

```text
Start benchmark
       │
       ▼
Capture current state
       │
       ▼
Acquire exclusive session
       │
       ▼
Validate environment
       │
       ▼
Apply authorized test conditions
       │
       ▼
Execute and monitor
       │
       ▼
Restore eligible previous state
       │
       ▼
Verify and release
```

**Decision:** Prevent conflicting manual writes, application switching and ordinary automatic workload changes during controlled experiments.

Continue enforcing essential safety restrictions and abort when power or thermal conditions invalidate the experiment.

### Q164 · Benchmark privilege separation

Should benchmark computation run as the normal user, with privileged operations restricted to the controller?

Currently, the CLI delegates the entire external benchmark through sudo.

**Decision:** The controller should provide authorized hardware operations and restricted telemetry access. CPU computation, GPU rendering, compilation and external benchmark applications should not require root privileges.

Do not let an external benchmark definition become an arbitrary privileged command.

### Q165 · Built-in CPU benchmark suite

Should we provide multiple deterministic CPU workloads rather than one synthetic computation?

Potential categories:

| Test | Purpose |
|---|---|
| Single-thread | Responsiveness and boost behavior |
| Multi-thread | Sustained throughput |
| Integer computation | Integer execution stability |
| Floating-point computation | Numerical correctness |
| Vectorized computation | High-throughput processor paths |
| Compression | Mixed CPU and memory activity |
| Memory-intensive computation | Memory subsystem behavior |
| Variable-load computation | Frequency and power transitions |

**Decision:** Start with a small set of deterministic, correctness-checkable workloads. Add categories only when they exercise meaningfully different behavior.

Use established maintained implementations where appropriate rather than building a collection of arbitrary synthetic loops.

### Q166 · GPU benchmark suite

Should we integrate GPU-specific performance and stability workloads?

Potential categories:

- Graphics rendering.
- GPU compute.
- Memory bandwidth.
- VRAM correctness testing.
- Sustained GPU utilization.
- Clock and power behavior.
- Intermittent GPU load.
- Rendering correctness or artifact detection where reliable.

**Decision:** Support standardized, reproducible GPU workloads with known inputs and verifiable results where possible.

Keep graphics rendering and computation separate because GPU settings that complete one workload may fail another.

### Q167 · Combined CPU and GPU benchmarks

Should we explicitly test mixed workloads?

Our laptop shares cooling capacity and power-management infrastructure between the CPU and GPU.

Testing each independently cannot fully characterize gaming, rendering or AI workloads.

**Decision:** Include controlled mixed-load scenarios to evaluate power allocation, thermal interaction, CPU/GPU contention and Dynamic Boost behavior.

Introduce combined-load tests only after the individual hardware domains have demonstrated reliable monitoring and recovery.

### Q168 · Real-world compilation benchmarks

Should we provide dedicated developer-oriented benchmarks for your actual use cases?

For example:

```text
Rust compilation
├── Clean build
├── Incremental build
├── Dependency-heavy build
└── Test suite execution

Nix
├── Evaluation
└── Controlled local build
```

Potential measurements:

- Wall-clock completion time.
- CPU package energy.
- Average CPU power.
- Sustained frequencies.
- Peak temperature.
- Cooling response.
- Throughput per unit of energy.

**Decision:** Make compilation efficiency a first-class benchmark, particularly for your Rust and NixOS workflows.

Use reproducible, isolated build fixtures and controlled caches. Do not clean or modify personal repositories just to run a benchmark.

### Q169 · Gaming performance integration

Should TUF Control support recording performance during actual gaming sessions?

Potential metrics:

- Average FPS.
- Frame-time distribution.
- 1% low FPS.
- Frame-time spikes.
- CPU and GPU power.
- CPU and GPU utilization.
- Temperatures.
- Fan speeds.
- GPU power constraints.
- Energy per rendered frame where measurable.

**Decision:** Integrate with established frame-time measurement tools where available rather than building a proprietary game overlay from scratch.

Require explicit recording, respect game compatibility, and distinguish controlled benchmark scenes from ordinary gameplay recordings.

### Q170 · AI and compute benchmarking

Should we include local AI inference and GPU compute as first-class workload categories?

For example:

```text
Local inference
├── Model loading time
├── Prompt processing throughput
├── Token generation throughput
├── VRAM utilization
├── GPU energy
└── Sustained thermal behavior
```

**Decision:** Provide integrations for installed inference and compute runtimes using reproducible test inputs.

Record model and runtime configuration sufficiently to make comparisons meaningful, without retaining private prompts or personal model contents.

### Q171 · Controlled A/B comparisons

Should the controller support comparing two configurations while changing only the intended variables?

For example:

```text
Experiment: Compilation power efficiency

Configuration A
  CPU sustained limit: 25 W

Configuration B
  CPU sustained limit: 30 W

Unchanged
  Platform
  Cooling
  Boost
  EPP
  GPU policy
  Display
  Power source
  Benchmark input
```

**Decision:** Automatically show every difference between the configurations and identify uncontrolled changes that could invalidate the result.

Where multiple settings differ, label the comparison as a workload comparison rather than attributing the result to one setting.

### Q172 · Repeated measurements and statistical confidence

Should benchmark comparisons require more than one execution before recommending a configuration?

Illustrative result:

| Metric | Configuration A | Configuration B |
|---|---:|---:|
| Median completion | 102.4 s | 98.7 s |
| Median energy | 2,510 J | 2,860 J |
| Peak temperature | 76°C | 82°C |
| Run-to-run variation | 1.2% | 1.5% |
| Valid runs | 5 | 5 |

*Illustrative data only.*

**Decision:** Provide warm-up runs, repeated measurements, median and variability statistics, and confidence-aware comparisons.

Alternate or randomize comparison order where appropriate to reduce thermal and ordering bias. Do not declare a winner when differences are smaller than observed measurement variation.

### Q173 · Comparable starting conditions

Should the benchmark engine check environmental conditions before each run?

For example:

- Starting CPU and GPU temperatures.
- Active power source.
- Battery charging state.
- Platform profile.
- Cooling configuration.
- Boost state.
- EPP.
- Background utilization.
- GPU mode.
- Display configuration.
- Relevant driver versions.

**Decision:** Establish preconditions and cooldown windows for controlled comparisons.

If equivalent conditions cannot be achieved, report the experiment as inconclusive or non-comparable rather than silently accepting misleading measurements.

### Q174 · Energy measurement boundaries

Should we explicitly distinguish the energy measurement domains?

Our existing benchmark reads CPU package energy. That is not the same as total system energy.

| Measurement | What it represents |
|---|---|
| CPU package energy | Energy reported for the processor package |
| GPU energy | GPU-reported or integrated GPU power measurements |
| Battery energy | Energy entering or leaving the battery |
| System input energy | External supply measurements, if available |
| Wall energy | External power meter measurement |

**Decision:** Track measurement origin, units, availability, sampling method and limitations.

Never add partially overlapping energy measurements together or label CPU package efficiency as whole-laptop efficiency.

### Q175 · Results tied to exact hardware and software state

Should every benchmark record include a configuration fingerprint?

For example:

```yaml
machine:
  model: FA507UI
  bios: "313"
  cpu: Ryzen 9 8945H
  gpu: RTX 4070 Laptop

environment:
  kernel: 7.3.5
  nvidia_driver: 615.78.08
  supply: conventional_ac
  graphics_mode: dedicated

benchmark:
  name: rust-build
  version: 1
  repetitions: 5

configuration:
  workload_revision: 18
  resolved_settings: ...
```

**Decision:** Preserve enough sanitized metadata to reproduce and compare results after driver changes, BIOS updates, configuration changes and software upgrades.

Mark historical results as requiring revalidation when relevant conditions change.

### Q176 · Stability evidence rather than a stable/unstable checkbox

Should we represent stability as accumulated test evidence?

For example:

```text
Gaming Optimized
──────────────────────────────────────
Hardware verification       Passed
CPU correctness             Passed
GPU compute                 Passed
Mixed-load test             Not tested
Idle transitions            Not tested
Suspend/resume              Not tested
Unexpected resets           None recorded

Assessment:
Limited validation under tested conditions.
```

**Decision:** Avoid declaring an undervolt, overclock or custom power configuration universally stable.

Record the tested workload, duration, conditions, errors and remaining coverage gaps.

### Q177 · Multiple stability-test durations

Should we have different testing levels?

| Level | Purpose |
|---|---|
| Quick check | Detect obvious configuration failures |
| Standard | Broader correctness and sustained behavior |
| Extended | Longer-duration reliability evidence |
| Custom | Explicitly configured test coverage |

**Decision:** Provide understandable testing levels, with documented workloads, expected duration and limitations.

Do not pretend that a short test establishes long-term stability. Longer tests should also require suitable external power and monitoring conditions.

### Q178 · Idle and transition stability testing

Should our stability suite include low-load and changing-load conditions, not just maximum CPU and GPU utilization?

Potential scenarios:

```text
Idle → short CPU burst → idle
Single-thread → multi-thread → idle
GPU sleep → GPU workload → sleep
Low utilization → sustained utilization
Boost transition
Suspend → resume
Power-source transition
```

**Decision:** Some configurations can withstand sustained heavy computation while failing during light-load or voltage/frequency transitions.

Treat physical charger changes and suspend/resume as explicitly supervised tests, not actions the benchmark can initiate indiscriminately.

### Q179 · Detect silent computation errors

Should tests validate actual output rather than relying exclusively on successful process termination?

Examples:

- Deterministic expected results.
- Verified numerical tolerances.
- Compression/decompression round trips.
- Memory data comparisons.
- Application-specific correctness checks.
- Repeatable rendering output where appropriate.

**Decision:** A workload exiting successfully does not prove that its computation was correct.

Every correctness-capable benchmark should check results, and failures should immediately invalidate the affected experiment.

### Q180 · Hardware error and crash correlation

Should the benchmark controller correlate test results with relevant kernel and driver diagnostics?

Potential signals:

- Machine-check events.
- Hardware error reports.
- GPU driver resets.
- NVIDIA Xid errors.
- Thermal shutdown indicators.
- Unexpected process termination.
- Interrupted benchmark markers.
- Unclean shutdowns.

**Decision:** Collect narrowly scoped diagnostic information surrounding an authorized test.

Distinguish correlation from causation. A hardware error observed during a benchmark is significant, but the software shouldn't claim to know the exact cause without sufficient evidence.

### Q181 · Guided tuning experiments

Should TUF Control eventually help users compare a bounded set of tuning configurations?

For example:

```text
Experiment: Find efficient CPU power limit

Objective:
  Minimize energy per completed compilation

Candidates:
  15 W
  20 W
  25 W
  30 W
  35 W

Constraints:
  Validated cooling
  Unchanged power source
  Correct compilation result
  Approved operating range
```

**Decision:** Start with bounded, explicitly authorized experiments within established operating ranges.

Record every candidate, skip invalid configurations, and restore the previous eligible state after the experiment.

### Q182 · Separate experimental undervolt testing

Should undervolt and overclock experiments use a stricter authorization model than ordinary power-efficiency comparisons?

**Decision:** Require explicit experimental-mode authorization, a visible test plan, interruption recovery and conservative limits.

Never autonomously search for the point at which the laptop crashes. A failed experiment must stop the sequence rather than automatically continuing toward more aggressive settings.

CO acknowledgement must remain distinct from voltage verification.

### Q183 · Evidence-based recommendations

Should the benchmark center recommend configurations based on measured objectives?

For example:

```text
Compilation results
──────────────────────────────────────────
Fastest                     Configuration D
Most energy efficient       Configuration B
Lowest peak temperature     Configuration A
Best balanced result        Configuration C

Configuration C
  96% of fastest throughput
  19% less package energy
  8°C lower sampled peak
```

*Illustrative results.*

**Decision:** Present multiple meaningful choices rather than a single opaque optimization score.

Allow users to prioritize performance, energy, temperature or other validated objectives. Exclude failed or insufficiently tested candidates from recommendations.

### Q184 · No automatic adoption of experimental results

Should benchmark recommendations require user confirmation before becoming persistent workload settings?

**Decision:** Completing an experiment should never silently change the user's permanent tuning.

Provide:

```text
[Compare]
[Create workload]
[Update existing workload]
[Discard]
```

Saving a recommendation and applying it remain separate operations. Experimental automatic restoration requires independent approval.

### Q185 · Reliable test interruption recovery

Should benchmarking use the same durable transaction and recovery architecture as ordinary workload application?

Currently, our external benchmark stores its own interruption marker and resets CO to zero, potentially discarding a previous request.

**Decision:** Unify interruption handling, exclusive ownership, cancellation and recovery.

Capture the previous verified state and authorized intent. Restore it only when still eligible. If previous experimental settings cannot safely be restored, enter conservative recovery and explain what remains unresolved.

A GUI crash must not leave an uncontrolled benchmark running indefinitely.

### Q186 · Local benchmark results database

Should benchmark runs have a dedicated, searchable local history rather than only text logs?

Potential capabilities:

- Compare runs side by side.
- Filter by workload.
- Filter by BIOS, kernel and driver version.
- Plot performance versus power.
- Plot temperature and fan behavior.
- Identify regressions.
- Export JSON and CSV.
- Attach notes.
- Delete selected results.

**Decision:** Use a structured local results store with bounded high-frequency telemetry retention. SQLite is a reasonable candidate for benchmark history, subject to implementation needs, while keeping portable configuration in JSON.

Do not upload results automatically.

## Safety and recovery

### Q187 · Non-negotiable hardware protections

Should we establish a small set of safety invariants that no workload, automation rule, imported configuration or experimental setting can bypass?

Proposed invariants:

- Never bypass firmware thermal protections.
- Never apply unsupported hardware commands.
- Never continue dependent power increases after a required cooling failure.
- Never automatically retry a failed undervolt.
- Never apply hardware-specific tuning to an unidentified machine.
- Never claim successful restoration without appropriate evidence.
- Never activate an imported experimental configuration without renewed authorization.

**Decision:** These are controller invariants, not optional user preferences. Advanced mode expands available controls without removing fundamental protections.

### Q188 · Separate control authorization levels

Should the application classify controls by their potential consequences?

| Level | Examples |
|---|---|
| Standard | Refresh rate, battery threshold, keyboard lighting |
| Advanced | CPU power limits, EPP, custom cooling |
| Experimental | Negative CO, GPU V/F tuning, unvalidated operating ranges |
| Disruptive | MUX switching, operations requiring logout or reboot |
| Recovery | Restricted operations for returning to a conservative state |

**Decision:** Assign authorization requirements per capability and operation.

A user should not need repeated confirmation to change keyboard brightness, but changing an experimental GPU curve or initiating a disruptive graphics transition should receive appropriate treatment.

### Q189 · Experimental authorization per domain

Should CPU undervolting, GPU overclocking and other experimental features have separate authorization?

Currently we primarily have:

```text
allow_co
restore_co
```

The future model could distinguish:

```text
CPU Curve Optimizer
  Manual application        Allowed
  Automatic restoration     Disabled

GPU clock tuning
  Manual application        Allowed
  Automatic restoration     Disabled

GPU voltage curve
  Manual application        Allowed
  Automatic restoration     Disabled
```

**Decision:** Authorize each experimental capability separately, with manual application and automatic restoration as independent permissions.

Enabling CPU undervolting must not implicitly authorize GPU overclocking.

### Q190 · Trusted local access

Should we retain a restricted local user group for privileged hardware control while supporting less privileged monitoring access?

Proposed permissions:

| Operation | Access |
|---|---|
| Non-sensitive hardware monitoring | Authorized local session |
| Workload application | Trusted control user |
| Configuration editing | Trusted control user |
| Experimental tuning | Trusted user plus explicit authorization |
| System integration changes | Administrator |
| Emergency recovery | Trusted user or administrator |

**Decision:** Keep typed, narrowly scoped operations and local authentication. Do not grant general-purpose root access to the GUI or session agent.

The daemon should validate every request independently of whether the GUI already validated it.

### Q191 · Preflight validation before every transaction

Should a hardware operation be rejected before writing anything if its prerequisites are not satisfied?

Example:

```text
Gaming workload — Preflight

Machine identity                Passed
Power source                    Passed
CPU backend                     Available
Cooling backend                 Unavailable
GPU backend                     Unavailable
Recovery path                   Incomplete

Result: Application blocked
Hardware writes: None
```

**Decision:** Capture the execution plan, required capabilities, ownership, permissions, applicable limits and recovery feasibility before making the first tuning write.

Recheck volatile conditions during execution.

### Q192 · Required versus optional workload components

Should we explicitly classify which parts of a workload must succeed?

Example:

```yaml
required:
  - cpu
  - cooling
  - gpu_tuning

optional:
  - keyboard_lighting
  - display_refresh
```

A Gaming workload with unavailable GPU tuning should not misleadingly report full success.

**Decision:** Reject missing required dependencies during preflight. Handle optional failures separately and report partial success visibly.

Users may define whether a nonessential preference is required, but they cannot downgrade an actual safety dependency.

### Q193 · Durable transaction journal

Should the daemon record a recoverable transaction record before performing hardware writes?

Conceptual example:

```text
Transaction #184
──────────────────────────────────
Requested workload    Gaming
Previous state        Captured
Power source          AC
Platform              Balanced

Stages
  Preflight           Complete
  Platform            Complete
  Cooling             Complete
  CPU                 In progress
  GPU                 Pending
  Verification        Pending
```

**Decision:** Maintain enough durable information to identify an interrupted operation, determine which settings may have changed, and select appropriate recovery actions.

Keep the original failure and subsequent recovery attempts as distinct records.

### Q194 · Per-domain rollback

Should every writable hardware backend declare how it can recover from a partially completed operation?

For example:

| Domain | Potential restoration |
|---|---|
| CPU boost | Previous observed state |
| EPP | Previous per-policy values |
| CPU power limits | Eligible captured limits |
| CO | Zero request or explicitly eligible known request |
| Fan curves | Verified previous curves or factory cooling |
| GPU tuning | Previous verified settings or driver stock |
| Display | Previous valid mode |
| Charging | Previous threshold |
| RGB | Previous known request, potentially unverified |

**Decision:** Every backend should describe whether restoration is verified, best effort, unavailable or requires a reboot.

The transaction executor must not assume that every hardware operation is reversible.

### Q195 · No silent partial success

Should transaction outcomes explicitly distinguish complete success from incomplete application and failed recovery?

Proposed outcomes:

```text
Applied and verified
Applied with unverified settings
Applied with optional failures
Rejected before application
Cancelled and restored
Failed and restored
Failed and entered safe recovery
Recovery incomplete
Reboot required
```

**Decision:** The GUI, CLI and daemon should share these outcomes.

A green success banner should never hide an unsuccessful required GPU, cooling or power operation.

### Q196 · Separate recovery actions

Should TUF Control provide multiple clearly defined recovery operations instead of one generic reset button?

| Action | Purpose |
|---|---|
| Undo last change | Restore the previous eligible transaction state |
| Restore previous workload | Reapply a known eligible workload |
| Restore boot snapshot | Recover compatible pre-management settings from this boot |
| Return performance tuning to stock | Relinquish custom performance tuning |
| Safe recovery | Establish a conservative operating state |
| Reset configuration | Replace saved preferences without implicitly applying hardware |
| Emergency recovery | Recover independently of normal controller startup |

**Decision:** These are different operations with different consequences.

In particular, returning CPU and GPU tuning to stock shouldn't automatically reset battery conservation, keyboard color or unrelated desktop preferences.

### Q197 · Conservative safe recovery policy

Should we define a dedicated recovery policy that is independent of normal workloads?

Proposed intent:

```text
CPU
  Boost                     Disabled where supported
  Curve Optimizer           Zero requested
  Power limits              Conservative verified policy

GPU
  Experimental tuning       Removed where possible
  Overclock                 Reset where supported
  Voltage curve             Driver stock where supported

Cooling
  Custom curves             Disabled
  Firmware cooling          Requested and verified

Automation
  Performance automation    Disabled
  Experimental permissions  Revoked or suspended

Display and battery
  Preserve unrelated preferences
```

**Decision:** Safe recovery should prioritize reducing hardware demand and returning cooling to trusted behavior.

Do not hardcode arbitrary recovery wattages until we have validated them for the machine and its different power conditions.

If GPU or firmware restoration cannot be verified, report that explicitly.

### Q198 · Emergency recovery independent of normal configuration

Should recovery remain available even if the main configuration is corrupt, missing or incompatible?

Example:

```text
Configuration database invalid

Normal management disabled.

Available:
  [Inspect hardware]
  [Enter safe recovery]
  [Restore backup]
  [Export diagnostics]
```

**Decision:** The minimal recovery path should not depend on successfully loading user workloads, shared presets, configuration history or the GUI.

Keep invalid configuration available for diagnosis rather than silently deleting it.

### Q199 · Emergency recovery independent of the main daemon

Should we provide a minimal recovery executable that can operate when `tuf-controld` itself is broken?

For example:

```bash
sudo tuf-recover inspect
sudo tuf-recover safe
```

This would use the same validated hardware backend primitives but avoid normal automation and workload resolution.

**Decision:** Make it a minimal offline recovery tool with exclusive hardware access, explicit model checks and conservative operations.

It must coordinate with systemd and the hardware lock so it cannot race a still-running controller. It should not become a second everyday management application.

### Q200 · Recovery boot environment

Should we maintain a permanent selectable NixOS recovery environment in addition to our baseline and managed environments?

```text
NixOS
├── Normal
├── TUF Control — Baseline
├── TUF Control — Managed
└── TUF Control — Recovery
```

The distinction:

- **Baseline:** Observe normal firmware and driver behavior without tuning.
- **Managed:** Run the full controller.
- **Recovery:** Prevent automatic tuning and offer minimal repair operations.

**Decision:** Ensure a broken configuration or problematic auto-applied workload cannot make the only available boot environment unusable.

Retain ordinary NixOS generation rollback as an additional escape route.

### Q201 · Unclean shutdown lockout

Should an unexpected shutdown while experimental tuning is active suspend automatic restoration of the affected experimental settings?

For example:

```text
Unexpected shutdown detected

Previously active:
  CPU Curve Optimizer       -20 requested
  GPU memory offset         +500 MHz requested

Automatic experimental restoration suspended.
```

**Decision:** Require review and explicit reauthorization before reinstating affected experimental tuning.

An unrelated power loss doesn't prove the tuning caused the shutdown, so record the event as an interruption rather than automatically labeling the configuration unstable.

### Q202 · Failed workload quarantine

Should repeatedly unsuccessful workloads be temporarily excluded from automatic selection?

For example:

```text
Gaming Optimized — Automatic selection suspended

Reason:
  Three consecutive GPU verification failures

Available actions:
  Review failures
  Edit workload
  Run validation
  Retry manually
```

**Decision:** Quarantine the affected workload revision or experimental configuration, not every workload on the laptop.

A changed revision should still require appropriate verification rather than automatically inheriting a previous revision's stability evidence.

### Q203 · Daemon watchdog and operation deadlines

Should we provide bounded execution deadlines and watchdog supervision?

Potential protections:

- Per-backend operation timeouts.
- Maximum transaction duration.
- Benchmark cancellation deadlines.
- Event queue limits.
- Deadlock detection.
- Service restart limits.
- Crash-loop detection.
- Hardware verification attempt limits.

**Decision:** No external hardware helper or stalled client should indefinitely block the entire controller.

Timeouts must leave durable evidence that hardware state might be uncertain. Killing a process is not equivalent to rolling back its hardware changes.

### Q204 · Emergency operations take priority

Should recovery requests be able to interrupt ordinary queued operations and request cooperative cancellation of an active transaction?

Currently a recovery request can immediately return a busy error if another transaction or benchmark owns the lock.

**Decision:** Recovery should have the highest executable priority, subject to safe interruption boundaries.

Cancel queued work, stop benchmark computation, prevent new ordinary writes and establish exclusive control before performing recovery.

Never solve a busy lock by allowing two concurrent hardware writers.

### Q205 · Persistence failure handling

Should the controller refuse to begin advanced tuning when it cannot reliably persist recovery information?

Examples:

- Disk full.
- Read-only filesystem.
- Failed synchronization.
- Invalid recovery directory permissions.
- Corrupt transaction journal.
- Unavailable state directory.

**Decision:** If the controller cannot reliably record a hazardous operation, it should not initiate it.

Emergency demand-reducing operations should remain available through the minimal recovery path, even when normal persistence is unavailable.

### Q206 · Timed confirmation for experimental changes

Should selected experimental operations require a keep-or-revert confirmation period?

For example:

```text
GPU tuning applied

Confirm before automatic restoration:

        00:25

[Keep settings]    [Revert now]
```

**Decision:** Use appropriate confirmation windows for reversible experimental changes, with the timer maintained by the controller rather than the GUI.

Be honest about the limitation: a timeout cannot recover a computer that has frozen completely, which is why boot recovery and interruption markers remain necessary.

### Q207 · Explicit acknowledgement of potentially disruptive actions

Should operations involving logout, reboot, interrupted GPU applications or experimental instability always display their consequences beforehand?

For example:

```text
Switching to Hybrid graphics

This operation requires:
  • A reboot
  • Reinitialization of graphics devices

Unsaved application work may be lost.

[Cancel]           [Prepare transition]
```

**Decision:** Never silently terminate applications, reboot the machine, log out the user or initiate a potentially disruptive graphics transition.

Preparation, request acceptance, pending transition and completed transition should be separate states.

### Q208 · Recovery diagnostics bundle

Should TUF Control provide a single command to collect relevant diagnostic evidence?

```bash
tufctl diagnostics export
```

Potential contents:

- Hardware and firmware identification.
- Backend availability.
- Ownership conflicts.
- Sanitized configuration.
- Relevant transaction records.
- Recovery results.
- Relevant service states.
- Recent hardware errors.
- Capability matrix.
- Software versions.

**Decision:** Produce a local, reviewable diagnostic archive with sensitive data removed by default.

Exclude credentials, unrelated system logs, personal application activity and identifying information not necessary for diagnosis. Never upload automatically.

### Q209 · Failure-injection testing

Should every new hardware backend have automated tests covering recovery failures, not just successful execution?

Examples:

```text
✓ Hardware interface disappears
✓ Write succeeds but readback differs
✓ Only the first fan curve applies
✓ Power source changes mid-transaction
✓ GPU becomes unavailable
✓ Backend process times out
✓ Configuration cannot be saved
✓ Daemon terminates during application
✓ Resume invalidates hardware settings
✓ Recovery itself fails
```

**Decision:** Build deterministic fake hardware and fault-injection tests into the architecture.

Prove how the software behaves during partial failure before performing equivalent approved live hardware tests.

### Q210 · Recovery readiness as a release requirement

Should we prohibit declaring a backend fully supported or retiring its previous management daemon until its recovery path has been demonstrated?

For example:

| Capability | Read | Write | Verify | Recover | Eligible for takeover |
|---|---|---|---|---|---|
| Battery threshold | Yes | Yes | Yes | Pending | Not yet |
| CPU boost | Yes | Pending | Pending | Pending | Not yet |
| Fan curves | Yes | Pending | Partial | Pending | Not yet |
| GPU offsets | Yes | Pending | Pending | Pending | Not yet |

**Decision:** Require appropriate restoration evidence, not just successful writes.

For inherently unobservable capabilities, document the limitation, establish an alternative recovery procedure, and require explicit acceptance before considering the capability supported.

## GUI and CLI

### Q211 · Keep native Rust and GPUI

Should we continue using GPUI as the primary interface framework rather than migrating to a web frontend, Electron, Tauri or another toolkit?

**Decision:** Keep the existing native Rust direction. Build a reusable component system on top of GPUI and evaluate accessibility, rendering performance and hardware compatibility as explicit requirements.

Avoid introducing an additional frontend technology stack without a demonstrated need.

### Q212 · Visual identity

Should TUF Control have its own understated, professional visual identity rather than imitating Armoury Crate's gaming-oriented aesthetic?

My proposed direction:

| Element | Direction |
|---|---|
| Background | Deep neutral charcoal |
| Surfaces | Subtle contrasting layers |
| Primary accent | Existing mint or teal |
| Typography | Clean, readable sans-serif |
| Numeric values | Tabular or monospace figures |
| Borders | Subtle, consistent |
| Animations | Short, functional and optional |
| Icons | Consistent vector icon family |
| Graphs | Precise, readable, restrained colors |

Avoid:

- Excessive RGB gradients.
- Decorative gaming graphics.
- Oversized gauges.
- Excessive glass effects.
- Unnecessary animated backgrounds.
- Decorative data that doesn't communicate anything.

**Decision:** Aim for something that feels like a well-engineered Linux hardware utility with the polish of a modern professional desktop application.

Information should take visual priority over decoration.

### Q213 · Sidebar navigation

Should we replace horizontal tabs with a grouped, collapsible sidebar?

Proposed structure:

```text
TUF CONTROL
────────────────────────
Overview
  Dashboard
  Workloads

Hardware
  CPU
  GPU
  Cooling
  Battery
  Display
  Lighting

Intelligence
  Automation
  Benchmarks

Diagnostics
  Monitor
  History
  Recovery

System
  Settings
```

**Decision:** Use a persistent sidebar with grouped sections and a compact collapsed state. Keep the most common actions accessible without navigating through multiple nested pages.

### Q214 · Responsive desktop layout

Should the application adapt to narrow tiled windows, normal floating windows and maximized layouts?

This matters particularly for your Niri environment.

Your internal panel runs at 2560 × 1440 with 125% scaling, giving approximately 2048 × 1152 logical pixels.

**Decision:** Design for tiling first.

- Narrow windows: collapsed navigation and stacked content.
- Normal windows: sidebar and two-column layouts where appropriate.
- Wide windows: additional comparisons, graphs and contextual details.

Avoid requiring fullscreen or horizontal scrolling for ordinary management.

### Q215 · Theme support

Should TUF Control support dark, light and system-following themes?

**Decision:** Prioritize a polished dark theme, preserve readability in a light theme, and support system preferences where available.

Use semantic design tokens for colors, surfaces, spacing and status indicators rather than scattering hardcoded color values throughout the code.

### Q216 · Dashboard as the landing page

Should the application open to a concise overview of the machine rather than immediately opening a workload editor?

A conceptual layout:

```text
┌───────────────────────────────────────────────────────────────────┐
│ TUF CONTROL                          AC POWER     ● CONNECTED     │
├───────────────┬───────────────────────────────────────────────────┤
│               │                                                   │
│ Dashboard     │  ASUS TUF A15                         FA507UI     │
│ Workloads     │  Ryzen 9 8945H · RTX 4070 Laptop                  │
│               │                                                   │
│ HARDWARE      │  ACTIVE WORKLOAD                                 │
│ CPU           │  ┌─────────────────────────────────────────────┐  │
│ GPU           │  │ Balanced                      Automatic     │  │
│ Cooling       │  │ Selected by AC power rule                   │  │
│ Battery       │  │                                             │  │
│ Display       │  │ [Silent] [Balanced] [Compile] [Gaming] [⋯]  │  │
│ Lighting      │  └─────────────────────────────────────────────┘  │
│               │                                                   │
│ INTELLIGENCE  │  CPU                   GPU                        │
│ Automation    │  ┌─────────────────┐   ┌──────────────────────┐   │
│ Benchmarks    │  │ Temperature     │   │ Temperature          │   │
│               │  │ Package power   │   │ Power draw           │   │
│ DIAGNOSTICS   │  │ Utilization     │   │ Utilization          │   │
│ Monitor       │  │ ▂▃▅▃▂▁▂▃▅       │   │ ▁▂▃▅▇▅▃▂▁            │   │
│ History       │  └─────────────────┘   └──────────────────────┘   │
│ Recovery      │                                                   │
│               │  Battery          Cooling          Display        │
│ Settings      │  Charging         Factory          165 Hz         │
└───────────────┴───────────────────────────────────────────────────┘
```

**Decision:** The dashboard should answer five questions immediately:

1. What workload is active?
2. Why is it active?
3. What is my hardware doing?
4. Is anything wrong?
5. How do I change it?

Detailed tuning should remain one navigation step away.

### Q217 · Quick workload switching

Should frequently used workloads be directly accessible from the dashboard without opening their editors?

```text
[Silent] [Balanced] [Compile] [Gaming] [+ More]
```

**Decision:** Support favorites, ordering and quick activation.

Ordinary validated workloads should be convenient to apply. Workloads with newly introduced experimental settings or disruptive actions must still require appropriate confirmation.

### Q218 · Dedicated quick-settings panel

Should we provide a compact, separate quick-access interface for common operations?

For example:

```text
┌───────────────────────────────────┐
│ TUF Control             AC · 80%  │
├───────────────────────────────────┤
│ Balanced                Automatic │
│                                   │
│ [Silent] [Balanced] [Gaming]      │
│                                   │
│ CPU Boost                  On     │
│ Display                   165 Hz  │
│ Charge limit               80%    │
│ Keyboard                  Medium  │
│                                   │
│ [Pause automation]                │
│ [Open control center]             │
└───────────────────────────────────┘
```

**Decision:** A lightweight, independently invokable quick panel would complement the full control center, especially under Niri.

Expose it through a command such as:

```bash
tuf-control --quick
```

Keep advanced tuning out of the compact panel.

### Q219 · Desktop shell integration

Should TUF Control integrate with Noctalia through a small, stable status and action interface instead of requiring its own permanent tray application?

Potential integration:

```text
Balanced · CPU 52°C · GPU 47°C
```

Or:

```text
[Workload icon] [Battery limit] [Automation status]
```

**Decision:** Provide lightweight status queries and event subscriptions suitable for Noctalia, Waybar or other desktop shells.

Keep native tray support optional. Don't require the full GUI to run continuously.

### Q220 · Separate workload library and editor

Should workloads have a dedicated library view and detailed editor instead of combining selection and editing into one page?

Example:

```text
Workloads
──────────────────────────────────────────────────
★ Silent       Quiet daily operation
★ Balanced     General-purpose desktop
★ Compile      Sustained CPU throughput
★ Gaming       GPU-focused performance
  Render       Rendering
  AI           Inference and compute

[Create workload] [Import] [Templates]
```

Selecting a workload opens:

```text
Gaming
├── Overview
├── CPU
├── GPU
├── Cooling
├── Display
├── Lighting
├── Power-source variants
└── Review changes
```

**Decision:** Separate workload browsing, activation and editing. Selecting an item for editing must never automatically apply it.

### Q221 · Simple and advanced editing

Should every appropriate hardware page expose a simple view and an advanced view of the same underlying settings?

For example:

```text
CPU — Simple

Power target          25 W
Burst behavior        Balanced
Boost                 Enabled
Temperature target    85°C

[Advanced settings]
```

Advanced:

```text
CPU — Advanced

STAPM
Slow PPT
Fast PPT
Time constants
Temperature target
Governor
EPP
Frequency boundaries
Curve Optimizer
```

**Decision:** Both views must edit the same configuration model. Switching between them must not silently discard advanced values or replace custom settings with defaults.

If a configuration cannot be represented accurately in simple mode, identify it as Custom.

### Q222 · Requested versus actual values in the interface

Should hardware pages show both configured and observed values wherever they differ?

For example:

```text
CPU power limits

                 Requested    Observed    Status
STAPM               25 W        25 W      Verified
Slow PPT            30 W        30 W      Verified
Fast PPT            40 W        45 W      Mismatch
Curve Optimizer     -10         —         Acknowledged
```

**Decision:** Make the difference visible without requiring users to open a separate diagnostics page.

Include observation age, backend availability and verification status in contextual details.

### Q223 · Configuration diff before applying

Should the application show a clear before-and-after comparison for hardware changes?

Example:

```text
Apply Gaming
──────────────────────────────────────────────
Platform           Balanced      → Performance
CPU STAPM          20 W          → 25 W
CPU boost          Enabled       → Disabled
Cooling            Factory       → Gaming
GPU tuning         Stock         → Optimized
Display            60 Hz         → 165 Hz

Unchanged
  Battery limit, graphics mode, lighting

Requires confirmation
  Experimental GPU tuning
```

**Decision:** Provide a reusable change-review component for workload application, imports, preset updates, restores and experimental tuning.

Don't require a modal dialog for every small, already-authorized operation.

### Q224 · Preserve unsaved drafts

Should the application retain unsaved edits when switching pages, receiving external configuration updates or refreshing hardware state?

Currently a configuration revision change can reload editing buffers and discard unsaved work.

**Decision:** Track draft changes independently from live hardware and persisted configuration.

When another client changes the same configuration, offer:

```text
Your saved configuration has changed externally.

[Compare] [Reload] [Keep my draft]
```

Prevent blind overwriting of newer revisions.

### Q225 · Precise numeric inputs and keyboard interaction

Should every numerical tuning control support direct input rather than only segmented meters and plus/minus buttons?

Example:

```text
STAPM      [ − ] ────────●──────── [ 25 ] W [ + ]
```

**Decision:** Support direct numeric entry, sensible stepping, arrow keys, reset actions, unit labels and inline validation.

Preserve accurate values rather than rounding them unnecessarily to match the visual slider.

### Q226 · Dedicated live monitor

Should TUF Control include a full monitoring workspace with synchronized time-series graphs?

Potential graphs:

- CPU temperature and package power.
- CPU utilization and effective frequency.
- GPU temperature, power and frequency.
- GPU utilization and VRAM usage.
- CPU and GPU fan RPM.
- Battery charging or discharging power.
- Power-limit changes.
- Throttle reasons.
- Workload transitions.

**Decision:** Support selectable metrics, synchronized timestamps, zoomable time windows and visible event markers.

Avoid turning the main dashboard into a dense engineering instrument panel.

### Q227 · Historical versus live monitoring

Should continuous monitoring history use a bounded in-memory buffer by default, with explicit recording for persistent telemetry?

**Decision:** Keep recent live measurements readily available without continuously writing high-frequency data to storage.

Allow users to explicitly record, save and export longer sessions when investigating performance or stability.

### Q228 · Capability-aware interface

Should the GUI adapt itself to actual hardware availability instead of displaying every possible feature as enabled?

For example:

```text
GPU voltage curve

Unavailable
The required tuning backend is not installed.

[View details]
```

Or:

```text
Battery temperature

Not exposed by this battery controller.
```

**Decision:** Show relevant unavailable features with actionable explanations, especially during backend migration.

Hide genuinely irrelevant capabilities by default, with an option to inspect the complete capability matrix.

Never substitute a fabricated zero for missing telemetry.

### Q229 · Central activity and notifications system

Should the application provide an activity timeline and meaningful desktop notifications?

Examples:

```text
Gaming workload applied.
Battery conservation restored to 80%.
GPU tuning could not be verified.
Automatic workload selection paused.
Recovery required after interrupted transaction.
```

**Decision:** Provide a local activity timeline with severity, timestamps, causes and available actions.

Use desktop notifications sparingly. Routine automatic operations should be quiet by default, while meaningful failures and required user intervention should remain visible.

### Q230 · Offline and degraded GUI operation

Should the GUI remain usable when the daemon is unavailable?

Possible functions:

- Inspect cached configuration with clear freshness information.
- Review saved benchmark results.
- Edit an unsaved workload draft.
- View troubleshooting guidance.
- Inspect service status.
- Access recovery instructions.

**Decision:** Do not show fabricated live values or allow hardware writes through an unauthorized fallback path.

Opening the GUI should never depend on every hardware backend starting successfully.

### Q231 · Keyboard-first navigation

Should we design complete keyboard navigation into the application?

Proposed shortcuts:

| Shortcut | Action |
|---|---|
| `Ctrl+K` | Command palette |
| `Ctrl+S` | Save current draft |
| `Ctrl+Enter` | Review and apply |
| `Ctrl+Z` | Undo draft edit |
| `Ctrl+Shift+Z` | Redo |
| `Ctrl+R` | Refresh observations |
| `Escape` | Cancel or close current overlay |
| `Tab` | Navigate controls |

**Decision:** Make every essential action reachable without a mouse. Include visible focus states, predictable traversal and keyboard-accessible dialogs.

No keyboard shortcut should bypass required hardware confirmation.

### Q232 · Command palette

Should the GUI include a searchable action palette?

For example:

```text
> charge

  Set battery charge limit
  Charge to 100% once
  Open charging history
  Inspect charging source
```

Or:

```text
> gaming

  Apply Gaming
  Edit Gaming
  Pin Gaming
  Compare Gaming against baseline
```

**Decision:** This would make the expanded application substantially easier to navigate, particularly for keyboard-driven workflows.

Actions should use the same typed operation model as the rest of the interface.

### Q233 · Non-blocking interface

Should users be able to continue navigating and inspecting the application during hardware operations?

Our current busy state can suppress navigation as well as hardware-changing actions.

**Decision:** Keep navigation, viewing and safe editing responsive. Disable conflicting operations selectively rather than freezing the entire interface.

Display long-running jobs with progress, current stage, cancellation availability and final outcome.

### Q234 · Accessibility and visual clarity

Should we make accessibility part of our component requirements from the beginning?

This includes:

- High-contrast text.
- Visible keyboard focus.
- Adjustable text scaling.
- Status symbols alongside color.
- Reduced-motion behavior.
- Descriptive labels.
- Accessible control semantics where supported by the toolkit.
- No reliance on color alone to communicate failures.

**Decision:** Treat toolkit limitations as issues to investigate rather than assuming native rendering automatically provides accessibility.

### Q235 · CLI feature parity

Should every meaningful management operation be available through the CLI as well as the GUI?

Proposed command structure:

```bash
tufctl status
tufctl explain
tufctl capabilities

tufctl workload list
tufctl workload show gaming
tufctl workload plan gaming
tufctl workload apply gaming
tufctl workload pin gaming
tufctl workload unpin

tufctl cpu status
tufctl gpu status
tufctl cooling status
tufctl battery status
tufctl display status
tufctl lighting status

tufctl automation list
tufctl automation pause
tufctl automation resume
tufctl automation simulate

tufctl benchmark list
tufctl benchmark run
tufctl benchmark history

tufctl verify
tufctl recover safe
tufctl diagnostics export
```

**Decision:** Both interfaces should be equal clients of the same controller. The GUI should not contain privileged business logic or functionality unavailable to scripting users.

Graphical editing can have equivalent structured configuration operations instead of literal CLI reproductions.

### Q236 · Human-readable CLI by default

Should we introduce properly formatted terminal output alongside structured JSON?

Our current CLI prints JSON for most results, even without `--json`.

Proposed human-readable output:

```text
$ tufctl status

TUF Control                         FA507UI

Management       Manual
Workload         Balanced
Power source     Conventional AC
Platform         Balanced

CPU              65 / 70 / 80 W
Boost            Enabled
EPP              Balance performance

Cooling          Factory
Battery          93% · Charging
Display          165 Hz

Automation       Disabled
```

And:

```bash
tufctl status --json
```

For structured output.

**Decision:** Provide readable terminal output for interactive use and stable, documented JSON for scripting.

Preserve existing script compatibility through a transition policy, particularly when stdout is not a terminal. Never mix progress messages into machine-readable stdout.

### Q237 · Structured errors and exit codes

Should the CLI provide predictable exit codes and machine-readable error categories?

Examples:

```text
Success
Invalid arguments
Unsupported capability
Permission denied
Controller unavailable
Operation busy
Validation failed
Hardware verification failed
Partial application
Recovery required
```

**Decision:** Define a stable exit-code contract and structured error responses containing the operation, affected capability, cause and suggested action.

Maintain consistent semantics between GUI errors, CLI errors and daemon responses.

### Q238 · Live CLI monitoring and event streaming

Should we support continuous terminal monitoring without requiring external polling loops?

Examples:

```bash
tufctl watch
tufctl watch cpu gpu cooling
tufctl events --follow
tufctl events --json
```

**Decision:** Use daemon subscriptions instead of repeatedly spinning up hardware inspection commands.

Support human-readable live output and streaming machine-readable events for shell integrations.

### Q239 · CLI discoverability

Should we implement structured command parsing, generated shell completions and complete per-command help?

For example:

```bash
tufctl workload apply --help
tufctl completion zsh
tufctl completion bash
tufctl completion fish
```

**Decision:** Replace the growing manual argument-matching implementation with a maintained structured CLI parser when justified by the expanded command surface.

Provide examples, available choices, units and relevant safety requirements directly in command help.

### Q240 · Backward compatibility

Should existing `tufctl` commands continue working while we transition to consistent domain terminology?

For example:

```bash
# Existing
tufctl profile apply gaming

# Preferred new command
tufctl workload apply gaming
```

**Decision:** Preserve safe aliases and existing JSON consumers during a documented migration period.

Where an existing command has ambiguous or unsafe semantics, provide an explicit migration message instead of silently preserving the defect.

## NixOS deployment

### Q241 · Keep TUF Control self-contained

Should all reusable hardware-management deployment logic live in the TUF Control repository rather than being scattered throughout your personal NixOS configuration?

Proposed ownership:

```text
tuf-control/
├── Hardware controller
├── GUI and CLI
├── Session agent
├── Recovery tools
├── NixOS modules
├── Optional desktop integration
├── Backend dependencies
└── Hardware validation

nixos-config/
├── Machine selection
├── Authorized users
├── Deployment preferences
├── Driver selection
├── Desktop configuration
└── Other personal preferences
```

**Decision:** Your personal NixOS configuration should consume TUF Control rather than implement TUF Control.

The project repository should contain everything required to deploy its supported management stack.

### Q242 · Minimal host configuration

Should our long-term goal remain a configuration as simple as this?

```nix
{
  imports = [
    inputs.tuf-control.nixosModules.default
  ];

  services.tuf-control = {
    enable = true;
    users = [ "user" ];
  };
}
```

With optional advanced configuration for management, integrations and experimental backends.

**Decision:** Keep installation simple while preserving explicit management opt-in.

Enabling the software installs and makes the controller available. Activating hardware management is a separate deliberate decision.

### Q243 · Modular deployment

Should we split the current monolithic NixOS module into smaller functional modules?

Potential structure:

```text
nix/
├── package.nix
├── module.nix
├── modules/
│   ├── controller.nix
│   ├── hardware.nix
│   ├── backends.nix
│   ├── permissions.nix
│   ├── session.nix
│   ├── recovery.nix
│   └── specialisations.nix
├── home-manager/
│   └── default.nix
└── checks/
```

**Decision:** Split responsibilities when they become independently configurable or testable. Retain one public default module as the entry point.

Avoid creating empty modules merely to match a proposed directory structure.

### Q244 · Explicit deployment modes

Should the NixOS module support different operating environments rather than relying exclusively on which services happen to be enabled?

Proposed modes:

| Mode | Purpose |
|---|---|
| Observe | Controller available without automatic hardware tuning |
| Baseline | Isolated firmware and driver testing environment |
| Managed | TUF Control owns validated capabilities |
| Recovery | Minimal recovery environment without automatic tuning |

**Decision:** Make these deployment modes explicit and independently testable.

The existing host environment can remain available during migration without being confused with the new managed environment.

### Q245 · Permanent NixOS specialisations

Should we replace our temporary manually created boot entry with declaratively generated NixOS specialisations?

Proposed boot menu:

```text
NixOS
├── Normal
├── TUF Baseline
├── TUF Managed
└── TUF Recovery
```

The existing systemd-boot configuration supports selectable generations and NixOS supports specialisations.

**Decision:** Generate the environments declaratively so they survive rebuilds and can be reproduced from source.

Remove the temporary manually created boot entry only after its replacement has been built, booted and verified.

### Q246 · Baseline boot isolation

Should the permanent baseline environment explicitly exclude every identified automatic performance writer?

Proposed:

| Component | Baseline |
|---|---|
| TUF automatic management | Disabled |
| TUF boost initialization | Disabled |
| ASUS automatic tuning | Disabled |
| LACT tuning restoration | Disabled |
| GameMode performance changes | Disabled |
| Experimental tuning | Disabled |
| NVIDIA driver | Retained |
| AMD driver | Retained |
| Graphics-mode infrastructure | Retained as required |
| NVIDIA Dynamic Boost | Explicitly defined and recorded |
| Desktop and ordinary applications | Retained |
| Hardware inspection | Available |

**Decision:** Make baseline behavior reproducible and document any remaining external writers.

Support recording separate NVIDIA Dynamic Boost enabled and disabled reference conditions, given the difference we observed between 55 W and 95 W ceilings.

### Q247 · Managed boot as an opt-in development environment

Should the new managed environment initially remain a separately selectable boot option rather than becoming your everyday default immediately?

**Decision:** Keep your existing normal environment available while developing the new controller.

Only promote Managed to the default after the relevant integration, recovery and hardware verification gates have passed.

This gives us a working laptop throughout development.

### Q248 · Recovery environment independence

Should the recovery specialisation avoid starting the ordinary persistent management controller and optional performance backends?

Proposed behavior:

```text
TUF Recovery
├── Standard kernel and graphics drivers
├── Essential system services
├── Minimal recovery executable
├── Configuration backup access
├── Hardware inspection
├── No workload automation
├── No experimental tuning restoration
└── No automatic third-party tuning
```

**Decision:** Keep it as small and dependency-light as practical.

Recovery should remain useful even if the normal GUI, controller, configuration database or a third-party tuning backend is broken.

### Q249 · Boot environment state isolation

Should baseline and recovery environments be prevented from accidentally modifying managed workload configuration or consuming its recovery markers?

For example:

```text
Managed configuration
  → Normal runtime settings

Baseline measurements
  → Separate observation records

Recovery session
  → Explicitly authorized repairs only
```

**Decision:** Preserve necessary cross-boot failure information, but prevent routine baseline startup from clearing interruption markers, enabling automation, rewriting hardware settings or modifying user workloads.

Sharing a filesystem does not mean sharing every runtime responsibility.

### Q250 · Explicit backend selection

Should NixOS deployment be able to select the implementation for each hardware domain?

Illustrative configuration:

```nix
services.tuf-control.backends = {
  cpu = "ryzenadj";
  platform = "native";
  cooling = "native";
  battery = "native";
  lighting = "native";

  gpuTuning = "lact";
  gpuSwitching = "supergfxd";
  dynamicBoost = "nvidia-powerd";

  display = "niri";
};
```

**Decision:** Use explicit backend selection during migration, with validated defaults for ordinary users.

Permit native, delegated, observe-only and disabled operation where appropriate.

The controller must know which backend is responsible for every capability.

### Q251 · Progressive removal of external management services

Should each external dependency have explicit retirement requirements?

| Dependency | Retirement requirement |
|---|---|
| asusd | Required platform, fan, charging, lighting and recovery parity |
| rog-control-center | GUI and hardware-key replacement |
| RyzenAdj | Verified native CPU access and restoration |
| LACT | Required GPU tuning, V/F curve and recovery parity |
| supergfxd | Reliable graphics lifecycle and recovery |
| tuf-bench | Integrated equivalent benchmark functionality |

**Decision:** Do not remove an external backend merely because its replacement compiles.

Retire it when the capability matrix demonstrates sufficient functionality, verification and recovery.

Kernel drivers and necessary proprietary infrastructure are not retirement targets merely because they are external.

### Q252 · Configuration conflict detection

Should our NixOS module proactively detect conflicting management services?

Examples:

```text
power-profiles-daemon
TLP
auto-cpufreq
Independent ASUS performance automation
Independent LACT profile switching
Other CPU tuning services
GameMode performance actions
Custom power-management scripts
```

**Decision:** Use NixOS assertions for known incompatible declarative configurations and runtime diagnostics for conflicts that cannot be determined during evaluation.

Do not blindly disable unrelated software. Identify the overlapping capability and explain what must change.

### Q253 · GameMode integration

Should we investigate replacing the overlapping performance-management responsibilities of GameMode?

Your host configuration already includes GameMode.

Potential replacement:

```text
Game launch
     │
     ▼
TUF workload session
     │
     ├── CPU policy
     ├── GPU policy
     ├── Cooling policy
     ├── Display policy
     └── Session lifecycle
```

**Decision:** Audit GameMode's actual enabled functionality and migrate overlapping hardware-management decisions into TUF Control.

Retain useful non-conflicting features or compatibility integration where warranted. Don't assume workload selection alone replaces every GameMode capability.

### Q254 · Remove automatic mutation of vendor configuration files

Should we eliminate startup behavior that directly edits `/etc/asusd/asusd.ron` using shell substitutions?

Our current implementation performs a backup and then changes several ASUS configuration fields using `sed`.

**Decision:** Prefer explicit deployment configuration, supported backend APIs and deliberate migration operations.

Where modifying an external configuration is unavoidable, make it a one-time, previewable, backed-up and reversible action rather than an invisible recurring boot mutation.

### Q255 · Local development override

Should we provide a convenient way to build and deploy an uncommitted local TUF Control checkout into a test NixOS generation without changing the permanent production flake pin?

Conceptually:

```text
Normal deployment
  → Pinned GitHub revision

Development deployment
  → Local tuf-control checkout

Recovery
  → Known working generation
```

An illustrative development build could use:

```bash
nixos-rebuild build \
  --flake .#tuf \
  --override-input tuf-control \
  path:/path/to/tuf-control
```

The exact deployment commands should be verified before use.

**Decision:** Keep rapid local hardware development separate from permanent deployment.

Avoid needing to commit, push to GitHub and update the host lock file for every small hardware experiment.

### Q256 · Version visibility

Should the GUI, CLI and daemon expose their own versions and identify mismatches?

For example:

```text
TUF Control

GUI              0.2.0-dev
CLI              0.2.0-dev
Daemon           0.2.0-dev
Protocol         2
Config schema    2
Build revision   06788a0
Deployment       Managed
```

**Decision:** Include build revision where available, protocol compatibility, configuration schema, deployment mode and backend versions.

If a development GUI is talking to an older deployed daemon, report it explicitly rather than letting unsupported requests fail mysteriously.

### Q257 · Production versus development builds

Should we distinguish optimized production packages from development packages?

Our current Nix package explicitly uses:

```nix
buildType = "debug";
checkType = "debug";
```

**Decision:** Provide optimized, tested release packages for normal deployment and faster incremental builds for development.

Measure startup time, telemetry overhead, memory use and binary behavior before making performance claims. Keep diagnostic information available through appropriate build settings.

### Q258 · Git workflow

Should we conduct this substantial rewrite on a dedicated development branch instead of continuously modifying `main`?

Proposed:

```text
main
└── central-control
    ├── Controller foundation
    ├── Hardware discovery
    ├── Native battery
    ├── Recovery
    ├── CPU and cooling
    ├── GPU
    └── User experience
```

**Decision:** Preserve the current `main` as a known reference and create a dedicated `central-control` branch from the existing local HEAD, including the pre-migration local commit.

Use small, coherent Conventional Commits with verification evidence. Do not force-push, automatically merge or publish changes without authorization.

### Q259 · Single migration tracking document

Should we establish a migration map similar to the one in your JDownloader project?

Proposed files:

```text
AGENTS.md
GLOSSARY.md
HANDOFF.md
CONTROL_MAP.md

docs/
├── architecture/
├── adr/
├── hardware/
├── migration/
└── evidence/
```

The control map would track:

| Capability | Previous owner | New backend | Read | Write | Verify | Recover | Status |
|---|---|---|---|---|---|---|---|
| Battery threshold | asusd | Native | ✓ | ✓ | ✓ | Pending | Testing |
| CPU boost | sysfs | Native | ✓ | Pending | Pending | Pending | Existing |
| GPU V/F curve | LACT | Delegated | Partial | Pending | Pending | Pending | Planned |

Existing manual observations and actual implemented backend verification would be distinguished.

**Decision:** Keep a concise, authoritative migration map, architecture decisions, sanitized hardware evidence and an actionable handoff document.

This is particularly important because the project is now large enough that future sessions must be able to resume without repeating our entire design conversation.

### Q260 · Independent repositories, coordinated changes

Should application development and personal NixOS integration remain separate Git histories?

```text
tuf-control
  → Product implementation
  → Reusable NixOS module
  → Tests and hardware evidence

nixos-config
  → Enable module
  → Deployment selection
  → Host-specific integration
  → Flake pin
```

**Decision:** Keep application changes in `tuf-control` and host-specific integration in `nixos-config`.

When both need changes, verify them together but commit them separately, preserving any unrelated existing personal edits.

### Q261 · Automated NixOS integration tests

Should we extend CI beyond building the Rust application and evaluating a minimal module?

Currently the flake checks primarily validate packaging, socket configuration and one conflicting service condition.

Proposed coverage:

```text
✓ Observe mode evaluation
✓ Baseline mode evaluation
✓ Managed mode evaluation
✓ Recovery mode evaluation
✓ Conflicting-service rejection
✓ Authorized socket access
✓ Unauthorized access rejection
✓ Service startup and restart
✓ Configuration migration
✓ Corrupt configuration handling
✓ Interrupted transaction recovery
✓ Backend unavailability
✓ Boot specialisation generation
```

**Decision:** Use NixOS evaluation checks and VM integration tests with fake hardware where practical.

Keep real FA507UI hardware validation separate. A successful virtual machine test cannot establish actual ASUS firmware or AMD SMU behavior.

### Q262 · Controlled deployment gates

Should we require an explicit progression before making a new controller version your everyday default?

```text
Source verification
       ↓
Rust tests
       ↓
Nix package build
       ↓
NixOS evaluation
       ↓
VM integration
       ↓
Managed test generation
       ↓
Read-only hardware discovery
       ↓
Approved live hardware verification
       ↓
Recovery demonstration
       ↓
Daily-use evaluation
       ↓
Default deployment
```

**Decision:** A successful build should qualify a version for testing, not automatically for everyday hardware management.

Keep an independently accessible known-working generation throughout migration.

### Q263 · Uninstallation and exit strategy

Should TUF Control provide a deliberate way to relinquish ownership and return to the previous management stack?

For example:

```text
Prepare to relinquish management

✓ Export TUF configuration
✓ Disable automatic tuning
✓ Cancel temporary overrides
✓ Restore eligible hardware defaults
✓ Verify cooling
✓ Identify previous vendor configuration
✓ Explain services to re-enable
```

**Decision:** Taking control should never create permanent dependency on TUF Control.

Provide documented deactivation and migration procedures, preserving backups and explicitly identifying settings that require a reboot or external application to restore.

## Implementation and execution

### Q264 · Incremental evolution rather than a blank rewrite

Should we evolve the existing codebase instead of deleting it and starting again?

Our current implementation already has useful foundations:

- Rust workspace and dependency structure.
- GPUI application.
- Typed communication protocol.
- CPU hardware verification.
- Workload configuration and validation.
- Recovery markers.
- Atomic configuration storage.
- Hardware transaction structure.
- NixOS packaging.
- Strict workspace lints.
- CI.

**Decision:** Retain working behavior and tests. Replace individual architectural boundaries deliberately.

Do not create an entirely separate application named something like `tuf-control-v2` or maintain two long-term implementations.

### Q265 · Vertical-slice development

Should each hardware domain be implemented end to end before we declare it complete?

For example, battery management would include:

```text
Hardware discovery
       ↓
Capability reporting
       ↓
Configuration
       ↓
Privileged operation
       ↓
Readback verification
       ↓
Recovery
       ↓
CLI
       ↓
GUI
       ↓
NixOS integration
       ↓
Automated tests
       ↓
Approved hardware validation
```

**Decision:** Once the necessary controller foundations exist, deliver complete usable capabilities rather than implementing all backends first and postponing the actual user experience until the end.

This gives us working, testable progress throughout development.

### Q266 · Control map as the source of implementation progress

Should every hardware capability have explicit completion stages?

Proposed stages:

| Stage | Meaning |
|---|---|
| Discovered | Hardware capability identified |
| Investigated | Upstream implementation and ownership understood |
| Designed | Intended behavior and constraints established |
| Implemented | Production code exists |
| Offline tested | Automated tests pass |
| Integrated | CLI, GUI and deployment connected |
| Hardware verified | Approved live test confirms behavior |
| Recovery verified | Restoration demonstrated |
| Owned | Competing writers removed or coordinated |
| Complete | All applicable requirements satisfied |

**Decision:** Track applicable stages in `CONTROL_MAP.md` with links to evidence.

Never mark an entire backend complete merely because one operation succeeded.

### Q267 · Architecture proportional to implementation needs

Should we avoid immediately creating dozens of new crates and interfaces for all anticipated features?

A possible eventual workspace:

```text
crates/
├── core/
├── protocol/
├── hardware/
├── daemon/
├── cli/
├── gui/
├── session/
├── recovery/
└── benchmark/
```

Hardware modules might eventually contain:

```text
hardware/src/
├── discovery/
├── cpu/
├── gpu/
├── asus/
├── cooling/
├── battery/
├── display/
├── lighting/
└── telemetry/
```

**Decision:** Start from the existing workspace. Introduce modules and crates when they establish meaningful isolation, dependency boundaries or independent testability.

Avoid speculative abstractions and empty scaffolding.

### Q268 · Accept this implementation sequence

Should we use Phases 0–11 as our primary roadmap?

**Decision:** Prioritize the shortest path to safe, independently useful capabilities.

Permit justified changes in ordering when implementation reveals a dependency, but record the reason rather than silently abandoning agreed priorities.

### Q269 · GUI development alongside backend development

Should we progressively redesign the GUI as each capability becomes available instead of waiting until every hardware backend is complete?

**Decision:** Establish the common visual system, navigation and hardware-status components early. Integrate each functional page alongside its corresponding backend.

Avoid spending an entire phase building a beautiful dashboard full of placeholder data.

### Q270 · Retain functional dependencies until replacement is proven

Should we avoid treating the removal of asusd, LACT, RyzenAdj or supergfxd as an implementation deadline?

**Decision:** Dependency retirement is an outcome of validated ownership transfer, not an arbitrary milestone.

If an external backend remains the most reliable implementation for a particular capability, retain it while continuing to own policy centrally.

### Q271 · Autonomous development within the agreed design

Should I proceed independently through implementation tasks without asking you to approve every routine technical decision?

This includes:

- Refactoring existing Rust code.
- Adding necessary modules.
- Writing tests.
- Selecting compatible maintained dependencies.
- Improving error handling.
- Fixing discovered defects.
- Updating documentation.
- Running offline checks.
- Investigating upstream references.
- Preparing deployment packages.

**Decision:** Continue independently within the established design. Ask when a meaningful product decision remains unresolved, when evidence contradicts an accepted assumption, or when an operation exceeds approved boundaries.

Don't turn ordinary implementation choices into additional design interviews.

### Q272 · Offline testing permission

Should compilation, formatting, linting, unit tests, simulated hardware tests, Nix builds and isolated VM tests be permitted without additional approval?

**Decision:** Run these whenever necessary.

Keep tests isolated from personal configurations, actual hardware tuning and the running host's management services. Do not require permission before every `cargo test` or `nix build`.

### Q273 · Read-only system inspection permission

Should I be able to inspect ordinary hardware state, relevant service status, source files and configuration to gather implementation facts?

**Decision:** Allow relevant, non-destructive inspection without repetitive approval requests.

Keep inspection scoped to the project. Avoid unrelated personal information, redact sensitive data and distinguish ordinary reads from tools that issue hardware mailbox commands or wake sleeping devices.

### Q274 · Live hardware testing boundaries

Should we separate live hardware validation into explicitly approved test sessions?

For example:

```text
Battery validation session

Planned changes:
  100% → 80% → 100%

Verification:
  Read threshold after each operation.

Recovery:
  Restore initial threshold if interrupted.

No CPU, GPU or cooling changes.
```

**Decision:** Request approval for each clearly scoped live test session rather than every individual command within it.

CPU undervolting, GPU voltage curves, overclocking, MUX changes and stress testing should always receive their own explicit authorization.

Administrative access does not constitute authorization for arbitrary privileged operations.

### Q275 · NixOS host modification boundaries

Should I be allowed to prepare changes to `<host-flake>` when deployment integration is necessary, while keeping activation separately authorized?

**Decision:** Permit preparing narrowly scoped, reviewable host changes and building test generations.

Require explicit approval before:

- Activating a new system configuration.
- Changing the default boot environment.
- Modifying the bootloader.
- Disabling currently active management services.
- Restarting disruptive hardware services.
- Rebooting or shutting down.

Preserve existing unrelated changes in the host repository.

### Q276 · Git commit policy

Should I create local commits at meaningful, verified implementation checkpoints?

Example:

```text
docs: establish central hardware management architecture
feat(core): introduce hardware capability observations
feat(daemon): add persistent controller lifecycle
feat(hardware): discover native battery controls
test(battery): cover threshold rollback and failed readback
feat(cli): expose battery management commands
feat(gui): add battery conservation controls
```

**Decision:** Make separate, coherent Conventional Commits on `central-control`.

Do not automatically push, open a PR, merge or publish releases without your approval. Never include credentials, unredacted hardware dumps or personal configuration backups.

### Q277 · Independent research and delegated work

Should I use fresh-context agents for bounded investigations, implementation units and independent reviews when useful?

For example:

```text
Agent A     Investigate ASUS fan behavior
Agent B     Inspect NVIDIA telemetry interfaces
Agent C     Review recovery failure cases
Agent D     Develop isolated test fixtures
```

**Decision:** Delegate well-defined, non-overlapping tasks when it improves accuracy or throughput.

Provide each agent the project guide, accepted design constraints and relevant reference entry points. Keep final integration and verification centralized.

No agent receives implied permission to change live hardware or deployment state.

### Q278 · Strict quality gates

Should completed applicable implementation checkpoints pass the existing project quality requirements?

```bash
python3 .github/check-source.py

nix develop -c cargo fmt --all -- --check

nix develop -c cargo clippy \
  --locked --workspace --all-targets -- -D warnings

nix develop -c cargo test --locked --workspace

nix develop -c cargo build --release --locked --workspace

nix flake check --print-build-logs

nix build .#tuf-control .#tufctl .#tuf-controld
```

Alongside the additional checks we introduce for new capabilities.

**Decision:** Preserve the current lint rules, source restrictions, hardware isolation and function-size limits.

Run focused checks during development and applicable full verification at meaningful checkpoints. Report any checks that could not be completed.

Never weaken checks just to produce passing results.

### Q279 · Evidence-backed implementation reports

Should progress reports focus on completed behavior rather than the number of files or lines written?

Proposed reporting format:

```text
Completed
  Native battery threshold control

Verified
  Unit tests
  Simulated hardware transactions
  Permission rejection
  Readback mismatch handling

Not yet verified
  Physical battery threshold restoration

Blocked
  Requires approved hardware session

Next
  GUI integration
```

**Decision:** Keep progress concise, distinguish implementation from verification and clearly identify outstanding work.

Include real check results rather than broad claims that everything works.

### Q280 · Long-term handoff discipline

Should every substantial development checkpoint update a resumable handoff containing the current state and next independent work?

Proposed `HANDOFF.md` sections:

```text
Current objective
Current branch and checkpoint
Accepted architectural direction
Completed capabilities
Hardware ownership matrix
Remaining dependencies
Known defects
Verification evidence
Current system assumptions
Live-test permissions
Next implementation steps
```

**Decision:** Future sessions should begin by reading the repository guide, handoff, control map and relevant architecture documents.

The project should not depend on retaining this conversation indefinitely.

### Q281 · No requirement to implement every future feature before shipping a useful version

Should we define intermediate releases?

Proposed milestones:

| Milestone | Deliverable |
|---|---|
| M1 | Persistent observation and capability discovery |
| M2 | Native battery management and recovery |
| M3 | Reproducible deployment environments |
| M4 | Unified workload model |
| M5 | Native ASUS platform and cooling |
| M6 | Complete coordinated CPU management |
| M7 | Desktop and lighting integration |
| M8 | Coordinated NVIDIA and Radeon management |
| M9 | Automation and daily-use integration |
| M10 | Benchmark center and evidence-based tuning |
| M11 | Advanced dependency retirement and optimization |

**Decision:** Each milestone should have its own measurable completion requirements.

We should have a useful application well before implementing advanced adaptive tuning or replacing every external dependency.

### Q282 · Shared understanding and authorization to begin

Do you confirm that the decisions across all 16 rounds represent our agreed direction, and authorize me to begin implementation under the boundaries established above?

**Decision:** Begin with Phase 0, preserve the complete design in the repository, create the development branch, establish the verification baseline, and proceed into the controller foundations without another general planning round.

Continue through independent implementation work until a genuine decision, environmental blocker or live-test authorization is needed.
