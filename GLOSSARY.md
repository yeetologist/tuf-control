# TUF Control

TUF Control coordinates laptop hardware settings for different uses and power sources. It distinguishes the behavior the owner wants from what the hardware actually reports.

## Language

### Policy and hardware

**Workload**:
A set of requested hardware settings for a purpose such as gaming or compiling. A **Workload** can select a **Platform profile** but is not itself a firmware mode.
_Avoid_: Profile, platform mode

**Platform profile**:
A firmware operating mode such as Quiet, Balanced or Performance. Two **Workloads** can select the same **Platform profile** and request different power limits.
_Avoid_: Workload

**Preset**:
A reusable group of settings for one domain, such as cooling. Several **Workloads** can share a **Preset**.
_Avoid_: Workload, template

**Template**:
A starting point for creating a **Workload**. An existing **Workload** does not track later changes to its **Template**.
_Avoid_: Shared preset

**Power-source variant**:
The changes to a **Workload** that apply on a particular power source, such as battery power.
_Avoid_: Separate workload

**Draft**:
A proposed change to settings that has not been saved. Applying a **Draft** does not save it.
_Avoid_: Saved workload

**Active snapshot**:
The resolved settings of a **Workload** at the time it was applied, including the selected **Power-source variant** and values from shared **Presets**. It records intent, not **Observed state**.
_Avoid_: Live readings, baseline

**Desired state**:
The settings TUF Control intends to maintain under the current conditions and safety restrictions.
_Avoid_: Actual settings

**Observed state**:
The most recent hardware readings and when they were taken. An acknowledged request without a readback does not establish **Observed state**.
_Avoid_: Requested settings

**Conservation preference**:
The normal end-of-charge limit the owner wants to keep across **Workloads**. A saved preference is not an observed threshold.

**One-time full charge**:
A temporary 100% charge limit that leaves the **Conservation preference** intact. Unplugging, expiry or cancellation ends the override; it does not guarantee the battery will reach 100%.

**Drift**:
A difference between **Observed state** and **Desired state** outside the allowed range or expected dynamic behavior.
_Avoid_: Any change in a reading

### Reference and recovery

**Stock**:
Operation under firmware and driver defaults without custom tuning. Stock is not a particular **Workload** or a fixed set of wattages.
_Avoid_: Balanced, safe mode

**Baseline**:
A measured reference state under recorded conditions, including power source, **Platform profile** and graphics mode. A **Baseline** is not necessarily **Stock**.
_Avoid_: Factory defaults

**Safe recovery**:
A conservative response to a failed or interrupted change. It is distinct from returning to **Stock** or restoring previous settings.
_Avoid_: Factory reset, undo

### Control instructions

**Set**:
A request for a particular value.

**Inherit**:
A request to use the applicable underlying policy rather than specify a value here.
_Avoid_: Preserve

**Preserve**:
A request to leave the existing setting untouched for this transition, even if previous tuning remains.
_Avoid_: Stock, inherit

**Unmanaged**:
A capability outside TUF Control’s authority. Its current value need not be **Stock**.
_Avoid_: Preserve, disabled

### Power management

**Power draw**:
The rate at which a component consumes energy, measured at a point in time or averaged over an interval.
_Avoid_: Power limit

**Power ceiling**:
An upper power allowance reported for a component under current conditions. It can change independently of a **Manual cap** and does not predict actual **Power draw**.
_Avoid_: Power consumption, sustained wattage

**Manual cap**:
A power limit explicitly requested by the owner. The effective **Power ceiling** may differ from the request.
_Avoid_: Driver default

**Dynamic Boost**:
NVIDIA’s automatic allocation of power between the CPU and GPU. Availability does not establish that allocation is active.
_Avoid_: CPU boost

**Validated tuning range**:
The range of manual settings tested for a capability under specified conditions. A value observed in a **Baseline** is not necessarily in this range.
_Avoid_: Hardware maximum, safe for every workload

### Cooling

**Fan curve**:
A set of temperature points and requested fan duties for one fan. Duty is a control input, not measured rotational speed or noise.
_Avoid_: RPM target

**Factory cooling**:
Fan behavior under firmware control with custom **Fan curves** disabled. Stored curve points alone do not identify the active firmware behavior.
_Avoid_: Resetting curve data

**Cooling preset**:
A **Preset** specifying coordinated CPU and GPU fan behavior. The two fans can have different temperature points.

**Thermal constraint**:
A temperature-related restriction on performance. A high temperature alone does not establish that thermal throttling has occurred.
_Avoid_: Power limit

### Battery and charging

**Charge limit**:
The requested percentage at which battery charging should stop. A lower limit is not a request to discharge the battery.
_Avoid_: Current charge, charge rate

**One-time full charge**:
A temporary override that permits charging to 100% without replacing the normal **Charge limit**.

**Capacity retention**:
The battery’s reported full-charge capacity divided by its design capacity. It estimates usable capacity, not the percentage currently charged.
_Avoid_: Charge level, remaining runtime

**Power source**:
The supply currently powering the laptop. Detecting an attached charger alone does not establish the effective source or the available input power.
_Avoid_: Connected port

### Display and lighting

**Refresh rate**:
The nominal number of display refreshes per second for the selected output mode. It is not the rate at which an application produces frames.
_Avoid_: Frame rate

**Variable refresh rate (VRR)**:
A display capability that allows refresh timing to follow frame delivery within supported limits. Support does not imply activation.

**Panel overdrive**:
A panel feature that changes pixel response behavior. It is independent of the selected **Refresh rate**.

**Lighting preset**:
A **Preset** for keyboard brightness, color and supported effects. The requested effect is not necessarily **Observed state**.

### Automation and manual control

**Automation rule**:
A condition or group of conditions with a priority and a requested action. Matching several rules does not combine their **Workloads**.

**Manual override**:
An explicit user choice that takes precedence over ordinary automation until it expires or is released. It remains subject to hardware and safety constraints.

**Pin**:
A **Manual override** that retains the chosen **Workload** across power-source changes. It preserves the choice, not the exact settings of an incompatible **Power-source variant**.

**Command-scoped workload**:
A **Workload** requested for the lifetime of a command. When it ends, the applicable policy is determined again.

**Automation pause**:
A temporary suspension of ordinary automatic selection. It does not reset tuning, suspend safety measures or select **Stock**.

### Benchmarking and verification

**Hardware verification**:
A check of whether the **Observed state** confirms a requested change. An acknowledgement without an independent reading is not verification of the physical effect.

**Benchmark session**:
An exclusive period for measuring a defined task under recorded conditions. It does not suspend safety restrictions.

**Efficiency**:
Useful work completed per unit of energy in a stated measurement domain. CPU package efficiency is not whole-laptop efficiency.

**Stability evidence**:
The tests, conditions, durations and outcomes associated with a particular tuning configuration. A passing result does not establish stability outside the conditions tested.
_Avoid_: Guaranteed stable

### Failure handling

**Required component**:
A part of a **Workload** that must succeed for the workload to count as applied. A cooling prerequisite for a power increase cannot be made optional.

**Rollback**:
An attempt to undo changes from a specific operation and restore the previous eligible settings. It is distinct from **Safe recovery**.

**Boot snapshot**:
A record of eligible hardware settings before management first changed them during the current boot. It need not match **Stock**.

**Quarantine**:
A restriction on automatic selection of a particular configuration after repeated failures. It does not establish the cause of those failures.

**Recovery readiness**:
The extent to which a capability has a demonstrated path back to an acceptable operating state after failure.
