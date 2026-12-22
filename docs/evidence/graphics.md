# M8 graphics diagnostics and transition previews

**Read-only AC baseline and active NVIDIA telemetry verified, including a short synchronized Vulkan render and two supervised ten-second FurMark runs with different NVIDIA power-service states.** No long-duration stability or tuning test. The diagnostics path reports observations, not ownership. A separate [Managed Dynamic Boost trial](#managed-dynamic-boost-trial) controls a bounded NVIDIA service instance. [One idle AC trial](#physical-managed-dynamic-boost-trial--2026-12-20) passed through the public controller and helper sockets. No GPU cap, clock, voltage, LACT profile or MUX writes. [Historical FA507UI measurements](fa507ui-baseline.md) are not validation of this code or recommended limits.

## Reading the snapshot

Use **Graphics → Read status** or `tufctl gpu status --json`. This is a separate on-demand request. Ordinary controller and GPUI polling do not request graphics samples. Explicit Dynamic Boost trials use separate monitored NVML samples until cleanup. `graphics_available` advertises the request, not the presence of a GPU. The GPUI view shows time since receipt, not a live stream. RPC failures do not silently fall back to legacy tuning.

- `devices` lists PCI display-class functions sorted by address, including unbound and suspended devices. A missing PCI tree is an error, not an empty list. Unknown runtime state does not mean off. An active AMD adapter bound to `amdgpu` can report device-local busy percentage, edge temperature, average power and clocks; missing fields are not zero. APU power can include shared consumption. Vendor alone is not a Radeon model identification.
- [`nvidia_audio`](#nvidia-audio-during-recovery) lists NVIDIA PCI HD Audio functions separately, including their driver and runtime status. `[]` means none observed; `null` or a missing field means unavailable. This is not sound output selection, activity or power-off evidence.
- `services` is systemd active state for known units, not start-at-boot intent or exclusive ownership. `not_loaded` is not proof of masking. `dynamic_boost_active` is unknown even with an active power daemon. `manual_cap_mw` is null because TUF Control has not requested a cap. The driver may have other writers.
- `supergfxd.reported` is the backend's Mode answer, **not** physically verified display routing. `configured`, `pending`, `required`, and `supported` are distinct. Unavailable or incoherent reads give no previews. `graphical_sessions` counts online/active graphical user sessions via logind, not all GPU clients. No count is permission to switch. The preview lists expected actions, blockers and warnings; dismissing it has no effect on a pending backend operation.
- If `lactd.service` is active, the controller can read profile metadata from its system socket. `selected: null` means the default configuration, **not stock**. `lact: null` means metadata unavailable; no property is emitted if the service was not observed active. Only names, selected profile, automatic switching and names with hooks are returned. No watcher state, application filters, commands or V/F data are exposed. Native cooling still excludes LACT. Do not start LACT to fill in a reading.

## Explicit NVIDIA inspection

`services.tuf-control.nvmlProbe` defaults off and is effective only in Managed mode. It installs a root-only systemd socket and short-lived unprivileged helper. The persistent controller keeps `PrivateDevices` and receives no NVIDIA nodes. The helper runs with a dynamic user, no capabilities, a private device namespace, specific device access for `nvidiactl` and `nvidia0`, and a five-second runtime limit. Outside a Managed trial only **Probe NVIDIA** or `tufctl gpu probe --json` requests a sample. No arbitrary paths, PCI selectors, limits or wake flag are accepted on the public socket.

`Controller::graphics` checks the platform and board, one active NVIDIA display adapter (`10de:2860`), NVIDIA driver and an idle, advertised Hybrid or dedicated mode. It obtains the same supergfxd state twice from a single root-owned D-Bus name owner. The helper checks the model and active PCI target again before loading the fixed NixOS driver library with lazy `nvmlInit_v2`. It looks up by PCI address rather than index and checks the combined device/vendor ID and BDF before and after telemetry. The controller rechecks the backend owner, state and active address before publishing. `can_probe` means preconditions passed, not that library access will succeed. Unsupported individual calls yield null.

The driver-reported draw on this Ada GPU is a one-second average. Driver power-management limit, enforced ceiling, default and reported min/max use different calls; none proves a safe manual range, actual allocation or Dynamic Boost activity. Time-of-check races with runtime suspend, external writers and hotplug remain possible. An explicit sample can affect power or hold the GPU awake. No automatic retry or fallback to `nvidia-smi`. The feature does not promise zero wakeups on real hardware.

## Reference trace

Independently implemented against the following behavior; no upstream code was copied. See [decisions](../architecture/decisions.md) Q11–13, Q42 and Q68–74.

| Reference | TUF Control boundary and differences |
|---|---|
| Linux 7.3.5 `drivers/pci/pci-sysfs.c` (`pci_config_attr`) and `drivers/base/power/sysfs.c` (`runtime_status_show`), GPL-2.0 | `hardware::graphics::scan` reads cached identity and PM status, not PCI config space, link attributes or driver statistics for sleeping devices. Missing PM status is unknown, unlike supergfxctl's read-error fallback to Off. |
| Linux 7.3.5 `drivers/gpu/drm/amd/pm/amdgpu_pm.c` (MIT), `amdgpu_pm_get_sensor_generic`, `amdgpu_pm_get_access_if_active`, `amdgpu_hwmon_show_*` | `hardware::graphics::amd` uses active-only attributes in this kernel. No frequency writes or inferred independent APU budget. |
| NVIDIA 615.78.08 `nvidia-settings` `NvCtrlAttributesNvml.c` (GPL-2.0) and `src/nvml.h` (NVIDIA terms); `nvml-wrapper` 0.13.0 (MIT OR Apache-2.0) | `hardware::graphics::nvidia` uses the safe Rust API, including `power_usage`, `power_management_limit`, `enforced_power_limit`, `power_management_limit_default` and constraints. Missing metrics remain unavailable. No proprietary powerd implementation was available. |
| supergfxctl 5.2.7 `a86383e` (MPL-2.0), `zbus_iface.rs`, `config.rs`, `controller.rs`, `actions.rs` | `controller::graphics` queries the running daemon via its unique name without activating it. `Config` uses the server's `(ubbbbtu)` structure, not the outdated proxy tuple. Dedicated `Supported` may return only dedicated. `core::graphics::Switching::preview` distinguishes a MUX reboot from Hybrid ↔ Integrated logout. Leaving dedicated initially stages only the MUX. `always_reboot` or `no_logind` can bypass waiting. The actual wait loop has a 30-second timeout, not the configured duration. Even Integrated startup can remove PCI devices and kill clients. No `SetMode` or `SetConfig`. |
| LACT 0.10.1 `30dc182` (MIT), `lact-daemon/src/{socket.rs,server.rs,server/handler.rs,suspend.rs,server/gpu_controller/nvidia.rs}` | `controller::lact` uses one bounded newline `list_profiles` with `include_state: false` on a restricted root-owned socket, matching root peer and service MainPID. No alternate user socket or reconnect. `set_current_profile` cleans up, reapplies and may execute hooks. Startup, rediscovery and resume can reapply settings; `apply_power_cap(None)` can reset the driver default. Neither null nor automatic switching off is a safe reset. Legacy GPU rollback remains incomplete. |
| ASUS 6.5.0 `ec09e76` (MPL-2.0), `ctrl_platform::manage_nvidia_powerd`, `asus_armoury.rs`, `asus-shutdown`; supergfxctl `StagedAction::perform` | ASUS supply changes and firmware writes, deferred shutdown actions, supergfxd startup and transitions can affect powerd or graphics state. Report unit states; do not assume a running service is an exclusive writer or alter its lifecycle. |

## Verification and remaining work

Rust tests exercise invalid/missing PCI attributes, non-display functions, inactive and ambiguous devices, device replacement, BDF normalization, partial AMD observations, unknown limits, strict request decoding, absent opt-in, session blockers, mismatched and pending mode reports, and privacy of LACT metadata. The shared `tuf_protocol::graphics::rows` renderer is used by both clients. The physical render checks below are separate from these tests.

`nix/test-graphics.nix` runs the packaged CLI and daemon, with synthetic PCI and DMI, a D-Bus fixture and a small test-only NVML library. The updated fixture requires lazy `nvmlInit_v2` and a non-default PCI address; the flagged `NO_ATTACH` path now reproduces a failed handle lookup. Distinct synthetic values are 12.34 W draw, 95 W driver limit, 80 W enforced ceiling, 55 W default and 15–140 W reported constraints. No real driver, firmware, clock, temperature, mode or power-state evidence follows from this test. The first VM attempt overmounted all of `/sys`, hiding the cgroup mount from the helper. The fixture now substitutes only the PCI and DMI directories; production protections were not relaxed.

On 2026-12-20, all 122 Rust tests, source checks, formatting, strict Clippy, locked release, package builds, flake checks and all eight VM suites passed. The graphics VM passed in 11.85 s. The real helper socket accepted zero connections through ordinary status, suspended GPU, conflicting pending mode, incompatible version and invalid enum cases; exactly one after explicit inspection. Removing the adapter blocked another probe. No fake `SetMode` call occurred. The LACT fixture saw only the metadata request, returned a profile with a hook and a private rule, and a later insecure socket was rejected. Neither private string appeared in the CLI reply. A missing daemon was not started by observation. An outsider could not query the controller. The CLI rejected `gpu limit 95 --apply`, `gpu mode Integrated` and `gpu probe --apply`; this is not a test of an implemented cap transaction or MUX recovery.

Before further live inspection, obtain separate approval and recheck deployment, private baseline and recovery route. Treat active NVML inspection as a separate power-affecting operation. Verify each adapter and graphics mode separately. Retain the current backends. GPU caps, V/F readback, profile application, rollback after partial writes, interrupted and cancelled switches, reboot routing, Dynamic Boost coordination and power impact still need independent evidence. Never use legacy `gpu mode` as a preview.

## Read-only AC baseline — 2026-12-20

At 01:16:22–24 WIB on FA507UI (BIOS 313, Ryzen 9 8945H, Balanced, conventional AC), the tested M8 CLI and daemon ran as the regular user in **Observe** mode, with private sockets, read-only sysfs and no NVIDIA device nodes. No test workload was running. A matching Managed specialisation had been built and dry-run against the earlier immutable host source, **not activated**. An ordinary activation can pull in enabled units through active targets. `nvidia-powerd` was enabled but had stopped successfully at 00:51:43 WIB, so changing generations could have disturbed the baseline. The existing M5 controller remained in place throughout.

Three `gpu status --json` responses and 13 independent PCI/sysfs snapshots agreed on both display functions: `0000:01:00.0` (`10de:2860`, nvidia) and `0000:66:00.0` (`1002:1900`, amdgpu). Both were already runtime-active. This does **not** establish no-wake behavior for a suspended GPU.

| AMD driver metric | TUF samples | Independent sysfs range |
|---|---|---|
| Busy | 0%, 0%, 0% | 0% |
| Graphics clock | 800 MHz throughout | 800 MHz |
| Edge temperature | 48, 46, 45 °C | 45–50 °C |
| Average power | 11.444, 11.396, 10.411 W | 10.369–13.876 W |
| Memory clock | unavailable | unavailable |

Dynamic readings were interleaved, not synchronized. This is a consistency check, not sensor calibration. AMD power may include the APU; it is not NVIDIA draw or necessarily iGPU-only consumption.

Separate D-Bus reads before and after matched supergfxd 5.2.7: dedicated `AsusMuxDgpu` reported, configured and solely advertised, no pending target or required action. TUF reported one graphical session, blocked switch previews, `supergfxd` active and `nvidia-powerd`, LACT and ASUS services inactive. No inference of Dynamic Boost allocation. `nvml_enabled`, `can_probe` and `writable` were false. No NVIDIA telemetry, service action, GPU switch or stress workload was requested.

Private backup checksums, archived controller and backlight files, desktop snapshot, brightness, overdrive, charge, power, boost, cooling and tracked service invocations matched after the observer exited. Original M5 process unchanged, generation 65 still default. No outstanding restoration.

## Active NVIDIA telemetry and Vulkan smoke check — 2026-12-20

**Scope:** FA507UI, BIOS 313, RTX 4070 Laptop, NVIDIA 615.78.08, conventional AC, Balanced, CPU boost on, factory fans, dedicated graphics with both adapters already active. Desktop 2560×1440 at 165.003 Hz, VRR off. `nvidia-powerd` remained inactive, LACT masked. No GPU limit, voltage, clock, MUX or service changes. A fresh private archive was compared before and after. The packaged `tuf-controld nvml-sample` helper was run as the regular user with read-only sysfs, private process and network namespaces, only the two necessary NVIDIA nodes, fixed driver library and a timeout. M5 stayed running. This exercised the actual hardware adapter, **not** the M8 Managed public socket or GUI on real hardware.

**Defect and correction.** At 01:20:41 WIB the original helper returned `NotFound` while `nvidia-smi` saw the target. In the same sandbox, the safe Rust binding's `NO_ATTACH` initialization failed to resolve both `0000:01:00.0` and `00000000:01:00.0`. Lazy `nvmlInit_v2` resolved both. NVIDIA's 615.78.08 `nvml.h` specifies lazy initialization with targeted handle acquisition; the handle request may initialize the device. `hardware::graphics::nvidia::collect` now uses that API only after the explicit active-device checks. There is no second attempt, index fallback or forced initialization. The initial successful Rust read printed the wrapper's `Four`; map the NVML numeric code to `P4` instead, and leave unknown states unavailable. The revised graphics VM checks both lookup behavior and `P4`.

**Packaged readback.** At 01:25:55 WIB the fixed helper reported 53 °C, GPU busy 31%, memory busy 8%, 8188 MiB total, 585 MHz graphics, 6001 MHz memory, P4 and 13.505 W. Bracketing `nvidia-smi` reads reported 53 °C, 31%, 8%, 8188 MiB, 600 then 585 MHz, 6001 MHz, P4 and 13.51 W. Both clients use the same underlying NVIDIA driver, not independent electrical instrumentation. Both reported a 55 W enforced ceiling and default, a 5–140 W reported range, and **unavailable** configurable limit (`null` / `[N/A]`). These numbers are not permission to set a cap. Compilation and VM activity affected early temperature readings; they were excluded from the render comparison.

**Render check.** After builds finished and the machine cooled, an unprivileged vkmark 2025.01 Phong shading scene requested 800×600, FIFO presentation, five seconds and an NVIDIA-only Vulkan ICD. Device enumeration and renderer output identified `10de:2860`. The ad hoc harness held the controller transaction lock during rendering and used a ten-second hard timeout. It monitored AC, profile, factory control, fan tachometers, GPU runtime state, powerd state, CPU Tctl, GPU temperature and power. Conservative trial cutoffs included CPU ≥86 °C, GPU ≥76 °C, draw ≥68 W, missing telemetry or a changed ceiling. These are trial guards, not validated hardware thresholds or permanent settings.

The first native Wayland attempt failed with `vk::Queue::presentKHR: ErrorOutOfDateKHR` and score zero **despite exit code zero**. The failure was retained; the stopped renderer, released lock and baseline were checked before using XCB via XWayland. The second attempt (01:28:26–40 WIB including baseline and cooldown) reported **165 FPS, 6.061 ms/frame**. This was synchronized to the display, not a throughput score. No visual artifact assessment was made.

| Native telemetry | Before (4 samples) | Render (12 samples) | After (6 samples) |
|---|---|---|---|
| Median one-second average draw | 13.429 W | 17.673 W (peak sample 17.947 W) | 13.541 W |
| Graphics clock | 465–495 MHz | 495–1605 MHz | 915 down to 555 MHz |
| Memory clock | 6001 MHz | 6001–8001 MHz | 6001 MHz |
| Performance state | P4 | P4 → P3 → P0 | P4 |
| GPU temperature | 50 °C | 50–51 °C | 50 °C |
| Enforced limit | 55 W | 55 W | 55 W |

Peak sampled CPU Tctl during the successful scene was 61.25 °C. GPU busy did not increase (38% before, 27–38% during); the clock and draw response, not utilization saturation, is the evidence here. A subsequent driver read at 01:29:07 WIB showed 465 MHz, P4, 13.44 W and 50 °C. No matching Xid, GPU reset, hardware error or critical thermal message was found in the checked kernel log interval. Both service invocation and backend state, Niri snapshot, controller readings, archive contents and boot default matched. No remaining test process or pending restoration.

**Remaining gates:** this does not establish power-limit enforcement under saturation, sustained stability, adaptive boost, no-wake behavior, visual correctness or performance improvement. Actual Managed deployment, supervised stress testing, active powerd comparison and tuning recovery are distinct gates. Keep the configuration unchanged until each is authorized and safe.


## Supervised FurMark Vulkan check — 2026-12-20

**Scope:** one short saturation check at the existing 55 W enforced ceiling, not a cap write. FA507UI, BIOS 313, driver 615.78.08, conventional AC, battery full, Balanced, CPU boost on, factory cooling, dedicated graphics, `nvidia-powerd` inactive, LACT masked. The internal screen remained at 2560×1440, 165.003 Hz, VRR inactive. The user confirmed readiness after being asked to keep the charger connected, vents clear and watch the display. The user subsequently confirmed normal rendering for this 55 W run.

A fresh private backup and direct service, mode, desktop, cooling and driver observations preceded the run. During preflight two FurMark **information-only** queries with `--no-gpumon --disable-traces` together segfaulted in `libgxc_r_linux_x64.so`. The same sandbox without that pair reported the expected NVIDIA device twice. The individual cause was not isolated. No GPU reset or Xid was observed. The actual render omitted those switches. Do not use a failed information query or a successful exit alone as evidence of rendering.

At 01:40:39–01:41:03 WIB, an ad hoc monitor used the same repaired M8 helper as the smoke check. The normal user ran FurMark 2.10.2.0 via XWayland, `furmark-vk`, GPU 0, 800×600 window, 10 s maximum and a separate 15 s timeout. A private network namespace, temporary home and NVIDIA-only ICD were used. The renderer identified `10de:2860`, NVIDIA GeForce RTX 4070 Laptop GPU, Vulkan 1.4.351. The transaction lock, AC, factory flags, both tachometers, runtime state, power service, CPU and GPU temperatures, draw and enforced ceiling were checked. Same conservative thermal and draw cutoffs as the smoke check. These checks are external to the application, not an integrated benchmark controller.

**Result:** FurMark exited normally after reporting 1,783 frames over 10,002 ms; minimum / average / maximum **176 / 178 / 182 FPS**. Not a standardized preset score. The monitor captured four baseline, 29 process-window and ten cooldown samples. The 25 samples with GPU busy at 100% spanned 9.58 seconds, each reporting `SW_POWER_CAP` and no thermal throttle flag. No thermal or driver fault was found in the checked render and cooldown kernel interval. No artifact scan was performed.

| Measurement | Before | Saturated samples | Cooldown |
|---|---:|---:|---:|
| Median one-second average GPU draw | 15.298 W | 54.901 W | 13.556 W |
| GPU temperature | 50–51 °C | 56–61 °C | 55 down to 53 °C |
| Median graphics clock | 1605 MHz | 1515 MHz | 712.5 MHz |
| Reported enforced ceiling | 55 W | 55 W | 55 W |

Peak sampled draw was 55.326 W. A reported power ceiling is not a guarantee every sample falls below it. GPU temperature peaked at 61 °C in NVML versus 60 °C in FurMark. Maximum sampled CPU Tctl was 71.125 °C in the process window and 72.125 °C during cooldown. CPU/GPU fans remained around 2900–3000 / 2800–2900 RPM. A later `nvidia-smi` read reported P8, 52 °C, 7.78 W and unchanged 55 W default and enforced limits. Configurable power limit remained unavailable.

The workload exited, the lock was released, and the private archive comparison, checksums, desktop, tracked service invocations, backend state, boost, charge, fan settings, keyboard brightness and panel overdrive matched. Original M5 process unchanged; boot default still generation 65. The observations support power limiting at the existing ceiling under this short workload. They do not establish manual cap support, a safe higher ceiling, long-run cooling, stability, or Dynamic Boost behavior. The subsequent powerd comparison is recorded separately below.


## Temporary NVIDIA powerd comparison — 2026-12-20

**Observed result:** with `nvidia-powerd` temporarily active, NVIDIA reported a varying enforced ceiling, reaching 95 W under load. Draw and clocks increased while the driver default stayed 55 W. Stopping the daemon returned the enforced ceiling to 55 W. This is evidence of dynamic allocation behavior in this session, not an independent readout of NVIDIA’s internal policy or a fixed 95 W setting.

The existing M5 deployment, AC, battery full, Balanced platform, boost, factory cooling, dedicated GPU, driver 615.78.08 and desktop were unchanged. The tester used the same non-root FurMark 2.10.2.0 Vulkan demo, 800×600 window, ten-second limit, independent 15-second timeout and packaged M8 helper. An external guard held the controller transaction lock, started the already enabled but inactive `nvidia-powerd.service`, checked its invocation, and stopped it on completion. Its control channel also had a timeout and disconnect cleanup. This did not change boot enablement, manually set a cap or add a service-control operation to TUF Control. The transient guard is not durable interruption recovery. CPU Tctl ≥86 °C, GPU ≥76 °C, draw ≥102 W, enforced ceiling outside 55–95 W during the active phase, AC loss, fan faults, thermal throttle flags or invalid telemetry would stop the check. These bounds are session guards, not recommended limits.

At 01:45:13–16 WIB a preflight expecting exactly 95 W stopped **before starting FurMark**. TUF sampled 92.018 then 90.657 W; `nvidia-smi` showed 90.66 W. The daemon exited and 55 W and the original state were verified. The comparison then required a raised pre-render ceiling no higher than 95 W and agreement between both clients to rounding precision, rather than an exact historical value. No forced allocation or retry of a failed power write.

At 01:46:09–36 WIB, including baseline and cooldown, powerd ran from 01:46:11 to 01:46:26. The pre-render ceiling moved from 83.972 to 91.079 W (`nvidia-smi`: 91.08 W). The renderer identified `10de:2860`, RTX 4070 Laptop, and exited normally. The following power and frequency summaries use only 100% busy samples, not startup and teardown. Peak temperatures cover the process window.

| Metric | Prior powerd inactive | Temporary powerd active |
|---|---:|---:|
| Frames / duration | 1,783 / 10,002 ms | 2,337 / 10,002 ms |
| FPS min / average / max | 176 / 178 / 182 | 217 / 233 / 242 |
| Saturated samples | 25 | 23 |
| Enforced ceiling | 55 W | 82.206–95 W |
| Median one-second average draw | 54.901 W | 89.105 W |
| Peak sampled draw | 55.326 W | 95.242 W |
| Median graphics clock | 1515 MHz | 2025 MHz |
| Peak GPU temperature | 61 °C | 67 °C |
| Peak CPU Tctl | 71.125 °C | 70.375 °C |

The second run reported `SW_POWER_CAP` on 22 of 23 saturated samples, `GPU_IDLE` on the first and no thermal reason. A one-second power average need not track the instantaneous ceiling exactly. The two rounded average frame rates differed by about 31%. These are single short runs with different starting temperatures, clocks and background load. No sustained performance, stability, efficiency, visual correctness for the second run, or game FPS conclusion follows. There was no artifact scan.

After powerd stopped, all ten cooldown samples showed a 55 W ceiling. Driver readbacks immediately after cooldown and again later confirmed 55 W enforced/default, configurable limit unavailable. All 113 sampled CPU policy attributes matched before, after startup, at the mid-load checkpoint and after stopping. This is not SMU package-power readback. The transaction lock was released, service inactive and still enabled, unrelated service invocations unchanged, renderer gone, archive and checksums verified. No matching kernel faults during the comparison. Desktop, supergfxd state, keyboard, overdrive, charge, boost, platform and cooling observations matched. M5 remained active, generation 65 still default; no outstanding restoration. No powerd ownership, cap or V/F writes are implied.

## Managed Dynamic Boost trial

**Scope:** a 15-second, explicit service-only experiment, not a persistent setting, a benchmark runner or an automatic workload action. The [physical service-only check](#physical-managed-dynamic-boost-trial--2026-12-20) is distinct from the simulated fault tests. The FurMark comparison above used the stock service under an external guard; its numbers do not validate this controller. The observed 55 W baseline and 95 W upper bound are rejection criteria for this experiment only, never limit requests.

### Deployment and competing writers

- Nixpkgs `nixos/modules/hardware/video/nvidia.nix` creates a `Type=dbus` service wanted by `multi-user.target` with the driver's `bin/nvidia-powerd`, `lscpu` and `nvidia.powerd.server`. The packaged D-Bus policy permits root to own that name. `supergfxctl` 5.2.7 `controller::do_boot_tasks`, `StagedAction::perform` and `toggle_nvidia_powerd` target `nvidia-powerd.service` directly. ASUS may act even when the battery toggle is off. An inactive unit alone is not isolation.
- `nix/central.nix` requires `nativeCooling`, `nvmlProbe` and the stock Dynamic Boost option off. **Opting in changes deployment ownership**: the stock service is masked, not commandeered. It cannot be used as an in-place trial of an enabled-but-stopped stock service. No central runtime enable/disable, unmask, generation switch or edit to the user's configuration. Restore the previous deployment and independently check enablement, runtime state and driver baseline after any future authorized test. A target activation can start an enabled service.
- A separate `tuf-powerd@<UUID>.service` uses the NVIDIA binary and D-Bus policy. It has no boot dependency pulling it in, no restart policy, no restart on NixOS definition change, a sleep conflict, a five-second job timeout, four-second start/stop timeouts and a 16-second runtime backstop independent of the controller. The controller's 15-second boottime deadline includes startup; observation frequency, scheduler delays and termination time mean this is not a hard physical cutoff.
- A VM originally reproduced an unsafe automatic second launch on `systemctl restart tuf-controld` with `BindsTo=`. systemd 262 `systemd.unit(5)` describes restart propagation. `StopPropagatedFrom=` instead propagates stops without requesting a new launch. The regression compares the simulated daemon start count before and after controller restart. The runtime backstop also applies if the controller crashes or stops sampling.

### Transaction and evidence boundary

1. `core::powerd::eligible`, `policy::Layer` and `ResolvedWorkload` preserve omission for old stores. The optional flag is inherited per source. AC, Balanced or unchanged platform and preserved/unmanaged GPU tuning are required for workload trials. The full planner blocks trial execution, including automatic requests. CLI and GPUI use `PowerdStatus`, `PowerdPreview`, `PowerdStart` and `PowerdRevert`; clients cannot select a unit, executable, duration, cap or arbitrary command.
2. `controller::powerd::system::context` checks FA507UI/8945H, conventional AC, factory Balanced, both ASUS RPM labels in 1001–7999 RPM, Tctl 10 to below 72 °C at preflight (below 86 °C during monitoring), no conflicting charge or CPU recovery, all 16 active boosted AMD P-State policies and frequency bounds, one active `10de:2860` on `nvidia`, and idle dedicated supergfxd state. It checks masks, current systemd states and absence of an existing powerd bus owner. The controller compares the preview again under the transaction lock, including boot, device inode, unique backend owner, workload revision and sequence. Preview does not probe NVML.
3. `Controller::begin_trial` validates the systemd template against the immutable installed fragment, refusing drop-ins or a pending reload. Two NVML samples require enforced and default 55 W, no configurable limit, GPU 10–60 °C, draw above zero and below 24 W and usage under 70%. The root-only helper socket and existing dynamic-user sandbox are unchanged. The controller durably saves `starting` before one `StartUnit` in fail mode. Running requires a matching systemd invocation ID, MainPID and root bus peer, plus **two consecutive raised ceilings**, not a successful start or a fixed 95 W. A later return to 55 W is not proof the daemon stopped.
4. While running, the controller retains the transaction file lock and samples on a nominal one-second timer and power notifications. `Record::monitor` brackets observations with fresh checks. Missing required readings, hardware/thermal slowdown, GPU temperature ≥76 °C, draw ≥102 W, ceiling outside 55–95 W, AC loss or context drift cause early cleanup. These are experimental guards, not safe operating recommendations. No SMU, voltage or internal NVIDIA allocation readback is inferred.
5. Expiry, explicit revert and recovery of a recorded running trial use `Record::restore`. For an active unit, `system::stop` opens a Linux PID handle and checks the same invocation and owner before sending TERM through the handle, never by service name or bare PID. It does not stop another invocation, replay CPU settings or re-enable anything. Restoration requires inactive/absent/failed unit with no bus owner, two matching 55 W enforced/default samples, absent driver limit and the original CPU policies and bounds. This verifies service release and those readings, not unrelated hardware state.
6. Inspect `tufctl gpu powerd status --json` and the private `powerd.json` journal alongside the unit and controller logs. A lost client reply is not a reason to resend a start. A same-boot recorded `running` trial without its in-memory lease is recovered, never resumed. A different boot, interrupted `starting`/`stopping`, failed or uncertain startup, identity mismatch, corrupt record or unverifiable restoration blocks new changes. Wait for the independent service timeout, preserve evidence and inspect the actual owner, driver and CPU state; do not delete the journal or stop an unknown replacement. No generic forced unlock is provided.

### Managed CPU and trial coexistence

`managedCpu` used to exclude `dynamicBoostTrial` at evaluation, preview and execution. With both explicitly enabled, the controller instead checks CPU and trial journals, the shared transaction lock and live service ownership. This is different from asusd’s supply-based powerd switching (`ctrl_platform.rs`) and supergfxd’s service actions (`actions.rs`): neither owns the masked stock unit here. The 15-second trial, two raised-ceiling samples, matching systemd invocation and post-stop 55 W plus CPU frequency/bounds checks remain mandatory. An active trial is not permission to run a factory-power benchmark. No automatic start on boot, reconnect or resume.

`nix/test-cpu.nix` exercises a synthetic CPU workload, refusal of a trial without creating its journal, CPU restore and the factory benchmark stream with trial support configured. `nix/test-powerd.nix` (replacement guest) checks both module flags, CPU probe and benchmark exclusion during a trial, return after expiry, and continued refusal after a replaced service stops without verified restoration. These checks do not establish physical compatibility or simultaneous tuning. Keep the isolated boots for recovery.

### Generation 70 idle Boost trial

**Physical, FA507UI, 2026-12-22.** The isolated host source reproduced generation 69 exactly. Pinning `cf6b922` from GitHub produced the reviewed candidate with CPU management, native cooling, `dynamicBoostTrial` and `dynamicBoostSession` together on the default Dedicated desktop. The alternative profiles stayed separate. Verified a root-only archive, its digest, generation 69 and the generation 66 recovery entry before test activation. The stock NVIDIA and LACT units remained masked and inactive. No CPU tuning transaction was active.

On confirmed barrel AC, Balanced, factory cooling and CPU boost enabled, the installed CLI started **one** service-only trial (sequence 7), then requested explicit revert. The controller observed 93,578 mW. Independent `nvidia-smi` readings of the enforced ceiling were 55.00 W before, 93.58 W on all three samples during, then 55.00 W twice after. The driver default stayed 55 W. Draw during the trial was only 14.12–14.16 W at 51 °C and 38% reported utilization. This was a running desktop without an added workload, not a sustained power or performance test.

`restoration_verified` was true with reason `explicit revert`; no active trial or session unit remained. All 94 original attributes plus 32 min/max CPU scaling bounds matched before and after the trial and after boot-entry promotion. These include CPU boost, EPP and governor settings, not independent SMU limits or voltage. The NVIDIA display function was active and audio suspended at both endpoints. No background Boost was left on.

The active system and default entry are generation 70; the running kernel was booted from 66. Verified boot files for 69, the 66 rescue entry and all three specialisations. Only the TUF pin and Dedicated profile flags were updated in the host checkout, excluding unrelated pending edits from deployment. Boosted Quick was previewed only. No stress, hour-long session, suspend, reboot, MUX change, LACT write or undervolt. The watchdog session and boosted workload still require separate physical acceptance.

### Supervised Dynamic Boost session

[Q12](../architecture/decisions.md#q12--dynamic-boost-ownership) retains NVIDIA's allocator. Unlike `asusd` supply events and supergfxd's `toggle_nvidia_powerd`, AC insertion never starts our service. `PowerdSessionPreview` and `PowerdSessionStart` are separate from the 15 s trial, available only through the combined Managed opt-in. The session uses the same exclusive journal and ownership checks, two raised-ceiling observations and invocation-matched stop. It is not tied to a client PID. It never applies a CPU workload, custom power cap, negative CO or LACT profile. The conservative trial limits still apply: GPU below 76 °C, CPU Tctl below 86 °C, both fans 1001–7999 RPM, reported ceiling 55–95 W, draw below 102 W, no explicit slowdown or telemetry gap. Actual dynamic allocation can vary. A journaled sample is not continuous evidence.

The NixOS session template runs NVIDIA as the main D-Bus owner with a watchdog helper in the same unit. The controller sends a suspend-aware timestamp to a private socket after rechecking identity and fresh telemetry. Only increasing samples less than four seconds old can refresh the eight-second systemd watchdog (`systemd.service(5)`, `WatchdogSec`, `NotifyAccess`, `WatchdogSignal`). Missed renewals cause termination even if the controller is frozen. The controller's one-hour deadline includes admission; systemd bounds active runtime independently to 3601 s plus shutdown. No restart or replay. A different invocation is never signalled. Restoration requires two factory readbacks, service and bus release, and CPU policy and scaling-bound agreement. Unresolved journals remain blocked; inspect rather than deleting them.

On systemd 262 an inactive guest template reported `WatchdogUSec=infinity` despite `WatchdogSec=8`. [`service_get_watchdog_usec`](https://github.com/systemd/systemd/blob/v262/src/core/service.h) reads the original or overridden value; [service start](https://github.com/systemd/systemd/blob/v262/src/core/service.c#L3640) initializes the original. Check the immutable unit, manager and launcher environment before execution, then the active property and manager on renewal. The guest observed systemd’s eight-second watchdog timeout when the controller was frozen, not just a journal timeout.

The replacement guest uses a simulated allocator and NVML, not a laptop. Its checks cover survival beyond the shorter trial, manual revert, a stopped controller, conflicting CPU requests, unplug, and no reapplication on reconnect. Physical admission, longer sessions, thermal stability and lifecycle behavior remain unverified. Keep the isolated configurations and recovery path.

### Queued writers during Dynamic Boost trials

`nix/module.nix` defines the legacy `tuf-clean-shutdown.service` with a shutdown action and `RemainAfterExit`. A synthetic start held behind another unit stayed `inactive` with `start waiting` in systemd. Before the fix, the packaged `tufctl gpu powerd trial` returned a successful preview in that state. The negative control stopped at preview.

`controller::graphics::unit_states` now keeps the job flag from `ListUnitsByPatterns` alongside active state (`org.freedesktop.systemd1(5)`, job ID zero means no job). `powerd::system::isolated` rejects pending jobs on tracked thermal, legacy, NVIDIA and trial units and on supergfxd. Its active backend is still expected. The same check runs at preview, under the transaction lock before baseline sampling and again before start, and in service and render supervision. It is a snapshot, not a lock against an external writer. It cannot detect every change between observations.

`nix/test-powerd.nix` checks preview, CLI apply and a direct operator confirmation using a previously valid preview. A queued writer must leave zero NVML connections, no trial journal and no service launch. If queued during a running trial, supervision must stop only the pinned invocation, check the simulated 55 W baseline and release the transaction lock. The fixture verifies the external job is still waiting before removing it. A pending job on the trial unit itself prevents treating that unit as released. `restoration_verified` covers the trial’s own service and readbacks, not the future behavior of another queued writer.

### Offline verification — 2026-12-20

Package `hx4ag85v7bnq7i4913p4zhbk443y7ddk-tuf-control-0.1.0`. `nix/test-graphics.nix` and `nix/test-powerd.nix` use the packaged CLI as an operator, the real controller socket, systemd, a synthetic D-Bus power daemon, synthetic sysfs and the isolated helper with a test NVML library. No NVIDIA device or host service is involved.

- `test-powerd` (53.94 s): masked stock unit, outsider, sleeping adapter, Hybrid mode, unconfigured workload, battery, competing service, transaction lock and template drop-in cases refused. Preview and refusals before probing yielded zero helper connections. A saved Balanced workload trial observed 55 → 90.567 → 55 W with explicit revert. Duplicate start, wrong trial ID and concurrent probe were refused. AC loss, simulated Tctl of 86 °C, hardware slowdown, no raised ceiling and expiry all returned to a verified baseline. Both orderly restart and abrupt controller death recovered without increasing the daemon launch count. Failed service startup left an unverified journal and blocked another start.
- `test-powerd-replacement` (34.01 s): freezing the controller demonstrated systemd's independent runtime cutoff. The first version left a failed unit reserving `nvidia.powerd.server` after verified release, preventing a later trial. `CollectMode=inactive-or-failed` lets systemd unload the expired instance without clearing the TUF journal. The regression verified the baseline after resuming the controller, started another trial, externally replaced that invocation, then confirmed the replacement stayed active and the controller rejected both replay and stale revert. The VM removed its own replacement.
- Formatting, source rules, strict Clippy, 126 Rust tests, locked release, flake checks, packages and all eight previous VM suites passed. The GPUI permission checks are automated; rendering, physical service behavior and the deployment transition are not verified. No host activation, boot change or live experiment was performed for this implementation.

### Manual Dynamic Boost revert in GPUI — VM

The original service trial checked expiry on hardware and explicit revert through the CLI in a guest. Neither exercised a click on the actual **Revert now** control. `nix/test-powerd-gui.nix` runs the packaged dashboard as the unprivileged guest operator under Xvfb and software Vulkan. The synthetic service-only fixture has no render option and no opted-in workload. The test locates the last narrow dark action, then the wide highlighted confirmation and the distinct highlighted revert button on the fixed-size virtual display. This is specific to the test layout, not an automation method for a real desktop.

The test clicks **Preview trial**, checks there is still no journal, then clicks **Confirm 15 s trial**. It reads status through the operator CLI until the manual trial is running at a simulated 90.567 W ceiling. After the **Revert now** click it requires the same trial ID, reason `explicit revert` rather than expiry, `restoration_verified: true` and a 55 W enforced ceiling. `nix/test-powerd.nix` independently checks that the fake process marker is absent, the transaction lock is free and exactly one additional launch occurred. No CLI apply/revert substitutes for a GUI action. The subsequent workload, fault and recovery checks still run.

This covers the packaged GPUI → controller → synthetic powerd path, not a physical click, real NVML, a desktop layout at native scale or a stress trial. The previously observed active stock service and distinct running/booted systems require their own authorized handoff before any physical test.

### Revert priority during a dashboard refresh

A passive poll used the same busy flag as an action. The packaged guest reproduced a lost **Revert now** click by withholding only the session agent's `status` response after a trial started. The independent journal still showed `running` six seconds after the click. Handling the click alone was insufficient: GPUI 0.2.2 `LinuxDispatcher::new` sizes the worker pool from available parallelism. On the one-CPU guest a blocking session read occupied the only background worker until its five-second timeout.

For Q204, `gui/src/status.rs::Panel::work` runs passive status reads on the existing `blocking` pool and retains their GPUI task. `powerd.rs::revert_button` allows `Panel::send` to check the running trial ID even during a refresh. Only a permitted `PowerdRevert` may supersede that passive task. Dropping the task cancels delivery of the outdated snapshot, not necessarily the socket read. No active operation is cancelled or started in parallel with another write. The controller still enforces trial identity, the writer lock, service identity and baseline checks. No new retries, shorter timeouts or changes to automatic expiry.

`nix/test-powerd-gui.nix` holds the old session reply, clicks once, requires the matching restored journal and answers the post-revert refresh first. The old reply is delivered last. The test checks that the dashboard does not show the running trial again. This is a synthetic session on an isolated guest, not a physical driver or desktop result.

### Manual GUI trial stopped before handoff — 2026-12-20

**No trial started.** At 20:43 WIB the running, booted and default systems all resolved to generation 66 (`ny5frpnz4nklq7ngapzxrnq7nlmlkb2g`, legacy `jjhifm2cpg71r9bpy4awn558icj0dwfm`). Unlike the [19:21 observation](#dedicated-display-readback--2026-12-20), stock `nvidia-powerd` was enabled **but inactive**. AC was online, platform Balanced and NVIDIA runtime active. No pending service job explained the difference. None of the [six temporary boot masks](#legacy-boot-and-render-handoff) were present. ASUS and LACT services were active, initialization and clean-shutdown units active/exited, the legacy socket listening, restore inactive and the [power timer failed](controller.md#legacy-restore-ordering-with-lact--2026-12-20).

The approved handoff from a running stock service does not cover removing those writers. LACT 0.10.1 `lact-daemon/src/lib.rs::listen_exit_signals` calls `server/handler.rs::cleanup`, which can reset clocks, reset PMFW settings and apply a default GPU configuration. An ordinary service stop is not a read-only isolation method. The legacy shutdown hook may affect recovery markers. Noninteractive privilege was unavailable, so private state and a fresh backup could not be verified. No dry activation, service control, GUI launch, NVIDIA probe, hardware write, reboot or pending rollback.

**Build only.** Unmodified host evaluation matched the exact generation 66 output. An offline input override at `e8190ff` produced Managed `0gl6y5graggpk2n9k5zhc503b406d7v0` with application `pzs601656mg0p5i0nljxzgy96113k2r4` and separate recovery `ahjcvrpvzf2cc45nnjwgxfbydsxz5l24`. The kernel, initrd, kernel modules, module-load list, supergfxd unit and override, Home Manager unit and NVIDIA executable matched. Managed retained the Ryzen SMU module without managed CPU, enabled native cooling, NVML and the bounded powerd template, and excluded rendering, Niri integration and accessories. It removes the GameMode wrapper, legacy timer and shutdown hook and masks the stock service, competing writers and legacy listener. Recovery contains `tuf-recover` and masks powerd, supergfxd and the controller. No boot entry installed. The generated parent is **not** the return system.

Before any reboot require separate authorization, a verified private backup and a recovery route. A one-time isolated boot would have to be checked again for actual masks, markers, owner and deployment. It is not permission for a trial. Never restart stock powerd merely to recreate the earlier observation.

### Isolated boot preparation — 2026-12-20

**Preparation only, 21:10 WIB.** The running, booted and default systems still matched generation 66, with ASUS and LACT running and stock powerd inactive. The first check stopped on a nonempty systemd job queue before backup. After local desktop authentication and waiting for the queue to empty, the second check found no active legacy request, snapshot, interruption or undervolt marker. No pending trial or restore job was observed. Battery, cooling, brightness and overdrive journals reported `verified`, CPU and powerd `restored`, RGB `accepted`. These are recorded stages, not independent hardware readings.

A fresh root-only archive of both controller directories, ASUS, LACT, supergfxd configuration and systemd backlight state passed comparison with the sources, SHA-256 verification and a final comparison (25 entries). The verified backup is a pre-shutdown snapshot, not a boot-independent configuration to replay. The selected systemd-boot 262 entry pointed at generation 66 and a fallback entry at generation 65. Both on-disk kernel and initrd pairs matched their respective store files byte for byte. Neither entry was changed or boot-tested. The separate recovery build is not an installed boot entry.

For the supervised single boot, use the systemd-boot editor on generation 66 and append the six [runtime masks](#legacy-boot-and-render-handoff) from `nix/test-render-handoff.nix`, preserving the original options. `systemd-boot(7)` documents Space for the menu, `e` for the editor, End for the end of the line, Esc to cancel and Enter to boot. `systemd-debug-generator(8)` documents repeated `systemd.mask=` for the current boot only. An unedited boot will not retain these masks and can re-enable writers. Normal shutdown itself may run LACT cleanup and the legacy shutdown hook. Verify a new boot ID, actual masks, service owners, journals and recovery route before considering any handoff. No reboot, new default, service control, hardware write or trial during preparation.

### Partial isolation after reboot — 2026-12-20

**Read-only verification.** A different boot ID and a 21:32:55 WIB start were confirmed. Generation 66 was booted, running and default. The selected entry and generation 65 fallback still matched their respective kernels and initrds. The preboot archive passed checksum verification; the 25-entry inventory, types, ownership, permissions and all 20 regular file contents matched. Archive comparison flagged supergfxd and saved backlight metadata; their modification times were newer than the backup. No active legacy request, snapshot, interruption or undervolt marker was found. The seven journal stages matched the [preboot check](#isolated-boot-preparation--2026-12-20). These checks do not verify hardware state.

Five intended masks were effective. `systemd.mask=tuf-restore.power` generated a mask for `tuf-restore.power.service`, **not** `tuf-restore.service`. The real restore was enabled and ran once at 21:33:05 with `no automatic policy`. In deployed `bcb8917` `crates/daemon/src/main.rs::automatic` that result returns before `activate`. The service was inactive but still eligible for a future start. Stock NVIDIA powerd was enabled/inactive; the legacy listener and clean-shutdown hook were active. No mask correction, activation, unit control, driver probe, tuning or trial occurred on the host.

**Guest-only alternative to another reboot.** `test-partial-boot` reproduces the misspelled argument with a synthetic supply and empty workload state. A negative run stopped before transition with the real restore unguarded. A plain runtime mask under `/run/systemd/system` cannot be assumed to override a unit in `/etc/systemd/system` (see `systemd-analyze unit-paths`). The guest instead adds a new runtime drop-in on the real unit with `ConditionPathExists=!/`, which cannot pass on a running system. This is a start condition, not a mask, and cannot stop a running writer. Only the guest explicitly requests a start to check refusal.

The Managed child must mask the actual unit. The guest checks for a fresh failed condition evaluation on the return to legacy, no second completed restore, and an inactive, unguarded service again after removing only the test drop-in. The ordinary six-mask handoffs still require the real mask. This is not authorization for a live guard or trial. Any live equivalent needs a fresh backup, no conflicting jobs or existing overrides, explicit permission, and a checked return plan. Do not test a guard by requesting a start of the real restore on the laptop.

### Physical GUI handoff without trial start — 2026-12-20

**Guarded deployment return verified; manual revert untested.** On the [partially isolated boot](#partial-isolation-after-reboot--2026-12-20), generation 66 matched running, booted and default. AC, Balanced, boost enabled, factory fans, 80% battery threshold, dedicated mode, active RTX 4070 Laptop. Niri reported eDP-1 at 165.003 Hz and **HDMI-A-1** at 60 Hz, VRR off on both. This was not the earlier DP layout.

A fresh 25-entry private archive passed source comparison and SHA-256 verification. Both boot images and the return closure were checked and dry activation reviewed. At 21:50:15 WIB the supervisor verified two owned runtime conditions on stock powerd and legacy restore, then drained the legacy listener and rechecked state. Only Managed `0gl6y5graggpk2n9k5zhc503b406d7v0` was activated with `test`. The transition cycled accounts-daemon, polkit and udev, reloaded D-Bus and temporarily removed the GameMode group and configuration. The Managed controller reported shared battery ownership. The isolated NVML probe and independent driver read agreed on a 55 W enforced/default ceiling and no configurable limit. The CLI service-only preview passed without applying anything.

The packaged `pzs601656mg0p5i0nljxzgy96113k2r4` GPUI dashboard opened as the desktop user on Niri at 21:50:22. **No new trial reached the journal during the 120-second window.** The supervisor timed out, requested closure of its own window and sent SIGTERM to its own GUI process after the close grace period. No bounded powerd instance started. Sequence 3 and its previous telemetry-abort reason were unchanged, not a new failure. There is no evidence that a confirmation click was attempted. The timeout is not a trial expiry or an explicit revert.

At 21:52:26 the original generation 66 was running again. Both starts were skipped on the verified conditions. Only the owned guards were removed. The legacy listener and shutdown hook returned, stock powerd and restore remained enabled/inactive, and no Managed socket, trial or outstanding recovery remained. The 20 archived file contents, ownership and modes, 113 CPU attributes, 38 settings including both fan tables, tracked service invocations and both outputs matched. The GameMode group and configuration link were present again. All 14 independent driver samples around the transitions reported 55 W, including three after return; these were not continuous readings during the GUI wait. No benchmark, MUX change, undervolt or reboot. A future trial needs fresh approval and explicit click instructions **before** the dashboard opens.

### Physical GUI session and repeated start — 2026-12-20

**Deployment restored; manual revert not verified.** A new supervised session was authorized for **one** service-only trial. Generation 66, the five effective masks and mistaken restore mask, AC, Balanced, factory fans and dedicated graphics were unchanged. A new root-only backup (25 entries), checksums, dry activation and both boot entries passed. The supervisor verified the two temporary conditions, drained the legacy socket and activated the same Managed child at 22:01:33 WIB. The packaged dashboard opened under the normal user on Niri at 22:01:39. No automated start or revert command was issued by the supervisor.

- **Sequence 4:** one bounded instance started at 22:02:06 and exited at 22:02:21. The journal reported 55 → 80 → 55 W, `restored`, `trial expired`. All 60 independent running samples showed a raised **ceiling** (71.62–94.86 W); observed draw was only 7.38–10.88 W. These are not load measurements. Four independent stopping samples read 55 W.
- **Unexpected sequence 5:** the original supervisor requested window closure, ended its own GUI process after the grace period and found the transaction lock held at 22:02:25. It stopped without switching back or removing the guards. A second instance started at 22:02:25.687 and exited at 22:02:41.402. The controller reported another service-only `restored` / `trial expired`, 55 → 80 → 55 W. No independent running samples for this instance. Neither systemd nor the receipt identifies which input or client requested it. Do not claim that the GUI retried, that a click was missed, or that the second start was authorized. The trial sequence check prevents replay of a previous preview, not a fresh preview for a new trial.
- **Return only:** after both instances exited, independent driver and helper checks read 55 W with no configurable limit. The recovery helper verified the latest receipt, free lock, guard contents and provenance, deployment and backup. It returned to generation 66 at 22:03:53. Both conditions skipped the intended jobs. Only the two owned guards were removed. The stock service and restore remained enabled/inactive, the legacy socket and shutdown hook were back, and no trial, Managed endpoint or pending job remained. Three final independent samples read 55 W. The sole changed archived file was the powerd journal. The 113 CPU attributes, 38 settings and both outputs matched **across the return**; the replacement helper's baseline was taken after sequence 5, not before sequence 4.

No benchmark, undervolt, mode switch, reboot or outstanding rollback. A supervisor watching the journal cannot exclude a second accepted request while closing a window. Require a controller-enforced single-trial restriction for further supervised handoffs and fresh authorization for any physical test.

### Supervised manual sequence

The [repeated physical start](#physical-gui-session-and-repeated-start--2026-12-20) exposed a gap between a supervisor's one-trial scope and a repeatable deployment. `test-powerd-handoff` reproduced it without a desktop: after verified expiry, another unprivileged `tufctl gpu powerd trial --apply` obtained a new preview and started a second bounded instance. This reproduces **acceptance of a fresh start**, not the cause of the second physical request.

`nix/central.nix` sets `TUF_POWERD_TRIAL=manual` and `TUF_POWERD_MANUAL_SEQUENCE` only for an explicitly restricted deployment. The old controller recognizes only `1`, so it cannot unintentionally expose unrestricted trials with the new mode. A missing or invalid sequence in manual mode blocks starts. The module requires a positive integer, Managed trials and no renderer. The ordinary opt-in is unchanged.

`controller/powerd.rs::next_sequence` derives the next number from an absent or verified restored journal. `trial_preview` checks the restriction before looking up a workload or collecting the preview. `begin_trial` rechecks under the existing writer and file locks before telemetry and again before saving `starting`. That durable record consumes the number **before** service launch. Start failures are not permission to retry. Supervision, status, explicit revert and independent recovery remain available. A restored record can now retain its receipt alongside `start_blocker`; `gui/src/powerd.rs` hides the start controls in that state. A running trial still offers **Revert now** for its exact ID.

This is a deployment restriction, not authentication, a time window or a guarantee that a particular client initiates the allowed start. All authorized clients share the sequence. Keep the journal intact: deletion or replacement of privileged state invalidates the guarantee. Verify the baseline and configured sequence, use the temporary child only for the approved session and return to the exact original system even if no trial starts. Never persist an unused authorization as a boot default.

**Offline verification.** `test-powerd-handoff` now rejects workload selection before the first manual start and rejects both a new CLI apply and a direct socket start carrying the next number after expiry. Repeating the checks after a daemon restart left the receipt, launch count and NVML connection count unchanged. `test-partial-boot` verified explicit GPUI revert with the restriction enabled and refused another trial without a new sample. `test-gui-handoff` and `test-powerd` retain ordinary repeated-trial coverage. An offline generation 66 evaluation produced Managed `zw64cl1difw6k15vllx055vdhp2hjpwz` with manual sequence 6 and no renderer. The subsequent physical session is recorded below.

### Physical manual GUI revert — 2026-12-20

**Passed once on conventional AC.** The FA507UI was on generation 66, Balanced, factory fans, boost enabled and dedicated NVIDIA graphics, with eDP-1 and HDMI-A-1. The [partial boot isolation](#partial-isolation-after-reboot--2026-12-20) was unchanged. A fresh 25-entry private backup passed comparison and checksums. Both boot entries, the return path, the previous restored sequence 5, CPU CO lock and dry activation were checked. The supervisor verified both owned runtime guards, drained the legacy socket and activated only Managed `zw64cl1difw6k15vllx055vdhp2hjpwz` via `test` at 22:19:51 WIB. Battery ownership remained shared, threshold 80%. No battery action.

The daemon reported `manual_only`, no workload or renderer, and a non-applying preview for sequence 6. The packaged `di0m5ijj3jyblnjs7975cf115h6gz54p` dashboard opened on Niri as the desktop user. The supervisor did not issue a start or revert. `gui/src/powerd.rs::revert_button` requests `PowerdRevert` for the running ID. In `controller/powerd.rs::powerd_action`, only a matching running trial takes the `explicit revert` path.

- systemd recorded **one** bounded instance, started 22:22:18.117 and deactivated successfully at 22:22:21.968, about 3.85 seconds later. Its invocation matched the running journal. At 22:22:22.762 the same sequence was `restored`, reason `explicit revert`, not expiry. Status confirmed the matching ID, verified restoration and a blocker for further starts. No second physical request was made to test rejection.
- Controller enforced ceiling before / sampled / after: **55 → 83.465 → 55 W**. All 13 independent `nvidia-smi` readings during `running` showed 83.46 W; one earlier `starting` sample reached 84.77 W. Running draw was 11.43–11.58 W, GPU temperature 51 °C and utilization 23–25%. Three stopping samples, the post-trial helper probe and three independent post-return readings showed 55 W. The driver exposed no configurable limit. This was not a load or performance test.
- After recording the revert, the supervisor requested window closure and ended only its own dashboard process after the close grace period. The transaction lock was free. Generation 66 was running again at 22:22:27.546, with booted and default paths unchanged. Both stock powerd and legacy restore starts were skipped. Both owned guards were removed, both services remained enabled/inactive and the legacy listener and shutdown hook returned. No Managed sockets, live trial or outstanding rollback remained.
- The original 113 CPU policy attributes, 38 settings including the fan tables, both Niri outputs and tracked service invocations matched. Only the powerd journal changed among 20 archived files. No MUX change, stress workload, undervolting or reboot. This verifies the bounded GUI revert and guarded return on this configuration, not other GPU modes, tuning ownership or a full M8 sign-off.

### Service-only GUI handoff and inactive return — VM

`test-gui-handoff` combines the packaged GPUI trial with the [legacy handoff](#legacy-boot-and-render-handoff). The guest boots with all six temporary masks. Unlike the render rehearsal, the booted and running legacy paths match. The guest stops its synthetic stock daemon **before** taking the enabled/inactive baseline. It drains the listener, guards against target-driven stock starts and activates the Managed child with neither rendering nor Niri integration enabled. The shutdown-hook and leftover-socket negative controls must refuse previews before NVML access.

The unprivileged operator scrolls the default 940 × 800 dashboard in Xvfb and clicks **Preview trial**, **Confirm 15 s trial** and **Revert now**. The first test driver missed the confirmation because the pointer hovered over it, changing its color. Scrolling from the margin fixed the fixture without changing the application. The separate `test-powerd` scenario retains the taller window and delayed display-agent response.

The guest verified one additional launch, a matching trial ID with `explicit revert`, a simulated 55 → 90.567 → 55 W enforced ceiling, separate probe checks before and after, and a free lock. After return to the exact running legacy path and removal of the temporary guard, stock stayed enabled/inactive. The listener, shutdown hook, masks, supergfxd invocation, synthetic settings, legacy sentinel and restored journal checksums all matched. This does not exercise shutdown of a real LACT daemon, an unmasked boot, Niri input or the NVIDIA driver.

## Managed deployment handoff rehearsal — 2026-12-20

**Build and VM only.** Passive checks found the temporary M5 controller still running, generation 65 still the boot default, and `nvidia-powerd.service` **enabled but inactive**. The machine's booted generation is not the M5 return point. The installed stock unit is wanted by `multi-user.target`. Nixpkgs `switch-to-configuration-ng/src/main.rs` queues active targets again, even when they are omitted from the displayed start list. A successful dry activation is not evidence that the original runtime state will survive rollback.

An ephemeral build against the earlier immutable host source `bdh6nhhbr15ljg1yyvyaq7pvgiqb2n13-source` selected the new options only in the Managed child. The candidate `1swlal2kq7sfk2zqbcvbq1wi205igna2` contains package `hx4ag85v7bnq7i4913p4zhbk443y7ddk`, masks the stock NVIDIA unit and competing platform writers, excludes managed CPU, accessories and Niri controls, and enables the isolated NVML socket. The trial uses the same NVIDIA 615.78.08 executable and D-Bus policy directory as M5. Kernel, initrd, supergfxd unit and Home Manager unit matched the M5 return closure `sahnqq7x8hkpa6nf01h6pzc5yvxkag2m`. The separate recovery child `y9wnjcx7jaj755nm0dqbdrwgys4bvpbl` contains `tuf-recover` and masks the controller, supergfxd and stock NVIDIA unit. Building these closures did not install a boot entry or activate them. Do not activate the legacy parent.

`test-powerd-handoff` in `nix/test-graphics.nix` and `nix/test-powerd.nix` exercises the actual NixOS `switch-to-configuration test` path with a fake stock D-Bus service and a synthetic Managed specialisation. Both use the packaged controller, not the older deployed M5 binary. No personal configuration is used by the VM.

| VM operation | Independent observation |
|---|---|
| Boot with stock service enabled, then stop without disabling | One launch; inactive, no MainPID |
| Enter the trial specialisation and restore without a guard | Return **started stock powerd again**, two launches total |
| Stop the synthetic stock service, install a runtime-only unmet condition for that service and repeat the switch | Stock service remained masked in the candidate; no new launch or automatic probe |
| Explicit probe, preview, one confirmed trial, expiry, explicit probe | 55 → 90.567 → 55 W simulated; only the trial incremented the launch count |
| Return under the guard, remove only the VM's own drop-in and reload | Three launches total, stock enabled/inactive, no remaining drop-in or helper socket, same supergfxd invocation and unchanged restored journal checksum |

The rehearsal passed in 41.66 s. The negative control belongs **only in the disposable VM**. No runtime guard is installed by the application. The protected return relies on an explicit temporary service change, not on overwriting immutable unit links or disabling boot enablement.

**Physical gate:** obtain specific approval for temporary activation, a stock-service start guard and a supervised service-only trial. Before changing anything, rediscover the actual running closure and baseline, verify a fresh private backup and independent rollback route, inspect both unit sets and pending jobs, confirm no existing conflicting drop-in or trial, and dry-activate. Check stable conventional AC, factory fans, temperature headroom and an idle GPU after builds. Verify the guard and stop on drift. Use the validated Managed child, verify the public probe and independent driver baseline, request at most one trial, and inspect both the journal and independent readings through cleanup. Return to the saved running closure under the guard; verify enabled/inactive status, absence of pending jobs, unchanged boot default, desktop, CPU and cooling, and remove only the owned guard after the transition settles. Do not retry uncertain starts, automatically restore another writer's settings or run a benchmark as part of this check.

## Physical Managed Dynamic Boost trial — 2026-12-20

**Passed once on conventional AC, idle GPU, dedicated mode.** The shipped CLI, controller socket, NVML helper socket and NVIDIA service instance were used together on the FA507UI, BIOS 313, Ryzen 9 8945H, RTX 4070 Laptop `0000:01:00.0`, driver 615.78.08. This was not the earlier external powerd comparison. The authorized scope was temporary activation, stock-service guard, public probe and one 15-second service-only trial with return to M5. No renderer, benchmark, manual GPU limit, CPU tuning, MUX switch, reboot or boot-profile update.

- The original state was Balanced, CPU boost enabled, both factory fan flags `2`, battery full, charge threshold 100% with normal preference 80%, no override. Supergfxd reported/configured `AsusMuxDgpu`, no pending target, action `Nothing`. The stock NVIDIA unit was enabled but inactive. A fresh private archive, checksums, 113 CPU attributes, service identities, desktop outputs and the running return closure were captured. Dry activation was reviewed. A background compilation raised Tctl above the preflight cutoff; no activation or service trial was attempted during that rejection. The build was left alone. After it finished, repeated cool readings and the preflight passed.
- At 02:43:55 WIB the temporary, stock-unit-only start condition was verified through systemd. The Managed child `1swlal2kq7sfk2zqbcvbq1wi205igna2` activated via `test`, using `hx4ag85v7bnq7i4913p4zhbk443y7ddk-tuf-control-0.1.0`. No helper connection preceded the explicit inspection. The CLI ran unprivileged. `gpu status`, `gpu powerd status`, `gpu probe` and `gpu powerd trial` preview passed. The public probe at 02:44:07 measured 55 °C, 13.922 W draw, 55 W enforced/default, driver limit unavailable. The adjacent `nvidia-smi` sample showed 55 °C, 13.92 W and the same ceilings. Tctl was 63 °C immediately before the apply request.
- Exactly one `tufctl gpu powerd trial --apply --json` was issued at 02:44:07.727. NVIDIA powerd 2.0 connected to D-Bus; systemd reported started at 02:44:08.274. The controller reported `running` at 02:44:09.309. The instance's invocation matched the private journal. NVIDIA reported clean exit and systemd deactivated the trial at 02:44:23.681, about 15.41 seconds after startup. The CLI observed `stopping`, then `restored` at 02:44:24.880, reason `trial expired`, `restoration_verified: true`. No retry or manual stop.

| Observation | Before | Running | After expiry |
|---|---:|---:|---:|
| Controller enforced ceiling | 55 W | 80 W | 55 W |
| Independent driver ceiling | 55 W | 80 W in 24/24 samples | 55 W |
| Driver default / configurable limit | 55 W / unavailable | 55 W / unavailable | 55 W / unavailable |
| GPU temperature, independent samples | 55 °C | 53–54 °C | 53 °C |

The 24 independent running samples were **0% GPU busy**, 6.06–6.20 W draw (median 6.145 W), Tctl 58.125–64.125 °C, CPU fan 2900–3000 RPM and GPU fan 2800–2900 RPM. The ceiling is not consumption. These idle observations do not establish a fixed allocation, improved efficiency, loaded performance or sustained stability. The post-expiry public probe and independent driver both showed 55 W enforced/default. The journal had sequence 1, no workload and no requested manual cap.

**Return verified.** The exact running M5 closure `sahnqq7x8hkpa6nf01h6pzc5yvxkag2m` was restored via `test`. The journal explicitly recorded the stock unit being skipped by the temporary condition at 02:44:26.050. The owned drop-in was removed and the service manager reloaded; at 02:44:27.991 the original controller was verified and the stock unit was enabled/inactive with no drop-in, MainPID 0 and unchanged invocation. No trial instance, helper socket, failed unit, pending job or outstanding restoration remained. The final independent sample at 02:44:51 still showed 55 W enforced/default. No matching Xid, GPU reset, critical temperature or hardware error was found in the checked kernel log window.

The controller restarted as expected during the transitions. The switch also cycled accounts-daemon, polkit and udev, reloaded D-Bus and ran normal activation units. Supergfxd, UPower and greetd invocations remained unchanged. All 113 CPU attributes, cooling observations, supply state, Niri output at 165.003 Hz with VRR off, keyboard brightness 0 and overdrive 1 matched. All pre-existing archive entries matched by contents and permissions; the sole addition was the restored `powerd.json`. The CPU CO lock remained set. Boot identity and default generation 65 were unchanged. The restored M5 package does **not** expose these M8 commands. At that point physical GPUI interaction, manual revert, failure recovery and loaded trials through the integrated path were untested. See the later [manual revert](#physical-manual-gui-revert--2026-12-20) and [integrated load abort](#integrated-load-and-telemetry-abort--2026-12-20). No further live action is implied.

## Supervised render verification

**Scope:** one explicit 800×600, five-second, Vulkan GPU verification request. Separate from the service-only command and from the historical physical comparison. Never started at boot, on a power event, by a workload preset, on resume, by reading status or by previewing. No automatic continuation after interruption. No CPU writes, MUX change, overclock, cap, LACT profile or persistent service enablement.

### Reference and differences

- Decisions Q161–166, Q173–175 and Q185 require an exclusive experiment, normal-user computation, cancellation and verified restoration. `tuf-bench/tuf-bench.py` takes the common file lock in its privileged entry point; comparison changes CO and resets it to zero in cleanup. The new GPU path shares that lock through the controller but never delegates computation to sudo or touches CO. This is not a replacement for the legacy CPU tests, a history database or a general external command API.
- Geeks3D [FurMark 2](https://www.geeks3d.com/furmark/) 2.10.2, Nixpkgs `pkgs/by-name/fu/furmark/package.nix`, `share/furmark/{EULA.txt,help.txt}`: unmodified, separately licensed external executable. Default builds do not require it. The opt-in NixOS closure references it; review the license before enabling or distributing a closure. The earlier approved external test used `furmark-vk`, GPU index 0, no resizing, no score dialog and printed frame statistics. Keep those inputs, but shorten the ten-second load to five seconds to leave startup and cleanup headroom inside the existing trial. Do not compare these results directly. Neither of the earlier problematic information flags is passed.
- `nix/render.nix` restricts the launcher to a numeric local X display, an active 10de:2860 device, matching PCI-derived DRM nodes and the NVIDIA ICD. One eligible NVIDIA adapter is required by the controller. The renderer runs in a new Bubblewrap PID/user/network namespace with temporary home, read-only store and driver, limited device mounts and a single X socket. X11 clients still share display trust; this is not an isolation boundary against untrusted X applications. No Xauthority copying, alternate device selection or automatic fallback. The launcher is not a privileged helper.

### Request and safety boundaries

1. The CLI and GPUI both use `crates/render` for preview, execution and parsing. The client rejects root or mixed real/effective UIDs, resolves the root-owned immutable launcher and checks its path against the deployment. Preview reads context and checks prerequisites only. CLI needs both `--apply` and `--confirm-stress`; the GUI uses a separate expiring confirmation and cancellation token. Ordinary `gpu powerd trial` cannot launch the renderer.
2. Strict `RenderStart` carries the expected manual preview, never an executable, arguments, PID or limits. The controller revalidates, takes the same file lease, writes `powerd.json` and starts only the trusted NVIDIA service. Two raised readings, a still-idle GPU, CPU below 72 °C and at least eleven remaining whole trial-clock seconds are required to arm the user launcher. The public trial ID permits early revert; a separate random ticket returned only to the starting client permits `RenderPulse` and `RenderFinish`. Never export the private root journal as a public report.
3. `controller/powerd/render.rs` rechecks context around fresh NVML observations. In addition to the service guard, the enforced ceiling must remain above 55 W. Each accepted sample includes boottime, GPU busy, power, limits and temperature, CPU Tctl and two tachometers. At most 48 samples are retained in the last trial. A sample gap of 1.5 s or a render window of 8.5 s invalidates renewal. The client checks cancellation and the lease during RPCs. The daemon also checks power and heartbeat expiry on its timer and on power notifications. The limits are conservative experiment guards, not hardware ratings.
4. The normal-user client owns its child and reaps it on exit. Bubblewrap uses `--die-with-parent`. A separate one-second permit timeout inside the sandbox stops the render if the CLI or GUI freezes, even without a disconnect. The renderer has its own five-second setting and an eight-second outer timeout. The controller stops only its pinned service invocation; on abort it retains the transaction lock for a further lease interval before verifying baseline. The independent service timeout still applies. These are bounded best-effort timers, not hard real-time guarantees. `restoration_verified` covers service, GPU ceiling and CPU policy readback, not proof that every user process exited.
5. `stats::parse` checks bounded output, one completion summary, model/device ID, demo, API, resolution, duration, frame count and consistent FPS. A clean exit alone is insufficient. `core::render::Render::loaded` separately requires at least five seconds of observations and at least three samples at ≥90% GPU busy with measured draw above 55 W. This demonstrates concurrent load, not attribution to a process, sustained saturation, artifact-free rendering or stability. The journal's `client_completed` records a client claim, not independent validation of its FPS. Successful CLI JSON includes configuration, client report, observations and restoration; GPUI shows the summary. No recommendation or persistent automatic setting is derived from a result.

### Distinct render timestamps

The synthetic regression in `crates/core/src/render.rs` reduced a five-second series to one qualifying 85 W observation and repeated that observation twice with the same boot-clock timestamp. Previously `Render::loaded` counted three and the journal validator accepted zero-length gaps. No such duplicate was observed on hardware.

`Render::renew` now requires time to advance before appending a sample. Checking an existing lease at its exact issue time is still valid. `Record::pulse` rejects a failed renewal before mutating the sample list and takes the existing stop and verification path. `Render::loaded` checks the same safety and strict 1–1499 ms gap requirements as journal validation. An old journal with duplicate timestamps is invalid, not a successful receipt; preserve it and inspect recovery rather than replaying the operation. Distinct collection times do not imply independent sensor updates or workload attribution.

### Recovery and pending physical work

Check `gpu powerd status`, the instance, renderer exit and independent baseline. An interrupted client can leave cleanup in progress. Do not assume a lost acknowledgement means a command failed, blindly retry, remove the journal or stop an unknown invocation. The same boot, owner and drift gates as the service-only trial apply. A real loaded trial requires separate approval, current deployment and competing-writer discovery, a fresh private archive, reviewed activation and rollback paths, a supervised desktop, thermal headroom and independent before/during/after checks. The previous M5 rollback script is not reusable. No real render or service transition was performed to develop this feature.

### Offline deployment check — 2026-12-20

Built `xsay361b2x2f7gnvrsyqi6fzjiy0qqz9-tuf-control-0.1.0` with the workspace packages, an opt-in Managed child `hvy2xxw7pfwg38m5kmibznmj2kkqk94l` and recovery child `7r9v6qm0kxmr90rpxvy0am4gs0i1j7gi` using the previous immutable NixOS source and a temporary flake input override. The Managed service points to the packaged daemon and the exact `rfh6cm76gic9dpixa9k3kq0asrs69cv3-tuf-render` launcher, with native cooling, NVML and trial flags, masked legacy/stock units and the bounded powerd template. Neither the parent nor recovery has the launcher installed. Store closure queries found FurMark 2.10.2 in the launcher's dependencies and not in the standalone application or recovery child. The real launcher was built, **not executed**.

Passive rediscovery at 08:42–08:45 WIB found the current and booted system and generation 65 resolving to `m6lk5xqwq12vsvr9jslihyqp59qx71pi`, **not** the prior temporary M5. `tuf-controld.socket` is active with the legacy `jjhifm2cpg71r9bpy4awn558icj0dwfm` service template. No persistent central unit; stock powerd enabled/inactive, supergfxd active. Runtime masks include asusd, asus-shutdown, lactd, tuf-restore, tuf-initialize and tuf-power.timer. The candidate kernel matched but its initrd differed. These facts invalidate the earlier handoff assumptions. No host activation, service action, hardware write, reboot or host checkout/lock edit. Preserve the runtime masks; treat any future deployment as a new ownership transition requiring its own rehearsal and approval.

### Synthetic render and fault tests

`nix/test-render.nix` via `.#test-render` exercised the packaged CLI as an ordinary operator, controller, file lock, journal, systemd powerd and NVML helpers, Bubblewrap, timeout and in-sandbox permit watcher. It substituted a synthetic executable, PCI and character-device paths, a dummy X socket and fake telemetry and omitted the host NVIDIA proc mount. No actual rendering or X protocol exchange. The simulated GPU report was 1,102 frames in 5,002 ms, average 220 FPS, with the VM injecting 99% GPU busy and 85 W draw at 90.567 W enforced. These values are **fixture inputs**, not performance measurements.

- Root, missing confirmation, unavailable display and a second trial/probe during the lease were refused. Preview made zero NVML connections. A successful process without a report and a valid report without measured load both failed. The successful run returned the original 55 W, verified release and no client ticket in status or report.
- The external revert, AC loss, killed client, stopped client and stopped controller paths returned to verified baseline without a surviving renderer or held transaction lock. The final 64.49 s VM run observed the renderer gone on the next check at +1.05 s for each freeze, **before** resuming the frozen component. This is polling evidence, not a guaranteed maximum. During development, stopping the test client also suspended its `su` wrapper; the fixture now resumes both only after verifying the watchdog and automatic restoration. The actual desktop client does not need `su`.
- The full GPUI flow has not been exercised interactively. Its panel-drop cancellation token, output validation, protocol shape and sample freshness are covered by Rust tests. Remaining physical work includes confirming the five-second output format and GPU attribution, the new sandbox/watchdog on this driver and a supervised guarded return from the **current** deployment. Do not infer display safety, stress stability, a speedup or CO status from these tests.

## Legacy boot and render handoff

**2026-12-20, user-initiated reboot.** The user confirmed the reboot. Generation 65 is the running legacy deployment, not a failed return from the previous M5 trial. Passive inspection after boot found six `systemd.mask=` arguments: `asusd.service`, `asus-shutdown.service`, `lactd.service`, `tuf-initialize.service`, `tuf-restore.service` and `tuf-power.timer`. Their unit fragments resolve through `/run/systemd/generator.early` to `/dev/null`. They are **not** six permanent NixOS masks or manually installed `/run/systemd/system` overrides. They do not appear in the generation's saved kernel parameters. Never remove them or assume that the next boot will recreate them. The legacy request socket is active/listening and `tuf-clean-shutdown.service` is active/exited. The stock NVIDIA unit is enabled/inactive. No live service, boot, hardware or host configuration changes were made in this rehearsal.

### Why the old handoff was insufficient

`nix/module.nix` installs an `Accept=true` socket and per-request `tuf-controld@.service`. A loaded instance can outlive the listener. The power-supply rule restarts a timer that can trigger restore; disabling automatic profiles alone is not isolation. `tuf-clean-shutdown.service` is a oneshot with `RemainAfterExit`, not a dormant file. Removing it in a `test` activation can run `ExecStop` as if shutting down. The deployed generation names `tuf-controld shutdown`; the current implementation in `crates/daemon/src/main.rs::handle` takes the transaction lock and may clear a matching same-boot undervolt marker. Treat the deployed binary as distinct. Do not run a change of ownership to clear a marker or hold the file lock across the shutdown hook.

The initial VM transition succeeded in the absence of competing units. A negative control then reproduced an isolation defect: while a synthetic `tuf-clean-shutdown.service` remained active/exited, the packaged controller still returned a successful `gpu powerd trial` **preview**. No trial start was attempted in that failing case. `controller/powerd/system.rs::isolated` now requires both legacy unit files and the stock service to be masked in the Managed deployment, refuses a lingering `/run/tuf-control.sock`, and checks active/transitioning request instances, listener, legacy power timer and shutdown hook via systemd alongside the existing writers. The same checks are used at preview, start and supervision. A rejection never stops the competing service or deletes a socket.

### Rehearsal result and rollback gate

`nix/test-render-handoff.nix` (`.#test-render-handoff`, 32.70 s) boots the current package in legacy mode with the six kernel masks, the real legacy socket/template and shutdown hook, fixture ASUS/LACT units, synthetic supergfxd, telemetry, NVIDIA service and renderer. It verifies a legacy request is refused, drains the socket, checks the absence of interruption/undervolt markers and tests the shared lock. A temporary condition on the **stock** NVIDIA unit blocks target activation. The real NixOS `test` transition ran the legacy shutdown handler, removed the old listener and started the persistent controller and NVML socket. Introducing a synthetic active/exited shutdown hook, then separately a leftover socket, now refused previews before a single NVML connection. Only the fixture removed its own test objects. `test-powerd` also injected the shutdown writer during a running trial: the controller restored its own service and left the synthetic writer active for inspection.

The Managed guest ran a single normal-user simulated verification with a 55 → 90.567 → 55 W ceiling, independent post-trial probe and no extra powerd start. The return restored the legacy listener and shutdown hook, skipped starting stock powerd, removed the owned condition, and retained the six generated masks, supergfxd invocation, synthetic sysfs and legacy sentinel checksums, verified trial journal, free lock and inactive/enabled stock service. The VM used the current binaries on both sides, not the laptop's legacy executable, real NVIDIA devices or desktop. This establishes a rehearsal, **not** physical validation.

The ordinary Managed build excludes the legacy `ryzen_smu` module. The rebooted kernel already has that module loaded. A separate offline host evaluation preserved the same package and module-load list **only in the ephemeral candidate**, without enabling managed CPU, RyzenAdj, Niri session or accessories. No module was loaded or unloaded on the host. The resulting `7yb16k295i0fv1xqby7zgpjifi95iza3` Managed child uses application `s5dxr7xisrvqk1dhff1a0bsf4w9vz5rf`, recovery `2ady9vnp7iicc57cx2n5y6wcgk31ml8q` is separate. Exact store identities now match generation 65 for the kernel, initrd, kernel modules, modules-load list, supergfxd unit and override, and Home Manager unit. The NVIDIA binary matches the stock unit. The candidate still changes ownership and removes the GameMode wrapper; the desktop GameMode service was inactive at passive inspection. Do not use this as evidence of CPU isolation or assume service activation has no side effects.

**Before a physical trial:** require explicit authorization to quiesce the legacy socket, install a temporary NVIDIA guard, activate only the Managed child, run one supervised stress verification and return. Rediscover the boot, generation, pending jobs, user services and writers, inspect both private archives and interruption markers, make a fresh private backup, verify the rollback route, review a dry activation and check the baseline again after draining the legacy socket. Abort on unsafe or ambiguous state, including an active request, marker, restore, unknown writer or unexpected activation. Do not issue a legacy RPC as a passive inventory shortcut. Preserve the boot masks and inactive/enabled stock state throughout. Check activation and cooling, supply and actual GPU idle headroom before the render. Compare independent readings and wait for verified restoration and renderer exit. Return to the exact saved running closure under the guard, not a generated parent. Confirm old listener and shutdown hook, no extra NVIDIA launch, unchanged masks, settings and boot default; remove only the owned guard after the transition settles. If blocked, preserve the journal and investigate rather than retrying or clearing state.

### Initially active stock powerd — VM return check

The [dedicated display readback](#dedicated-display-readback--2026-12-20) found stock `nvidia-powerd` running. The previous physical trials and their rollback guard assumed it was enabled **but inactive**. Leaving it inactive would not reproduce an active baseline. Conversely, starting it on every return would change an inactive baseline.

`nix/test-render-handoff.nix` now checks the synthetic stock service before quiescing it: enabled, active/running, no drop-ins, a nonzero invocation ID and systemd MainPID matching the D-Bus owner of `nvidia.powerd.server`. The existing guarded return still verifies the original legacy socket, shutdown hook, restored trial journal, file checksums, six masks, unchanged supergfxd invocation, released lock and absence of an automatic stock launch. After the guest removes its own guard, the **test driver**, not the controller, explicitly starts the fixture once. A fresh stock invocation must own the bus name. Exactly three launches are expected: stock at boot, bounded trial, stock after return. `test-powerd-handoff` still ends enabled/inactive.

The earlier rehearsal used `/run/booted-system` as the return point. On the observed laptop that would not select the running deployment. The revised guest boots the parent, activates a separate `current-legacy` specialisation, then saves the **resolved** `/run/current-system` before entering the Managed sibling. The return uses that immutable saved path, not either mutable symlink. An `/etc` marker unique to the running legacy child must disappear under Managed and reappear after return. The resolved booted parent must remain unchanged. This exercises NixOS `specialisation.nix` and `switch-to-configuration test` inside the VM; it does not change the application or host boot policy.

This verifies the two different service-state outcomes in disposable guests. It models distinct closures but does not test the host’s actual generations, prove physical allocation, or authorize stopping or restarting an existing daemon. Before any physical trial, rediscover the exact running return closure, owner and baseline, including active state independently of enablement. A trial journal describing a restored 55 W baseline only covers release of the temporary instance, not restoration of a previously active stock service or its driver behavior.

## Physical renderer failure and recovery — 2026-12-20

**Render failed; automatic service cleanup and guarded deployment return passed.** No usable frame count, FPS, sustained GPU load or performance comparison. The operator authorized one supervised five-second request. No second attempt or information-only FurMark query was made.

- Preflight: generation 65 `m6lk…`, six boot masks, legacy listener and active/exited shutdown hook, no legacy request/restore markers, previous powerd journal restored sequence 1, CPU journal restored with CO lock. Stock powerd enabled/inactive. Conventional AC, Balanced, boost enabled, factory fan controls and spinning fans, dedicated RTX 4070 Laptop on 615.78.08. Unlike the earlier external render, Niri had **two** outputs: eDP-1 165.003 Hz and DP-1 179.999 Hz, both 2560×1440, VRR off. The active battery threshold was **80%**, not the preceding boot's 100%; UPower advertised `CHARGE_LIMIT=75,80`. Managed reported battery ownership as shared. No battery operation was requested.
- A fresh private archive, checksum verification and dry activation preceded the handoff. The temporary stock powerd condition was verified before draining the legacy socket. At 09:09:19.791 WIB the matched Managed child `7yb16…` was active. Thermal and adapter checks, public NVML readback and render preview passed. The independent driver read 55 W enforced/default with configurable limit unavailable. The activation cycled accounts-daemon, polkit and udev, reloaded D-Bus and temporarily removed GameMode as expected.
- At 09:09:28.759, the normal desktop account issued one `tufctl gpu render --apply --confirm-stress --json`. NVIDIA powerd started at 09:09:29.324. Four accepted controller samples showed 89.596 → 84.989 W enforced, **17.116–17.663 W draw**, 22–26% busy, 52 °C GPU, Tctl 61.25–66.75 °C and both fans at 2700–2900 RPM. Independent driver samples during `running` agreed on the ceiling to rounding (89.60 → 84.99 W). The raised ceiling is not evidence of a completed benchmark.
- At 09:09:31.102 the kernel recorded a FurMark segmentation fault in `libgxc_r_linux_x64.so`. systemd-coredump identified UID 1000 and no saved core. The launcher reported exit status 139; the client returned failure, **not a score**. Neither of the earlier problematic information-query flags was present. The library also appeared in those earlier crashes, but the cause here is unknown. No matching Xid, GPU reset, hardware error or critical thermal event was found in the checked 09:09:09–09:10:00 kernel log window. This does not establish driver or hardware stability.
- The client requested early revert. The pinned trial service exited successfully at 09:09:31.576. Independent samples from 09:09:31.810 showed 55 W. The controller recorded sequence 2, `stage: restored`, reason `explicit revert`, `client_completed: false`, 55 W enforced/default, no configurable limit. The return to generation 65 succeeded at 09:09:35.346; systemd skipped the stock start under the temporary condition. Guard removal and legacy verification completed at 09:09:36.951.
- Post-checks: original listener and shutdown hook restored, stock enabled/inactive without overrides, six boot masks intact, no trial, renderer, helper socket or held lock, unchanged boot/default. All 113 CPU attributes, both Niri outputs, supergfxd mode and invocation, UPower, greetd and keyboard-backlight invocation matched. Battery threshold 80%, brightness 0, overdrive 1 and CO lock preserved. Of 21 archived entries only `powerd.json` changed. The root-owned transaction lock file remained present and was independently verified free. A pre-existing failed tmpfiles-clean unit was no longer listed as failed after activation; no manual reset was issued.

Keep this route experimental. Isolate the renderer failure separately before requesting another loaded Dynamic Boost check. Do not infer a dual-display cause, weaken the watchdog, enable automatic retries or repeat the old host harness. A future live diagnostic requires a new scoped approval.

**Offline regression after the incident:** `nix/test-render.nix` now simulates a renderer exiting 139 after heartbeat renewal. It requires a failing CLI exit, explicit renderer error, measured restoration, no client-completion claim and a released lock. This models the exit status, not the underlying memory fault. The updated `test-render` (70.22 s) and `test-render-handoff` (33.38 s) VMs, flake checks, package, source checks, documentation links and `git diff --check` passed. Application package unchanged. No live retry.

## Isolated renderer startup checks — 2026-12-20

**A reproducible X11 prerequisite, not a diagnosis of the physical crash.** The physical kernel record was a read at `0x1c` in `libgxc_r_linux_x64.so`. Software-only failures were reads at zero in `libc.so.6` after logging display dimensions. Both can produce exit 139. Do not attribute the physical fault to the number of outputs, DPI, GPU monitor, watchdog or NVIDIA from these results.

Used the same unmodified Nixpkgs FurMark 2.10.2 executable as a non-root user with a private Bubblewrap environment, no host X socket, GPU devices, system bus, controller, external network or physical screen. Mesa 26.3.1 lavapipe was the sole Vulkan ICD (llvmpipe, Vulkan 1.4.363). The Xvfb control and headless Sway 1.12 / XWayland 24.1.15 reported dimensions before the fault. For the paired tests, Sway used pixman and either one 1280×800 virtual output or two side by side. Used CPU affinity 0–1, one llvmpipe worker, a temporary home and a six-second external cutoff. Requested `furmark-vk --gpu-index 0 --width 320 --height 240 --no-resize --max-frames 2 --max-time 1 --no-score-box --print-render-speed` (demo selected with `--demo`); software frames could exceed the requested time. These are initialization checks, **not GPU benchmarks**.

| Virtual X root `RESOURCE_MANAGER` | Virtual outputs | Observation |
|---|---:|---|
| Missing | 1 and 2 | 139 after reporting display size; also failed at 800×600 on one output |
| Missing; `--dpi-scaling 1.0` added | 2 | Same failure |
| `Xft.dpi: 96` | 1 and 2 | Exit 0, two frames, detected DPI 96 |
| `Xft.antialias: 1` alone | 2 | Exit 0, two frames, detected DPI 0 |

Changed only temporary X resources **inside the isolated test**, never the desktop. A preliminary low file-size limit interrupted Vulkan buffer creation after adding the DPI entry. Repeated the two-output no-resource control and both resource variants with the same 128 MiB per-file ceiling. The non-DPI entry also worked: no basis for forcing a particular DPI. An isolated check of the packaged watcher with its fixed 800×600 request and synthetic permits reached a first software frame with resources; the permits ended without a completion report, so no score. No authorized NVIDIA render, powerd request or system activation in these checks.

### Confirmed-start guard and failure hints

- `crates/render/src/lib.rs::run` calls the immutable launcher's `check-display` after confirmation and before `RenderStart`. Preview still makes no X connection. `nix/render.nix` checks for a nonempty `RESOURCE_MANAGER(STRING)` via `xprop -root -len 1` on the sandboxed local socket with a half-second query timeout and one-second outer preflight timeout. Missing property, unexpected format, denied connection and timeouts block the request. Only the opt-in launcher needs this tool. No `xrdb` merge, Xauthority copying, DPI setting, second GPU, alternate renderer or automatic retry. The watcher repeats the check after the first permit, before launching FurMark; a late failure aborts through normal restoration. This narrows, but cannot eliminate, a display race.
- Nixpkgs links `_furmark_log.txt` to `/tmp/furmark-furmark.log` in the launcher's private tmpfs. On a nonzero renderer exit the watcher checks up to the first 65,536 bytes of a regular non-symlink log for known lines and emits at most one fixed marker. `crates/render/src/stats.rs::milestone` maps a terminal marker to a fixed CLI/GPUI hint. No log text, resource value, display dimensions or paths are copied from the log into that hint. It is diagnostic only: logging may be buffered, incomplete or misleading. Preserve the failure status, reject any score and check restoration separately.
- The packaged check rejected missing, empty and `UTF8_STRING` resources on private XWayland and accepted the nonempty `STRING` case. A missing property at the watcher returned 78 without running FurMark. Ignored local experiment material: `target/m8/isolated/`. Do not reuse scripts against the physical display. The physical 09:09 session's X property and startup log were not captured.

**Updated offline verification:** `test-render` (78.94 s) and `test-render-handoff` (35.00 s) now use a real Xvfb server in the VM, still with synthetic GPU, renderer and powerd. Both rejected missing, empty and wrong-type properties before NVML or a journal entry and continued with a populated `STRING`. The render suite exercised exit 139 with and without a log, checked the fixed hint and excluded a private sentinel, with the earlier measured-load, cancellation and supervision cases retained. 131 Rust tests, strict Clippy, format, release, source, flake and package checks passed for `vpvhifaygay4hq73nfcladndkfm8whdc-tuf-control-0.1.0`. The opt-in `f0a7j57bxdsrn6yi0v9sqs8xhz2a7yzf-tuf-render` references FurMark; the application alone does not. No new host candidate activated.

## Physical two-frame diagnostic — 2026-12-20

**Passed at stock power.** One authorized launch, no retry, on generation 65 with the legacy listener and six runtime masks in place. No activation, Dynamic Boost request, service change, desktop setting change or hardware control write. The renderer ran as the desktop user. A fresh private archive matched the preceding guarded return. A bounded lock holder excluded cooperating transactions during the diagnostic; the renderer and observer did not run under sudo.

- Conventional AC, Balanced, factory fan controls, dedicated RTX 4070 Laptop `10de:2860` at `0000:01:00.0`, driver 615.78.08. Both Niri outputs remained active at 2560×1440: eDP-1 165.003 Hz and DP-1 179.999 Hz, VRR off. The `f0a7…` launcher's prerequisite and isolated `check-display` checks passed; the resource check passed again under the lock and inside the watcher. No X resources were written. This does not establish their state during the earlier failure.
- One-session adaptation of the packaged launcher and watcher, not a new production command: kept the Bubblewrap isolation, NVIDIA ICD, 800×600 Vulkan window, GPU index 0 and one-second permit watchdog. Replaced `--max-time 5` with `--max-frames 2 --max-time 1`, shortened the outer timeout to four seconds and supplied user-side permits based on independent checks, not Managed RPC. This did **not** exercise `RenderStart`, the controller lease or the five-second score parser.
- 09:37:07.446–09:37:09.003 WIB (launch to observed exit): status 0, one FurMark (VK) summary, Vulkan 1.4.351, matching RTX 4070 Laptop model and PCI ID, **2 frames in 58 ms**. The reported minimum/average/maximum was `-1 / 0 / -1`, not a usable FPS measurement. No performance, artifact or stability conclusion.
- Eight independent samples spanning startup through exit: 55 W enforced/default throughout, configurable limit unavailable, 19.04–19.58 W sampled draw, 21–34% GPU busy, 53 °C GPU, Tctl 62.25–66.875 °C, fans 2700–2800 RPM. No hardware or software thermal slowdown reported in those samples. Sampling intervals exceeded the two-frame duration; the readings cannot resolve peak power during those frames.
- Post-check: both outputs, graphics mode, service identities, boot/default, 113 CPU attributes, battery threshold 80%, brightness 0, overdrive 1 and factory controls matched. The full 21-entry archive was byte-identical, including restored trial sequence 2 and the CPU CO lock. The lock was independently verified free. No remaining renderer, powerd process or relevant service/kernel fault in the checked 09:36:02–09:37:42 window. Private checksums verified; ignored pointer `target/m8/two-frame/backup`.

Two active displays and the watcher are compatible with at least this stock startup. The `libgxc_r_linux_x64.so` failure remains unexplained. No permission to extend this diagnostic into another live run. A new integrated attempt needs a rebuilt matching Managed child, separate authorization and fresh ownership, backup and recovery checks.

## Integrated load and telemetry abort — 2026-12-20

**Measured load and guarded return verified. Benchmark completion not verified.** One authorized request, no retry. The tested application was `vpvhifaygay4hq73nfcladndkfm8whdc`, before the reporting changes below. Both displays remained connected. No manual limit, CPU, fan curve or display change was requested.

- Confirmed generation 65, six boot masks, AC, Balanced, factory fans, active dedicated RTX 4070 Laptop GPU, 615.78.08, legacy socket and shutdown hook, no pending transaction and recovery route. The fresh private archive matched the stock two-frame diagnostic. Reviewed dry activation, confirmed the stock NVIDIA runtime condition, stopped and drained the listener, verified state and activated only the matching `x0br…` Managed child with `test`. Managed ready at 09:42:05.249 WIB. NVML, desktop-user preview, X resource and thermal checks passed. No prior override or automatic workload was applied.
- At 09:42:14.222 the desktop account issued one `tufctl gpu render --apply --confirm-stress --json` for the five-second 800×600 FurMark Vulkan workload. The matching temporary powerd invocation started at 09:42:14.804. Default 55 W; configurable driver limit unavailable. First raised independent reading 82.42 W; not a fixed allocation.

| Evidence during the trial | Controller journal | Independent `nvidia-smi` observer |
|---|---:|---:|
| Samples | 16 accepted over 6,051 ms | 24 polls tagged running |
| Samples with 100% GPU busy | 13 | 19 |
| Those also above 55 W draw | 11 | 17 |
| Enforced ceiling at 100% busy | 90.075–95 W | 90.07–95 W |
| Median sampled draw at 100% busy | 89.908 W | 90.04 W |
| Peak reported draw | 95.680 W | 95.68 W |
| Peak GPU temperature | 67 °C | 67 °C |

The independent saturated polls span 09:42:16.915–09:42:21.739. Sampling is asynchronous, with repeated values and averaged draw. A reported draw can transiently exceed a reported ceiling. Journal peak Tctl 73.5 °C. These samples demonstrate real concurrent GPU activity, not exact frame duration, workload attribution, visual correctness, performance or sustained stability. No valid FPS or completion receipt. No matching segfault, Xid, reset or critical thermal event in the 09:41:58–09:42:56 kernel window.

### Stop and recovery

- Busy fell to 9% at 09:42:22.004. The controller rejected a subsequent sample with `missing GPU readings or hardware throttling`. This message collapsed strict clock-event query failure, unrecognized flags, missing data and a true slowdown into one error. The rejected sample was not retained. The independent observer did not report a hardware or software thermal slowdown at its polling instants. **The cause cannot be reconstructed**; neither a real short-lived slowdown nor a telemetry failure can be excluded. Do not disable the gate or infer that the previous FurMark crash was fixed.
- The pinned service quit successfully at 09:42:22.272; independent ceiling back to 55 W at 09:42:22.284. At 09:42:23.563 the client exited 1 with `Resource temporarily unavailable (os error 11); restoration uncertain`. The daemon reported a broken pipe at 09:42:24.562. The supervisor separately confirmed sequence 3 `restored` at 09:42:24.645, `client_completed: false`, after 55 W enforced/default, 55 °C and 18.923 W. The 1,050 ms heartbeat timeout is shorter than the abort hold of 1,500 ms plus two baseline samples and stop time. A competing revert can fail to acquire the writer within 300 ms; a single status read then sees `stopping`. This explains how a client can miss verified cleanup without a failed rollback.
- Exact generation 65 return succeeded at 09:42:26.080 under the guard; systemd skipped the stock start. Guard removed and return checked at 09:42:27.688. Stock enabled/inactive, legacy listener and shutdown hook restarted, six masks retained, no renderer, helper socket or held lease. All 113 CPU entries, both Niri outputs, supergfxd configuration and invocation, UPower, greetd, backlight ownership, 80% threshold, CO lock, brightness 0, overdrive 1 and factory mode matched. Only `powerd.json` changed among 21 archived entries. No recovery pending. Checksummed private backup pointer `target/m8/guarded-render/backup` is ignored; the session-specific supervisor is not reusable.

### Offline changes after sequence 3

`crates/hardware/src/graphics/nvidia.rs::collect` still uses `nvml-wrapper` 0.13 `current_throttle_reasons_strict` (rejects unknown bits). Keep the raw mask on `IncorrectBits(U64)` or the NVML query error on failure. `controller/powerd/system.rs::check_telemetry` now distinguishes these from missing driver-limit data or actual hardware/thermal clock flags. None are accepted as safe. The wrapper documents that `HW_SLOWDOWN` can also occur during clock changes; this is not evidence that it occurred here.

After a failed revert or missing finish acknowledgement, `crates/render/src/lib.rs::recovery_status` checks the same public trial ID and follows only `stopping` for a short window, using `tuf_protocol::render_journal` with a 500 ms socket read timeout. No further start, pulse, finish or revert is sent by this reconciliation. The CLI and GPUI still fail the render, include the controller reason when available, and require a matching restored journal, verification flag and 55 W readback to confirm recovery. Powerd status and revert now require a root peer on the central socket instead of falling back to legacy. This changes reporting, not the supervision lease, permit timing, stop conditions or evidence required for a score.

**Regression results:** the updated `test-render` VM (97.97 s) injected three distinct faults after synthetic load appeared: `HW_SLOWDOWN`, a failed event query and an unknown bit (`0x10000000000`). Each reproduced the delayed heartbeat response and daemon broken pipe. Each client failed the render, reported the corresponding journal reason and verified baseline instead of reporting an uncertain restoration. No client-completion claim, leaked ticket, held lease or renderer. The pulse timeout intentionally remains short. Also passed `test-graphics` (12.31 s), `test-powerd` (57.47 s), `test-render-handoff` (33.10 s), 132 Rust tests, strict Clippy, formatting, source rules and locked release. These are offline results only; no new hardware attempt.

### Clock-event consistency during trials

The one-shot helper in `hardware::graphics::nvidia::collect` emits both diagnostic fields as null and a nonempty reasons string when its strict NVML clock-event query succeeds. A synthetic contradictory reply showed that `controller::powerd::system::check_telemetry` previously accepted `hardware_or_thermal_slowdown: false` even alongside an unknown mask. Dynamic Boost and render supervision now check all three fields before accepting a clear flag. Missing, malformed or non-null mask or query-error fields and absent or blank reasons block that sample. A true slowdown still stops the trial; an unknown mask or failed query still carries its diagnostic. No temperature, power, heartbeat or restoration threshold changed.

The unit regression covers unknown masks, query errors, blank reasons and missing fields alongside a false slowdown flag. The packaged render VM injected a simulated hardware slowdown, an unavailable event query and an unknown bit. Each stopped the simulated render and retained a distinct diagnostic and verified synthetic baseline. The Dynamic Boost VM also exercised its throttle stop. Neither result establishes a physical benchmark, driver behavior or rollback on the laptop.

### Clock-event reporting in both clients

Previously the interactive CLI and GPUI printed only `throttle_reasons`. A query failure and an unknown mask both looked unavailable, and a contradictory sample could show `GPU_IDLE` instead of an unknown mask. `tuf_core::graphics::ClockEvents::from_sample` now classifies the same fields for trial supervision and `tuf_protocol::graphics::rows`. A slowdown takes priority; otherwise the clients show the unknown mask in hexadecimal, the query failure, or the reported flags when the sample is complete. The supervisor still accepts only the complete, non-slowdown case. The driver-limit check remains separate.

The graphics VM ran the packaged `tufctl gpu probe` as an unprivileged operator on a pseudo-terminal against a simulated driver. It verified the unknown mask `0x10000000000`, failed query and hardware slowdown messages. The control JSON still reported `GPU_IDLE`. Exactly four helper connections were accepted for four explicit probes; passive status added none. The shared row regression also covers contradictory fields. This did not exercise a physical display, a real driver or host GPU power management.

## Pending transitions and panel evidence

**Read-only, explicit observations only.** Central `gpu status` and the GPUI **Read status** view now show the last pending target seen by this controller and cached eDP evidence for each eligible adapter. Neither requests a mode change, cancels a request, starts a daemon or initiates logout or reboot. A successful explicit `gpu probe` includes the same fields. No new polling, service, persistent journal or boot action. These observations are not a switch authorization or a restoration receipt.

### Why pending can disappear

Reference: supergfxctl 5.2.7 `a86383e` (MPL-2.0), `src/{controller.rs,config.rs,actions.rs,zbus_iface.rs,daemon.rs}`. Independent implementation; no upstream code incorporated. `CtrlGraphics::set_gfx_mode` records a pending mode and action, then runs staged work asynchronously. The worker clears both fields before either persisting a new configured mode or attempting fallback. Some direct user-action returns do not run that worker. `GfxConfig` skips both pending fields when serializing. Startup reconciles configuration and hardware; resume can reassert the ASUS dGPU-disable setting. A disappearing request is therefore **not** evidence of cancellation, rollback or success. `wait_logout` also stops waiting when its loop flag changes; submitting another `SetMode` is not a safe cancel operation. No supported cancel method was found in the reviewed D-Bus interface. Do not use `SetConfig`, another mode request or a service restart as a substitute.

`core::graphics::Tracker::observe` uses the existing graphics observation lock in `Controller::graphics`. A pending mode or required action records `{target, action, progress}` in `last_transition`. It replaces the previous observation; the record is global to the controller, not a per-user transaction. Before any pending observation the field is null. It compares current reports with that last target, not with an authenticated request ID or a recorded history of actions.

| `progress` | Meaning |
|---|---|
| `pending` | The backend still reports a pending mode. Do not replay it. |
| `action_pending` | A required action was observed without a known pending target. `target` is null, not the reported or configured mode. |
| `conflicting_reports` | Pending mode absent, but modes disagree or an action remains for an unresolved comparison. |
| `cleared_without_target` | Pending cleared with no known target or with a different reported/configured mode. Cancellation, fallback and intervening changes cannot be distinguished. |
| `target_reported` | Reported and configured modes match the last target, without pending work. Neither physical routing nor persistence is verified. |
| `backend_unavailable` | No compatible coherent reading. No preview from stale data. |
| `observation_interrupted` | Owner changed or a previous read lost the backend. Do not infer completion from a later idle report. A fresh pending observation begins a new comparison. |

Observations can miss transitions between calls. A controller restart or reboot discards the comparison. Always recheck the actual mode, outputs, configuration and service ownership after reboot; never replay a remembered target. The central UI does not offer a cancel button for an external transition it cannot safely cancel.

### Actions without a pending target

The reference worker sets and clears the pair together, but `zbus_iface.rs` exposes `PendingMode` and `PendingUserAction` through separate calls. The daemon requires two matching snapshots under the same owner. The inconsistent pair here is a synthetic input, not an observed hardware transition. If a target was already pending under that owner, repeated action-only reads retain the last target and action as conflicting evidence. They do not associate a new action with a guessed mode. A different owner cannot inherit that unresolved target.

The regression reproduced a second read replacing `AsusMuxDgpu` with null. In `nix/test-graphics.nix` a refused probe also re-observes the conflict. The packaged CLI checks that the target survives until both modes agree, and that after controller restart the same action by itself produces `target: null`, `action: Reboot`, `progress: action_pending` and a target-unavailable warning. A later idle read cannot prove cancellation.

### Transition history after inspection refusal

A pending request first seen during a supergfxd recheck used to abort the inspection but leave no record in `last_transition`. If that request cleared before the next status read, the CLI and GPUI could show no previous request at all. `Controller::graphics` now passes the changed observation (including an unavailable backend) to `Tracker::observe` under the existing observation lock before returning the mode-change error. This reuses the same D-Bus reads; no failed inspection data is returned and no new probe or switch is requested.

`nix/test-lact.nix` reproduced the missing record with a pending Integrated logout after the first LACT clock read. After returning to Hybrid, status now reports `cleared_without_target`, not cancellation. A temporarily incompatible supergfxd version during the next curve inspection leaves `observation_interrupted` on return. Another pending observation after the audit helper starts a new comparison, with the repeated clock request still skipped. Earlier refusals that never reach the backend recheck cannot record an unseen change. History remains volatile and is not a transaction receipt.

### Conflicting mode previews

Supergfxctl 5.2.7 `zbus_iface.rs::mode` can report the dedicated MUX state while `controller.rs::set_gfx_mode` plans from `config.mode`. The old preview used only the reported source for its prediction. With `AsusMuxDgpu` reported but `Hybrid` configured, it predicted `Nothing` for dedicated even though the configured source would imply a MUX transition.

`core::graphics::Switching::preview` now returns `action: null` for every target during disagreement. It omits source-dependent warnings rather than guessing at a route. The mismatch, pending action, target advertisement and graphical-session blockers remain visible, including when a target matches just one source. The actual backend `required` action and `last_transition` remain separate observations. This does not cancel or start a switch.

`nix/test-graphics.nix` checks all three packaged JSON predictions and `Preview only · AsusMuxDgpu → Unavailable` with the disagreement blocker in terminal output. The coherent dedicated fixture still produces the blocked reboot preview for Hybrid. The VM does not verify physical MUX state.

### ASUS MUX and dGPU readback

**Problem.** In supergfxctl 5.2.7 `src/zbus_iface.rs::mode`, a dedicated MUX reading takes precedence, but an Optimus or failed read falls through to `controller.rs::get_gfx_mode`, which returns a temporary or configured mode. `supported` can also fall through to a list including dedicated. Two identical D-Bus snapshots therefore need not establish that the MUX still selects dedicated graphics. The packaged `test-powerd` guest reproduced an accepted preview with dedicated reported and configured, but `gpu_mux_mode=1`. No physical mismatch was induced.

**Read-only cross-check.** `hardware::graphics::asus_graphics` reads the same `devices/platform/asus-nb-wmi/{gpu_mux_mode,dgpu_disable}` attributes as `special_asus.rs` on the FA507UI board. Unlike the reference's first-digit and substring parsers, only exact `0` and `1` readings are accepted. Missing or malformed values are unavailable. `asus_graphics.mux_optimus` is false for dedicated and true for Optimus; `dgpu_disabled` is the firmware flag, not PCI presence, runtime power or proof of driver state. The two readings are not atomic. They do not establish which display is physically lit.

`core::graphics::AsusGraphics::blocker` requires a dedicated MUX and a clear disable flag for dedicated, and Optimus with a clear flag for Hybrid. Integrated requires Optimus but can use a non-firmware removal path, so either known disable value is possible. Missing or contradictory evidence leaves the backend's own reports visible but withholds switch predictions and blocks active inspection. The shared CLI/GPUI status distinguishes those inputs. `last_transition` still describes backend reports only. No control writes or polling were added.

`controller::graphics` checks these readings on demand and during inspection rechecks. `controller::powerd::system::isolated` checks them for preview, confirmation and supervision. If the condition changes during a trial, the controller stops only its own verified service instance; it does not attempt to repair firmware settings. A recovered ceiling is not a MUX rollback receipt. The original service identity, lock, thermal, AC and independent restoration checks still apply.

**Guest checks.** With a dedicated report held constant, changing just the simulated MUX to Optimus now refuses the trial preview and apply before NVML. A separate dGPU-disable conflict also refuses preview. Changing the MUX during a running trial led to verified release and left the simulated MUX untouched. The graphics guest retained the backend report but withheld actions and probe eligibility for conflicting and missing readings. The private audit guest changed the MUX during `get_gpu_config`; neither inspection reached the first LACT clock read or NVML. These faults were not induced on the laptop.

**Physical read-only check, 2026-12-21 11:54 WIB.** On the [six-mask generation 66 boot](#six-mask-boot-graphics-baseline--2026-12-21), an isolated normal-user Observe process with the two WMI files bound read-only returned `mux_optimus: false` and `dgpu_disabled: false` three times. Direct WMI and ASUS Armoury `current_value` reads before and after showed `0` for both settings. These interfaces may share underlying firmware. The dedicated-only backend reports, 12 DRM connector observations, Niri eDP-1 and DP-1 on NVIDIA, tracked service invocations and both active adapters matched. No host deployment, service change, GPU probe, MUX switch or pending restore. No Hybrid or Integrated hardware claim.

### Switch ownership checks

A synthetic active/exited `asus-shutdown.service` appeared in `services`, but no preview mentioned its potential to change GPU settings. The VM first reproduced this on Hybrid → Integrated. For Q13, `core::graphics::Switching::previews` now attaches service blockers to every proposed change, not to an agreed current mode. This is independent of the backend’s predicted action. Missing service observations, queued jobs and an unconfirmed active supergfxd also block changes.

- ASUS 6.5.0 `asusd/src/asus_armoury.rs::set_current_value` can queue GPU attributes rather than applying them immediately. `asus-shutdown/src/main.rs` listens for logind shutdown, fetches that queue and can apply MUX and dGPU changes. Either service outside `inactive`/`not_loaded` is a potential conflict. The VM uses a harmless oneshot to test the systemd state, not an actual shutdown handler. No ASUS queue read or claim of a queued firmware write.
- LACT 0.10.1 `lact-daemon/src/server/handler.rs::reload_gpus` can reset clocks and reapply configuration on rediscovery. Disabling automatic profiles does not exclude this path. A running LACT can still be inspected separately.
- supergfxctl 5.2.7 `actions.rs` can change stock NVIDIA power service state. A non-idle stock service or `tuf-powerd@` instance requires coordination before switching. No allocation is inferred from a service state.

`Controller::graphics` reuses the same systemd snapshot for the JSON and shared CLI/GPUI rows. `nix/test-lact.nix` checks active ASUS, LACT and NVIDIA services, a waiting start, the unchanged current mode and terminal output. `nix/test-powerd.nix` checks an unrelated trial instance in dedicated mode. No writer is stopped by the controller. A clear list is not evidence of masks, exclusive access or an available return path. Central switching remains disabled.

### Discrete GPU vendor conflict

**Physical blocker, 2026-12-21.** On the six-mask generation 66 boot, `org.supergfxctl.Daemon.Vendor` returned `AMD` repeatedly. The supergfxd 5.2.7 boot journal classified `10de:2860` at `0000:01:00.0` as the iGPU and selected `1002:1900` at `0000:66:00.0` as the dGPU. It logged driver and runtime PM work against the AMD device. Direct PCI reads showed `nvidia` with `boot_vga=1` and `amdgpu` with `boot_vga=0`. Both the internal panel and external DP display were on NVIDIA. A correct dedicated MUX report does not establish correct backend device selection.

**Reference.** supergfxctl 5.2.7 `a86383e` (MPL-2.0), `src/pci_device.rs::Device::find` assumes a connected `eDP-1` identifies the iGPU. `lib.rs::find_connected_displays` uses connector status, not a hardware role. This assumption fails in the observed dedicated layout. `DiscreetGpu::new` derives the vendor from the selected devices. `CtrlGraphics::get_gfx_vendor` exposes it via `zbus_iface.rs::vendor`; startup and switch paths use that device set and vendor for driver handling, power management and vendor-specific actions. The initial dedicated exit stages only the MUX, but it is unsafe to assume the rest of the lifecycle, failure handling or return path will operate on the intended device.

**TUF Control.** The daemon includes `Vendor` in both observations from the pinned owner. `supergfxd.vendor` is a backend claim, not a replacement for PCI identity. The shared CLI and GPUI rows show the claim even when it conflicts. `Switching::previews` blocks changes when the backend returns AMD or Intel, or cannot confirm NVIDIA. Missing and unrecognized replies do not become NVIDIA or leak arbitrary strings. Older snapshots without `vendor` remain readable. Even `Nvidia` is not a PCI address or proof of safe switching. The restriction concerns backend mode changes; it does not redirect PCI-based inspection to the backend's chosen device. No service restart, PCI rescan, mode write or corrective driver operation is performed by these checks.

**Verification.** Before the change the graphics guest returned only the advertisement blocker on a dedicated → Hybrid preview despite a simulated AMD vendor. The packaged CLI now reports the conflict for Hybrid and Integrated but not the currently selected mode. An unrecognized vendor produces an unconfirmed blocker without echoing the reply. No helper or mode request was issued during these checks. On the physical boot at 12:05 WIB, three isolated Observe samples matched direct `Vendor` calls, `supergfxctl --vendor`, both firmware settings and independent display reads. The new blocker appeared on both change previews. The earlier saved snapshot without vendor still compared successfully across the five existing categories; those categories do not compare backend vendor identity. No activation or host change. The installed legacy executable predates these checks.

### Legacy vendor refusal

Central previews cannot protect the separate legacy `tufctl gpu mode` and GUI **GPU MODE** path. Both call `tuf_hardware::execute(Action::Graphics)`, previously forwarding `-m` directly. In supergfxctl 5.2.7 `src/cli.rs::do_gfx`, `--vendor` reads the vendor but `--mode` calls `set_mode` independently. The installed `--vendor` returned `AMD` on the dedicated boot. No live `--mode` call was made.

The legacy action now checks `--vendor` before forwarding a mode request. It uses the same `tuf_core::graphics::BackendVendor` parser and blocker as the central preview. A missing, disabled, failed, unrecognized or non-NVIDIA response refuses the request. This conservative difference can block a legacy request to leave Integrated if the backend cannot identify the disabled GPU. A `Nvidia` response only passes this particular check. Separate helper calls cannot pin an owner, prevent a backend replacement or verify that the selected device is safe. No automatic retries or direct firmware fallback.

`nix/test-legacy-order.nix` ran the packaged CLI as a normal operator through the legacy socket. The pre-change client forwarded Hybrid despite the simulated AMD reply. The guarded version left the fake mode marker absent for AMD, Unknown, ASUS dGPU disabled, malformed or failed lookups. Only `Nvidia` reached the marker-only mode handler. This did not use a real switch or exercise the physical GUI.

### FA507UI backend identity experiment

`nix/supergfxctl/default.nix` builds `.#supergfxctl-fa507ui` separately from TUF Control. No module or overlay selects it. It modifies the pinned Nixpkgs supergfxctl 5.2.7 (same `src` as reference `a86383e`, MPL-2.0). The package supplies the patched source, manifests and upstream license under `share/doc/supergfxctl/`. The separate `.#supergfx-identify-fa507ui` output contains only `supergfx-identify` and that attribution directory; it deliberately has no `supergfxd`, `supergfxctl`, systemd unit or D-Bus policy. The original TUF Control sources remain MIT. This is a hardware-specific experiment, **not a replacement to start on the laptop**.

Instead of assuming that a connected panel belongs to an iGPU, `Device::find` and `DiscreetGpu::new` use `nix/supergfxctl/fa507ui.rs`. Require ASUS FA507UI DMI, a recognized WMI MUX state, clear dGPU-disable, and the sibling NVIDIA display `0000:01:00.0` (10de:2860, VGA or 3D) and audio `.1` (10de:22bd, HDA), both ASUS 1043:35a8. Reject missing, additional slot or other NVIDIA functions; never fall back to AMD. No PCI rescan during identification. `daemon.rs` checks before configuration loading and propagates controller construction failures. Integrated with a removed device is intentionally unsupported.

**Physical read-only evidence, 2026-12-21 12:53 WIB.** On the same generation 66 boot, the regular user's `supergfx-identify` invoked the packaged `Device::find` without starting a daemon. It returned exactly the NVIDIA display and audio functions. Before and after: both GPUs active, audio suspended, MUX and disable both 0. This does not change the installed daemon's wrong selection.

**Initial VM baseline.** `nix/test-supergfx.nix` used the modified daemon and CLI with a real guest system bus, isolated synthetic sysfs and configuration, and recording substitutes for system and driver commands. TUF Observe reported NVIDIA with eDP first on NVIDIA, then AMD in simulated Hybrid, then NVIDIA again. The guest exercised both D-Bus MUX requests and service restarts, not firmware or a physical reboot. Wrong board, WMI, adapter or audio attributes, missing audio and extra NVIDIA hardware failed identification. Ambiguous inventory stopped startup before configuration, driver commands or rescan. With valid identity, upstream boot and switch behavior still requested four powerd starts, changed NVIDIA runtime policies and rescanned PCI in Hybrid. Correct identity alone does **not** isolate a MUX trial or prove recovery.

### Single-use MUX staging in a guest

The [identity experiment](#fa507ui-backend-identity-experiment) exposed unwanted changes even at startup. The separate FA507UI build now omits upstream service and udev installation. `nix/supergfxctl/start.rs` registers the controller without `GfxConfig::load` (rewrites the file), `CtrlGraphics::reload` (boot actions) or the logind resume writer. Only an explicit service with a private root-owned staging directory can start it. The ordinary NixOS module still uses stock supergfxd.

`staging.rs` accepts only Dedicated ↔ Hybrid with matching firmware and configuration. It rejects kernel mode overrides and incompatible hotplug, VFIO or login settings. The modified D-Bus interface denies `SetConfig`. `SetMode` requires UID 0 addressing the unique bus owner and a matching boot, owner and target permit. A legacy CLI invocation to the well-known name cannot use it. The backend creates an exclusive attempt marker before calling the retained `StagedAction::perform` for **only** the corresponding ASUS MUX action. No worker, automatic fallback, logout, config save or completed-mode signal. It rechecks identity, WMI and Armoury; the two firmware views may share a source. A failed post-write check leaves mode unavailable and blocks retry, not a claim of rollback. Successful staging retains the source and exposes the target as pending with `Reboot`. The marker must survive any service restart; it is not a cross-boot recovery journal.

`nix/test-supergfx.nix` exercised the packaged daemon via the real guest bus and read the result via the unprivileged Observe client. It rejected a replaced owner, wrong or absent permit, ordinary CLI, non-root caller, other targets, configuration mutation, repeat and same-boot restart. The guest rebooted twice with six generated masks. The fixture carried the synthetic MUX bit over shutdown and rebuilt isolated per-boot configuration and eDP routing from it. Dedicated → Hybrid → Dedicated gave NVIDIA → AMD → NVIDIA eDP with no recorded commands, PM changes, PCI rescan or modprobe/config edits. A conflicting firmware mirror refused before writing; splitting the mirror from the write then produced an unresolved attempt with no retry. These are synthetic device results, **not** evidence of panel routing, cancellation after a write or a usable recovery boot on the laptop. The installed power-supply udev rule, stock daemon and legacy socket must be isolated separately. Never rely on a generation change to undo a firmware setting.

### Guest MUX interruption across boots

The runtime permit and attempt marker in `/run` disappear on reboot. Before the fix, the guest accepted a new owner-addressed Dedicated request with a fresh permit immediately after rebooting from a staged Hybrid request, without any review of the first attempt. `supergfxctl` 5.2.7 `config.rs::GfxConfig` skips pending fields when serializing. The upstream asynchronous worker and config writes are deliberately not used here. An idle backend after boot is not a transaction receipt.

For Q193 and Q205, only the guest staging unit gets a private `StateDirectory=tuf-mux`. `staging.rs::stage` requires a root-owned 0700 directory and no unresolved record. After claiming the permit it exclusively creates `/var/lib/tuf-mux/unresolved.json` (0600) with the boot ID, source, requested target and stage `attempted`. The file and parent directory are synchronized before rechecking source identity and firmware and invoking the single retained MUX action. Any failure stops the request. The record means **a write may have occurred**, not that a write succeeded or that the panel moved. The runtime marker still blocks same-boot retry. Neither verifier includes this code.

The backend never clears the record or uses it as a permit. The guest driver checks observations on the next boot and models external review by archiving the record before testing a separately permitted return. That fixture step is not an implemented production review flow. A stale, malformed or inaccessible journal must block another write, not prevent passive observation. A controller-owned review and recovery path is still required before deploying a writer. No hardware activation or power-loss guarantee.

### Pending MUX readback in the guest

Upstream supergfxctl 5.2.7 `controller.rs::set_gfx_mode` sets pending state before asynchronous work and clears it when the worker finishes. The guest experiment instead retains the source mode and a pending target until reboot. Previously `readback.rs::reported` skipped every check in that interval. In `test-supergfx`, after the guest accepted a Hybrid request, reversing the simulated MUX to Dedicated still produced a valid-looking `pending: Hybrid`, `required: Reboot` response from the normal user's `tufctl gpu status --json`.

`Mode` now requires the attempt marker's presence to agree with the pending state and repeats `verify` against the **target** while pending, otherwise the current mode. A valid pending response still returns the source; the panel need not move before reboot. A mismatch makes `Mode` fail. `controller/graphics.rs::backend` then returns no usable backend or previews; `Tracker` keeps the requested target and marks the observation `backend_unavailable`. This is not a cancellation, rollback, or a retry instruction. The pending fields alone describe the request, not hardware state. No new write path or automatic remediation.

### Graphics inspection on the recovery console

The console recovery boot intentionally has no central socket, graphical session or running supergfxd. Previously `tuf-recover inspect` omitted graphics entirely. Its `asus_graphics` now uses the same FA507UI WMI reads as Observe, independently of `graphics`, the double-scanned PCI inventory and cached DRM connector observations from `tuf_hardware::graphics`. If enumeration fails, `graphics.error` does not hide the firmware readings, battery or CPU state. A missing flag or an unavailable connector list is not an off state. Neither the Optimus bit nor a connected panel proves Hybrid mode or successful recovery. `safe` still does not attempt a MUX return.

On generation 66 (not the recovery boot), the unprivileged release executable reported both flags false and connected, enabled eDP-1 and DP-1 on `0000:01:00.0`. Both Armoury values were 0; both GPUs were active before and after. No daemon request, driver probe or host change.

### Console-only Dedicated return rehearsal

`test-supergfx-return` boots the recovery module on simulated Hybrid hardware with no graphical target, controller or stock graphics services. The test adds the modified backend under a **guest-only** unit, not to the installed recovery image. It has no automatic start. A normal-user `tuf-recover inspect` sees Optimus and AMD eDP before the request. Removing the permit before `SetMode` blocks the request without creating an attempt marker. This verifies withdrawal **before submission**, not cancellation of an in-flight switch.

With a new permit for Dedicated, the owner-addressed request returns `Reboot`. Before reboot the firmware bit changes but the panel still appears on AMD. Stopping the daemon and trying to restart it cannot replay the request. After guest reboot, the synthetic panel appears on NVIDIA without launching either backend. All six early masks, the stock daemon, NVIDIA power service, legacy listener, shutdown hook and central controller were checked on both boots. The fixture, not firmware, supplies the simulated card and connector changes. `tuf-recover safe` was not used for the return. No live service handoff, console visibility, physical cancellation, or hardware return is established.

### Cancelling a guest request during readback

The previous withdrawal check only removed the permit before `SetMode`. In the guest-only `staging.rs::stage`, a permit read before taking the GPU lock remained effective through the last identity and firmware checks. The `test-supergfx-return` regression pauses that request on a synthetic Armoury FIFO, unlinks the permit, restores the mirrored attribute and supplies the expected Hybrid value to the blocked reader. Before the fix `special_asus.rs::asus_gpu_mux_set_igpu(false)` logged success and the D-Bus reply was `u 1` (`Reboot`) even though withdrawal had succeeded.

The daemon now holds the validated permit file open. After the last readback it creates the exclusive attempt marker as a hard link, checks the device and inode against the open file, removes the original permit and verifies the claimed contents and single link again before invoking the retained MUX action. Withdrawal before the claim blocks the write without creating an attempt. Replacement with identical bytes on a different inode fails closed; an existing marker prevents retry and restart. A caller must never treat an absent permit as proof of cancellation: once consumed, even a lost reply can mean the write occurred. Never remove the attempt marker to retry.

This is a root-only, private-directory guest protocol. No cancellation of an issued firmware operation, no cross-boot authorization and no change to the read-only verifier or installed backend.

### Dedicated console candidate — 2026-12-21

Offline only. At `d921e4d` the host flake evaluated to running, booted and default generation 66 (`ny5frpnz4nklq7ngapzxrnq7nlmlkb2g`) before overriding the TUF input. The separate build used recovery mode, no legacy ownership or nested specialisations, the original Ryzen SMU kernel module package and the six early masks. No edits to the host checkout or lock file. Candidate `yfgdpx1mvpsr3y2qrypzqyhgr35r596w` matched the original kernel, initrd and module paths. All 16 recovery units resolved to `/dev/null`. Multi-user default, tty1 getty, same Home Manager unit, empty acpid handlers, no stock NVIDIA AC rule or stock supergfxd executable. Host-provided `tuf-bench` is still on PATH; do not run it. No experimental MUX backend or automated rollback in this image.

The normal user's packaged `f1cbc7w4vzrb4lavdfjp6prpdnjhfqbj` `inspect` on the **original** boot reported `recovery_boot=false`, both firmware flags false, eDP-1 and DP-1 enabled on NVIDIA. Both adapters stayed active across the reads. This did not verify the console boot, login, a change of routing or rollback.

**First physical gate is console access, not a switch.** Require specific authorization for temporary boot preparation, boot and guarded return. Before changing anything, recheck deployment and masks, verify a fresh private backup, inspect the actual systemd-boot entry and preserve its kernel, initrd and unrelated options. Ensure a selectable generation 66 return with the six masks; they are not part of its stock parameters. Verify entry contents, keep both closures available, leave the default unchanged and stop on any mismatch. Do not rely on a store path as a GC root. Keep Dedicated throughout. Check a visible console and login and compare unprivileged recovery observations. Return to the original deployment and verify masks, services, displays and settings before removing temporary entries and roots. Do not invoke `safe`, start a graphics backend or stage the MUX as part of the console check.

### Physical Dedicated console and guarded return — 2026-12-21

**Passed for console access and deployment return only.** The [matched image](#dedicated-console-candidate--2026-12-21) booted on conventional AC after a verified private 25-entry archive, journal checks and comparison of the generation 66 and fallback boot files with their store images. Temporary console and masked return entries reused the original kernel and initrd. One-shot selection did not change the default.

- 13:32:44 WIB: recovery boot. Getty on tty1, multi-user target, user login and invocation of the return helper were logged. The checksummed receipt recorded all 16 writer units masked, inactive and without queued jobs. Both controller sockets were absent, the graphical target inactive. Normal-user `tuf-recover inspect` reported `recovery_boot=true`, both graphics flags false and enabled eDP-1 and DP-1 on NVIDIA `0000:01:00.0`. The separate Armoury checks passed. Connector evidence does not establish which screen the operator used.
- 13:34:02: the first masked generation 66 boot reached the greeter. At 13:34:30 logind recorded a power-off request from the greeter session. It reached System Power Off; a clocksource watchdog timeout was logged during shutdown. Do not infer a crash, a reason for the request or an uninterrupted two-boot sequence.
- 13:34:49: another masked generation 66 boot, this time with desktop login. Running, booted and default system matched. All six early masks remained effective; the legacy socket and shutdown hook and stock supergfxd were active, stock powerd inactive. The installed backend **still reported AMD**. Both GPUs remained active across the inspection. The enabled outputs, Niri modes, layout, scaling and VRR matched the original desktop, as did the firmware flags, 80% threshold, Balanced profile, boost and fan observations. Battery and AMD telemetry varied. Archive comparison reported three modification-time differences only; no settings or interruption markers were replayed.

The temporary boot files, return helper and recovery GC root were removed after verification. Original loader file hashes and generation 66 default matched; no pending one-shot. `bootctl list` still showed the removed entries as type `loader` from this boot's firmware inventory. `bootctl --no-variables list` and direct checks confirmed both files absent. No EFI history was erased. The private backup was retained. The six temporary masks are **not** in the default boot entry. No MUX change, `safe` operation, graphics tuning or physical Hybrid/Integrated return test. A future switch needs separate authorization and a tested route that does not depend on the misidentified stock backend.

### Dedicated daemon readback console

**Offline and VM evidence only, 2026-12-21 (`b84de44`).** The [helper](#fa507ui-backend-identity-experiment) identified the NVIDIA pair, but did not test `CtrlGraphics` on the laptop. `.#supergfx-verify-fa507ui` builds the same patched supergfxctl 5.2.7 `Device::find`, `DiscreetGpu::new` and `start.rs` with the same MPL-2.0 source and attribution. It omits `staging.rs`, both D-Bus setters and the upstream CLI. The verifier reads an immutable Dedicated configuration from the store, not `/etc/supergfxd.conf`. It advertises only the verified current mode. Both builds now use `readback.rs` to repeat PCI and WMI/Armoury checks on `Mode` outside a pending transition. A staged guest request still reports the old mode until reboot. The write-capable experiment remains guest-only.

`nix/verify-supergfx.nix` is a separate import, not a default module or specialisation. This console shares the recovery writer masks in `console-isolation.nix` but **runs Observe**, not `tuf-recover`. No stock supergfxd, legacy socket, LACT, asusd, powerd or graphical target. `tuf-supergfx-verify.service` requires `tuf_control.verify_gpu=1`, has no automatic start or restart and is limited to 120 seconds. Its private devices, empty capability set and read-only `/sys` and `/run/tuf-mux` are additional safeguards, not substitutes for removing setters. Observe still treats the stock service as inactive; its preview blocker is intentional.

`test-supergfx-verify` passed in 19.08 s. The initial whole-sysfs fixture hid systemd's cgroup pressure file; binding only synthetic devices, class and bus kept the sandbox intact. The normal-user `tufctl gpu status --json` saw no backend before manual start, then NVIDIA, Dedicated only, enabled NVIDIA eDP, clear firmware flags and no probe, audit, curve or write access. Guest mount flags were read-only. With a matching synthetic Hybrid permit and unique owner, even root got `Unknown method` for both setters. No attempt, MUX, PM policy or rescan change. Mirror disagreement and PCI drift invalidated the running observation. Conflicting firmware, Hybrid, a prior attempt or wrong PCI identity prevented startup. Staging, console return and recovery VM outputs also passed. This does not establish physical daemon behavior or switching.

Offline host evaluation matched running, booted and default generation 66 before overriding only the TUF input and extending the configuration with this console, the existing Ryzen SMU module and six early masks. Candidate `04nii727d4mj9d9h838h8asd11594kh3` matched kernel, initrd, modules and the tested console's tty1 setup. All 15 competing units masked, Observe selected, verifier `xf8d6lw4nca9csp3ksic6s6jd7cdvldw` manual only; neither stock nor staging backend in the closure. No deployment or boot changes. A store path is not a GC root.

**Next physical gate: Dedicated only.** Require fresh approval for private backup, temporary boot entries and root, two boots, verifier start/stop and cleanup. Revalidate the actual default and boot files: firmware still names the previous deleted return entry as selected. Keep the default unchanged and provide a distinct selectable generation 66 return with all six masks **before** selecting the test console once. On AC, check masks, jobs, sockets and firmware, then capture normal-user Observe results before, during and after one verifier run. Pin its bus owner to the executable and service PID, inspect methods without calling setters, check read-only mounts and compare PCI/PM, WMI, Armoury and both NVIDIA outputs. On failure stop the verifier and use the independent masked return, not the unmasked default. On return verify deployment, masks, original services, displays, settings and backup before cleanup. No MUX change, tuning, `safe`, or automatic replay of recovery markers.

### Physical Dedicated daemon readback and return — 2026-12-21

**Passed for the read-only daemon, not for switching.** The [matched Observe console](#dedicated-daemon-readback-console) booted at 14:49:14 WIB after a verified private 25-entry backup, journal checks and kernel/initrd comparisons for generations 66 and 65. Generation 66 remained the default. On AC, all six early masks were effective and 15 excluded units were masked, inactive and without queued jobs. The normal-user Observe client sampled the real system bus before, during and after one manual verifier invocation. The checksummed receipt and boot IDs matched the journal. At 14:49:45 systemd recorded one successful start and stop (179 ms wall time).

- Before and after: no graphics backend. During: unique owner matched the verifier PID and executable, read-only mounts, no setters on introspection, vendor `Nvidia`, reported/configured/only advertised `AsusMuxDgpu`, no pending mode, action `Nothing`. No setter was invoked. All three samples had writes, NVML probing and LACT curve/audit access disabled. Both GPUs active; connected, enabled eDP-1 and DP-1 on `0000:01:00.0`. Both WMI and Armoury flags stayed 0.
- The 25 PCI, PM and firmware attribute hashes taken **on the console** matched during the verifier run and again after it stopped. Across the reboot 23 matched; AMD `0000:66:00.0/power/control` was `on` on the console and `auto` back on the desktop. Stock supergfxd logged setting this AMD function to Auto on both desktop boots (`controller.rs::do_boot_tasks` → `pci_device.rs::set_runtime_pm`), not on the isolated console. NVIDIA audio `.1` was active on the console and suspended on the desktop before and after the test. These are different boot environments; do not force PM settings to make them identical.
- 14:50:04 masked return: running, booted and default generation 66, all six masks, original services and inactive powerd verified. Stock `Vendor` still returned **AMD**. Niri outputs matched exactly. Recovery inspection matched except for battery capacity/voltage and AMD power/temperature telemetry; Balanced, boost and 80% charge limit unchanged. Archive comparison found three modification-time differences only. No settings or markers replayed.

Both temporary entries, the helper and the test GC root were removed after verifying the receipts and restored state. Original boot files, on-disk menu, default and absence of one-shot selection checked; private backup retained. No MUX request, tuning or deployment of the modified backend. The six masks remain specific to this boot. An independent return from Hybrid is still unverified.

### Firmware-only Hybrid rehearsal — 2026-12-21

The operator reports a direct Dedicated/Discrete and Hybrid/Optimus choice in firmware setup on the FA507UI (BIOS 313). This is a possible route independent of Linux graphics services, **not** evidence of a successful change or recovery. The WMI attribute and ASUS Armoury `0;1` values alone do not identify a setup menu. Do not use the stock daemon for the experiment: it misidentifies the dGPU in Dedicated and its persisted startup policy may change state before an observation.

At `0901e0a`, the host evaluation still matched generation 66. The offline recovery build reproduced `yfgdpx1mvpsr3y2qrypzqyhgr35r596w`, the console previously booted in Dedicated. Same kernel, initrd, modules and tty1; six early masks, all 16 writer units masked, no controller or graphics daemon binary. `nix/test-recovery.nix` exercised the normal user's packaged `tuf-recover inspect` without a graphics service: synthetic AMD eDP with sleeping NVIDIA and unavailable NVIDIA connector data, AMD eDP plus active NVIDIA DP, then both outputs on NVIDIA after simulated Dedicated restoration. The fixture changes sysfs data, not firmware. Missing connector evidence is not a disconnected display.

**Physical gate, separate approval required.** Before any BIOS change, verify a fresh backup, boot files, original selection and absence of conflicting EFI overrides. Keep an independent masked return and a pinned recovery console. Guard repeated boots into the console, not just one: the firmware may restart more than once and the ordinary default lacks the six masks. Record the exact original graphics choice. Change only that option manually, never load firmware defaults. Capture both firmware views, drivers, runtime power and cached connector state on the isolated console. Restore the original option manually even if Hybrid evidence is incomplete. Recheck Dedicated on the console before allowing a masked desktop return. Remove only the verified temporary override and artifacts and confirm the original default, desktop, settings and services. This would test firmware routing and return, not a TUF-initiated switch, Integrated mode or post-write cancellation.

### Physical firmware Hybrid round trip — 2026-12-21

**Verified manual BIOS routing and return on AC, not a controller-initiated switch.** The operator used BIOS 313 to change only the graphics selection. The [recovery console](#firmware-only-hybrid-rehearsal--2026-12-21) was the temporary EFI default across setup restarts. All three console boot IDs matched the journal, with six early masks and 16 excluded units masked, inactive and without queued jobs. Both display functions were active in the samples; NVIDIA DP-1 stayed connected and enabled. No Hybrid desktop session, NVIDIA sleep test or switching daemon was involved.

| Console boot (WIB) | WMI MUX / dGPU disable | Connected, enabled internal panel | Primary framebuffer |
|---|---|---|---|
| 15:12:31 Dedicated | 0 / 0 | NVIDIA `0000:01:00.0` eDP-1 | NVIDIA |
| 15:14:29 Hybrid | 1 / 0 | AMD `0000:66:00.0` eDP-2 | AMD |
| 15:19:22 Dedicated | 0 / 0 | NVIDIA `0000:01:00.0` eDP-1 | NVIDIA |

**Hybrid evidence exception.** The temporary helper stopped twice at line 65 because it required AMD **eDP-1**. Neither attempt completed a Hybrid receipt or requested a reboot. Both partial samples matched the Hybrid boot and passed offline review when changing only the expected AMD suffix to eDP-2. Two additional unprivileged `tuf-recover inspect` observations matched each other and direct DRM-to-PCI checks: NVIDIA `card1-eDP-1` disconnected and disabled, AMD `card2-eDP-2` connected and enabled, NVIDIA `card1-DP-1` connected and enabled. WMI and Armoury agreed on 1 / 0. The operator returned through firmware independently. The checksummed Dedicated receipts matched before and after. No partial receipt was marked complete.

`hardware::graphics::panels::scan` already accepts numbered eDP connectors. Verify the connected, enabled panel against the expected PCI adapter, not a fixed suffix, card index or a connector's mere presence. This also illustrates why supergfxctl 5.2.7 `Device::find` testing only for connected `eDP-1` is insufficient. Stock supergfxd was **not** run in Hybrid. `nix/test-recovery.nix` now covers the disconnected counterpart, AMD eDP-2 and NVIDIA DP-1 with active NVIDIA, plus missing NVIDIA observations when suspended. The supergfx guests check both routes and distinguish pending firmware state from the panel still on the source adapter.

**15:20:18 desktop return.** Running, booted and default generation 66 matched. All six current-boot masks, services, firmware flags, both outputs and Niri configuration matched. Recovery inspection differed only in battery capacity/voltage and AMD temperature/power telemetry. Balanced, boost and 80% threshold unchanged. The 25-entry private backup verified; four modification times differed, no content changes reported. Cleared only the temporary default override, checked the original default before deleting both temporary entries, removed the verified helper and GC root, and rechecked the menu on disk. Backup retained; no one-shot or pending cleanup. Stock `Vendor` still reported AMD. The normal boot entry does not include the six masks. Integrated, Linux MUX writes, recovery from a failed write and automatic cancellation remain unverified.

### Hybrid daemon readback console

**Offline only.** The [manual round trip](#physical-firmware-hybrid-round-trip--2026-12-21) ran without supergfxd. It cannot verify the running backend with AMD eDP-2 and NVIDIA DP-1. The [Dedicated verifier](#dedicated-daemon-readback-console) intentionally rejects Hybrid. `nix/verify-supergfx.nix` now also accepts `services.tuf-control.verifyGraphicsMode = "Hybrid"` only on the separately imported Observe console. This selects `.#supergfx-verify-hybrid-fa507ui` with a fixed Hybrid JSON store path and requires `tuf_control.verify_gpu=hybrid` for manual start. It does **not** request that mode. The Dedicated default still uses the original `xf8d6lw4nca9csp3ksic6s6jd7cdvldw` package. Neither verifier can select a mode, use the staging action or load the machine's graphics config. Do not infer panel routing from the configured mode.

`test-supergfx-verify-hybrid` (18.15 s) and `test-supergfx-verify` (19.72 s) used the same Observe client, D-Bus checks and sandbox. With the Hybrid fixture both GPUs were VGA class as observed on this machine. The verifier reported NVIDIA and advertised only Hybrid; the panel appeared on AMD and DP on NVIDIA. Root got `Unknown method` for both setters with a matching opposite-mode permit. Opposite firmware at startup, a split mirror, a prior attempt and PCI drift were rejected. The firmware is synthetic. This does not establish physical backend identification in Hybrid, sleep behavior or safe switching.

Offline image `vm5l5adzvav3dbx7c7dm4jaijq5ff9jd` matched generation 66 kernel, initrd and module paths and included only the Hybrid verifier `a1h66bw9mgxcc1kxpwvaij0j6rbj4pab` alongside Observe, with the six early masks and 15 excluded units. It is neither selected nor deployed. Before a physical test require new authorization, a fresh backup and the same guarded BIOS route. Sample passive GPU status before, during and after a single manual verifier run; compare owner, executable, methods, read-only mounts, firmware, PCI, PM and both displays. Use the connected enabled internal panel's PCI address, not a fixed DRM number. Do not invoke setters, start a trial, switch via Linux or use the staging build. Restore Dedicated through BIOS and verify both outputs before returning to the masked desktop.

### Physical Hybrid daemon readback and return — 2026-12-21

**Passed for read-only backend identification in Hybrid.** The operator switched the FA507UI through BIOS 313, not Linux. The [Hybrid verifier](#hybrid-daemon-readback-console) ran once on conventional AC. The private 25-entry backup, generations 66 and 65 boot files and temporary console default were checked before the first reboot. All three Observe console receipts matched the boot journal and checksums. The six early masks were active; all 15 excluded services, sockets and timers were masked, inactive and without jobs. There were no partial samples.

| Console boot (WIB) | Unprivileged `tufctl gpu status --json` samples | Connected, enabled outputs | Verifier launches |
|---|---|---|---|
| 15:36:51 Dedicated | 2, no backend | NVIDIA eDP-1 and DP-1 | 0 |
| 15:38:31 Hybrid | 3, backend only during the middle observation | AMD eDP-2 and NVIDIA DP-1 | 1 |
| 15:40:15 Dedicated | 2, no backend | NVIDIA eDP-1 and DP-1 | 0 |

At 15:38:59 systemd logged one successful start and stop of the isolated 5.2.7 verifier (175 ms wall time). The unique bus owner matched the service PID and pinned executable. `/sys` and `/run/tuf-mux` were read-only in its mount namespace. Introspection showed no `Set` methods. `Controller::graphics` saw vendor `Nvidia`, reported and configured `Hybrid`, only `Hybrid` advertised, no pending mode and action `Nothing`. The fixed configuration is not proof of a switch. WMI and Armoury readings agreed on MUX 1 and dGPU disable 0, both GPUs were active, and the primary framebuffer was AMD. All seven samples had writing, NVML probe and LACT curve/audit access disabled. The helper compared 25 PCI, runtime PM and firmware attributes against the **same boot's** baseline during and after the verifier run. No change, including the connector observations. No setter was called.

The two Dedicated console graphics records matched. The 15:41:04 masked desktop return restored generation 66, the original services and Niri output configuration. Both firmware flags were 0. Balanced, boost and the 80% threshold matched. Only battery capacity/voltage and AMD temperature/power telemetry differed in `tuf-recover inspect`. Archive comparison found four timestamp differences and no content change. The console EFI override was cleared, the original default verified before deleting the two temporary entries, and the helper and GC root removed. The original boot files and disk menu matched; no one-shot remained. Private backup retained. The six masks apply to this boot, not the default entry.

The installed stock daemon still reported AMD in Dedicated. The verified package was not deployed as its replacement. No Hybrid desktop or sleeping dGPU validation, Linux MUX transaction, Integrated mode or V/F rollback evidence follows from this test.

### MUX actions before reboot

`Reboot` is the user action reported for a MUX transition, not a promise that supergfxd defers changes until reboot. In supergfxctl 5.2.7 `controller.rs::set_gfx_mode` stages work asynchronously. `actions.rs::action_list_for_switch` includes no `WaitLogout` for either direction. On the NVIDIA paths, `StagedAction::perform`, `config.rs::{check_vulkan_icd,create_modprobe_conf}` and `lib.rs::toggle_nvidia_powerd` show these differences:

- Hybrid → dedicated: supergfxd can restore an inactive NVIDIA Vulkan ICD file and request `nvidia-powerd.service` start before setting the MUX.
- Integrated → dedicated: it can also truncate its modprobe configuration and, depending on hotplug policy, re-enable the dGPU. Service masks, missing paths and other local conditions can prevent actions from succeeding.
- Dedicated → Hybrid or Integrated: only the MUX change is staged initially. Check actual display routing and service state after reboot. A same-mode preview does not imply any of these actions.

`core::graphics::Switching::preview` supplies these warnings through the existing JSON, CLI and GPUI rows. `nix/test-graphics.nix` checks both entry previews, including the Integrated-only note, and packaged terminal output. The VM saw no `SetMode` or helper access from these status reads. This does not simulate successful switching, verify the physical panel or provide a cancellation API.

### Startup after leaving dedicated graphics

The immediate MUX-only warning was accurate but incomplete. In supergfxctl 5.2.7 `src/daemon.rs` calls `CtrlGraphics::reload` on startup. `controller.rs::do_boot_tasks` runs `special_asus.rs::asus_boot_safety_check` before selecting `actions.rs::StagedAction::action_list_for_boot`. The reconciled mode can differ from the requested target. The switch preview now separates the immediate action from these conditional startup effects:

- **Integrated:** for NVIDIA the startup path can stop stock powerd, call `kill_nvidia_lsof`, unload GPU drivers and unbind/remove PCI devices. This is a blocker even if there are no current graphical sessions or the configured hotplug method is `None`. A missing `lsof` can skip termination but does not establish safe removal.
- **Hybrid:** the startup path can rescan PCI, load drivers and request a stock powerd start. Current service inactivity does not predict the next boot. Neither path proves display routing or which services will actually start.

`core::graphics::Switching::preview` previously omitted the Integrated blocker with zero sessions and an advertised destination. The regression covers all three hotplug policies, zero, nonzero and unknown session counts, the same-mode case and conflicting reports. `nix/test-graphics.nix` uses the dedicated-only advertisement from `zbus_iface.rs::supported`; the existing not-advertised blocker remains. The shared JSON and terminal rows are checked without invoking a switch, client termination or driver probe. No central switching or cancellation action was added.

### Configured dGPU hotplug policy

The old `controller::graphics::switching` discarded the last member of supergfxd 5.2.7 `Config`. The private audit VM changed only that field during the first LACT configuration read and `gpu curve` still succeeded. It is now decoded as `supergfxd.hotplug_type` and included in the paired observations and inspection rechecks. An unknown variant makes the backend unavailable, not `None`.

Reference: `config.rs::GfxConfigDbus`, `pci_device.rs::HotplugType`, `actions.rs::{action_list_for_switch,perform}`, `special_asus.rs::asus_dgpu_set_disabled`. The configured method is not the current power state. `core::graphics::Switching::preview` warns for Hybrid → Integrated (remove) and Integrated → Hybrid or dedicated (add):

- `Std` (0): supergfxd may toggle PCI slot power if a hotplug path exists.
- `Asus` (1): supergfxd may use the ASUS dGPU-disable control; enabling can also rescan PCI.
- `None` (2): no such hotplug action. Other stages, including unbinding, driver changes or a MUX write, are not ruled out.

Rust tests cover the three policies and nine source/target pairs, plus conflicting reports. `nix/test-graphics.nix` checks JSON and packaged terminal output, unknown policy refusal and no unexpected mode request or probe. `nix/test-lact.nix` changes `None` to `Asus` with stable reported/configured modes. Both inspections fail before a LACT clock request or helper connection, release the lock and regain eligibility after cleanup. No new D-Bus call or physical operation. This detects observed drift only, not an exclusive reservation or a guarantee that a backend action would succeed.

### Integrated and NVIDIA external displays

On both [physical Hybrid console runs](#physical-hybrid-daemon-readback-and-return--2026-12-21), the panel moved to AMD but DP-1 remained enabled on NVIDIA. In supergfxctl 5.2.7 `actions.rs::action_list_for_switch` the Hybrid → Integrated path can unload and remove the NVIDIA device. Leaving Dedicated for Integrated can reach the same removal at startup. Neither an AMD panel nor zero graphical sessions guarantees that an external monitor can keep its signal.

Before the change, the graphics VM showed an enabled NVIDIA DP-1 but only generic pending and driver-removal blockers for Integrated. `Switching::previews` now uses the existing PCI-local `external` observations from `Controller::graphics`. A connected, enabled DP or HDMI-A on NVIDIA adds an Integrated-only display-loss blocker in JSON and the shared CLI/GPUI rows. Missing or stale data is not proof of safety. The rule does not treat Radeon connectors or internal eDP as NVIDIA external displays, predict an actual disconnect or change the backend action. No extra reads or mode requests.

### Hybrid panel before Integrated

The operator confirmed that BIOS 313 offers only Dedicated and Hybrid. There is no independently selectable Integrated firmware route. On the [Hybrid console](#physical-firmware-hybrid-round-trip--2026-12-21) the internal panel ran on AMD eDP-2. The 5.2.7 `actions.rs::action_list_for_switch` Hybrid → Integrated path can remove the NVIDIA devices without first verifying that the internal panel has a working route.

Before the fix, the packaged `test-graphics` Hybrid fixture with sleeping NVIDIA and no observed panel predicted `Logout` with only the generic client/driver/PCI blocker. `Switching::previews` now adds a separate blocker unless exactly one observed enabled eDP is connected on an active `1002` adapter bound to `amdgpu`. The connector number is not fixed. The VM checks JSON and terminal output with missing evidence, enabled and disabled AMD eDP-2, and a conflicting NVIDIA route. Supplying the AMD panel clears **only** this blocker. The test does not require waking a sleeping GPU. Leaving Dedicated needs a MUX change before a different panel route can be observed, so this check is specific to Hybrid. Neither a cached encoder nor this preview proves the screen is usable.

### NVIDIA audio during recovery

The [FA507UI identity check](#fa507ui-backend-identity-experiment) identifies NVIDIA display `01:00.0` **and** audio `01:00.1`. In supergfxctl 5.2.7 `actions.rs::action_list_for_switch`, Hybrid → Integrated can invoke `UnbindRemoveGpu`. In `pci_device.rs::unbind_remove`, unbind and removal are separate passes over the tracked functions, in reverse order. A partial change is possible; the reverse path rescans PCI and can load drivers. A missing display function is insufficient evidence of removal or return. The stock backend's [vendor conflict](#discrete-gpu-vendor-conflict) remains unresolved. Neither backend was asked to switch.

Before the fix, the packaged `tuf-recover inspect` fixture showed only `amdgpu` after the synthetic display function disappeared with NVIDIA audio still bound. `tuf_hardware::graphics::inventory` now takes two observations of class `040300`, vendor `10de`, independently of whether a GPU at the same slot is present. A malformed identity or differing audio observations make this list unavailable without discarding a stable display inventory. A missing driver link is not proof of a successful unbind. The new list is **not** part of display selection, NVML eligibility or the offline display comparison. The CLI and GPUI share `tuf_protocol::graphics::rows`; standalone recovery exposes the same list under `graphics.nvidia_audio`.

`test-recovery` checks a retained bound audio function with only the AMD display present, then both NVIDIA functions absent with simulated dGPU disable, then both back with AMD eDP and NVIDIA DP. These are fixture changes, not a switch. Unit tests distinguish unavailable audio identity, missing driver/runtime, AMD audio and a display eligible for inspection. `test-graphics` checks JSON and the operator terminal with NVIDIA display and audio at different PCI functions.

**2026-12-21, Dedicated, six-mask generation 66 on AC.** Three unprivileged release and three packaged `tuf-recover inspect` samples on the running desktop matched independent PCI identities, driver links, runtime states and enabled outputs. NVIDIA `10de:2860` (`nvidia`) and AMD `1002:1900` (`amdgpu`) active, NVIDIA `10de:22bd` (`snd_hda_intel`) suspended before and after each observation. NVIDIA drove eDP-1 and DP-1. No observed runtime transition. This does not test a sleeping display adapter or an Integrated boot. The same audio driver was bound at `66:00.1` and `66:00.6`; do not globally unload or blacklist it to isolate NVIDIA.

The generation 66 recovery build `7aha8074xqpybaq65advhdnwfqf6mpa6` contains `lamwc2lsxlcwddxya9vi5kpccsdyi7n0` and matches the original kernel, initrd and module set. All 16 exclusions were masked, including supergfxd and powerd. **It is not an AMD-only image**: `modules-load.d/nixos.conf` explicitly includes `nvidia_uvm`, `modprobe.d/nixos.conf` configures DRM and runtime PM, and `99-local.rules` contains NVIDIA module and PCI power hooks. The stock desktop additionally has supergfxd's PM rules and an AC rule that can start powerd. The six early masks are not sufficient isolation. No boot entry or system activation was performed.

Three additional isolated, unprivileged Observe samples from package `rncw123bmx78bm6b8676dqg7l44n5mx5` matched the audio, display and firmware readings. The running stock daemon still reported AMD as its dGPU in Dedicated with no pending mode. Every Integrated preview flagged both the vendor conflict and NVIDIA external display. No NVML access, tuning, host service change or observed change in runtime states.

### AMD display rehearsal candidate

**Offline only, not Integrated.** BIOS 313 has no iGPU-only choice. The next independent question is whether the AMD internal console remains usable without the NVIDIA display driver in firmware Hybrid. It is not whether PCI removal works, the dGPU is off or a switch can be reversed. Do not boot this experiment in Dedicated.

Built `d424pdm2gyzfygixgrvj8vmgfcffrgwb` from an ephemeral extension of the generation 66 configuration, not a host edit. It uses the same recovery settings, six early masks, kernel, `tuf-recover` and 16 unit exclusions as the normal recovery build. The `getty.target` and `getty@.service` files and overrides match the previously booted console, including `autovt@tty1.service`. The initrd and module tree **differ**. A source-only build hit a GNU mirror 403; the ordinary Nix cache supplied the missing dependencies.

- Selected `amdgpu` only in `services.xserver.videoDrivers`. No NVIDIA display modules in the module dependency list, no explicit UVM load, NVIDIA module device-node rules, supergfxd PM rules or NVIDIA AC service rules in the inspected configuration. The original and new initrds have the same 59 module filenames and no NVIDIA display module. No claim that their contents are identical.
- Alias resolution for `10de:2860` as either VGA or 3D matched **both** `nvidiafb` and `nouveau`. The final candidate excludes both in modprobe configuration and `module_blacklist`, alongside kernel exclusions for `nvidia`, `nvidia_drm`, `nvidia_modeset`, `nvidia_uvm` and `nvidia_peermem`. AMD graphics and NVIDIA audio still resolve to `amdgpu` and `snd_hda_intel`. No PCI unbind, rescan, dGPU disable or runtime PM request. Firmware framebuffers may still exist; verify the actual route, not just the loaded modules.

**Physical gate, new approval required.** Before any change, verify a private backup, the current return entry, boot files and menu. Keep the normal dual-driver console as the independent fallback across firmware restarts. First confirm Hybrid there on AC, with a working internal panel and the external DP cable disconnected. Only then consider a single one-shot AMD display boot. Verify tty visibility on the laptop, AMD framebuffer and enabled eDP, no NVIDIA display binding, both NVIDIA PCI functions, firmware 1/0 and runtime states. A blank screen, unknown reading or unexpected binding is a stop, not a reason to remove devices. Return through the normal console, restore Dedicated in BIOS, verify both outputs after reconnecting DP and confirm the six-mask desktop before cleanup. No blacklisting in the default generation, backend request or dGPU-disable write is part of this rehearsal.

### Physical AMD display rehearsal and return — 2026-12-21

**The laptop panel worked in firmware Hybrid without an NVIDIA display driver. This was not Integrated mode.** On AC, the operator disconnected the external monitor after the initial Dedicated check and confirmed the panel was readable on the isolated console. The tested [AMD display image](#amd-display-rehearsal-candidate) booted once. WMI and Armoury reported Optimus with dGPU disable clear (1/0). Both NVIDIA PCI functions remained present. The display function was unbound and runtime **active**; audio remained bound to `snd_hda_intel` and suspended. No Linux switching request, PCI removal, dGPU disable, or power-off verification.

| Console boot (WIB) | Internal panel and primary framebuffer | NVIDIA display | Evidence |
|---|---|---|---|
| 19:09:26 Dedicated | NVIDIA eDP-1 | `nvidia` | Complete, NVIDIA DP-1 also enabled |
| 19:11:53 Hybrid | AMD eDP-2 | `nvidia` | Complete, external cable disconnected |
| 19:12:58 Hybrid, AMD display image | AMD eDP-1 | Unbound | Complete, no NVIDIA display module observed |
| 19:14:32 Hybrid, normal console | AMD eDP-2 | `nvidia` | Partial helper record; independent readback below |
| 19:19:08 Dedicated | NVIDIA eDP-1 | `nvidia` | Complete, original NVIDIA DP-1 restored |

Four completed receipts matched boot IDs, image parameters, manifests, 16 inactive masked units, framebuffer and connector checks. The kernel journal showed AMD `fb0` on the middle three boots; NVIDIA DRM initialized on both normal Hybrid boots but not the AMD display boot. AMD panel numbering changed with the driver environment; the PCI-local route, not a fixed connector number, identified the panel.

**Stage 4:** The helper stopped on exact graphics equality before offering firmware setup. Both individual samples passed the Hybrid route guard; the only differing field was `graphics.nvidia_audio[0].runtime` (`active` → `suspended`). Three later unprivileged `tuf-recover inspect` samples matched each other on the same boot, with both display drivers active, AMD eDP-2 alone enabled, audio suspended and all 16 excluded units masked and inactive. The operator entered BIOS manually. No completed Stage 4 receipt or helper-driven firmware entry is claimed. The independent readings establish the driver return without another trial.

**Stage 5:** The first reconnection showed AMD DP-3 enabled alongside NVIDIA eDP-1, not the preflight NVIDIA DP-1. The guard correctly rejected the different external route. This is connector evidence in Dedicated, not proof of an external display in Integrated. With the original NVIDIA route back, a later confirmation stopped at the audio runtime position in the PCI comparison. The failed comparison stream was not saved. The preceding pair showed active audio; later samples showed suspended audio. The final helper run passed and selected the existing six-mask return once.

**Cleanup verified.** At 19:25:02 the generation 66 desktop returned with six effective masks, both NVIDIA outputs, unchanged Niri configuration, original service states and 80% threshold. Only battery and AMD telemetry differed in the standalone comparison. The 25-entry private archive matched apart from four modification times. Cleared the owned temporary EFI default and verified the original generation 66 default. Original loader inventory and checksums matched, including the pre-existing `tuf-return-66.conf`. The trial entry was already gone; removed the temporary recovery entry, trial initrd, console helper and both GC roots. No pending one-shot or override. The six masks are not part of the normal default. Backup retained; no outstanding recovery or further physical authorization.

### dGPU return evidence

A readable `dgpu_disable=0` does not establish that the display and audio functions were re-enumerated or their drivers bound. The [physical AMD display rehearsal](#physical-amd-display-rehearsal-and-return--2026-12-21) had both PCI functions present but the display driver deliberately absent. During restoration, the audio function could suspend without losing its driver. Neither condition should be reported as a complete power transition.

`tuf-recover inspect` reads WMI (`asus_graphics`) and the Armoury view (`armoury_graphics`) on either side of the PCI inventory. The two interfaces expose firmware state, not independent measurements of electrical power. The fields show the final readings. `tuf_core::graphics::recovery::DgpuReturn` classifies the evidence under `dgpu_return` without a running controller, supergfxd, NVML, a hardware write or a retry:

- Unsupported hardware, changed, missing or conflicting firmware, a Dedicated MUX, unavailable inventory or an unconfirmed AMD panel do not establish a Hybrid return. Dedicated plus disabled is a conflict. `dedicated_mux` is a MUX observation only.
- With Optimus and one observed enabled, connected panel on active `amdgpu` at `66:00.0` (`1002:1900`), a set disable flag gives `disabled_absent` only if the AMD display is the sole display function and no NVIDIA HD Audio function was observed. Otherwise it gives `disabled_with_devices`. These labels describe the display/audio inventory, not all PCI classes or proof of power-off.
- With disable clear, `incomplete_pci_pair` distinguishes missing, extra or unexpected identities from `bindings_unconfirmed`. `hybrid_bindings_observed` requires `01:00.0` (`10de:2860`, `nvidia`) and `01:00.1` (`10de:22bd`, `snd_hda_intel`) in the expected domain with stable active or suspended readings. An audio transition within the inventory can leave the audio list unavailable. A later stable suspended reading is not an unbind. No baseline, permit, panel visibility, power draw, external route or actual restoration is inferred from this single observation.

The packaged recovery guest checks partial removal, missing firmware mirrors, split readings, both functions absent, disable clear before re-enumeration, missing driver and lost panel. Rust tests also cover changes across the inventory and audio runtime states. The old `safe` repair scope and command set are unchanged. On the returned generation 66 desktop, a normal-user packaged inspection reported `dedicated_mux`; direct WMI and Armoury values were both 0/0. NVIDIA display remained active and audio suspended. No physical Hybrid or disable action was run with this reader.

### Guest re-enable and failed rescan

**Reproduced on synthetic files only.** In supergfxctl 5.2.7 `special_asus.rs::asus_dgpu_set_disabled(false)`, an already clear flag returns success immediately. Otherwise the action waits 500 ms, clears the flag, waits 50 ms and calls `pci_device.rs::rescan_pci_bus`. That function writes `1` to the global PCI rescan attribute. Neither call verifies a returned PCI function or driver. `controller.rs::do_boot_tasks` can run `asus_boot_safety_check` and additional actions, including driver and runtime PM changes. `daemon.rs` also has a resume path that can reassert disable. Starting the stock daemon is not a standalone repair. The patched FA507UI identity check intentionally needs both functions already present and disable clear; the guest MUX service could not start with them absent.

`nix/supergfxctl/enable-fixture.nix` builds only a test entry point to the pinned upstream action, checking the two source hashes and substituting `/run/gfx/sys` paths for both the disable attribute and PCI bus. It supplies MPL-2.0 license and modified sources with the fixture. Only `test-supergfx-return` references it. No recovery command, host module, activation unit or general-purpose write interface was added.

| Synthetic case | Upstream result | Independent normal-user `tuf-recover inspect` |
|---|---|---|
| Both functions missing, disable set, AMD panel enabled | Before request | `disabled_absent` |
| Rescan endpoint replaced by a directory | Error **after** clearing disable | `incomplete_pci_pair` |
| Retry with endpoint restored but flag already clear | Success; rescan sentinel untouched | `incomplete_pci_pair` |
| Split WMI and Armoury values | Success, rescan requested | `firmware_conflict` |
| Both views clear, rescan accepted, neither function or only display visible | Success | `incomplete_pci_pair` |
| Both visible, audio driver missing | No further request | `bindings_unconfirmed` |
| Both expected drivers, audio runtime suspended | No further request | `hybrid_bindings_observed` |

The test driver supplies PCI rediscovery and driver links; the action does not create them. The AMD panel, MUX, configuration and PM policy remained intact. Success does not establish hardware recovery. Before any physical disable trial, a separate guarded recovery route must handle a clear flag with missing functions **without replaying the firmware write**. A global PCI rescan can affect unrelated devices and is not authorized by this test.

### Persistent disable across a recovery guest reboot

The original `nix/test-supergfx.nix` startup fixture always cleared `dgpu_disable` and repopulated both PCI functions. That made an interrupted disable impossible to distinguish from a successful boot-time return. The new model carries a synthetic disable bit separately from the MUX and the attempt record. The driver in `nix/test-supergfx-return.nix` saves the bit before each simulated persistence boundary. It is not inferred from the attempt record.

With Optimus and the AMD panel unchanged, the driver records intent, removes the two inventory links and sets the synthetic disable flag through the split fixture. On a new boot, the recovery console must still show `disabled_absent`, the old intent and no global rescan. The staged MUX backend must refuse startup. The driver explicitly calls only `enable` on the independent fixture, then checks for `incomplete_pci_pair`, not a successful Hybrid return. A further guest boot with the saved clear flag supplies the inventory, and only then can `hybrid_bindings_observed` be checked and the record archived by the driver.

These are simulated firmware values and inventory links, not PCI recovery on the laptop. The test driver, not a production command, makes the decision to clear the bit. It does not establish that a real disable or enable persists, that the physical panel works after interruption, or that it is safe to switch to Dedicated.

### Guarded enable-only dGPU return

`tuf-recover enable-dgpu` replaces the unguarded test-driver flag clear in the persistent-disable recovery model with an explicit, enable-only recovery action (`tuf_hardware::recovery::DgpuEnable` and `crates/recovery/src/dgpu.rs`).

- Requires root, `tuf_control.recovery=1`, `/run/tuf-control.lock` and all 16 competing writer units masked and inactive (`gate::exclusive`).
- Requires root-only `0700` `/run/tuf-recover-dgpu` and `/var/lib/tuf-recover-dgpu`, no existing `/var/lib/tuf-recover-dgpu/unresolved` attempt, and `DgpuReturn::DisabledAbsent` with a stable empty downstream FA507UI branch (including pinned bridge and bus inodes) and a verified regular `dgpu_disable` file reading `1`.
- Consumes a single-use, root-only `0600` boot-bound permit (`/run/tuf-recover-dgpu/permit` containing `<boot_id> enable-dgpu\n`) into `claimed`, durably writes and fsyncs `/var/lib/tuf-recover-dgpu/unresolved` and its directory, re-verifies state and file identity, then writes only `0` to `dgpu_disable` without touching `gpu_mux_mode` or `/sys/bus/pci/rescan`.
- Reports `outcome: "recovery_incomplete"`, `pci_rescan_requested: false`, and honest post-write `DgpuReturn` readback (exit code `2` when both stable firmware views clear, even if PCI rediscovery has already occurred; exit code `1` on conflict or refusal). Same-boot and cross-boot retries stay blocked until the unresolved attempt is explicitly archived, and an already-clear flag is refused rather than replayed.

Verified offline with unit tests and the packaged `test-supergfx-return` and `test-recovery` NixOS VM suites. This is synthetic firmware evidence only, not physical dGPU disable/enable verification on the FA507UI.

### Controller-initiated Hybrid/Dedicated switching

Added default-off `services.tuf-control.graphicsSwitch` (`TUF_GRAPHICS_SWITCH` pins the patched Nix store executable in Managed mode) and `Request::GpuSwitch { target, expected_source }` across `tuf-protocol`, `tuf-controld`, `tufctl`, and GPUI (`crates/daemon/src/controller/graphics/switch.rs`, `crates/cli/src/switch.rs`, `crates/gui/src/graphics.rs`).

- Restricts controller switching exclusively to `Hybrid` and `AsusMuxDgpu` (never `Integrated`), requires `Managed` mode, exclusive hardware lock, `graphics_lock`, zero pending graphics service jobs, idle `supergfxd` matching `expected_source`, zero preview blockers, root-only `0700` `/run/tuf-mux`, no existing permit/attempt, and no `/var/lib/tuf-mux/unresolved.json`.
- Writes a single-use, boot-and-owner-bound `/run/tuf-mux/permit` (`0600`), invokes `SetMode` directly on the pinned unique D-Bus owner, cleans up any unconsumed permit on error, and re-observes backend and ASUS firmware state honestly (`required_action: "Reboot"`, `review_required: true`).
- `tufctl gpu switch hybrid|dedicated --confirm` rejects unconfirmed calls and `integrated`; GPUI renders `"Stage Hybrid · reboot required"` / `"Stage Dedicated · reboot required"` only on fresh Managed observations with unblocked `switchable_targets`.

The module rejects stock `services.supergfxd.enable` and defines an explicitly started staging-only unit, not an automatic writer. An isolated caller must provide a reviewed `/etc/supergfxd.conf` matching the current mode; the controller neither installs a source-mode guess nor starts the service. The controller matches the executable, systemd invocation/MainPID and unique root D-Bus owner, checks the ASUS owner and refuses interrupted benchmark, legacy and active transaction state. Readiness requires both firmware interfaces. The NixOS graphics fixture impersonates the version/vendor but must receive no `SetMode` or permit. `test-supergfx-switch` injects the persistent markers on both legs.

Unlike upstream `zbus_iface.rs::set_mode` and `special_asus.rs::asus_gpu_mux_set_igpu`, a Reboot response alone is not a receipt. `stage_switch` rechecks service identity, pending target, source, action, both target-mode firmware views, the claimed permit inode and the exact private boot/source/target journal. Uncertain staging requires review, not an automatic retry. Recovery consoles mask both services, so the normal recovery image does **not** exercise this managed switch path.

Verified offline with unit tests, `nix flake check`, and the packaged `test-supergfx-switch` (full round-trip `AsusMuxDgpu → Hybrid → reboot → blocked by unresolved journal → review → Hybrid → AsusMuxDgpu → reboot`) and `test-supergfx` NixOS VM suites. This is synthetic VM evidence only, not physical MUX switch verification.

### PCI rescan scope in a recovery guest

The [failed re-enable](#guest-re-enable-and-failed-rescan) leaves a distinct recovery problem: rediscovering functions when the disable flag is already clear. Linux 7.3.5 [PCI sysfs ABI](https://github.com/gregkh/linux/blob/v7.3.5/Documentation/ABI/testing/sysfs-bus-pci) and [`drivers/pci/pci-sysfs.c`](https://github.com/gregkh/linux/blob/v7.3.5/drivers/pci/pci-sysfs.c) distinguish three scopes. `rescan_store` covers all buses. `dev_rescan_store` scans the device's **parent** bus, so selecting the bridge device itself includes its siblings. `bus_rescan_store` targets that bus and descendants. For an empty non-root bus it uses [`pci_rescan_bus_bridge_resize`](https://github.com/gregkh/linux/blob/v7.3.5/drivers/pci/probe.c), which can assign bridge resources before adding devices. This is not a read-only operation or limited to one function.

`test-pci-return` uses the actual guest kernel and QEMU `pci-testdev` devices (`1b36:0005`), not a sysfs directory fixture. It checks for two distinct single-bus bridges and unbound test endpoints before removing anything. The first bus has functions 0 and 1 of one device. A separate endpoint on the second bus is deliberately left out of the guest inventory as a control.

- The first bus rescan restored just the missing function, and then both functions after the bus was emptied. The neighboring endpoint stayed absent in both cases. A separate scan of its own bus restored it.
- With one function and the neighboring endpoint removed again, the bridge **device** rescan brought both back. The wider scope is a negative control in a disposable VM, not a proposed laptop action.

Read-only inspection on the Dedicated FA507UI found `1022:14ed` at `0000:00:01.1`, secondary and subordinate bus 1, with just `0000:01:00.0` and `.1` on that bus. This observation does not establish that the bridge persists when disabled, matches Hybrid topology, or that PCI resource assignment and driver rebinding will succeed. No laptop PCI writes, module changes or new recovery commands. A future physical path still requires identity and topology checks before and after the action, an explicit single-use authorization, durable interruption handling and independent return evidence.

### Guarded PCI rediscovery in QEMU

**Guest-only.** `test-guarded-pci` exercises a real Linux bus rescan against two QEMU `virtio-rng-pci` functions (`1af4:1005`) bound to `virtio-pci`. Unlike the [scope test](#pci-rescan-scope-in-a-recovery-guest), it tests the recovery program, not just a sysfs operation. `guest-pci` is a non-default Cargo feature. Neither the standard `tuf-recover` nor the application includes the `tuf-pci-guest` executable. The fixture accepts no path, bridge address, firmware command or driver name from the caller. Its fixed QEMU bridge (`1b36:0001` at `00:12.0`) is not the ASUS laptop's bridge.

**Why capture before loss?** The first guest exercise directly rescanned a shared bus and brought the missing function back despite an unrelated device on that bus. A first guard correctly rejected visible sharing but still rediscovered the unrelated device if it had been removed from the kernel inventory too. Post-scan rejection could not prevent that side effect. The final test requires a baseline taken with the original driver-bound pair present. A guest with an extra visible endpoint cannot obtain one, and removing that endpoint along with a target function does not allow capture or a scan.

- `crates/hardware/src/guest_pci.rs` checks bridge type, vendor, device, bus range, exact child functions, class and driver. The same-boot baseline binds the bridge, bus, rescan attribute and both function inodes. Surviving functions must still match. Only the bus-specific attribute is opened. The code checks its file identity and rechecks the snapshot before one write. A missing binding, missing function, replaced survivor or unexpected device after the write prevents a success result.
- `crates/recovery/src/pci_guest.rs` requires the recovery boot, explicit fixture boot flag, exclusive recovery lock and writer isolation. A private single-use permit must match the boot and baseline. The helper consumes it, creates and syncs a private unresolved attempt and its directory before the write. Success also leaves the record for review. A new boot and permit cannot bypass it. Only the test driver simulates review by archiving that exact record. No automatic replay or physical authorization.
- The isolated guest recovers both a missing second function and an empty target bus. The neighboring removed endpoint stays absent. The test independently verifies both kernel driver links and exercises missing, malformed, stale, withdrawn and overly permissive permits, a non-root caller, lock contention, an already complete pair and restart protection. Synthetic tests cover absent, replaced or widened bridges, redirected attributes and missing/replaced functions.

The baseline is not an atomic hardware lease. A device already invisible at capture, later hotplug or a change during a kernel scan can escape preflight. This cannot establish physical dGPU recovery, safe NVIDIA driver loading, or that an ASUS bridge survives firmware disable. Nothing here changes a laptop boot, service, module, MUX or PCI device.

### Mixed PCI and HDA recovery in a guest

The [physical audio-only test](#physical-nvidia-audio-detach-and-rebind--2026-12-21) confirmed an important difference from the original QEMU pair: in the AMD display console, function 0 intentionally has no display driver, while function 1 has an HDA driver and playback endpoints. The original `tuf-pci-guest capture` rejected a virtual pair with this binding pattern. A valid return must not require loading a display driver or accept a missing audio card.

`test-guarded-pci` adds a third, isolated `mixed-hda` guest selected by a distinct kernel flag. `GuestPair` is part of the captured baseline, permit and unresolved attempt. The original two Virtio fixtures still require both `virtio-pci` links. The mixed case requires an unbound QEMU `pci-testdev` (`1b36:0005`, **not a GPU**) and an `intel-hda` function (`8086:2668`) bound to `snd_hda_intel`, with control and playback 0 on the same PCI-local ALSA card. Ambiguous fixture flags are rejected. No address, driver or device ID can be supplied by the caller.

The guest hides the ALSA tree while keeping the driver link and checks refusal before baseline capture. After a complete capture the test driver removes an unrelated control endpoint on a neighboring bus and then the HDA and unbound functions on the target bus. A permit for the other fixture cannot trigger rediscovery. The proper permit allows one scoped scan. The helper rechecks the pair and waits up to 50 readback intervals of 100 ms for asynchronous ALSA registration, without repeating the scan. The test checks the new target control identity, unchanged second audio controller, absent neighbor and persistent review marker independently. The display stand-in must stay unbound.

Only the disposable test driver requests removal. The normal packages have no such command. This does not test a real NVIDIA PCI removal, GPU power-off, firmware disable, audio playback or recovery with the ASUS bridge missing.

### Two PCI returns in one guest boot

`test-guarded-pci` now exercises two separate loss/return cycles during the same mixed guest boot. An unresolved first attempt prevents further capture. Only after independent endpoint, peer and neighbor checks does the **test driver** simulate review by archiving the attempt, claim and baseline. The subsequent baseline has the same boot ID but different function identities. The first permit is refused with both functions still absent. The second permit restores the unbound endpoint and HDA controller with a new control node; the peer is unchanged, the neighboring endpoint remains absent and the first records are retained. No automatic marker clearing or retry was added. Inode changes observed in QEMU are not guaranteed unique across repeated physical removals. A physical design must also bind the trial leg explicitly.

#### Separating the two permits

The mixed guest accepted a first-leg permission made with the **second** baseline's function identities. Rejecting a stale inode alone did not distinguish the intended operations. `crates/recovery/src/pci_guest.rs::trial_leg` now binds `rescan-pair` or `rescan-after-enable` to the capture, permit, claim and attempt. The latter names the intended second scan, not proof of firmware state. Second capture and execution require matching private first-leg baseline, claim and reviewed attempt from the same boot, fixture, bridge, bus and scan attribute. Missing or inconsistent review records, removal of all three after second capture, or a first-leg permit with fresh identities must leave the devices absent. The driver still supplies the independent review. These records are not tamper-proof against root and are not a physical authorization mechanism.

#### Separate firmware action and scoped scan

The normal supergfxctl 5.2.7 action couples re-enable to a global scan; see [the synthetic failure](#guest-re-enable-and-failed-rescan). `nix/supergfxctl/enable-fixture.nix` retains that control and adds a second, guest-only `splitScan` build. In `special_asus.rs::asus_dgpu_set_disabled` only the global rescan call is removed, leaving the flag check, write and timing intact. The pinned hashes, redirected paths, MPL-2.0 license and modified source distribution apply to both builds. Neither build adds a command to the normal recovery image.

`nix/test-guarded-pci.nix` uses the second build during the second mixed-guest cycle. After both QEMU functions disappear, the test driver checks separate synthetic Optimus and disable values, invokes disable and enable on **files only**, and models delayed Armoury agreement. It checks that the neighboring endpoint stays absent, the peer HDA control stays unchanged and the synthetic global scan remains untouched. It issues the separate second-leg permit only after both views are clear. The actual guest bus rescan uses the fixed QEMU topology. The driver models firmware values; no ASUS firmware, NVIDIA device, electrical power state or persistent disable bit is emulated.

**Early scan regression.** A valid second-leg permit issued while synthetic WMI reported disabled and Armoury still reported enabled was consumed and the guest scan succeeded. The driver had been enforcing an ordering the helper did not check. `pci_guest.rs::check_firmware` now uses the same `graphics::recovery_firmware` reader against `/run/gfx/sys` and requires both views to accept Hybrid before preparing the second scan, after syncing the attempt and after the return. Conflicting flags in either direction, both disabled, both Dedicated or a missing mirror must leave the preflight permit unclaimed, both functions absent and the peer unchanged. A failure after claim leaves the attempt unresolved. This checks sampled state, not whether the firmware cycle happened or whether a setting will persist across reboot.

#### Interrupted second scan

A separate `interrupted` QEMU guest verifies a change between the first and second firmware samples. A FIFO supplies the initial clear Armoury value while its replacement already contains a set bit. The helper claims the second permit and syncs its private attempt, then sees disagreement with WMI and exits unsuccessfully. Both functions and the neighboring endpoint stay absent. Even after the test driver restores agreement and issues an identical permit, the unresolved attempt prevents rediscovery. The VM reboots with the reviewed first record and unresolved second record intact. The new boot has no runtime baseline, claim or permit; capture and execution remain blocked. This is an ordinary guest reboot, not a laptop power-loss test or a firmware re-enable path.

### FA507UI branch readback

The [guarded guest](#guarded-pci-rediscovery-in-qemu) requires evidence from **before** a device disappears. Ordinary `graphics.devices` and `graphics.nvidia_audio` filter by class; they cannot account for an unrelated USB function, a substitute subsystem or a matching PCI address under a different bridge. `tuf-recover inspect` therefore reports `dgpu_branch` separately from `dgpu_return`. Only the former describes the observed branch. It never opens the rescan attribute, captures a permit or runs the guest action.

`crates/hardware/src/graphics/branch.rs` checks the FA507UI board, canonical paths from both the PCI index and bus class, `0000:00:01.1` (`1022:14ed`, subsystem `1043:1c23`, bridge class), and secondary and subordinate bus numbers both 1. The child names in the bridge and global PCI view must agree. It accepts only display `0000:01:00.0` (`10de:2860`, VGA or 3D) and HD audio `0000:01:00.1` (`10de:22bd`), each with subsystem `1043:35a8`. Two observations must agree on directory identities and membership. `pair_observed`, `display_only`, `audio_only` and `empty_observed` refer to those visible functions only. A missing bridge, widened range, shared bus, wrong identity, conflicting paths or changed observation yields `unconfirmed`. A matching pair says nothing about driver bindings, power, or invisible hardware. An empty bus after loss is not a pre-removal baseline.

The recovery VM exercises a plausible pair in the wrong directory, both single-function outcomes, an empty branch, unexpected child, widened range, wrong subsystem and matching return pair. A sentinel checks for unintended writes. The test does not change recovery's `safe` scope. The observed bridge belongs to this laptop's Dedicated boot; do not assume the same topology in Hybrid or when firmware disables the dGPU.

**Read-only comparison, 2026-12-21.** Three release and three packaged samples on AC in Dedicated agreed with direct parent, bus, identity and function checks: `pair_observed`, `dedicated_mux`, bridge and NVIDIA display active, audio suspended. No observed runtime change. Kernel logs from all five earlier rehearsal boots (19:09–19:19 WIB) showed the same `1022:14ed` root port, bus 01 and two NVIDIA IDs, including Hybrid without the NVIDIA display driver. The old logs do not provide all current subsystem, link and stability checks. They cannot validate the new reader on Hybrid hardware.

Offline recovery builds `55bqvfz539s767k710f23c9w2qppm4ah` (normal) and `yjhpj0ssq4vvpfwz1mb1m7lpq97w7l82` (AMD display) include `j031vkhd397nv7lxmjnbszz4hwnb3w9y` and no guest helper. Each matches its previously tested kernel, initrd, module tree and tty1 configuration. Neither was activated, rooted or added to a boot menu.

### NVIDIA audio runtime power link

A restored driver and PCM endpoint set do not establish that Linux restored the power dependency between the functions. In Linux 7.3.5 [`drivers/pci/quirks.c::quirk_gpu_hda`](https://github.com/gregkh/linux/blob/v7.3.5/drivers/pci/quirks.c#L5813-L5862), `pci_create_device_link` links HDA function 1 (consumer) to display function 0 (supplier) using `DL_FLAG_STATELESS | DL_FLAG_PM_RUNTIME`. The consumer depends on the supplier for D0. [`drivers/base/core.c::runtime_pm_show`](https://github.com/gregkh/linux/blob/v7.3.5/drivers/base/core.c#L553-L560) reports that flag. The observed `status` string `not tracked` is not evidence that runtime PM is disabled. The [mixed guest](#mixed-pci-and-hda-recovery-in-a-guest) lacks this NVIDIA-specific dependency.

`tuf-recover inspect` reports `nvidia_audio_runtime_link` separately from `dgpu_branch`, runtime states and driver bindings. A confirmed pair must point in both directions to the same device link. Its `supplier` and `consumer` must resolve to the correct PCI-local display and audio nodes. Two matching readings of the link identity and binary `runtime_pm` value are required inside the branch checks. `true` and `false` mean that the flag was set or clear; `null` means the relationship or value was not confirmed. No device power measurement, recovery approval or firmware inference follows from this field.

`test-recovery` covers missing and one-sided links, a wrong supplier, a widened bridge range, absent audio, malformed values, both flag states and an intact link without the NVIDIA display driver. The earlier five console boots and the returned desktop each logged `D0 power state depends on 0000:01:00.0` for the NVIDIA audio function. Those messages establish boot-time registration only, not link restoration after PCI removal.

**Dedicated desktop readback after the trial.** Three release and three packaged observations agreed with the two direct links and their endpoints: `pair_observed`, link flag 1, display active and audio suspended before and after each check. Linux [PCI removal](https://github.com/gregkh/linux/blob/v7.3.5/drivers/pci/remove.c#L20-L58) releases the driver and deletes the device, unlike an ordinary driver detach. On rediscovery [`pci_device_add`](https://github.com/gregkh/linux/blob/v7.3.5/drivers/pci/probe.c#L2725-L2746) runs header fixups, including the conditional NVIDIA HDA enable quirk, and [`pci_bus_add_device`](https://github.com/gregkh/linux/blob/v7.3.5/drivers/pci/bus.c#L345-L375) runs final fixups before driver probing. A scoped scan is a hardware change; it may assign resources and run kernel configuration and driver actions. Neither firmware disable nor global rescan is needed to test this separate dependency in principle. No laptop rescan has been performed.

The new reader `xdqyjppk3wz64s1v0ysfjk99kmw9if4m` is present in offline dual-driver `nml5lsd7imqhjq5v7gnkr1d0b5f66s9v` and AMD-display `jvbnaw9hqwghncb5f9zrl84pkykm3adl` builds. Their kernel, initrd, modules, command lines, tty1 configuration and system/user audio masks match the corresponding tested consoles. No installation, EFI override or boot selection. A separate offline filter exercised 47 synthetic pair, display-only, empty-branch and refusal cases using a copy of a prior AMD-console reading. The runtime link and client state for the synthetic baseline were supplied as test inputs; that check is not live Hybrid evidence.

### Shared audio driver and open handles

NVIDIA audio at `01:00.1` shares `snd_hda_intel` with `66:00.1` and `66:00.6` on the Dedicated desktop. Kernel logs showed all three functions on both Hybrid consoles and on the AMD-only display image. The NVIDIA display driver exclusion did not isolate its audio function. supergfxctl 5.2.7 `pci_device.rs::Device::unbind` addresses individual functions. Linux 7.3.5 [`drivers/base/bus.c`](https://github.com/gregkh/linux/blob/v7.3.5/drivers/base/bus.c) `unbind_store` and `bind_store` resolve one device name. Removing the shared driver module is not equivalent.

`test-guarded-pci` now detaches just function 1 from `virtio-pci` in the isolated QEMU guest. It checks that the device still exists, function 0 stays bound and the recovery helper refuses to capture a baseline. Explicit rebind by the test driver restores both links before the normal guarded cases. This exercises the Linux per-device interface, not NVIDIA or ALSA removal.

**A suspended function can still be in use.** In Linux 7.3.5 [`sound/hda/controllers/intel.c::azx_remove`](https://github.com/gregkh/linux/blob/v7.3.5/sound/hda/controllers/intel.c) calls [`snd_card_free`](https://github.com/gregkh/linux/blob/v7.3.5/sound/core/init.c), which waits for resource release. A non-root read-only check on the returned desktop mapped six ALSA character nodes below the NVIDIA PCI function. One visible open control descriptor matched by device number while audio remained runtime suspended. Many processes were inaccessible to this user, so this is a lower bound, not a complete client list. No audio device was opened, service interrupted or driver changed. Runtime suspension alone is insufficient preflight for any physical unbind.

### Open control descriptor in a recovery guest

`test-hda-return` uses two QEMU `intel-hda` controllers (`8086:2668`), separate codecs, a silent audio backend and the guest kernel's real `snd_hda_intel`. The baseline run detached and rebound one controller with no open control handle. The regression run holds that controller's ALSA control node open before requesting the same detach. The node disappears, but detach is still pending a second later. The guest releases the handle, observes completion, verifies the other card remained available and rebinds the original PCI function. A bounded holder prevents an indefinitely stuck fixture. The script checks each controller by PCI address, not a fixed card number.

This demonstrates why the disappearance of a control node is not proof of completed removal. It does not establish a timing bound on the laptop or reproduce the NVIDIA codec, firmware or wake path. No real audio session or device was changed. A physical experiment must not force clients to exit or unload the common driver.

### Visible NVIDIA audio clients

The [open control descriptor](#open-control-descriptor-in-a-recovery-guest) can block removal even with no playback. `tuf-recover inspect` reports `nvidia_audio_clients` separately from `graphics.nvidia_audio` and `dgpu_return`. It is a point-in-time observation, not clearance to detach. A matching driver or runtime suspension is not evidence that the client has closed.

`crates/hardware/src/graphics/audio.rs` checks the FA507UI board and `01:00.1` NVIDIA HD Audio identity, driver and a single ALSA card. It maps that card's character devices by major/minor from sysfs, requires its control interface, and compares the set and card inode before and after the scan. It does not open audio nodes. The bounded scan reads visible `/proc` descriptor metadata, not command lines or descriptor contents. Output includes no client names, paths, PIDs or recording data.

- `in_use`: at least one visible descriptor matches the card. This takes priority over incomplete visibility elsewhere.
- `incomplete`: identity unavailable, ambiguous or changed, a directory or descriptor could not be read, or the scan reached its limit (8,192 process-tree entries or 65,536 descriptors) without a positive match.
- `none_observed`: no matching descriptor was observed in a completed scan. Namespaces, permissions, races, thread-specific descriptor tables and references not held through ordinary open descriptors limit coverage. It is **not** a lease or a guarantee that unbind will complete.

`test-hda-return` uses two real emulated sound controllers and a synthetic NVIDIA identity backed by the target controller's ALSA sysfs subtree. It distinguishes the other card's open handle, a target handle while runtime reports suspended, a restricted user's incomplete view and release followed by rebind. The holder, unbind and rebind exist only in the guest test. No additional reads are part of the ordinary GUI poll or `tuf-recover safe`.

**Dedicated desktop, 2026-12-21.** Three normal-user release and three packaged samples reported `in_use` while the NVIDIA audio function was suspended. An independent device-number scan before and after each observation saw at least one matching descriptor. No observed runtime change. A separate comparison of the three running audio services’ main processes found a matching descriptor on WirePlumber, not on PipeWire or its PulseAudio service. This does not exclude other clients. No client was interrupted. In the VM the first plain bind mount hid the nested HDA tree under the fixture; switching the test to a recursive bind exposed the actual guest ALSA devices. The resulting sequence was `none_observed`, `incomplete` for the restricted user, `none_observed` with only the peer open, `in_use` with the target held, and `none_observed` after release and explicit rebind.

### Audio isolation on the recovery console

On all five [display rehearsal](#physical-amd-display-rehearsal-and-return--2026-12-21) boots the user manager logged PipeWire sockets and started PipeWire and the multimedia session manager. A text console and the 16 system writer masks did not stop user audio activation. This is not evidence that a particular sound node was held on those historical boots. The current Dedicated desktop has a [confirmed WirePlumber handle](#visible-nvidia-audio-clients). The NixOS PipeWire module `services/desktops/pipewire/pipewire.nix` adds user sockets to `sockets.target` for socket activation; `wireplumber.nix` adds the session manager to `pipewire.service`. Disabling the display manager does not remove those dependencies.

`nix/recovery-audio-isolation.nix` is **not** imported by the normal module. It is only for a separately built standalone recovery console, with `testBoots` disabled. It masks PipeWire and PulseAudio sockets and services, WirePlumber including its template and the session manager alias at both system and user levels. It does not stop a running service, modify a user's preferences or remove the shared audio driver. Do not activate this configuration over a live desktop. Manually launched clients or higher-priority per-user configuration can still defeat isolation; check actual unit states and open handles after login.

`test-audio-isolation` ran a real user manager with PipeWire and WirePlumber configured. Without this module both user sockets listened and `pipewire.socket` was `loaded/active`. With it all nine names in each scope were masked, inactive and job-free; explicit starts failed and neither audio socket was present. Two offline generation 66 candidates, normal drivers `nlldanikard3sbjpxbnsvmzx56vb4a4k` and AMD display `ivyw5gx20wkbbm9x6cv5m8wlyaw33va0`, have the 18 audio masks, the original 16 exclusions and standalone reader `5ayl7mlrv0jjs7gslb8b1pzpp9gxqc7z`. Kernel, initrd, module set, command line and tty1 matched each respective tested console. Neither was installed or booted. No dGPU-disable or audio-unbind operation is in either image's recovery helper.

### Physical Dedicated audio isolation and return — 2026-12-21

**Passed for the Dedicated console login and return on AC.** The [isolated recovery console](#audio-isolation-on-the-recovery-console) `nlld…` ran once at 20:28:37 WIB with both displays connected. The preflight, console and returned desktop boot IDs matched the journal. The console manifest and all files verified, with no partial samples. The user manager started, but the earlier PipeWire listener and session-manager startup messages were absent. All 16 writer units and nine audio units in each of the system and user managers were masked, inactive and job-free. The four checked audio socket paths were absent.

Three privileged `tuf-recover inspect` observations reported `none_observed` for NVIDIA audio clients. The final normal-user observation reported `incomplete`, not client absence. All four confirmed WMI and Armoury 0/0, `dedicated_mux`, `pair_observed`, suspended NVIDIA audio bound to `snd_hda_intel` and enabled NVIDIA eDP-1 and DP-1. On both desktop boots the detector reported `in_use` with audio suspended. The console results are point-in-time readings, not a lease, a driver-detach test or evidence of Hybrid isolation.

At 20:30:08 the original generation 66 desktop returned through `tuf-return-66.conf`. All six early masks, Niri outputs, both audio sockets, PipeWire, its PulseAudio service, WirePlumber, the legacy listener and shutdown hook, supergfxd and inactive powerd matched. Balanced, boost and the 80% threshold were unchanged. Only battery and AMD telemetry differed in the standalone comparison. The private 25-entry archive matched except for three timestamps.

The cleanup guard stopped after deleting the temporary entry because `bootctl list` still included an unselected, non-default `type=loader` record. `bootctl --no-variables list`, file absence and the complete on-disk menu checksums independently verified removal. The remaining helper and GC root were checked and removed. The existing six-mask entry, original generation 66 default and private backup remain. No one-shot or persistent EFI override, pending recovery or authorization for physical actions. No MUX, PCI, driver or tuning request.

### Physical Hybrid audio isolation and return — 2026-12-21

**Passed for audio isolation, panel routing and driver return on the FA507UI. Not a dGPU power-off or Integrated test.** The operator selected Hybrid and restored Dedicated in BIOS 313 on conventional AC. The dual-driver console `nlld…` was the temporary EFI default across setup restarts; `ivyw…` ran once with NVIDIA display modules excluded. No driver was manually detached, no device removed or rescanned, and neither the Linux MUX nor dGPU-disable setting was written by the test.

| Console boot (WIB) | Firmware MUX / disable | Enabled displays | NVIDIA display binding | Privileged samples |
|---|---|---|---|---:|
| 20:41:38 Dedicated | 0 / 0 | NVIDIA eDP-1 and DP-1 | `nvidia` | 3 |
| 20:44:18 Hybrid | 1 / 0 | AMD eDP-2 | `nvidia` | 4 |
| 20:46:19 Hybrid, AMD display image | 1 / 0 | AMD eDP-1 | Unbound | 3 |
| 20:47:26 Hybrid, normal drivers restored | 1 / 0 | AMD eDP-2 | `nvidia` | 3 |
| 20:49:13 Dedicated restored | 0 / 0 | NVIDIA eDP-1 and DP-1 | `nvidia` | 4 |

All five receipts matched the boot journal, image command lines and checksums. No partial attempts. Each had 16 excluded writer units and 18 system/user audio units masked, inactive and job-free; no checked audio socket was present. The user manager started on every boot. No PipeWire listener or multimedia session-manager startup was logged, unlike the [earlier non-isolated rehearsal](#physical-amd-display-rehearsal-and-return--2026-12-21). PCI-local driver and primary framebuffer checks before and after each observation agreed with the route. Both ASUS firmware views agreed. The monitor was disconnected for the three Hybrid boots and returned to the original NVIDIA port.

All 17 samples from `tuf-recover inspect` (`5ayl…`) reported `pair_observed` and `none_observed` for audio clients. The NVIDIA display function was runtime **active throughout**, including while unbound. Audio remained bound to `snd_hda_intel` and suspended. The AMD display image correctly reported `bindings_unconfirmed`; both normal Hybrid boots reported `hybrid_bindings_observed`. Stage 4 has a complete independent return receipt this time. Observing no open audio descriptor does not prevent a later open, establish quiescence of other interfaces or prove that a physical detach would complete.

**Return and cleanup.** At 20:50:49 WIB generation 66 returned through the existing six-mask entry. Both displays and Niri configuration, user audio services and sockets, legacy listener and shutdown hook, supergfxd, inactive powerd, Balanced, boost and 80% threshold matched. Audio clients returned to `in_use` on the desktop. Only battery and AMD telemetry varied in standalone inspection. The 25-entry private archive matched apart from four modification times. Cleared only the owned EFI default, verified the original generation 66 default, and removed the matching recovery entry, separate trial initrd, helper and both GC roots. The trial entry was already gone. Original on-disk menu inventory and checksums matched, including `tuf-return-66.conf`. No pending one-shot, override or rollback. The masks remain specific to this boot, not the ordinary default.

### NVIDIA audio endpoint readback

A returned PCI driver link does not imply that ALSA has registered the sound card. Linux 7.3.5 [`sound/hda/controllers/intel.c`](https://github.com/gregkh/linux/blob/v7.3.5/sound/hda/controllers/intel.c) schedules `azx_probe_work` from `azx_probe`; `azx_probe_continue` can retry codec configuration before `snd_card_register`. A control node alone is also insufficient to compare playback endpoints. The three physical Hybrid boot journals from the [audio-isolated round trip](#physical-hybrid-audio-isolation-and-return--2026-12-21) listed NVIDIA HDMI/DP input events for PCM devices 3, 7, 8 and 9. Those logs are not a previous endpoint receipt.

`tuf-recover inspect` now reports `nvidia_audio_endpoints` from the same PCI-local ALSA card observations used for the client check. Sorted `playback` and `capture` arrays contain PCM device numbers, not card indices or character-device minors. A stable control-only card can report two empty lists; no uniquely identified card, malformed PCM names, inconsistent card indices or a changed observation yields `null` and incomplete client evidence. The driver, endpoints, client visibility and actual audio output are separate observations. This change does not open an audio stream or change a setting.

The packaged HDA guest checks the emulated output before and after binding and while a client holds the control interface. The recovery fixture checks a bound function with no sound card, a control-only card, unsorted playback and capture devices and a foreign-card PCM name. Compare the actual pre-trial endpoint sets on the intended boot, not a fixed card number, before accepting any later return.

**Dedicated readback, 2026-12-21.** Three normal-user release and three packaged observations matched independent `class/sound` links and PCI-local PCM names: playback `[3, 7, 8, 9]`, capture `[]`. The audio function remained suspended and `in_use`; no client or driver intervention. Refreshed normal `nz0vx5z4q48ylkgp3qypw5dysq1nxm2q` and AMD display `v4lcmczn6jh3hnfia3fl4dl5cg9pdrzm` console builds contain `6rwy9ily39axrg9n975wacq8aqf5w9n9`. Their boot images, modules, command lines and tty1 configuration match the respective audio-isolated consoles just tested. Both are offline builds, not new boot entries or physical evidence of rebind.

### HDA interruption and re-enumeration on guest reboot

After the [held-client and explicit rebind checks](#open-control-descriptor-in-a-recovery-guest), `test-hda-return` detaches the target again without opening a new client. It checks that the target driver's link and sound subtree disappear while the second controller's control device survives. The guest then reboots **without** explicitly rebinding the target. A new boot ID, isolated console, both driver links, distinct ALSA controls and playback endpoint 0 on each controller are required. This passed on the two silent QEMU controllers. No host action or new recovery command was added.

The guest does not exercise the NVIDIA codec, PCI power loss or an ASUS firmware setting. On the actual laptop `snd_hda_intel` also registers with `vga_switcheroo`; `azx_free` can change runtime PM, and `azx_probe_continue` can register the card later. A future separately authorized test must capture both audio peers, the exact target, bindings, PM policy and endpoints before touching only that function. No client termination, driver-module unload, driver override, display driver write, PCI removal, rescan or firmware disable. Preserve the independent normal console boot even if explicit rebind fails; a reboot alone is not a restoration receipt.

### Physical NVIDIA audio detach and rebind — 2026-12-21

**Verified one driver detach, rebind and endpoint restoration on AC, not audio playback or GPU power-off.** The supervised helper targeted only `0000:01:00.1` (`10de:22bd`, subsystem `1043:35a8`) through `snd_hda_intel`. No module unload, peer detach, PCI removal, bus rescan, dGPU-disable write, software MUX switch or client termination. The operator selected Hybrid and restored Dedicated through BIOS 313. Eleven synthetic transaction cases and a three-controller QEMU rehearsal preceded the test. The first virtual run refused the laptop-specific parent path; the adapted QEMU topology then passed, including replay refusal. The guest does not reproduce NVIDIA hardware.

| Console boot (WIB) | Panel / external | NVIDIA display binding | Privileged route samples |
|---|---|---|---:|
| 21:34:13 Dedicated | NVIDIA eDP-1 / DP-1 | `nvidia` | 3 |
| 21:38:33 Hybrid | AMD eDP-2 / disconnected | `nvidia` | 4 |
| 21:42:04 Hybrid, AMD display image | AMD eDP-1 / disconnected | Unbound | 4 |
| 21:47:04 Hybrid restored | AMD eDP-2 / disconnected | `nvidia` | 3 |
| 21:50:53 Dedicated restored | NVIDIA eDP-1 / DP-1 | `nvidia` | 4 |

All five complete manifests, image parameters and boot IDs matched the journal and independent stage checks. No partial attempts. Each boot had 16 excluded writers and 18 audio units masked, inactive and job-free. All 18 route observations reported the expected PCI pair, both firmware views in agreement, no visible NVIDIA audio descriptor and playback `[3,7,8,9]` with no capture. Unprivileged client visibility was incomplete, not an absence verdict. The NVIDIA display function remained runtime active even with no display driver. The normal Hybrid returns matched all 12 connector routes after ignoring the DRM card index.

**Single transaction at 21:45:01 WIB.** The local confirmation followed isolation checks on the AMD console with the external cable disconnected. The helper recorded same-boot intent, checked the PCI and driver identities, and addressed the audio function once in each direction. During detach the PCI function stayed present, its driver link and sound subtree disappeared, and only `66:00.1` and `66:00.6` remained on the driver. Both peer card identities, nodes and minor numbers matched. The target's PM policy went from `auto` to `on` while detached and back to `auto` after rebind. Its runtime reading was suspended before and during detach, active in both immediate restoration samples, then suspended in the independent same-boot observation. The NVIDIA ALSA card inode changed; the control, hardware and four playback nodes returned. The two stable post-bind observations, preserved PCI objects, PM policies and independent pre/post snapshots matched the transaction record.

**Kernel warning retained.** Linux 7.3.5 logged `GPU sound probed, but not operational` once during teardown. In [`azx_free`](https://github.com/gregkh/linux/blob/v7.3.5/sound/hda/controllers/intel.c#L1370-L1387) this warning is emitted when unregistering a registered `vga_switcheroo` audio client. The log then showed the client registering again and four new HDMI/DP input events. No recurrence in the subsequent normal Hybrid, Dedicated console or desktop boot. This warning is not a post-bind playback test. No audio stream was opened, and no driver quirk was applied.

**Return and cleanup.** At 21:53:53 the desktop returned through `tuf-return-66.conf` with all six masks, Dedicated 0/0, both NVIDIA displays, the original Niri layout, audio services and sockets, all three HDA endpoint sets and PM policies, Balanced, boost and the 80% threshold. The isolated console had reported 100% threshold; the desktop battery went from 99% to 100% across the trip. Only battery and AMD telemetry differed in the standalone comparison. Four modification times differed in the verified 25-entry archive, with no content or inventory change. The original generation 66 default, menu and hashes were verified after clearing the temporary override and removing the owned recovery entry, separate initrd, helper and both GC roots. The one-shot AMD entry was already gone. Existing masked return and private backup retained. No pending one-shot or recovery. These results do not authorize a PCI or firmware trial.

### AMD console checkpoints

On the isolated AMD display boot, `bindings_unconfirmed` is expected even after a successful PCI return: the NVIDIA display driver is intentionally absent. Conversely, `incomplete_pci_pair` alone cannot distinguish audio removal, loss of the whole pair or a different PCI topology. `tuf-recover inspect` now reports `amd_console` alongside those broader diagnostics. The field is a read-only observation, **not** a switch permit or an Integrated mode verdict.

`core::graphics::recovery::AmdConsole` combines the [firmware and inventory evidence](#dgpu-return-evidence) with the [FA507UI branch](#fa507ui-branch-readback). It requires a recovery boot, AC, matching Optimus readings before and after inspection, one connected and enabled AMD eDP panel and a nonempty list of observed AMD DP/HDMI-A outputs all disconnected and disabled. The operator must still confirm cable removal and panel visibility. A driver read error other than a missing link no longer looks like an unbound adapter.

| Observation | Evidence in this sample |
|---|---|
| `pair_observed` | Disable clear, NVIDIA display unbound, HDA bound, both runtime readings active or suspended, runtime PM link enabled, playback 3/7/8/9, no capture and no observed audio client |
| `display_only` | Disable clear, only the unbound NVIDIA display remains on the branch |
| `empty_flag_clear` | Both functions absent and both firmware views clear; possible before disable **or** after enable, not proof of a successful return |
| `empty_flag_set` | Both functions absent and both views report disable; not evidence of electrical power-off or persistence |
| `unconfirmed` | Other cases, including a normal Hybrid or Dedicated boot, conflicting firmware, unexpected membership or incomplete audio evidence with a pair present |

The packaged recovery VM (`nix/test-recovery.nix`) uses synthetic sysfs in one guest boot. It walks an OS-only loss/return, then loss → disable → clear → return. Each cycle observes audio loss first, then an empty branch, partial return, a missing runtime dependency and a complete pair. It rejects a connected external port, extra capture endpoint, split firmware readings and disabled runtime link. The bus rescan sentinel remains untouched. Restoring the NVIDIA driver ends the AMD-console observation and gives `hybrid_bindings_observed`. These fixture changes do not run a PCI or firmware write through TUF Control.

The same packaged reader run unprivileged on the masked generation 66 desktop reported `unconfirmed`, `dedicated_mux`, both firmware views 0/0, the expected pair and enabled runtime link. NVIDIA display stayed active and audio suspended with a visible client. No boot or hardware changes. Inspections are not atomic; they cannot prove unchanged peers, service isolation, bridge continuity across a transaction, or a safe recovery path.

### Clear disable flag with no NVIDIA pair

In [Round 4B](m8-rounds.md#round-4b--live-disable-observed-pci-return-failed-safe-recovery-next)
the disable flag went 0 → 1 → 0. The bridge remained present, but the
kernel reported link down and neither function returned. Standalone
`tuf-recover inspect` reported `empty_flag_clear`, `empty_observed` and
`incomplete_pci_pair`. The [supervised SAFE reboot](m8-rounds.md#round-5--reboot-restored-the-nvidia-pair-live-cycle-still-failed)
restored both functions and bindings. It did not make the live cycle a
success. No playback or general recovery guarantee follows.

`inspect` now adds `dgpu_recovery.state = flag_clear_pair_absent` only for
`AmdConsole::EmptyFlagClear`. This snapshot can also occur **before** disable.
It does not establish which action ran, PCIe link state, or electrical power.
Other checkpoints return `dgpu_recovery: null`, not permission to retry.
The advice uses existing observations, not private records or another probe.
After a failed return, keep the journal and do not repeat enable or rescan.
Verify a known SAFE boot path and obtain separate authorization before a
supervised restart. The original temporary boot entries are no longer installed.

After durable firmware intent, an error from `PairTrial::execute` now returns
`recovery_incomplete` with the error and one fresh inspection, still exit 1.
It cannot write `firmware.observed`. Admission failures remain rejections.
`nix/test-pair.nix` withholds both synthetic functions after one scoped scan,
checks refusal of replay and models the pair and drivers returning only after
a guest reboot. The intent hashes and missing receipt must survive.
`nix/test-recovery.nix` checks the advisory against partial, conflicting,
disabled and returned states. No physical operation or new automatic recovery.

### One six-stage session boundary

**Planning only. No live authorization.** Add one iGPU-only boot to the
original five-console route, not another trip. Check in at every stage.
Require a verified private backup, normal fallback, separately bootable AMD
recovery and an independently reviewed recovery procedure before arming.
Never assume BIOS Dedicated reverses a persisted firmware disable.

1. **Dedicated:** check AC, normal drivers, both original NVIDIA routes, masks,
   PCI and audio baselines. Disconnect the monitor only after the baseline.
2. **Hybrid:** select Hybrid in BIOS. Verify the AMD panel, both NVIDIA drivers,
   enable flag, HDA peers and power policies. Retain the stage 5 comparison.
3. **Isolated AMD display:** confirm the panel and isolation. Test the PCI-only
   return, review it, then separately authorize the live firmware disable and
   enable cycle. Review both returned devices **before** considering a third
   removal to hold Eco. The third leg requires its own consent. It must show
   the flag set, empty verified branch and working AMD panel before reboot.
4. **Integrated persistence:** boot the isolated AMD image once more, still
   in BIOS Hybrid. Inspect before any change. Require a different boot ID,
   both disable readings set, neither NVIDIA function present, the expected
   empty bus, AC and the working internal AMD panel. A firmware reset at boot
   is a negative result: do not reapply. After review, separately authorize
   enable-only recovery if needed. Require both flags clear on the Hybrid MUX
   before the normal Hybrid boot. An empty bus here is not a restored pair.
5. **Normal Hybrid:** compare both functions, bindings, HDA, link, power,
   displays and neighbors against stage 2. On disagreement remain in Hybrid
   for recovery; do not proceed to Dedicated or the desktop.
6. **Dedicated:** restore via BIOS, reconnect the original monitor port,
   compare to stage 1 and return to the six-mask desktop. Verify cleanup.

This is one more planned reboot, not a guarantee against additional recovery
boots. If the verified bridge disappears, independent enable-only recovery
will refuse. Stop in Hybrid; never substitute a global scan, driver reset,
forced MUX change or another disable. A console test does not verify desktop
hot switching, actual power gating, playback or controller-driven MUX changes.

Linux 7.3.5 [`asus-wmi.c::dgpu_disable_store`](https://github.com/gregkh/linux/blob/v7.3.5/drivers/platform/x86/asus-wmi.c#L844-L893) notes that saving a setting on some systems can require a second store after rediscovery. That is not evidence that this model needs one or permission to replay a write. Both WMI and [`asus-armoury.c`](https://github.com/gregkh/linux/blob/v7.3.5/drivers/platform/x86/asus-armoury.c#L463-L539) interlock disable and Dedicated selection. A separate post-boot observation is essential.

No LACT tuning, benchmarks or competing stock switching service. Never use
a global or bridge-device scan as fallback. Six console stages mean seven
planned restarts including entry from and return to the desktop, excluding
any extra firmware or recovery restarts.

### G-Helper comparison: live Eco versus MUX reboot

The operator reports working Standard → Eco without reboot on this FA507UI
under Windows. G-Helper `ddece35f5cb3b19b46ad88db1e06d3db036f511f`
(GPL-3.0 reference only, no code copied), `app/Gpu/GPUModeControl.cs`
`SetGPUMode` and `app/AsusACPI.cs` `SetGPUEco` distinguish Standard ↔ Eco
(ROG Eco endpoint `0x00090020`, MUX remains Optimus) from entering or
leaving Ultimate (ROG MUX `0x00090016`, restart). Entering Ultimate first
requests Eco off and checks the bit. Leaving Ultimate does not prove Eco.
`Program.cs` invokes `AutoGPUMode` on power handling and `StandardModeFix`
on session end and suspend; `AppConfig.IsStandardModeFix` does not default
that workaround on for FA507UI. Windows success is not Linux evidence.

TUF does not kill clients, enable automatic reapplication or start services
for parity. Linux `asus-wmi` and Armoury flag readback, PCI inventory and
panel routing replace Windows device checks. The extra reboot tests retention,
not a requirement for the live transition. The supervised console is already
isolated; nothing here relaxes the retained backend's logout or reboot previews.

### Hybrid switch fallback

`core::graphics::Switching::preview` previously showed no blocker for Integrated → Hybrid with no graphical sessions and default logout handling. The forward route does not kill GPU clients, but the failure path can. In supergfxctl 5.2.7 `controller.rs::set_gfx_mode`, a failed staged switch clears the pending fields and can attempt the reverse route. `actions.rs::action_list_for_switch` for Hybrid → Integrated can stop the display manager and NVIDIA power service, invoke `KillNvidia`, unload drivers and remove PCI devices. `lib.rs::kill_nvidia_lsof` can forcibly terminate clients of `/dev/nvidia0` when its prerequisites are present. A logind session count is not a client inventory.

The preview now names this conditional fallback as a blocker, separate from the direct Hybrid → Integrated blocker. It retains the predicted logout or reboot action. The reference `wait_logout` uses a local 30-second threshold rather than `Config.logout_timeout_s`; an error can lead to fallback, not a cancellation receipt. Neither the timeout nor a second request is a safe cancellation mechanism.

Rust regressions cover zero sessions with default, `no_logind` and `always_reboot` behavior, the unchanged same-mode preview and the distinct MUX route. The graphics VM checks both directions in packaged JSON and the fallback blocker in the terminal. No switch, fallback or client termination was executed.

### Cached internal display evidence

Linux 7.3.5 `drivers/gpu/drm/drm_sysfs.c` (GPL-2.0), `drm_sysfs_connector_add`, `status_show`, `enabled_show`: `cardN-<connector>` belongs to the primary DRM device. Reads expose the cached connector status and whether an encoder is attached. `hardware::graphics::panels` enumerates eDP, DP and HDMI-A connector directories below the corresponding PCI function for active `nvidia` or `amdgpu` adapters. It checks matching card numbers, skips symlink entries, bounds discovery, sorts and compares two observations within the existing PCI inventory checks. No EDID, connector detect write, firmware access, PCI configuration read or new NVML operation. Runtime state and routing can still race observation.

`devices[].edp` is null for skipped or unavailable evidence, an empty array for no eDP entry observed in a readable tree, or a list of `{connector,status,enabled}`. Missing or invalid attributes are null; `disabled` is not the same as disconnected. `tuf_protocol::graphics::rows` renders the same distinction for the terminal and GPUI. A cached enabled connector is not proof that the screen is lit, that a specific application rendered on that GPU, or that the MUX completed a transition. External output routing and physical no-wake behavior remain unverified.

### External display evidence after a switch or reboot

The earlier AC session included both eDP-1 and DP-1. The inventory exposed only the internal connector, so the original external route could not be compared. For Q124 the existing DRM scan now reports numbered `cardN-DP-M` and `cardN-HDMI-A-M` entries separately in `devices[].external`, with the same fields and null/empty distinction as `edp`. Both groups are compared between reads. A changing group is unavailable, not a list of disconnected monitors. Sleeping adapters are skipped. No output layout, display preference or hardware setting is changed.

Compare the adapter PCI address, connector type, cached status and encoder with an independent compositor observation before and after recovery. Card indices can change across boot. Niri 26.04 `src/backend/tty.rs` (`format_connector_name`, `DrmScanEvent::Changed`) uses interface name and ID; a dock may report connected before modes are available. A matching name alone does not identify the same monitor or prove successful display restoration. No EDID, monitor serial or mode list is collected by this scan.

The hardware fixture separates NVIDIA DP and HDMI from AMD eDP, including disabled, malformed, foreign-card, symlink and suspended cases. In `nix/test-graphics.nix`, the packaged CLI observes DP connect and disconnect while an external transition is pending. A guest reboot discards a pending dedicated target. The next synthetic Hybrid snapshot has a sleeping NVIDIA adapter and DP-1 on Radeon. The test checks no stale target, no backend activation by status, no mode request and no NVML connection after reboot. This is not a physical MUX switch, a verified return to a prior mode or a measurement of power impact.

### Dedicated display readback — 2026-12-20

**Approved read-only check, 19:21:05–06 WIB.** FA507UI, conventional AC, Balanced. The current system matched generation 66 (`ny5frpnz4nklq7ngapzxrnq7nlmlkb2g`); the booted system was still `m6lk5xqwq12vsvr9jslihyqp59qx71pi`. The legacy listener was active, with `jjhifm2cpg71r9bpy4awn558icj0dwfm` in its template. Stock `nvidia-powerd` was **already running**. Do not assume the earlier inactive baseline or use it as a reason to stop the service.

The packaged `5934113` application (`2k2116rmwarpql6rxlldka5hhargwggq`) ran as the normal user in an isolated Observe process, not the deployed socket. Bubblewrap used a private runtime directory, no GPU device nodes, read-only PCI and model information, and the existing system bus. Three `tufctl gpu status --json` responses matched independent `/sys/class/drm` reads of all **12** eDP, DP and HDMI-A entries before and after. The direct comparison used each primary card's `device` link, connector `status` and `enabled`. Niri supplied the active output names and modes separately:

| Adapter | Cached connected and encoder enabled | Niri mode | Disconnected and disabled |
|---|---|---|---|
| NVIDIA `0000:01:00.0` (`10de:2860`) | `card1-eDP-1`, `card1-DP-1` | eDP-1 2560×1440 at 165.003 Hz; DP-1 2560×1440 at 179.999 Hz | HDMI-A-1 |
| AMD `0000:66:00.0` (`1002:1900`) | None | No corresponding enabled output | eDP-2 and DP-2 through DP-9 |

Independent non-activating D-Bus calls matched supergfxd 5.2.7: dedicated `AsusMuxDgpu` reported, configured and solely advertised, hotplug `None`, no pending target or required action. Both other previews reported `Reboot` and three blockers: unadvertised target, one open graphical session and power service not confirmed idle. No Dynamic Boost allocation or manual cap was inferred. NVML and writes were disabled.

Before and after, the deployment, tracked service states and active invocation identities, supergfxd replies, Niri modes, logical layout and VRR, DRM records and both active GPU runtime states matched. The observer exited. No activation, service control, NVIDIA probe, mode or layout change, tuning, reboot or workload. No restore required. This checks the current dedicated-mode inventory only, not pixels, a switch or return, Hybrid/Integrated routing, or the power impact of inspecting a sleeping GPU.

### Six-mask boot graphics baseline — 2026-12-21

At 11:43 WIB the running, booted and default systems matched generation 66, still using the legacy listener. All six intended units, including `tuf-restore.service`, were masked by the early generator and inactive. Stock powerd was enabled/inactive. Conventional AC, Balanced, one graphical session. The packaged `ef8a2ba` application ran as the desktop user in an isolated Observe process using the [same read-only method](#dedicated-display-readback--2026-12-20), not the deployed legacy socket.

Three status responses agreed with independent cached DRM status and encoder reads for all 12 connectors. Niri reported eDP-1 at 165.003 Hz and DP-1 at 179.999 Hz, both 2560×1440 with VRR off. Both enabled connectors belonged to NVIDIA `0000:01:00.0` (`10de:2860`); none belonged to AMD `0000:66:00.0` (`1002:1900`). Both adapters were active before, during and after inspection. Independent non-activating supergfxd 5.2.7 queries agreed on dedicated mode, no pending target or action, and only dedicated advertised. The Hybrid and Integrated previews retained the unadvertised-target and open-session blockers, plus the new startup note and blocker respectively.

The first and last saved samples compared `same` for all five categories, with restoration unverified. Deployment, tracked service identities, masks, backend replies, layout and display modes were unchanged. No service activation, NVML probe, switch, logout or tuning. This baseline does not establish a safe Hybrid return path, actual panel pixels or sleep impact. Do not infer switch authorization from the six masks.

### Offline graphics comparison

A controller restart discards `last_transition`. Comparing a post-reboot snapshot with a saved observation should not require replaying a pending request or granting the controller access to arbitrary files. `tufctl gpu compare BEFORE AFTER` and `tuf-control --gpu-compare BEFORE AFTER` read two regular JSON files locally. `protocol::snapshot` reuses the V/F import limits (256 KiB each, no final symlink, metadata consistency and duplicate-key rejection). The original status files can contain private profile or service names. Protect them; the comparison exports only selected observations, never the entire input.

`core::graphics::compare` evaluates five separate questions. Each answer is `same`, `different` or `incomplete`:

- **Mode:** compare the current `Mode` and `Config` result only if they agree, the mode is advertised and neither `PendingMode` nor `PendingUserAction` indicates work. See supergfxctl 5.2.7 `src/zbus_iface.rs` and `controller.rs`. No inference from the last target or from two absent backends.
- **PCI adapters:** compare address to vendor/device ID, independent of enumeration order. This is not a hardware serial number. A missing inventory or different set of adapters prevents a complete connector comparison.
- **Runtime power:** `before.runtime` and `after.runtime` show the saved PCI runtime status by address. Only matching, nonempty PCI inventories with an `active` or `suspended` reading for every adapter can yield `same` or `different`. Transitional, unsupported, error and missing states yield `incomplete`. An absent adapter is not a sleeping adapter. The readings do not establish physical power draw or sleep duration.
- **Connectors:** compare the same PCI function and DRM port name, ignoring only the `cardN-` prefix. Linux `drm_sysfs_connector_add` derives that prefix from the primary index. Moving DP-1 to a different PCI function is not simple renumbering. Null, unknown, sleeping or contradictory evidence cannot establish equality. A missing port is not an observed disconnection.
- **Services:** compare supergfxd, stock powerd, LACT and ASUS unit states, not invocation identity, enablement or GPU allocation. Missing, transitional or failed states, pending jobs or an observed trial unit prevent a complete comparison.

The CLI JSON marks `offline: true`, `writable: false`, `restoration_verified: false` even for identical files. Input files are unauthenticated. This is a review aid, not a rollback command or receipt. It cannot verify capture order, physical output, sleep power, Niri layout, configuration persistence or exclusive ownership.

Verification: the pre-change packaged CLI failed the comparison command in `nix/test-graphics.nix`. After the change, the guest saved a dedicated snapshot, rebooted, observed Hybrid with suspended NVIDIA and DP-1 on AMD, then stopped its controller. The operator CLI reported a different mode, incomplete route evidence and a newly observed AMD connector in JSON and terminal output, and rejected `--apply`. `nix/test-curve.nix` opened and closed the comparison window under a normal user on Xvfb. Synthetic cases cover card renumbering, adapter replacement, a moved port, changed power service, ambiguous input and unresolved mode. Separate packaged checks rejected empty, oversized, duplicate-key, invalid, writable, symlink and FIFO inputs. This was not a physical trial.

### Runtime power across a reboot

The original offline comparison used `devices[].runtime` only to decide whether connector evidence was available. It could not distinguish an active → suspended NVIDIA adapter from unavailable DRM observations in the summary. For Q71–72, both clients now use `protocol::graphics::compare::lines` to show each adapter's saved runtime readings, including an unchanged suspended state. An unmatched address or replacement is labelled separately, not shown as a power transition of the original GPU.

`hardware::graphics::scan` reads Linux `power/runtime_status` during the original inventory. Unlike supergfxctl 5.2.7 `src/pci_device.rs::get_runtime_status`, which can return `Off` on a read error, the importer maps missing or unrecognized values to `unknown` and never echoes untrusted runtime strings. The comparison performs no new hardware, controller or backend reads. It does not change the independent connector, mode or restoration checks.

The original comparison returned no runtime result in the synthetic active → suspended and unknown → unknown cases. The packaged graphics guest now checks `active → suspended` on NVIDIA and `active` on Radeon across the dedicated → Hybrid guest reboot. PCI identities stayed the same, runtime differed and connector evidence was incomplete. The controller was stopped during comparison and the helper accepted zero connections after reboot. The packaged CLI passed 288 synthetic runtime pairs and missing-state, absent-adapter, replacement and empty-inventory checks. This does not verify physical switching or power impact.

### Offline transition checks

`nix/test-graphics.nix` now simulates a pending Integrated logout clearing back to Hybrid, an AsusMuxDgpu request with a reboot action, an action without a pending mode, configured/reported mismatch, the target being reported, supergfxd owner replacement, incompatible version and an invalid enum. The packaged controller and CLI returned the expected distinctions. A synthetic NVIDIA eDP connector appeared only with the adapter active. Pending and inconsistent states blocked explicit probes, and the helper accepted zero connections until the intentional eligible probe. No `SetMode` call. The graphics VM finished in 13.71 s. Rust fixtures also cover missing attributes, disabled encoders, malformed or foreign connector names and symlink entries. No physical transition, cancellation, reboot, panel observation or stress workload was performed in this round.

## LACT NVIDIA curve inspection

**Opt-in and read-only.** `services.tuf-control.lactCurve` defaults off and is effective only in Managed mode without `nativeCooling` or Dynamic Boost trials. It does not install, start, unmask, restart or reconfigure LACT. A deployment excluding LACT cannot provide this feature. Do not enable the service merely for inspection: its startup, rediscovery and resume paths can reapply tuning. LACT remains the only tuning backend. No clock, voltage, profile, fan, limit or configuration writes, hook execution or automatic resets were added.

`gpu status` and GPUI **Read status** still request at most profile metadata from the already-active LACT service. `can_read_curve` signals preliminary eligibility, not confirmed driver or version support. Only `tufctl gpu curve --json` or **Graphics → Read LACT V/F · may affect power** requests a curve. The GPUI action requires a fresh Managed snapshot and a recent eligible graphics response. The daemon always checks again, including for CLI calls. The request takes no GPU ID, profile, arguments or target settings. No fallback to legacy or a user socket. The graphics observation lock excludes other TUF graphics queries while sampling.

### Reference and data boundaries

Reviewed LACT 0.10.1 `30dc182` (MIT): `lact-schema/src/{request.rs,response.rs,lib.rs,config.rs}`, `lact-daemon/src/{server.rs,system.rs,server/handler.rs,server/gpu_controller.rs,server/gpu_controller/nvidia.rs}` and `lact-gui/src/app/pages/oc_page/vf_curve.rs`. Independent implementation; no upstream source or NVAPI bindings incorporated. See decisions Q11, Q68–71.

- `hardware::graphics::lact_identity` reconstructs `CommonControllerInfo::build_id` using PCI vendor/device, subsystem vendor/device and BDF for the sole eligible active RTX 4070 Laptop GPU. No GPU index, model-name match or `list_devices` scan of possibly sleeping adapters. Reject missing subsystem identity, unsupported platform, non-NVIDIA driver, ambiguous devices, suspended state, pending switch or unstable supergfxd. Check the active adapter and inode around the reads. A runtime suspend race is still possible; LACT uses driver APIs and may affect power.
- `controller::lact` verifies the restricted root-owned system socket and root peer against the service MainPID. After the initial metadata observation, use one connection for `system_info` (requires 0.10.1), `get_gpu_config`, `list_profiles` without watcher state, `device_clocks_info`, and repeated configuration and metadata checks. Use the existing bounded newline transport. Reject changes in returned GPU configuration, profile summary, peer PID, adapter identity or switching state. These are separate reads, not a transactional snapshot. Unobserved changes between reads are possible. Only curve fields, P0 offset bounds, preservation categories and sanitized profile metadata are exported, never arbitrary configuration, process rules, hook commands or raw backend responses.
- LACT `get_clocks_info` can substitute remembered offsets for zero-valued per-P-state results, and locked clocks are cached. **Neither is used to synthesize the curve.** `get_vf_curve` and `build_vf_curve` read the NVAPI info, status and control tables, retaining only editable voltage-based points. The reported base tuple changes with operating conditions and may be derived when absent. A missing or empty curve is unavailable, never stock. `get_gpu_config` describes the current profile configuration, which may be absent or include tuning even when the selected profile is null. Settings may be sparse; a missing offset is not zero.
- `core::vf::compare` joins by point index, not position, voltage or nearest frequency. Require strictly increasing reported indices and positive current frequencies and voltages. Preserve reported and base mV/MHz and explicit reported offsets. Compare the configured voltage, when present, to the reported **current** point voltage, and compare the configured offset to `freq_offset`, not `freq − base_freq`. `matches` means only those LACT fields agree. `offset_only` means no voltage anchor was provided. A voltage mismatch takes priority over offset mismatch. `missing_point` and `no_setting` preserve one-sided entries. No interpolation, independent voltage verification, stock claim or rollback guarantee.
- `tuf_protocol::graphics::curve_rows` provides a shared point table. The GPUI scatter plot displays reported and base coordinates without drawing synthetic connections across gaps. `vf_curve.points` in JSON retains both sides and the comparison. The ordinary dashboard does not fetch the curve. No automatic history, live edit or apply path.

### Offline curve checks

`nix/test-graphics.nix` exercises the packaged CLI and controller with an already-running fake LACT socket, synthetic PCI and DMI, and supergfxd fixtures. It rejects arbitrary requests, checks the exact derived subsystem/BDF key, and returns synthetic `nvidia_gpu_vf_curve` configuration and `device_clocks_info` responses. The resulting rows included one matched offset (60 MHz despite a 70 MHz reported frequency delta), a configured index absent from the reported table, and a reported index without a setting. No private hook, rule, arbitrary setting, LACT write, or TUF NVML sample was observed. Missing subsystem identity, suspended GPU, a pending transition, wrong LACT version, changing selected profile, changed configuration, empty readback, mid-read switch and mid-read suspend were rejected. Insecure socket metadata remains unavailable.

An early fixture assertion incorrectly expected no prior transition after injecting a pending switch. The corrected fixture verifies an empty history **before** the injected switch and `cleared_without_target` afterward; the packaged graphics VM passed in 15.24 s. The synthetic backend is not proof of a working NVAPI path, profile stability, physical no-wake behavior or interactive chart rendering. No real LACT service was started or contacted. Do not retire LACT or grant apply/rollback capability based on these results.

## Offline LACT YAML import

LACT 0.10.1 (`30dc182`, MIT) `lact-daemon/src/config.rs::Config::gpus` selects `profiles[current_profile].gpus` or the default `gpus`. `lact-schema/src/config.rs::NvidiaCurvePoint` holds an offset in MHz and optional voltage in mV. `tuf_protocol::curve::lact` requires the saved FA507UI `10DE:2860-1043:35A8-0000:01:00.0` entry and a TUF capture with `active_nvidia` at that address. This checks file consistency, not live identity: the redacted capture does not expose the subsystem key. Unlike LACT, require every imported voltage to match a reported point. Reject unknown indices, aliases, duplicate or noncanonical keys, multiple documents, invalid arithmetic and missing selected profiles without partial edits. Only bounded regular files (≤256 KiB each), no symlinks or includes. Errors do not echo YAML. Neither client contacts the controller for import.

`Draft::import_offsets` preserves the original configured settings and evidence; YAML changes become relative edits. CTRL+Z returns to reported values. The review describes the original capture and proposed edits, not omitted YAML settings. The synthetic profile test maps +45 MHz reported to −635 MHz requested via −680 MHz delta. The packaged graphics guest checks identical CLI and GPUI exports for a +60 to +50 MHz edit. No original personal configuration, independent V/F readback or hardware application is claimed.

## Importing configured V/F offsets

LACT 0.10.1 `lact-daemon/src/config.rs::Config::gpus` selects the active profile or default. `lact-daemon/src/server/gpu_controller/nvidia.rs::build_curve_control` indexes the curve by point and treats a supplied voltage as immutable. We reuse TUF's already redacted `gpu curve` JSON, not the original configuration file. The curve capture holds both configured and reported settings. `Draft::edit(Edit::Configured)` uses the configured offset minus the **reported offset**, not frequency minus base. The original evidence and unconfigured edits survive. Unlike LACT, a missing voltage anchor is a refusal here. The editor neither clamps nor writes. Missing limits and out-of-range proposals remain review findings, not approvals.

The synthetic tests cover non-contiguous indices, positive and negative offsets, mismatch, absent readback, arithmetic failure, undo and redo. `nix/test-graphics.nix` and `nix/test-curve.nix` compare CLI and GPUI edits and check no controller query is made. A real V/F capture, independent readback and rollback evidence remain outstanding; this does not recreate memory tuning.

## Offline V/F draft editor

**Edit offline copy** copies the visible sample into a separate GPUI window. Later status changes, refreshes, disconnection or closure of the main panel do not rebase that copy. Alternatively `tuf-control --vf-draft FILE` opens just the editor instead of constructing `Panel`, requesting status or polling. GPUI still needs a graphics renderer. `tufctl gpu draft FILE` is local file processing, with no controller fallback. Neither editing path starts LACT, obtains a tuning lease, applies anything, or creates a policy preset. Only the explicit clipboard action and CLI standard output export JSON. No automatic saves, imports at startup or recovery writes. Save clipboard output before quitting; normal close warns on unsaved changes but cannot protect against forced termination.

### Semantics and validation

Reviewed LACT 0.10.1 `lact-gui/src/app/pages/oc_page/vf_curve.rs` (`FlattenSelection`, `FlattenCurve`, `ResetCurve`, `set_point_freq`, `get_configured_curve`) against decisions Q69 and Q224. No upstream code copied. LACT can edit and submit voltage-anchored offsets. In contrast, this editor previews changes relative to **reported** points, not a fabricated stock curve or an interpolated configuration. The table keeps the sparse configuration separate. Anchors and selections are **indices** rather than voltage intervals: repeated voltages do not change which indices are edited. Config-only rows remain visible but cannot be selected as endpoints or synthesized as editable points. A range shift moves every reported point in the inclusive range. Flatten uses the anchor's current draft frequency. Restore undoes local changes in the selection back to the original reported snapshot, not LACT's zero-offset reset.

`tuf_core::vf::draft::Draft` stores signed deltas separately from the immutable snapshot. For each point, preview frequency = reported frequency + delta and preview offset = reported offset + delta. LACT's `set_point_freq` recomputes an offset against base frequency. Those formulas can disagree when the initial offset is not the frequency minus base; preserving the discrepancy makes a zero edit lossless and avoids manufacturing hardware settings. No conversion to a LACT payload. Invalid endpoints, missing anchors, nonpositive frequency or arithmetic overflow reject the whole edit. A descending frequency step is flagged, not silently smoothed. These are structural and arithmetic checks only. No driver limits, voltage suitability, thermal behavior, safety, stability or performance are inferred. Undo/redo retains up to 64 edits in memory; a successful new edit replaces redo history. Selection and no-op edits do not consume history.

`tuf_protocol::curve` accepts a bounded regular file (up to 256 KiB) containing `gpu curve --json` output or a v1/v2 draft. `tuf-vf-draft-v1` exports only the version tag, `writable: false`, comparison rows and sorted nonzero changes `{index,delta_mhz}`. `tuf-vf-draft-v2` adds the redacted review evidence below. No profile names, adapter identity, rules or commands. Input rows are recomputed and checked; changes require distinct increasing reported indices and valid preview arithmetic. Parsing does not authenticate provenance. These files are **not** restoration snapshots. The daemon separately decodes the LACT field names and rejects offline points as driver replies. No draft request exists in the daemon protocol.

### Offline verification

- `nix/test-graphics.nix` exercises the packaged CLI with a synthetic LACT response. It creates a draft from reported indices 7 and 12 with configured-only index 9, checks shift, flatten, restore and rejected arguments. `nix/test-curve.nix` runs the packaged editor as an unprivileged VM operator on Xvfb with Mesa lavapipe. Shift+Right skips the missing point. Shift+Up removes the two −15 MHz deltas. Copied JSON, undo, redo, first close warning, Escape cancellation and confirmed discard are checked. No TUF NVML helper connection. This is a simulated backend, not a real controller deployment.
- Additional isolated normal-user GPUI test: private Xvfb 1280×900, software Vulkan, no host X socket, GPU device, controller, network or user configuration. The [synthetic example](../examples/synthetic-vf.json) contains 32 reported points and one unmatched configured point. Click #4 and Shift-click #12, shift +15 MHz then flatten to #4. All five draft frequencies were 1563 MHz. Copied deltas `[15, −18, −49, −80, −109]` agreed with the CLI. Select-all restore cleared the changes; CLI serialization after restore matched the original normalized draft byte for byte. Values are illustrative, not recommended settings.
- A virtual close test exposed a pre-existing application panic: `on_window_closed` called `App::quit` while GPUI 0.2.2's X11 `ClientMessage` handler held a mutable client borrow. Both Linux backends stop the loop in `drop_window` after the last window. Removed the redundant callback. Repeated the close, Escape, close, discard sequence with a normal exit on X11. Physical Wayland, real LACT and actual panel-to-editor interaction are unverified.
- Separate native Wayland smoke check: the packaged editor opened the example as `tuf-control` under headless Sway with XWayland disabled, software Vulkan and a virtual keyboard. An initial synthetic sequence selected only #0; after an initial Escape and modifier delay, Shift+Right and Shift+Up followed by Ctrl+C produced +15 MHz at #0 and #2. The first compositor close left the process running; the second exited normally. This does not establish physical keyboard timing or Niri behavior.

### Cancelling an editor close

With unsaved edits, the first normal window close warns before discarding. Previously Escape dismissed that warning **and** collapsed the selected range. The next shift then changed only the cursor point. `Editor::key` now cancels the pending close without touching the selection. A subsequent Escape with no warning collapses the selection as usual. Ctrl+↑/↓ in review also cancels a pending discard, so the next close must warn again.

The packaged graphics VM reproduced the selection loss in the old editor. The extended `nix/test-curve.nix` checks clipboard deltas after cancelling: Up shifts both reported points #7 and #12 by 1 MHz, skipping configured-only #9. After a second Escape, Up changes only #12. The test also requests close, navigates review with Ctrl+↓ and confirms the editor survives the next close before an explicit second close discards the edits. This is an Xvfb/software-rendering check, not a physical Wayland test. Clipboard export does not save to disk or protect against forced termination.

### Draft file identity and size

`curve::load` checks for a nonempty regular file of at most 262,144 bytes before opening. The old `File::open` could follow a substituted final symlink, wait for a writer on a substituted FIFO, or read a different regular file. `read_draft` now opens read-only with `NOFOLLOW` and `NONBLOCK`, checks the descriptor against the initial device, inode, length and change/modification times, then requires the expected byte count and unchanged descriptor metadata after the bounded read. This detects observed changes; it does not lock the file, authenticate its contents or guarantee an atomic snapshot.

The protocol regression swaps in a different valid draft of the same length, then a symlink to the original file. The graphics VM checks both CLI commands and GPUI against a symlink, a FIFO with no writer and a 262,145-byte input. The CLI accepts a valid draft padded to exactly 262,144 bytes. These cases run as an unprivileged operator before the valid editor test.

## Offline LACT review

Use **Review** (V) in the draft window or `tufctl gpu review FILE [--json]`. The file may be a prior curve inspection or exported draft. Review does not connect to a controller, refresh telemetry, mutate the draft or generate a write payload. The exit status indicates whether a report was produced, **not** whether the curve is safe. Even a report with no point warnings has `writable`, `exclusive_owner_verified` and `rollback_verified` false. The sample is a historical observation, not proof of the current driver, GPU identity, configuration or limits.

### Imported snapshot evidence

A `gpu curve --json` snapshot and an exported draft previously had different evidence checks. The old packaged CLI accepted positional arrays for the evidence and P0 bounds, discarded repeated exposure categories and filled in an omitted `graphics_p0` with null. These malformed inputs could be converted to apparently valid v2 drafts.

`curve::decode` now requires supplied snapshot evidence to round-trip through the same `Evidence` representation as a draft. The P0 range is a named object or explicit null; exposure categories are unique and in export order. A legacy snapshot with no evidence block still exports as v1. Null limits in a complete block stay unknown in v2. Only rows and evidence are retained, not the surrounding controller response. This checks structure and consistency, not authenticity or freshness.

The graphics VM tested all four malformed shapes against `gpu draft`, `gpu review` and `--vf-draft` using an unprivileged operator. A separate packaged exercise checked 12 rejections with unchanged input and two valid CLI imports with unchanged evidence. No hardware or live LACT was involved.

### What the backend actually checks

Reviewed LACT 0.10.1 `30dc182` (MIT) `lact-daemon/src/server/gpu_controller/nvidia.rs` (`get_clocks_info`, `apply_vf_curve`, `build_curve_control`, `build_vf_curve`, `point_count_from_mask`), `lact-schema/src/{config,lib}.rs` and the upstream GUI's NVIDIA P0 selection. Independent Rust logic; no driver calls or LACT source incorporated.

- `controller::lact::{p0,evidence}` reads `table.value.gpu_offsets["0"].{min,max}` from the **existing explicit** clocks reply. This is the graphics P0 offset range, not memory, an absolute clock range, power or a per-point safe envelope. Do not substitute cached `current`, another P-state or a static fallback. Missing, malformed, reversed or kHz-unrepresentable bounds become null. `graphics_p0_known` refers only to the file. Legacy v1 files still round-trip without manufacturing evidence.
- For positive base frequency `B` MHz and graphics offset range `[L,H]`, the reference tests `min(L,−B) ≤ offset ≤ H` and then uses `max(offset,1−B)`. `tuf_core::vf::review` reports `outside_p0` independently of `outside_lact_range` and flags `would_clamp` instead of silently changing the preview. With `B=270`, `L=−100`, `H=1000`, −270 is below P0 but passes the backend range check and would become −269. −271 and +1500 are outside the backend range. These match the behavior of LACT's `clamps_an_offset_that_would_reduce_the_frequency_to_zero` and `rejects_an_offset_outside_of_the_range`. A missing/zero base or missing range cannot predict that clamp. The actual backend samples again during apply, so even an exact match to this model is not a promise of acceptance.
- The offline editor allows all 256 u8 indices. The LACT tables allow at most 255 entries: index 255 is flagged even when the file supplies a point. A configured anchor must match **current** mV, not base mV. Absent anchor, missing point, offset drift, a nonzero offset without a configuration entry and discrepancies between reported offset and frequency minus base are distinct findings. The range check uses the proposed **absolute offset**, not the edit delta. Baseline findings remain visible even if an edit would mask the problem. The review preserves untouched configured offsets (including missing or unset entries) rather than materializing the entire readback as settings. This simulates a sparse change, not the effects of a driver reset.

### Configured points without readback

A row present only in the LACT configuration used to show just `missing_point`. `tuf_core::vf::review::baseline` now also reports an unspecified configured voltage (`missing_anchor`), an offset outside the captured graphics range (`outside_p0`) and signed kHz conversion overflow when applicable. These checks use the configured value and optional P0 evidence alone. They do not require a reported point. LACT `build_curve_control` checks point availability before applying its base-dependent limits. Without readback the review does not predict acceptance, clamping, a voltage mismatch or an offset mismatch.

The synthetic graphics VM preserves configured-only #9 at −50 MHz with a −10 to +65 MHz P0 range. It has no reported offset or voltage anchor. The row shows all three applicable warnings (`missing_point`, `missing_anchor`, `outside_p0`), no edit and no proposal warnings. No point is created. A separate packaged CLI exercise used 44 combinations of anchors, limit availability and signed offsets, including both kHz overflow boundaries. All cases preserved the input and original offset.

### Voltage anchors in review

The shared terminal and GPUI review previously displayed only the reported voltage, even when the configured anchor differed or was the only voltage available. `tuf_protocol::curve::review::lines` now pairs each offset with its own voltage. For example, `Reported +60 MHz @ 680 mV · Config +50 MHz @ 675 mV · Draft +45 MHz` distinguishes an edited offset from both inputs. `Config unset` means no configured point; `@ unspecified voltage` means a setting exists without an anchor. `Reported unavailable` does not erase a configured anchor. The review never substitutes base voltage or proposes a voltage edit.

A packaged pseudo-terminal check exercised different anchors, an unset point and a configured-only anchor, then checked the input bytes and re-exported draft. A protocol regression also covers explicit zero with no anchor. JSON formats and edit arithmetic are unchanged.

### Why applying and reverting remain blocked

- In LACT `lact-schema/src/config.rs::apply_clocks_command` the generic V/F controls change a different map from `nvidia_gpu_vf_curve`. `handler.rs::set_gpu_config` replaces the entire GPU configuration. `edit_gpu_config` invokes `apply_config` even for smaller edits. The NVIDIA path can reset an omitted power cap to default, set PowerMizer, reset clocks and reapply offsets, locks and an NVIDIA curve, change voltage boost, reset or set fans and thermal targets. Several failures are logged rather than returned. `reset_clocks` also depends on process-local knowledge of earlier writes. Preserving a JSON field is not equivalent to preserving hardware.
- `vf_curve.evidence.exposures` is a fixed set of categories for other configuration fields, absent GPU configuration, automatic profiles, defined hooks and potentially competing services. Unrecognized configuration keys collapse to `other_settings`. The before/after service map must agree for the curve read. This is not a writer lock; unloaded or idle units can start later, other clients can connect directly, and LACT can reapply configuration at startup, resume or GPU rediscovery. No hook text, other tuning values, user settings or service instance IDs enter v2 evidence. Empty categories do not establish exclusivity.
- `handler.rs::{edit_gpu_config,wait_config_confirm,confirm_pending_config}` uses a shared confirmation sender without an owning-client token, trial ID or GPU ID. The timer is armed after applying. `get_gpu_config` can already expose the pending object. Applying with no previous entry starts from a default configuration, and rollback can insert a default entry rather than restoring absence. Timeout/revert can update the in-memory profile before attempting hardware restoration. Sending a confirmation is not evidence of persistence or hardware recovery. No unscoped confirmation, cancellation or timed write was added.
- Before enabling any application: establish an exclusive writer and scoped confirmation mechanism, bind exact adapter, profile and service identity to a fresh baseline, prove restoration of both configuration (including absence) and all affected hardware independently, and test interruption, owner replacement, sleep, power transitions and partial failures with a separate recovery route. The review is not an authorization mechanism, a backup or a substitute for these checks.

### Review verification

- Core tests cover reference boundaries, the 1 MHz clamp, missing base, kHz overflow, changed voltage, unsupported index, sparse preservation and independent baseline findings. A separate packaged CLI exercise compared 2,040 synthetic point results across eight ranges to the documented inequalities, with byte-identical input files afterward. It also checked v1/v2 round trips, rejection of seven invalid evidence variants and three action flags, and terminal output. These are model comparisons, not execution of LACT's driver backend.
- `nix/test-graphics.nix` ran the packaged controller and CLI against a synthetic LACT socket. Missing graphics P0 remained unknown even with P1 available. Only the P0 bounds and fixed categories survived export. A −15 MHz shift yielded +45 MHz at #7 with a base discrepancy, retained configured-only #9 at −50 MHz, and flagged #12 at −15 MHz against the synthetic −10 MHz P0 lower bound. `nix/test-curve.nix` entered review mode and checked edit, undo, redo, clipboard evidence and normal closure. Neither offline command nor editor requested a new clocks sample. Graphics VM completed in 23.57 s.
- Private Xvfb and native headless Wayland sessions exercised the review with software Vulkan and synthetic −30..70 MHz bounds. The X11 packaged and development captures matched. The isolated Wayland clipboard retained the edited points and redacted evidence. No real LACT, driver readback, physical tuning, service activation or hardware rollback was attempted.

## Private LACT recovery audit

The former public read-only LACT path remains available only for `lactCurve`: it never starts LACT, never changes its socket and never reads direct configuration limits beyond the explicit curve request. A separate **disabled-by-default** `privateLactAudit` option now exists for a future approved recovery session. It is intentionally not enabled by ordinary Managed mode.

When explicitly configured, NixOS requires `services.lact.enable`, LACT **0.10.1**, `lactCurve`, `nvmlProbe`, no native cooling and no stock NVIDIA Dynamic Boost service. It moves the explicitly enabled LACT daemon to `/run/tuf-lact/lactd.sock` under a root-owned 0700 runtime directory, with `PrivateNetwork=true` and only `AF_UNIX`/`AF_NETLINK`. The normal `/run/lactd.sock` must be absent. The central controller remains `PrivateNetwork=true`; `tuf-control` group members cannot open the private LACT socket directly. This is a deployment boundary, not proof that LACT itself cannot issue writes.

`gpu audit --json` is central-only, opt-in and read-only. It takes the existing transaction lock before inspection, then pins the LACT peer to root, MainPID, systemd InvocationID, socket device/inode/mode/group and private runtime directory inode. It rejects a public endpoint, symlink, replacement socket, wrong service properties, changed profile metadata, changed PCI identity, changed supergfxd state, changed LACT clock table or changed GPU configuration. It uses one bounded LACT connection and a separate one-shot direct NVML helper. The direct helper rechecks PCI identity and compares two complete settings samples before returning. No LACT set command, confirmation call, reset, profile activation or arbitrary input reaches the daemon. An audit may still affect runtime power because both LACT reads and NVML calls can wake or query the dGPU.

The audit compares LACT’s cached P-state offsets, selected configuration and ranges with direct NVML clock-offset, power-limit, PowerMizer, acoustic-target and fan-policy observations. A zero NVML offset is reported as `zero_ambiguous`; it is never treated as stock. `private_transport`, `writable`, `exclusive_owner_verified` and `rollback_verified` are explicit fields; the latter three remain false. Missing V/F, locked-clock, voltage-boost and full fan readback are listed as unresolved. The audit is evidence for designing recovery, not a recovery receipt or an application path. It does not prove LACT’s profile file is absent, that another privileged writer cannot act later, that a setting will persist or that stopping LACT restores hardware.

The private service intentionally retains LACT’s startup, DRM reload and suspend/resume behavior. It does **not** disable automatic reapplication; ownership is not granted merely because the socket is private. A future write session must still suspend or otherwise bind those paths, snapshot the complete affected configuration and independent hardware state, use an owner-scoped confirmation token, and verify restoration after normal, timeout, process-kill, GPU rediscovery, sleep and service replacement faults. `privateLactAudit` therefore remains an audit-only deployment prerequisite and does not make `gpu audit` a tuning authorization.

### Private audit verification

`nix/test-lact.nix` runs the packaged service and helper with synthetic PCI, supergfxd, LACT and NVML backends. It checks operator `PermissionError`, public socket absence, private directory mode, TCP denial, no helper connection before eligibility, public-symlink refusal, lock contention, profile/hook drift, endpoint replacement, permission change, runtime suspend, adapter replacement, clock-table drift and two-sample NVML setting drift. A successful audit reports memory P0 zero ambiguity, independent power/PState/fan/thermal comparisons, unresolved domains and false ownership/rollback fields. It exits in 11.56 s. The Nix matrix also verified valid private settings and rejected missing LACT, missing NVML, thermal isolation and Dynamic Boost configurations. It did not activate the host service or contact physical LACT.

### Binding an inspection to the observed state

Two compatibility problems were invisible to the original unit tests. LACT 0.10.1 `ProfilesInfo` serializes `watcher_state: null` for `list_profiles(include_state=false)`. NixOS installs the package's `lib/systemd/system/lactd.service` **and** adds its own `lactd.service.d/overrides.conf` via `asDropinIfExists`. The original synthetic package was empty, so its generated unit did not exercise that split. Rejecting all drop-ins would reject the intended deployment.

- `controller::lact::profiles::Metadata` accepts an absent or null watcher state, not a populated process list. It reads both maps in wire order and rejects duplicate names, mismatched hook keys/order and invalid selections. LACT `server/profiles.rs::evaluate_current_profile` selects the first match, and `server/handler.rs::list_profiles` emits rules and hooks in configuration order. A priority-only change can change behavior even when the active name and every rule are identical. Repeated reads compare the ordered entries privately; only names, selection, automatic mode and names with hooks are displayed.
- `nix/central.nix` passes the two expected store paths to the controller only in private mode. `lact::endpoint` requires the loaded fragment and sole drop-in to resolve to those files, no pending unit reload, an active running service and the private sandbox properties. The VM now installs a package-provided fixture unit; an additional runtime override blocks the audit, and removing it restores eligibility. The generated override for the actual Nixpkgs LACT package was also built and inspected offline, not activated. These checks identify the loaded unit definition, not the running process's entire history.
- `controller::graphics` compares systemd invocation IDs for active tracked units around explicit curve and audit reads, not just their state strings. The VM restarts a dummy `nvidia-powerd` inside the final configuration read. Both observations say `active`; the changed invocation invalidates the audit. The replacement stays running, the lease is released and fresh inspection reports the competing service. Invocation IDs stay out of the reply.
- The audit helper matches NVML's subsystem vendor and device halves against the sysfs-derived LACT target, checks the entire NVML PCI record around both samples and rechecks sysfs identity. The controller requires the helper's target to match the one used on the LACT connection. This internal identifier is not returned in audit results. The VM rejects a mismatched subsystem vendor and a changed subsystem device at the same BDF. Ordinary `gpu probe` does not gain an extra subsystem requirement.
- `get_gpu_config` returning null is distinct from an object with `fan_control_enabled: false`. Both may have no configured points. The graphics VM verifies this distinction, rejects materializing a default entry mid-read and catches removal or addition of unrelated fields, including a new null field. The draft reader rejects contradictory `config_present`, `no_gpu_config`, configured rows and setting categories; profile and service warnings remain possible without a GPU entry. No file version change. The live parser requires named point fields, not positional arrays, and rejects index 255; offline drafts can still flag that index for review.

### Service handoff without a restart

Systemd accepts `MAINPID=` notifications (`sd_notify(3)`). A service can stay active under the same invocation while handing its main process to another PID. The original invocation-only comparison missed this in the private VM's synthetic writer during `gpu curve`.

`controller::graphics::services` now compares both `InvocationID` and `MainPID` for active tracked services around explicit curve and audit reads. It requires a nonzero invocation ID and either a running process with PID above 1 or an exited unit with PID 0. Active exited units still count as preservation exposures. Neither identity is exported. Passive status still uses state strings without pinning or NVML access.

The `nix/test-graphics.nix` dummy `nvidia-powerd` uses `systemd-notify --pid` during reload. `nix/test-lact.nix` verifies the same invocation, changed main process and rejection of both reads with the transaction lock released. It also checks that a stable `RemainAfterExit` fixture with no main process is still visible as `asus_services`. These are before/after observations, not an exclusive lease: they cannot rule out an intervening change that reverted, a same-PID exec, other workers or untracked writers.

### Queued graphics service jobs

A writer can still be `inactive` while systemd has a start job waiting on another unit. The private VM reproduced `can_read_curve` and `can_audit` being advertised during that wait. The `ListUnitsByPatterns` tuple includes a numeric job ID (zero when none is queued; `org.freedesktop.systemd1(5)`). `controller::graphics::services` now checks this field for every tracked unit, including inactive units. Status preserves the active-state strings and adds `graphics_service_job_pending` (`true`, `false`, or `null` if the service observation failed), without publishing job IDs or paths.

A known pending job blocks both explicit LACT reads before opening the inspection session. A job still pending at the second service snapshot invalidates the result. The CLI and GPUI explain the unavailable inspection using shared graphics rows. This does not start or cancel jobs, add polling, or turn status into a probe. It cannot detect every transition completed between observations or establish exclusive ownership.

`nix/test-lact.nix` queues the synthetic `nvidia-powerd` behind a waiting oneshot in the VM. It checks status JSON and terminal messages, both refusal paths, no LACT system/clock reads or NVML connections, lock release and renewed eligibility after the VM cancels the job. A separate fault queues the start on LACT’s final configuration read, after sampling. The VM fixture’s ordering dependency keeps the inactive writer loaded, so the service state maps are identical before and after. Both curve and audit requests reject the result with `graphics service state changed during inspection`. The lock is released and a fresh status permits inspection again after cancellation.

### Before the NVML audit sample

Previously the private audit detected a graphics mode change at the end of inspection but still contacted the NVML helper first. The VM reproduced this by changing the synthetic supergfxd pending mode and required action on LACT's first clock read. `tuf-nvml.socket` counted a connection even though the audit ultimately failed.

`Controller::graphics` now supplies the same service and supergfxd owner/state comparison to `Session::curve` immediately before `audit_sample` and retains it at the end of inspection. The VM verifies zero helper connections for both a pending switch and a start queued during the first LACT configuration read, the expected refusal, lock release and fresh eligibility after cleanup. The separate final-read faults still invalidate already sampled data. This is not atomic exclusion, physical no-wake evidence or a change to passive status.

### Before each LACT clock read

An early queued writer already prevented the private helper connection, but the synthetic LACT server still received `device_clocks_info`. LACT 0.10.1's NVIDIA clock query can itself access the driver. `Session::curve` now uses one `read_clocks` path for the initial curve sample and the audit repeat. Each checks profile, endpoint, active adapter, tracked services and supergfxd owner/state before requesting clocks. The separate pre-helper and final checks remain.

In `nix/test-lact.nix`, a writer queued on the first configuration read now prevents both curve and audit clock requests, with zero helper connections. A second fault changes the mode during the profile check after NVML. The audit reaches the helper once but does not request a second clock table. Both cases release the lock and recover eligibility after fixture cleanup. These are synthetic request counts, not proof of physical power behavior or a guarantee against changes between checks.

### Adapter activity after mode checks

The adapter activity check used to precede the systemd and supergfxd queries. The synthetic supergfxd fixture suspended the adapter during its `Version` call while returning unchanged mode information. The controller rejected the result but still sent a clock request. `Session::curve` now completes the service and mode checks before its `lact_identity` check, including before either clock request and private NVML access. This rechecks the active GPU, PCI/subsystem target and sysfs inode after those D-Bus calls.

`nix/test-lact.nix` verifies that both explicit requests fail with the synthetic device suspended, no clock marker, no helper connections and the transaction lock free. Eligibility returns after the fixture restores the active state. This narrows an observation window; it cannot prevent suspension immediately after a check, establish exclusive ownership or verify physical no-wake behavior.

### NVML PCI field consistency

The synthetic driver returned `00000000:02:00.0` but set the numeric domain to 1. The old private audit accepted this stable contradiction. `nvml-wrapper` 0.13.0 `Device::pci_info` returns `PciInfo` with numeric domain, bus and device (slot) fields distinct from `bus_id`, combined device/vendor ID and subsystem ID. `hardware::graphics::nvidia::matches_pci` now checks all three numeric fields against the sysfs slot as well as matching the text address including function, allowing case differences and the zero-extended domain. The probe now compares complete NVML PCI records before and after telemetry, as the audit already did. Only the private audit also binds the subsystem to the LACT target.

`nix/test-lact.nix` changes domain, bus and slot independently, keeping the text address and device ID fixed. Both `gpu probe` and `gpu audit` reject all three. Changing just the subsystem on the second PCI query also invalidates a probe. Both paths work again on consistent synthetic data. The Dynamic Boost and render VMs exercised the same helper. These changes do not add NVML calls, change telemetry thresholds, authenticate a physical board or establish tuning safety.

### LACT reply and profile object checks

LACT 0.10.1 `lact-schema/src/response.rs::Response` serializes an object with `status` and `data`. `ProfilesInfo` in `lact-schema/src/lib.rs` uses named fields. Socket-pair regressions showed that the controller also accepted `["ok", {"version":"0.10.1"}]` and a positional profile array. `controller::lact::Object` now passes only maps to the typed reply and profile decoders, preserving profile order and duplicate-key detection. Unknown envelope fields, including an `error` alongside `status: ok`, are rejected. This does not require every `data` payload to be an object: a null GPU configuration still records absence.

In the private audit VM, positional profile metadata disabled both inspection actions before `system_info`. Positional and mixed success/error `system_info` replies stopped both actions before clock requests or NVML helper connections. Errors did not expose the private fixture value, the lock was released and eligibility returned after cleanup. These are synthetic transport checks, not a live LACT compatibility or recovery test.

### Baseline and offset validation

The example at index 0 reports 1480 MHz with a 1425 MHz base and a +60 MHz offset. The configured +60 MHz matches the reported offset, but the frequency difference is only 55 MHz. Previously `gpu review` showed no warning until an edit. Both clients now show `base_discrepancy` before editing, retain it across edits and undo, and display the reported offset separately. A zero base gives `missing_base` rather than a computed discrepancy. No offset is inferred or rewritten.

For the private audit, `controller::lact::valid_offsets` validates present graphics and memory maps against LACT `ClocksConfiguration` and `NvidiaClockOffset`. The audit covers canonical P0–P15 only. Omitted maps are allowed, but invalid entries cannot silently appear as `not_configured`. A null configured offset, P16 or an incomplete reported P0 blocks the audit before a helper connection. Ordinary curve inspection still returns unknown graphics limits for missing or malformed P0. A typed `current` is required for an intact report but is never used as a limit or proof of recovery.

The local graphics VM compared the untouched and edited baseline, exercised GPUI via software rendering and finished in 21.62 s. The private audit VM verified the three malformed-map refusals with zero helper connections and finished in 14.16 s. The packaged CLI passed 2,040 synthetic point checks over eight ranges, v1/v2 round trips, seven malformed evidence cases, three action refusals and terminal rendering. These tests do not exercise real LACT or the NVIDIA driver.

### Ambiguous JSON and invalid audit settings

A draft with both `"writable": true` and `"writable": false` used to pass if the last value was false. The same problem hid a conflicting nested `offset_mhz` when one spelling used a JSON escape. `tuf_protocol::curve::UniqueValue` now checks decoded keys within each object before constructing a JSON value. `gpu draft`, `gpu review` and `--vf-draft` reject both files. Reusing the same field in separate points remains valid, and the v1/v2 formats are unchanged.

The controller uses the same reader for LACT system information, GPU configuration, clock tables and nested profile rules and hooks. The profile maps retain their separate ordering checks. Both graphics VMs inject duplicate memory offsets, point offsets and hook commands. The private audit rejects these replies before opening the NVML helper and does not echo private fields.

`vf::audit::coverage` compares the power cap, PowerMizer mode and acoustic temperature target separately. LACT 0.10.1 `GpuConfig` omits absent settings and empty `NvidiaThermalOptions`. A present null thermal object is therefore **not** an absent target. With a usable NVML observation the audit distinguishes:

- `observed_without_setting`: LACT omitted the setting.
- `invalid_setting`: the thermal object lacks an unsigned 32-bit target, the mode is unrecognized, or the cap is not numeric or falls outside 1 to 4,294,967,295 mW after conversion from watts.
- `agrees` or `differs`: the configured value can be compared to the observation. The comparison uses the configured target, not a prediction of driver clamping.

Missing or invalid direct observations give `unavailable`, even when the LACT field is malformed. These classifications do not establish hardware safety, ownership or rollback. None of the raw settings are included in the comparison labels.

The graphics VM ran the three packaged commands against both conflicting drafts as an unprivileged operator, checked for nonzero exits, empty stdout and unchanged input, then exercised the valid editor under Xvfb (22.80 s for the suite). The private audit VM checked malformed settings and a matching 95 W, Adaptive, 85 °C fixture (16.43 s). Both cases kept writes, ownership and rollback verification false. These were synthetic readings only.

### NVML reply separation

`controller::graphics::read_sample` checks replies from the one-shot `nvml-sample` helper. Previously a synthetic private reply with the expected PCI address passed the public probe reader, and a later duplicate JSON key could replace a slowdown flag or offset. The reader now rejects duplicate keys at any depth, mixed success and error objects, and public probe replies containing `settings` or `lact_target`. An audit requires the address, target string and settings object without extra top-level fields. `Session::curve` still checks the target against LACT. A standalone helper error remains an error, and individual readings may still be unavailable.

Socket-pair tests use synthetic malformed messages, not a live driver. The same probe reader feeds Dynamic Boost supervision. No eligibility check, threshold or restoration requirement changed. The packaged graphics (22.90 s), private audit (16.01 s) and Dynamic Boost (57.04 s) VMs passed, including the simulated hardware-throttling stop. This is not a physical benchmark or a recovery receipt.

### Partial independent readback

The audit could report agreement for a synthetic offset record containing only `current`, or report fan policy coverage for `[0, 2]`. `tuf_core::vf::audit` now requires signed 32-bit `current`, `min` and `max` with ordered bounds before comparing an offset record. It does not clamp the current value or assume a cached value is within the advertised range. A missing NVML observation leaves comparisons unavailable, not equal. An absent configured offset is still `not_configured` and a complete zero observation remains `zero_ambiguous`.

The pinned `nvml-wrapper` 0.13 `FanControlPolicy` has temperature-controlled and manual policies (0 and 1). Only a complete list of up to 16 recognized entries counts as `policy_only`. An empty list remains `no_nvml_fans`; an unsupported policy, missing entry or oversized list gives `unavailable`. None of these states verifies fan settings or restoration.

The graphics and memory domains remain independent. The private VM injects a reversed graphics range and an unknown policy for the second fan. The helper cannot supply those readings, while the memory zero remains visible as ambiguous. Unit tests additionally exercise partial and overflowing records at the comparison boundary, including shapes the normal helper does not emit.

### P-state offset range warnings

Agreement does not mean the offset fits the advertised range. In the private audit fixture, LACT and NVML both report graphics P0 at +777 MHz against identical −10 to +65 MHz bounds. Previously both comparisons said `agrees` without identifying this contradiction. The comparisons still report equality, but `tuf_core::vf::audit::coverage` also checks each P-state in each clock domain independently.

For each `graphics_offsets` or `memory_offsets` entry, `outside_range.nvml` and `.lact` check each source's own reported offset against its own inclusive bounds. `config_vs_nvml` and `config_vs_lact` check the configured offset against each range separately. `true` means outside, `false` means within, and `null` means a required observation or setting is missing. These checks do not disclose the offsets, assume clamping, or establish hardware safety. LACT 0.10.1 `gpu_controller/nvidia.rs` can substitute `last_applied_offsets` for zero; NVML's `zero_ambiguous` warning is independent of range membership.

The CLI and GPUI share `tuf_protocol::graphics::audit_rows`. The packaged `nix/test-lact.nix` checks JSON and the operator's terminal output for graphics P0 outside both ranges, LACT-only graphics P1 and a configured memory P0 outside NVML's range. Losing NVML graphics readback leaves LACT's own warning intact. This does not change ordinary curve inspection, passive status or the offline draft format.

### Exclusive session and recovery requirements (design only)

The inspection compares observations, not an atomic generation. A change followed by a return to the same values between observations can be missed. LACT 0.10.1 has no suitable lease. In `handler.rs`, `hold_profile` changes automatic switching, selects a profile and stacks holds. Disconnect can trigger `release_profile`, reselect another profile or restore and save the snapshot. Neither operation excludes other writers. `edit_gpu_config` uses `unwrap_or_default` for an absent entry; `wait_config_confirm` reopens the **then-current** GPU map and inserts the saved object on timeout or revert. Even a successful revert can therefore populate a different profile or create an entry that was previously absent. Do not use holds or shared confirmation as a substitute for a transaction.

A future LACT backend would need to enforce all of the following, not just the TUF controller:

1. **Reserve before capture.** Exclude competing mutations and automatic reapplication across clients, file reload, profile changes, resume and GPU rediscovery. Bind a single-use session to its authenticated owner, boot, backend invocation, exact adapter, selected profile (including default), ordered profile revision and monotonic expiry. A lost binding invalidates the session, not the replacement owner.
2. **Prepare before writing.** Record private durable intent and a complete before-image including absence of the GPU entry, omitted fields, explicit defaults, all other settings and persistent configuration revision. Capture independent observations for every domain that could change. Reject before the first write if any affected domain lacks a tested recovery route. Neither a redacted draft nor an audit report qualifies.
3. **Scope the decision.** Only a matching, still-eligible session may confirm or cancel its own proposal once. Reject wrong-client, wrong-GPU, stale and replayed decisions. A timeout, client loss, partial failure or interruption must revoke confirmation and leave recovery independently supervised. Do not replay a proposal on restart or write through a replaced owner.
4. **Verify the outcome.** Compare configuration presence and contents, persistence and independent hardware observations separately for V/F, graphics and memory offsets, locks, power, PowerMizer, voltage boost, fan settings and thermal targets. An ambiguous zero, cached value, missing sample, fallback to defaults or partial match is not a restoration receipt. Keep unresolved state blocked across restart. Require fault tests for every transition and an independent recovery route before any physical trial.

No such write session, confirm/cancel request, journal replay or automatic recovery action is implemented by this audit.

### Exclusive V/F session and rollback state machine

Implemented the offline core state machine in `tuf_core::vf::session` (`crates/core/src/vf/session.rs`) enforcing the four write-ownership and recovery invariants before any backend write route is exposed:

- **Reserve before capture:** `TuningSession::reserve` binds a single-use session to `boot_id`, authenticated `client_uid`/`client_pid`, backend `MainPID`/`InvocationID`, socket `(dev, ino)`, exact `adapter_id`, selected profile and revision, and monotonic expiry; refuses if an unresolved attempt exists.
- **Prepare before writing:** `TuningSession::prepare` requires an internally consistent `BeforeImage` (preserving exact absence vs. presence of the GPU entry), independent observations and verified recovery routes for every affected domain, and offsets within verified `Limits`.
- **Scope the decision:** `TuningSession::confirm` is single-use and rejects wrong session ID, wrong client/GPU/backend/profile/revision, expiry, or post-revocation state. `TuningSession::revoke` transitions immediately to `Unresolved`; `TuningSession::on_restart` blocks every non-terminal state across restarts without replaying proposals.
- **Verify the outcome:** `TuningSession::verify_restoration` checks config presence, config contents, and per-domain independent `Readback` (`ZeroAmbiguous`, `Cached`, `Missing`, and mismatched values all fail restoration and keep the session `Unresolved`).

Verified offline with `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, and `python3 .github/check-source.py`. No live LACT write endpoint is enabled yet.

### Durable V/F session journal and write-readiness guard

Wired `crates/daemon/src/controller/lact/journal.rs` into private LACT audits (`Session::curve`) and shared CLI/GPUI `audit_rows` (`crates/protocol/src/graphics.rs`):

- `JournalStore` reads `/var/lib/tuf-control-central/vf-tuning-session.json` (bounded non-symlink regular file, fail-closed on corrupt/unreadable journals) and evaluates `TuningSession::on_restart` against `/proc/sys/kernel/random/boot_id`.
- `write_readiness` reports `eligible: false`, `unresolved_session`, and explicit blockers (unresolved V/F session, LACT auto-switch, profile hooks, competing GPU services, unrecoverable/untracked GPU settings, missing P0 bounds, and LACT 0.10.1 lacking an exclusive write lease and scoped confirmation).
- Verified offline with unit tests (atomic save/load, restart blocking, corrupt fail-closed, terminal-only archive), `nix flake check`, and the packaged `test-lact-audit` VM (confirming clean readiness and fail-closed `unresolved_session: true` detection when a corrupt/unresolved journal is present). No live V/F write endpoint is enabled.

### V/F session review boundary

`vf::session::validate_capture` limits this offline model to a single P0
proposal, a matching revision and a nonzero independent offset in the
verified range. The regression supplies a fan-only null observation for a
P0 proposal, then checks stale revisions, malformed readings, zero and
out-of-range recovery. They cannot enter a prepared transaction. Restart
validation also rejects terminal labels without valid capture evidence.
`controller/lact/journal.rs` checks the private file, inode and unambiguous
JSON before exposing its read-only readiness verdict. Save and archive are
**test-only**. There is no production journal writer, backend lease or
permission to apply V/F changes. A safe audit cannot grant that permission.

### Pooled FA507UI.313 console trial (not physical acceptance)

`nix/test-pair.nix` runs the packaged recovery CLI with synthetic sysfs and
actual system/user isolation. Unlike supergfxctl 5.2.7's mode action and
`pci_device.rs` rediscovery, `PairTrial` accepts only the verified `00:01.1`
branch, removes `01:00.1` before the already unbound `01:00.0`, observes both
intermediate states and permits one request on `pci_bus/0000:01/rescan`
per leg, never the global attribute. It does not unload modules, reset a GPU,
force driver binding or switch the MUX. A matching `PairObserved` requires the
AMD panel, no external route, AC, both firmware views, no observed HDA client,
playback 3/7/8/9 and the runtime PM link. Unconfirmed or conflicting state is
not success. Bounded retries are observations, never writes. A blocked kernel
write can still stall; preserve intent and do not launch a competing action.

Admission requires a dedicated isolated AMD trial boot (`tuf_control.recovery=1`
and `tuf_control.pair_trial=1`), uid 1000's isolated console, root-owned 0700
session and state directories, fresh 0600 one-use consent and the controller
lock. `preview-pair` and `preview-firmware` open endpoints for validation but
do not request changes or create consent. Only `trial-pair`, `trial-firmware` and
`trial-eco` can issue trial writes. Each consumes its own pre-issued
boot/leg/device permit, persists intent first, and returns 2 for **observed,
review required**, not normal desktop recovery. Never copy a permit or review
from backup. Never remove markers to retry. Lost session state does not clear
persistent intent. Reject a changed PCI neighbor, audio peer, endpoint or
power policy even between legs. The separate firmware leg requires the first
receipt reviewed on that same boot and a new approval. It repeats removal,
sets the disable flag only on an empty branch, observes `empty_flag_set`,
requests enable once and skips rescan on spontaneous pair return. Partial or
uncertain reappearance stops the sequence. A firmware request is not proof of
power gating, persistence, playback or successful post-reboot driver return.

`preview-eco` / `trial-eco` require the same-boot pair and firmware reviews
and the current returned pair. They use a distinct `eco` permit. After
fresh removal and firmware disable, the Eco leg validates enable-only
eligibility but deliberately does not enable, rescan or reboot. A missing
`eco.observed` receipt is an interruption, not a license to repeat the leg.
`verify-eco` is read-only with respect to hardware. It correlates the prior
firmware return, intent and observed hold with a different kernel boot and
three fresh console and recovery checks. It never treats prior boot inodes
as authorization. Check boot history independently for direct succession.
The separate `enable-dgpu` action needs fresh boot-specific consent; it does
not rescan. Driver return is verified separately on the normal Hybrid boot.

`nix/test-pair.nix` models retained firmware with synthetic sysfs across an
actual guest reboot. Negative controls include same-boot verification,
missing hold receipt, prior permit, cleared flag and unexpected branch member.
The VM restores modeled devices separately from enable, not as evidence of
rediscovery. See [the six-stage boundary](#one-six-stage-session-boundary).

### Emergency return with no visible bridge

The regular empty-branch check still refuses missing or ambiguous topology.
Only after an interrupted, recorded firmware or Eco leg, review the original
PCI baseline and boot history. If the upstream bridge, bus and children have
all disappeared, `tuf-recover enable-missing-bridge` is a **separate**
emergency action, never an automatic retry. It requires the isolated AMD
trial console, AC, FA507UI.313, the AMD panel alone, matching remaining PCI
identities, stable peer observations, both disabled firmware views and a
consistent intent chain. Its distinct private single-use permit binds the
current boot, original boot and interrupted leg. It shares the unresolved
journal with ordinary enable. No permit is issued by the application.

The only request is WMI `dgpu_disable=0`. Exit 2 means flag clearance with
review still required, not device return. No rescan or MUX write. Keep AMD
routing and the records; check both firmware views and the topology again
before planning driver recovery. Stop on ambiguous state or failed clearance.
The packaged pair VM simulates bridge disappearance after reboot; wrong PCI
identity, leftover links or children, a connected external display, ordinary
consent and replay are rejected. This does not establish that the physical
firmware will accept the request or that the bridge will return.

### Reviewed MUX return

`test-supergfx-switch` previously moved the journal aside in the test driver.
Instead, after a physical route and boot-history review, the root-only CLI
`tufctl gpu review-mux hybrid|dedicated ORIGIN_BOOT --confirm` submits the
observed target and the **originating** kernel boot ID. The daemon verifies
socket credentials before dispatch. There is no GUI privilege escalation or
automatic acknowledgement. Normal CLI and GUI switching remain blocked while
an attempt is unresolved, including unreviewed PCI or dGPU return records.

`Controller::review_mux` takes both locks, rejects same-boot review and
requires the exact private attempt, idle pinned backend, both firmware views,
zero graphical sessions, no competing transactions and two observations of
the FA507UI graphics pair, audio binding and target panel. An inactive GPU
may be suspended. The operator must independently check boot succession,
playback endpoints, external routes and physical usability. Only the original
attempt is archived under `reviewed-<origin>.json`. A no-clobber link and
directory sync precede removal of the unresolved name. An interrupted archive
with both names requires independent review. No MUX write, permit, service
start or reboot occurs during review. The next request needs new authorization.

The VM rejects unprivileged clients, stale or invalid boot IDs, wrong direction,
a disabled target panel, missing audio driver, archive collision and replay.
The synthetic MUX and firmware mirror remain unchanged during review. This
is not evidence of a physical controller-initiated transition.

### Deferred MUX readback

In [physical rounds 1–3 and 6–8](m8-rounds.md), `special_asus.rs::asus_gpu_toggle`
acknowledged one write per direction. Both WMI and Armoury still showed the
source (Dedicated 0/0 or Hybrid 1/0), and the target appeared after reboot.
`asus-wmi.c::gpu_mux_mode_store` acknowledges the setter; it does not guarantee
that `gpu_mux_mode_show` already reports the target. Requiring `verify(target)`
in `nix/supergfxctl/staging.rs::stage` prevented publication of the pending
mode, and the controller also required immediate target readback.

After a successful write the pinned backend now requires both firmware views
to agree on source or target with the dGPU enabled. It holds that observation
for the pending attempt; disagreement, missing data or subsequent drift makes
backend reporting unavailable. `Controller::stage_switch` independently checks
both views, the consumed permit, journal, owner, source, pending target and
reboot action. The switch reply reports `write_acknowledged`, `reboot_required`
and `target_readback`. Neither readback case proves routing. Keep the journal,
do not retry and use [post-reboot review](#reviewed-mux-return). Only successful
review returns `observed_after_reboot` and archives the attempt.

`test-supergfx-switch` redirects only the guest setter to a next-boot value.
Both directions exercise unchanged source readings, drift refusal, blocked
replay, simulated reboot, route checks and journal archival. `test-mux-hybrid`
and `test-mux-dedicated` cover immediate target readback. The revised software
has not been tested on the physical MUX.
