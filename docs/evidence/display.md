# M7 display session — offline, VM and physical evidence

**Refresh retest passed on AC:** the repaired agent verified 60.000 Hz and automatically restored 165.003 Hz without a timeout or manual checkpoint cleanup. A separate live VRR trial also passed compositor readback and automatic rollback.

The read-only system controller exposes display policy only when explicitly configured with `niriSession = true` in Managed mode on the supported FA507UI. The unprivileged `tuf-session` service obtains `NIRI_SOCKET` from the user session and talks directly to Niri IPC. It does not run as root, use the privileged daemon socket for display writes, kill applications, switch the GPU MUX or alter layout, scale, workspaces or external outputs.

`core::display` validates output identity, rejects duplicate or ambiguous internal panels, disabled/custom modes, invalid logical layouts and inconsistent VRR state. It identifies a numeric `eDP-*` panel, uses Niri's advertised mode dimensions and millihertz refresh values, and rejects a workload target unless exactly one same-resolution mode is available within the explicit policy rate. The CLI accepts exact decimal rates such as `165.003`; it does not construct a hard-coded 2560×1440 mode.

The agent checkpoints a 15-second trial in the user runtime directory before sending a transient request. The checkpoint survives agent restart within the same runtime directory, not a reboot. The agent checks policy and desktop before applying, requires two matching desktop observations after a write and rechecks policy, desktop and deadline on Keep. On expiry or Revert, a reverse write is permitted only from the exact expected trial desktop. The agent never retries the change after an uncertain acknowledgement. If the old desktop appears immediately after an error, a delayed action remains possible: Keep stays blocked, the checkpoint is retained and expiry can reverse a matching late change. Unresolved or interrupted records block further writes. Explicit VRR writes replace on-demand behavior, which cannot be reconstructed from the activity flag alone.

Niri upstream v26.04 (`8ed0da44d974c32c6877d2f4630c314da0717ecb`, GPL-3.0-or-later) was read from the reference collection. Its IPC reports `Output::{modes,current_mode,vrr_supported,vrr_enabled,logical}`, uses `Mode::refresh_rate` in millihertz, and returns `OutputConfigChanged::{Applied,OutputWasMissing}`. TUF Control reuses the wire behavior independently rather than copying code.

## VM result

`nix/test-session.nix` runs a synthetic Niri socket with an internal and external output under an unprivileged operator. It exercises exact rates, no-op, missing session, explicit VRR, Keep, Revert, expiry and agent restart with a pending checkpoint. The fixture delays mode replies by 650 ms to exceed the old 450 ms read deadline. Rust backend tests separately exercise hotplug, compositor replacement, late changes and lost verification. Neither fixture measures real compositor latency or rendering.

## Benchmark admission

Changing refresh or VRR can invalidate an experiment. The synthetic `session_policy_is_managed_only_and_resolved_for_current_power` regression returned policy even with another owner holding `/run/tuf-control.lock`. `Paths::display_policy` now requires the shared transaction lock, a clear [legacy benchmark marker](benchmarks.md#interrupted-legacy-benchmark) and no pending or unreadable configured Dynamic Boost journal. It does not start NVML or infer safety from a missing marker.

`Agent::status` can still show the desktop and pending trial with `writable: false` and `policy_error`. Both `apply` and `finish` with Keep require a fresh policy; explicit Revert and expiry instead verify the actual desktop and remain independent of policy availability. The session VM covers a held lock, refusal before a refresh request, and a synthetic marker appearing mid-trial: Keep fails, Revert restores the original desktop, and the marker survives.

This is an admission check, not continuous exclusion. The controller releases the file lock before the user agent talks to Niri. A trial already pending can expire during a later benchmark. A supervised collector still needs to check the desktop throughout and invalidate changed conditions. External compositor requests remain outside TUF Control.

## Initial physical trials — 2026-12-19

On 2026-12-19 Niri reported `eDP-1` (Sharp LQ156T1JW05, 2560×1440, 60.000 and 165.003 Hz). The first attempt returned `Resource temporarily unavailable (os error 11)`. A later direct sample showed 165.003 Hz; no during-trial sample established whether it changed. On the second attempt the CLI timed out, but a separate Niri query observed `current_mode: 0` / 60.000 Hz while the agent showed a matching pending trial. After expiry a direct Niri query observed `current_mode: 1` / 165.003 Hz. The manual revert arrived too late (`stale display trial`). The agent timed out verifying rollback and stayed locked. Both checkpoints were manually removed after the original mode was observed, then the agent was restarted. VRR remained inactive at the sampled times. No panel timing or visual measurement was made.

During troubleshooting the legacy parent system was temporarily activated several times instead of its Managed specialisation. The socket service was expected in that parent, **not** evidence of stale systemd units. The Managed specialisation contained the persistent service. For any future approved trial, resolve and inspect `specialisation/tuf-managed` before both dry-run and activation; never substitute the parent. M5 was restored, with no change to the boot default. The fresh per-request sockets and two-second Niri read deadline were implemented **after** these initial trials.

## Refresh retest on AC — 2026-12-20

After a fresh private backup and preview, the temporary `tuf-managed` specialisation used package `nbk1da525zhv0six47jyk0iw4cdrmf3v-tuf-control-0.1.0` for the CLI, controller and user agent, with `niriSession` enabled and Managed CPU and native accessories disabled. On conventional AC, Balanced, the internal Sharp panel was the only output, at 2560×1440, scale 1.25, VRR inactive.

At 00:16:33 WIB a single `tufctl display refresh 60 --apply` returned `changed: true`, `verified: true`, `kept: false` in 1.51 s, with 13,495 ms left in the 15-second window. No Keep, manual Revert or retry was sent.

| Approximate time from request | Separate `niri msg -j outputs` | Agent and checkpoint |
|---|---|---|
| Before | 165.003 Hz | Ready, no checkpoint |
| +2, +7, +12 s | 60.000 Hz | Same matching pending trial, checkpoint present, other changes blocked |
| +17, +20 s | 165.003 Hz | Ready, no error or pending trial, checkpoint removed by agent |

Only the current mode index differed during the trial. The agent and separate compositor queries agreed, including VRR inactive and unchanged layout. The agent kept the same invocation with zero restarts and its complete status matched the baseline before shutdown. This verifies the normal expiry path, not fault recovery or physical panel timing. No manual checkpoint cleanup was needed.

M5 was restored at 00:17:20 WIB. The final Niri snapshot, overdrive, keyboard brightness, power, platform, boost, cooling and charge observations matched the baseline. The archived controller and systemd backlight files compared cleanly. Generation 65 remained the boot default. No further live approval remains.

## VRR trial on AC — 2026-12-20

**Compositor control and automatic rollback passed.** On conventional AC, Balanced, the internal Sharp panel was the only output. Niri reported VRR supported but inactive at 2560×1440, 165.003 Hz, scale 1.25. The inspected Niri configuration did not specify on-demand VRR. The temporary Managed build and user agent matched the refresh retest package. A private backup was verified before activation; the preview differed from the baseline only in `vrr_enabled`.

At 00:19:45 WIB one `tufctl display vrr on --apply` returned `changed: true`, `verified: true`, `kept: false` in 82 ms. Separate `niri msg -j outputs` queries and agent snapshots agreed: VRR enabled at +2, +7 and +12 seconds, disabled at +17 and +20 seconds. Mode, layout, compositor identity and policy were unchanged. The pending trial matched and blocked other changes until automatic expiry. No manual Revert, retry, timeout, restart or checkpoint cleanup was needed.

Before stopping the agent its full status matched the preflight snapshot. After returning to M5 at 00:20:29 WIB, Niri output, overdrive, keyboard brightness, platform, boost, power, cooling and charge readings matched the baseline. Archived files compared cleanly. Generation 65 remained the boot default.

## Remaining gate

This verifies the compositor's VRR flag, not instantaneous refresh, frame pacing, flicker, gaming performance or restoration of a previous on-demand policy. See [panel overdrive](accessories.md#panel-overdrive-on-ac--2026-12-20) and [keyboard lighting](accessories.md) for separate trials. Do not enable `niriSession` or `nativeAccessories` in the host deployment without a separate scoped session, private backup and a visible rollback path. External-output and MUX behavior remain intentionally unowned.
