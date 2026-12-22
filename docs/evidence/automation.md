# Automation and quick settings — M9

## Offline decisions

The reference `crates/core/src/lib.rs::Config::select` keeps a valid same-source active profile. `crates/daemon/src/main.rs::automatic` drops the active record on a source change, even for a pin, before choosing a mapped default or entering safe mode. `nix/module.nix` schedules the legacy restores on boot, power events and resume. None of those paths run in the simulator. The central policy planner already distinguishes automatic resolution from manual resolution, but simulation never invokes the separate manual transaction.

[Q138–160](../architecture/decisions.md#automation-and-overrides) call for one explainable winner and pins that retain an identity, not settings. `tuf_core::automation::Scenario::simulate` resolves the chosen identity through `PolicyStore::resolve_workload` for the supplied source with automatic safety restrictions, even for simulated manual choices. A pin can use a battery variant instead of carrying AC settings over. Dynamic Boost remains a manual trial. A snapshot is intent, not evidence that the controls are owned, writable or safe on the current machine.

Use the [example](../examples/automation.json) with either [offline client](../../README.md#automation-simulator-offline). Inputs are local regular JSON files up to 256 KiB each. Duplicate keys, unknown fields, unknown workloads, invalid conditions and duplicate rule IDs are errors. Application facts are not echoed; rule IDs, workload IDs, warnings and resolved settings are visible in reports. Use non-sensitive names.

- `source` is required: `ac`, `usb_c` or `battery`. `automatic` and `paused` default to false. `automatic` is a hypothetical opt-in, not stored permission. `now_ms` defaults to zero on a simulated clock.
- Optional facts: integer `battery_percent` (0–100), `running` (up to 128 exact application IDs), `focused` (must be in `running` if supplied). IDs use ASCII letters, digits, dots, underscores and hyphens. Missing facts do not satisfy a condition.
- Up to 64 `rules`, each with `id`, `workload`, integer `priority` (0–255), and nonempty `when`. All supplied `source`, `running`, `focused`, `battery_above` conditions must match. The battery threshold is strict. Higher priority wins; equal priority retains file order. No implicit merge.
- `restrictions` can set `recovery` or `exclusive`. Recovery wins over an exclusive session; either prevents selection. Next come `manual` overrides, then `command` (a workload ID, never a command line). Paused or disabled automation prevents ordinary rules and defaults only. Otherwise select the highest matching rule, then the source default if configured.
- A manual request such as `{"workload":"gaming","lifetime":{"until_ms":30000}}` expires at the deadline. Other lifetimes: `"pinned"` or `{"until_source_change":"ac"}`. The latter compares the start source to this one observation. Switching the simulator back to AC creates a fresh hypothetical case.

`nix/test-automation.nix` exercises both packaged clients as an ordinary user on a VM without either controller socket. The Blender fixture has two matches (80 and 40); the AC rule selects Render. The GUI clipboard report must equal CLI JSON. Pausing must yield no snapshot, not a stock reset. The test also checks invalid input, deadline expiry and the absence of central state. Core cases cover ties, command release, restrictions, unknown input, variant re-resolution and automatic CO clamping. No live rules, event collection, command execution or restoration are implied by these tests.

## Offline event replay

[Example](../examples/automation-replay.json) · [Commands](../../README.md#replay-automation-events-offline). `crates/core/src/automation/replay.rs` uses the same `Session::observe`, `update` and `explain` as the controller. The older simulator takes a single snapshot and cannot remember a departure from AC after AC returns. Replay uses one fresh in-memory session per file. The CLI JSON contains the full steps; the GUI and terminal share the explanation lines from `Timeline::load`. Input file limits and privacy constraints above apply. Use synthetic application IDs; replay does not record or scan windows.

- Version 1 accepts 1–128 events, each with a nondecreasing `at_ms` on one suspend-inclusive clock and a known `source`. Equal times use list order. Top-level `rules` and `automatic` override the template or supplied policy in memory only. Omission inherits the policy value; `rules: []` clears matches. No mid-trace policy replacement.
- Each event supplies fresh optional `battery_percent`, `restrictions` and `windows` facts. Omission means unknown battery, no blocks and no window sample, not reuse of the previous facts. `windows.running` must be sorted, unique and limited to configured application IDs. Optional `focused` must be among them. This models the filtered evidence from the session agent, not arbitrary compositor output.
- After observing time and supply, each event can carry either one `change` (`pause`, `resume`, `release`, `select`, `pin`, `timed`) or one `command` transition. Use `{"start":"compile"}` to open a hypothetical scope, then `"exited"` or `"failed"` to close it. These are workload IDs, not programs. Invalid transitions, simultaneous actions, blocked starts and invalid facts reject the entire trace. A final open scope represents a sample while still active.
- The example breaks the initial tie by rule order. Gaming expires on battery. Compile resumes on battery exactly at the timed override deadline (60,400 ms), then failure selects Silent. Exclusive and recovery restrictions suppress a later pin without forgetting it. Pause does not suppress the pin; release reveals the pause. Resume waits for confirmation, then the AC rule wins without reusing old focus.

`nix/test-automation.nix` checks all fourteen decisions without a daemon, matches the GPUI clipboard to CLI lines and checks invalid transitions in both clients. This models resolution, **not** physical event delivery, sleep reconciliation, application stabilization, transaction locks, command execution or workload activation. No replay result is permission to write hardware.

## Central preview

`tufctl explain` and the central dashboard use `controller::automation::explain`, the same `Session::explain` and `Scenario::simulate` resolver and the same explanation lines. Unlike the offline simulator they use the controller's observed source, battery capacity if available, policy revision and boot clock. They do not infer power from the charge threshold. Unknown or simultaneous supplies, data at least 15 seconds old, and an invalid store produce an unavailable preview, not a guess. Other dashboard sections remain independent. A preview is neither an ownership audit nor an execution plan; no CPU probe, GPU request, command or workload runs.

The optional v2 `rules` array uses the scenario rule format. Old stores without it retain their defaults. With `--policy`, omitted scenario rules inherit the file's rules; `"rules": []` tests no rules. In the controller `permissions.automatic_switching` gates ordinary matches and source defaults. Imports and migrations leave that permission off; revision restore cannot renew a revoked permission. A policy save still changes configuration, not hardware. Existing clients predating `rules` cannot read nonempty rule stores; keep the previous store for rollback. Application conditions cannot match without application evidence.

In Managed, preview actions update one in-memory controller session only. A pin survives observed supply changes and resolves the new variant. An ordinary selection ends on a different or unknown sampled source, even if AC returns before the next client query. Changes between samples may be missed. Timed selection accepts 1–1440 minutes on the suspend-inclusive boot clock. Policy revision changes invalidate the manual selection; pause remains separate. Restart clears both. Visible charge interruption/drift, unresolved trial or backend errors can suppress a selection. A running Dynamic Boost trial takes precedence as an exclusive session. These indicators are not an exhaustive hardware recovery check.

`crates/daemon/src/server/tests.rs::preview_*` uses a synthetic AC → battery Gaming pin with a 60 Hz battery variant, missing app facts, source changes, changed revisions and a broken charge journal. The threshold, saved fixture and broken journal remain unchanged. `nix/test.nix` exercises the packaged CLI and shared dashboard response, restart, timed selection, saved AC rule and power-event fallback. This is not live activation, event delivery proof on the laptop, or verification of an applied workload.

## Suspend-inclusive freshness

`Controller::status` previously used Rust `Instant` for `age_ms`, while timed overrides used Linux boot time. On Linux the monotonic clock excludes time suspended. An old power sample could therefore still look fresh when an override expired across sleep and before `tuf-resample` provided another observation. GUI receipt and confirmation timers had the same limitation.

`crates/protocol/src/lib.rs::BootInstant` uses the existing `now_ms` boot clock. Central age starts before sampling. The dashboard conservatively adds elapsed time from before the status request, including the controller round trip and any Niri wait. This may overestimate age by time already included in the controller reply. On-demand graphics, Dynamic Boost and supervised render preview windows also start at request time, so delayed replies cannot grant a new 15 seconds. Existing explicit revert and cancellation paths remain independent of new-start freshness.

The synthetic clock test covers 14,999 ms, the 15,000 ms boundary, a 90 s advance and reversed time. This is an age bound, not a suspend detector. A short sleep can still leave an observation inside the window. No actual laptop suspend, new hardware probe or stress was required. Resume sampling, current context checks and explicit confirmation remain necessary.

## External power confirmation

[Q114](../architecture/decisions.md#q114--charging-event-stabilization) and [Q152](../architecture/decisions.md#q152--automation-stability-and-cooldowns) separate protective reductions from upgrades. The legacy timer in `nix/module.nix` waits four seconds after any source event. Before this change the release replay for battery at 0 ms → AC at 100 ms → battery at 200 ms selected Silent → Render → Silent with an AC rule. That middle selection was not evidence of an established supply.

`Session::observe` treats the first known source at startup as the preview baseline. After a changed or unknown supply, AC and USB-C need another observation of that same source at least 4,000 ms later. The controller uses the suspend-inclusive millisecond clock. Switching chargers or seeing unknown restarts confirmation. A query of the cached result cannot confirm a transition. Battery is immediate. This is not a charger wattage measurement, continuous monitoring, or authorization to raise limits.

While waiting, normal rules and source defaults return `confirming_source`, with matches but without a selected snapshot, variant or domain coverage. Recovery, exclusivity, manual and command previews, pause and disabled states retain precedence. Existing protective actions and one-time charge recovery are not delayed. A one-shot simulator has no prior transition. The [event replay](#offline-event-replay) does; it checks the same transition state as the controller. The VM uses a fake supply, a root-only power notification and a later sample, not a real unplug. [Barrel-adapter observations](#physical-barrel-adapter-confirmation) now cover the classifier and confirmation policy. The [temporary Observe daemon](#temporary-observe-daemon-on-the-laptop) also sampled both transitions. Delivery through the deployed central udev rule and resume reconciliation are still open.

## Physical barrel-adapter confirmation

On 2026-12-22 the operator disconnected and reconnected the FA507UI barrel
adapter once on generation 66, Dedicated. An unprivileged observer linked
against the `2788d63` release libraries read `discovery::power` at nominal
250 ms intervals and fed `Session::observe` the parsed source and suspend-
inclusive `tuf_protocol::now_ms`. It logged changes and five-second
checkpoints. A separate `udevadm monitor` recorded kernel and udev events
for power supplies. Neither process applied settings or started a service.

| Observer elapsed | Source | `Session::confirmed` |
|---:|---|---|
| 0 ms | AC baseline | true |
| 22,813 ms | First battery sample | true |
| 42,894 ms | First returning AC sample | false |
| 46,903 ms | Sustained AC | true |

Battery was accepted on the first observation. AC remained unconfirmed
until a matching sample **4,009 ms** after the first returning AC sample.
This measures the interval between observations, not plug-to-daemon latency.
Each transition generated three ACAD kernel changes and three processed
udev changes, not three plug operations. Relative to each burst's first
udev event, the offsets rounded to 0/10/20 ms on loss and 0/10/461 ms on
return. Both USB-C inputs stayed offline in all logged samples.

Independent final readback matched the baseline: ACAD online, BAT1 100%
not charging, WMI MUX and dGPU disable both 0. The six existing runtime
masks, including the legacy power timer and restore service, were unchanged
and inactive. No new deployment, tuning, service or boot changes. The host
still used the legacy udev rule, **not** the central `power-event` path.
This does not establish USB-C behavior, workload application, device sleep
or physical delivery to `tuf-controld`.

### Replaying the notifications

`nix/test-automation.nix` combines the sampled transitions and relative
udev offsets into a synthetic timeline, with an extra boundary probe at
3,999 ms after AC return. The release CLI cleared a source-scoped selection
on battery, produced no workload snapshot during confirmation and selected
the AC default at 4,009 ms. Duplicates neither confirmed early nor restarted
the four-second interval. The injected manual selection and boundary probe
were not part of the laptop run.

`nix/test.nix` sends the same burst pattern through the packaged Managed
`power-event` command and the private socket, with a synthetic ACAD file.
This exercises both sides of `server::wait_for_power`'s 100 ms coalescing
window. It checks the immediate battery decision, missing manual selection,
pending AC without a snapshot, then the original AC rule with no application.
The guest uses the daemon's own sampling cadence, not the observer's 250 ms.

## Temporary Observe daemon on the laptop

On 2026-12-22 the operator performed a second barrel cycle on generation 66
(Dedicated, Balanced). This time the packaged `af86639` controller ran in
`observe` mode in a five-minute transient systemd unit with read-only sysfs,
a private empty read-only central state directory and no tuning backends.
The central socket's root peer matched the new controller PID. The existing
legacy socket was not used. The unprivileged packaged `tufctl explain --json`
reported template revision 0, `disabled`, preview only and no application.
Battery control was shared and non-writable. No saved policy was used.

The recorder paired direct ACAD and UCSI reads with cached CLI responses at
nominal 250 ms intervals. Independent kernel and udev monitoring recorded
three ACAD changes each way. Times below are differences between first
observations, relative to the first sample of each new ACAD value. They are
not latency guarantees or measurements of when the connector moved.

| Direct ACAD change | First CLI response | Next reported state | Confirmation |
|---|---|---|---|
| Offline | Cached AC, age 3,041 ms | Battery after 2,073 ms | True on first battery report |
| Online | Cached battery, age 1,706 ms | AC pending after 3,561 ms | True after 8,650 ms total |

The two returning AC reports were **5,089 ms** apart. This meets the
4,000 ms minimum. `source_confirmed` describes the sampled supply, not an
instantaneous read. A client refresh does not force hardware discovery.
Generation 66 still routed power events to the masked legacy timer. The
observed behavior is consistent with the five-second fallback in
`crates/daemon/src/server.rs::run` and `Controller::sample`, not proof of
`nix/central.nix` → `power-event` → `power.sock` delivery on this laptop.
The disabled decision remained unchanged throughout, so use the separate
confirmation field rather than expecting a rule or workload to run.

Both UCSI inputs were offline in all recorded samples despite a UCSI change
notification. BAT1 reported discharging on battery, then not charging on AC;
the end threshold stayed at 80%. The NVIDIA display function stayed runtime
active. Its separate HDA function went from active to suspended on battery,
remained suspended at AC confirmation, was active on a later readback and
was suspended at final cleanup.
No causal attribution or playback result. No CPU, GPU, charge, firmware or
profile setting was requested. This does not test Managed application,
USB-C charging, sleep or recovery from a failed transaction.

The bounded unit and both recorders exited. The transient service was
unloaded, its runtime directory and both sockets were gone, and the original
legacy socket was still active with the same inode. Generation 66, all six
inactive runtime masks, Dedicated firmware flags 0/0, ACAD online, both UCSI
inputs offline, BAT1 100% not charging, the 80% threshold and Balanced profile
matched the preflight checks.

### Central udev delivery in the guest

The laptop's legacy timer does not call `tuf-controld power-event`. Calling
that command directly in `nix/test.nix` tests the socket but misses errors
in NixOS rule matching, the RUN executable or udev's execution context.

The Managed VM now boots with a **guest-only** ACPI table defining an
`ACPI0003` mains adapter named `ACAD`. The guest kernel's `ac` driver
registers the real power-supply device for the production `nix/central.nix`
rule. The adapter itself reports online; only the daemon's separate bound
fixture changes its source value. `udevadm trigger --action=change` on the
virtual device supplies a notification, not a requested state. This checks
that the daemon rereads its own inputs rather than trusting event data.

The guest restarts once during the existing one-time charge check, cancels
that session and starts another at 100%. It switches the fixture offline and
triggers the ACAD change. Restoration to 80% must be observed before five
seconds have elapsed **since before restart**, ruling out the normal fallback
interval. The test also requires the `unplugged` journal receipt and a
confirmed battery report. A second change back to AC must report pending
confirmation without reapplying the override. The separate burst test still
covers coalescing and the eventual AC decision. No host ACPI or udev rules
are changed. These are integration checks, not physical timing measurements.

## System wake

[Q157](../architecture/decisions.md#q157--resume-reconciliation) requires rediscovery, not blind reapplication. Previously `tuf-resample` used the same notification as udev. In `server::tests::activation::wake_invalidates_the_pre_sleep_selection_even_on_matching_ac`, a power → wake → power burst with identical AC before and after left the Desk selection eligible. Submitting the old manual request actually changed the synthetic profile from Balanced to Quiet. Matching endpoints do not establish uninterrupted supply during sleep.

The central NixOS sleep hook now sends `resume-event` on the existing root-only socket. Unlike best-effort udev notifications, a failed wake send is reported, with a two-second send timeout. `server::wait_for_power` retains a wake anywhere in the coalesced burst. On receipt, `Session::wake` treats supply continuity as unknown before resampling. The stale request is now refused without creating a cooling journal. Even a new manual selection cannot expose an activation until the current source is confirmed. `source_confirmed` reports this separately from cached coverage. Existing charge reconciliation and cooling and CPU drift checks still run.

In a replay event, optional `"wake": true` marks a wake **before** that event's source observation and any explicit change. It is not `{"action":"resume"}`, which only releases a pause. A wake ends a source-scoped selection. Pins, command previews and pause keep their normal precedence. Timed selections use the original boot-clock deadline. Battery is immediate; AC or USB-C needs a second observation at least four seconds later, even if the laptop slept longer. Neither wake nor expiry writes a workload or restores prior settings.

The controller VM invokes the real post-sleep unit between power events on fixed synthetic AC. The automation VM replays a 30-second sleep and confirmation. These do not exercise physical sleep, guarantee notification delivery before a concurrent client request, revoke an in-flight transaction or establish complete device readiness. No automatic workload writes.

## Cached domain coverage

Previously the controller could select Gaming without explaining that its CPU change had no eligible preview under the current cooling profile. The separate manual `policy plan` path reads hardware and resolves manual permissions. Calling it on every dashboard refresh would add device reads and could evaluate a different CO request. Instead `controller/automation.rs::coverage` uses the same `PolicyStore::plan_workload` with automatic safety restrictions and the decision's policy and supply. No additional hardware queries or state files are needed for this step.

When there is a selection, `coverage.blockers` lists missing required actions and preconditions; `optional_unavailable` is separate. `unchanged` lists domains with no requested action. Matched cooling ownership, a writable paired target and CPU preview settings are taken from the existing sample, requiring the same revision and power source. A missing or mismatched preview is not permission to act. GPU tuning and session display actions remain unmanaged by workload automation. Dynamic Boost remains manual. `coverage` is null when no workload wins. Both the dashboard and CLI use `central_lines`.

These are cached limitations, **not** a fresh execution plan or exclusive ownership check. An empty required-blocker list alone cannot enable activation. Only the [manual platform and cooling path](#manual-platform-and-cooling-activation) can set `activation_available: true`. The synthetic Managed CPU fixture selects Balanced with no required blocker, but Gaming has `cpu: backend unavailable` because the current cooling does not satisfy the CPU preview. The VM checks both explanations, matching dashboard data, and no SMU invocation or tuning journal. This does not grant command previews permission to change hardware or affect whether the unprivileged child can run.

## Sampling during a transaction

Legacy `nix/module.nix` restarts a four-second timer for power changes. The central udev and resume hooks in `nix/central.nix` instead notify `server::sample`, which coalesces bursts and rereads current facts. Previously `Controller::sample` returned success without doing anything if another request held the writer mutex. A consumed wakeup could then leave a source-scoped manual preview or a [one-time charge override](controller.md#one-time-full-charge) waiting for the periodic fallback.

The single sampling thread now waits for the current in-process writer and reconciles the latest state before returning to its event wait. It does not enqueue one operation per event, retry a failed hardware write, wait on another process's file lock, or change client admission. A poisoned writer returns an error. A stalled writer can still delay observation; an unplug and reconnect between actual reads can still be missed. This does not establish physical notification latency or enable automatic workload changes.

`power_sample_survives_a_busy_controller_writer` failed before the change because the only sample returned while the test still held the writer. With synthetic AC loss, a saved 80% limit, temporary 100% and a Gaming preview, the same sample after release observes battery, ends the override as `unplugged`, verifies 80% and clears the source-scoped preview. No second sample or timer tick is needed.

## One window sample

Previously `Session::explain` always supplied absent application facts. With `niriSession`, an explicit `tufctl explain --apps` or **Check Niri windows once** now asks the user agent for a single preview. No new service, launch hook, power-event action or recurring window poll. The display agent refuses while a display trial or interrupted recovery is outstanding. It requests the configured IDs and revision first; no configured IDs means no window query.

Reference: Niri v26.04 (`8ed0da44`, GPLv3, protocol observation only), `niri-ipc/src/lib.rs::{Request::Windows,Response::Windows,Window}`. `crates/session/src/niri.rs::applications` uses `app_id` and `is_focused` from one bounded reply; it does not combine two temporally different queries. Zero focused windows is valid. Multiple focused windows, invalid shape, timeout or changed policy revision fail the request. Null or unconfigured IDs contribute nothing. Multiple windows with one configured ID represent one open application. Matching is exact, not classification. This does not detect headless processes, recent focus or fullscreen. The invoking terminal or GUI may have focus.

The compositor supplies other fields including titles to the unprivileged agent. Only sorted, unique configured matches, configured focus if present, and revision go to the controller. These are user-supplied preview facts, **not** authorization or proof of execution. The controller validates membership and revision, evaluates existing restrictions and overrides and does not retain the sample. Reports expose rule and workload names, not window metadata. The GUI labels its last result separately from the unsampled dashboard. Automatic off still allows inspecting matches, not selecting a rule.

`nix/test-session.nix` exercises the packaged CLI, session service, synthetic compositor and central controller: a focused Writer matches both 80 and 20, the focused rule wins, unrelated metadata is absent and ordinary explanations are unchanged. The fixture counts window queries across normal display requests, pending and interrupted rollback. Rust tests also cover unconfigured IDs, duplicates, malformed focus, missing evidence, stale revisions and pause. No real windows are required.

## Delayed window check

With one immediate `Windows` query the invoking terminal or dashboard can win a focus rule instead of the application under test. `tufctl explain --apps --stable` and **Check twice after 3 s** wait three seconds in the client to allow a focus change without occupying `tuf-session`. The dashboard uses a separate dismissible task, not the controller's busy flag. Dismissal discards the result; an IPC request already sent may still finish. A changed preview context or lost controller clears the dashboard sample. The ordinary `--apps` check remains immediate.

The same Niri reference distinguishes `Window::is_focused` from the debounced, monotonic `focus_timestamp` used for recent windows. `src/niri.rs` can assign a timestamp immediately to a new window, so timestamp presence does not confirm sustained focus. The opt-in check compares two filtered `Windows` replies from the same compositor process. `niri::confirm` requires identical configured application sets and configured focus, with completions 500–1,500 ms apart on the boot clock. Individual reply deadlines are 700 ms. Only the second matching sample reaches the controller, which validates the policy revision. The session adds `application_interval_ms` and labels the report. These are preview facts, not authorization or continuous monitoring.

At `50e1fd6` the packaged guest accepted a Writer → unrelated window → Writer transition between matching endpoints. Niri v26.04 `niri-ipc/src/lib.rs::{Request::EventStream, Event}`, `state.rs::WindowsState` and `src/ipc/server.rs::ipc_refresh_windows` distinguish focus changes, complete replacements, opens, title changes and closes. Protocol behavior only; no upstream code copied. `crates/session/src/events.rs` now opens a separate same-compositor stream only for this opt-in check. It requires the initial `WindowsChanged` snapshot, compares configured running and focused applications after every relevant buffered event through the second sample and refuses a transient mismatch. Changes to titles, layouts or focus within the same configured application do not themselves invalidate an application match.

The stream also supplies unrelated events and private metadata. These are processed transiently in the unprivileged session, never forwarded to the controller or written to an activity log. State tracks local window numbers, configured IDs only and a focus number. Stream setup has a 500 ms deadline. The reader allows at most 512 frames, 256 KiB per line and 1 MiB total, with a bounded nonblocking drain. Missing state, partial data at drain, ambiguity, disconnect or overflow refuses the check rather than falling back to an unguarded result. Separate IPC sockets do not provide a synchronization barrier: delayed or unreported changes can still be missed. No persistent subscription.

The session VM expects exactly seven window requests and three streams: one ordinary sample, a matching pair with a title change, a rejected transient and a mismatched pair. It checks that private metadata is absent and the unsampled controller decision is unchanged. Session tests also reject changed running sets, invalid gaps, mismatched revisions and both pending and interrupted display trials. This does not verify physical focus timing or GUI interaction.

## Command lifetime

[Q144–145](../architecture/decisions.md#q144--headless-workload-detection) require a real unprivileged program and a temporary workload. Command-scoped hardware execution is unavailable, so the ordinary `run ID` syntax is deliberately rejected. `tufctl run --preview-workload ID -- PROGRAM [ARGS...]` runs **the actual program** with the caller's privileges, working directory, environment and standard streams. Only the workload is a preview. No implicit shell. Child arguments, including `--json`, are passed through without interpretation. A warning goes to stderr. Normal exits propagate the program's status, signal death uses 128 + signal, and launch/refusal errors exit 1. The command itself can have side effects; this is not a sandbox.

`crates/cli/src/main.rs::scoped` waits for an explicit Managed decision before launch. `tuf_protocol::command_preview` sends only a workload ID on the central socket. The daemon never receives a program or arguments and never launches a process. Root, Observe, an unknown workload, an existing command preview, a higher-priority override, recovery or exclusivity block admission. Pausing ordinary rules does not prohibit explicit commands. The session resolver uses current supply and automatic safety constraints. A manual override can supersede the command; releasing it while the wrapper remains restores the command preview.

`controller/automation.rs::State::reap` checks the Linux Unix socket for full disconnect on samples and before decisions. A half-close ends the request, not the preview. No worker is held for the program lifetime. Disconnect (including failed spawn, wrapper death and normal exit) drops the command at the next evaluation, which resolves the then-current policy, not a pre-launch snapshot. Revision changes invalidate the preview and controller restart drops it. Neither kills the command. No process tree tracking: descendants may outlive the wrapper. This lifetime is suitable for a preview, **not** for authorizing writes. No command history, pending marker or saved override is created.

`server::tests::command_scope_releases_on_disconnect_and_cannot_steal_a_pin` exercises supply change, competing preview, pin/release, pause, policy invalidation, a stale peer closing after replacement, and a broken recovery journal. `nix/test.nix` exercises the normal-user CLI, literal arguments, nested refusal, missing program, exit 37 and abrupt wrapper death. No performance workload or stress test is required.

### Admission during a legacy benchmark

The privileged `tuf-bench.py` takes the exclusive `/run/tuf-control.lock` before it calls `main`. That includes a period before the [interruption marker](benchmarks.md#interrupted-legacy-benchmark) exists. With only the file lock held, the socket regression in `command_scope_releases_on_disconnect_and_cannot_steal_a_pin` previously returned `decision.reason: command`. That authorizes the CLI to start a real program.

Managed `preview_action` now takes the same nonblocking transaction lock for command admission, including the marker check and scope registration. A busy lock leaves no scope. `nix/test.nix` exercises an ordinary user's `touch` under a separately held lock and checks that no file was created. Explanations and manual what-if actions are not launch requests and do not take this extra lock.

The lock is **not** held across client receipt, process creation or child execution. An unprivileged wrapper cannot hold up recovery for the life of an arbitrary program. This is an admission check, not end-to-end benchmark exclusivity or a way to stop an already running program.

## CPU session precedence

`nix build .#test-cpu` with an otherwise healthy battery fixture initially returned `disabled` after the guest applied Balanced. Cooling already refused changes. `Paths::cpu_options` sets `can_reduce` from `Journal::blocks` and returns a valid `restore` without an error for a restorable session. The preview previously checked CPU errors only. The isolated `restorable_cpu_sessions_block_even_without_an_error` regression failed on the same input without a cache, clock or client.

`controller::automation::restrictions` now gives an applied, restorable blocking CPU session exclusive precedence. Other blocking CPU sessions, including an incomplete reduction retaining its snapshot, require recovery. A historical `applied` label alone does not imply an active session. This consumes the existing passive status, not another SMU query. The guest checks command refusal before launch, controller restart, verified restore and the reduced-with-snapshot case. No changes to the CPU writer or recovery procedure.

## CPU benchmark exclusivity

Before the fix, a socket client held the first baseline permit and the process lock while `Explain` returned `disabled`. The writer already excluded new command previews and hardware transactions. The cached automation report did not reflect that exclusion.

`controller::benchmark::observe` now scopes `benchmark_active` to the locked starting window or supervised baseline. `controller::automation::restrictions` uses that live bit for both `Explain` and the dashboard status response. The resolver still prioritizes recovery. The shared explanation names the CPU session without implying that work started. This is not an inventory of legacy or arbitrary external work. A cached dashboard may miss a short session.

Socket tests check the first permit, both views, and a separate observation window; timeout, disconnect, incorrect acknowledgement, thermal cutoff and a changed battery state must release the flag with the locks. The synthetic disabled decision returns after the session. No preview is activated.

## Manual platform and cooling activation

[Q191–195](../architecture/decisions.md#q191--preflight-validation-before-every-transaction) require a complete plan, ownership and a recoverable transaction. Legacy `crates/daemon/src/main.rs::activate` accepts a profile or draft, snapshots multiple domains, runs the legacy machine and records an active profile for later restores. The Managed path deliberately **does not** invoke that machine, save an active profile or schedule a restore. Before this change `cooling workload ID --apply` could apply just the thermal portion of a larger profile. It still reports `workload_applied: false`. Only a separate confirmed `WorkloadActivate` can report a complete workload, and only if the existing verified thermal transaction covers all of it.

Example entry for the `workloads` object of a v2 store, not a full policy file:

```json
{
  "desk": {
    "name": "Desk",
    "required": ["platform", "cooling"],
    "base": {
      "platform": {"mode": "set", "value": "quiet"},
      "cooling": {"mode": "factory"},
      "cpu": {"mode": "unmanaged"},
      "gpu": {"mode": "unmanaged"},
      "display_hz": {"mode": "unmanaged"}
    }
  }
}
```

`core::automation::Simulation::activation` checks the **resolved** AC variant. It must be a saved, source-scoped manual selection, not a rule, default, command, pin or timed preview. No required domain outside platform and cooling, no Dynamic Boost request, no indirect preserve/stock action or optional tuning silently skipped. Unmanaged means no request, not proof of unchanged clocks or limits: platform changes themselves can affect firmware behavior. No SMU, GPU, display or charge command. An active command scope, one-time charge, unavailable charge ownership, recovery or an exclusive session prevents offering the action. No window sample can authorize it. A cached offer is not a write permit.

The dashboard binds confirmation to the full proposal. The CLI requires the workload ID and saved revision and obtains a fresh matching proposal from `Explain` on each invocation. Both use the trusted central socket. Under the writer and process locks `Controller::activate` checks legacy interruption and undervolt markers, refreshes observations, recomputes the current decision and compares the complete expected proposal, including source, revision, observed fan tables and target. `Paths::thermal_locked` checks the policy again and uses the [existing thermal transaction](cooling.md) for writer and source checks, journal, paired readback and bounded failure recovery. No second writer or replay on power events, resume, shutdown or restart. A matching target returns `changed: false`. The transaction receipt is not ongoing ownership, fan motion or a guarantee that settings will persist. The preview and its lifetime do not own a restoration job.

Tests: `server/tests/activation.rs` uses an AC variant overriding Balanced to Quiet. It covers wrong mode, forged target, competing lock, stale revision and fan context, interruption, manual release, pin, timer, AC loss and return, successful receipt and no-op readback. `nix/test-cpu.nix` checks the installed unprivileged CLI with a synthetic Desk entry, refusal without selection, ID and revision mismatches, no writes on preview, Balanced → Quiet, unchanged repeat, release without restore and explicit return to factory Balanced. The guest checks that no SMU call or CPU journal appears. GUI coverage checks proposal matching and permissions, not physical clicks. No laptop workload activation, automatic switching or cross-domain restoration verified.


## Manual activation explanations

`coverage.blockers` describes the cached domain plan, not permission to start
a transaction. In the Managed guest a pinned Desk preview had an empty list
but no proposal. Neither client said why. `coverage.activation_blocker` now
reports the first unmet manual requirement for a selected workload. It is
absent when a proposal is available. If nothing is selected `coverage` stays
null; use the decision reason instead.

`State::eligibility` checks confirmation, persistence, command and window
preview context. `controller::automation::activation` checks Managed ownership
and the cached thermal target. `Simulation::activation` checks the selection
and **resolved** variant. For example, pinned or timed Desk is preview only;
source-scoped Balanced requests CPU control and cannot be partially applied.
No extra probes, policy writes or new eligible domains were added.

Quick Settings and `tufctl explain` use `central_lines`. Both the CLI and
the daemon use `selected_activation` to distinguish a changed policy revision,
a different selection and an unavailable proposal. The daemon still refreshes
and compares the entire proposal under the transaction lock. A changed target
or observation requires review, not an automatic retry.

`server/tests/activation.rs` exercises stale requests and wake confirmation.
`nix/test-cpu.nix` checks explanations and CLI refusals before applying the
eligible Desk variant. GUI permission tests reject a contradictory proposal;
the guest does not physically operate Quick Settings or the laptop.

## Session conflicts before selection

When a recovery or exclusive session wins, there is no selected workload
and therefore no `coverage.activation_blocker`. Previously an unreadable
Dynamic Boost journal returned only `recovery`, and an attempt to apply a
saved selection could say that the workload was not selected. The controller
now reports the first relevant `session_blocker` from the same facts that
produce `Restrictions`. Charging, CPU, cooling and Dynamic Boost recovery
still take priority over active trials and CPU sessions. The benchmark bit
and legacy benchmark marker are reported separately. This is not a scan for
external processes. No new hardware query or policy writer is involved.

`central_lines` supplies Quick Settings and `tufctl explain` with the same
message. `selected_activation` names conflicts before testing the selected
ID, without returning journal contents. The daemon still checks the writer
lock, unresolved trial, current observations and complete proposal before a
write. A restored trial is not an activation or an automatic retry.

The `test-powerd` guest uses a synthetic battery to isolate the service trial
from charge recovery. It checks running → exclusive, verified restoration →
no trial blocker, and unverified restoration → recovery. `test-cpu` checks
manual CPU and retained-snapshot refusals. Socket tests exercise a held
benchmark permit and a malformed trial journal after a valid proposal.
No live trial, performance comparison or physical restoration is implied.

## Opt-in Niri window watch

The previous one-shot and delayed checks could not follow a change after
their final sample. `tufctl explain --apps --watch` and Quick Settings now
open a **preview-only** watch. No subscription starts at login or on a
normal status request. `--json` and non-terminal output emit one JSON
object per line. Stop with Ctrl+C, **Stop window check**, or by leaving
Quick Settings. This is current state, not a history of every focus event.

The reference is Niri v26.04 `8ed0da44`, `niri-ipc/src/lib.rs` (`EventStream`
and window variants), `niri-ipc/src/state.rs` (`WindowsState`) and
`src/ipc/server.rs`. The existing independent Rust reader extends
`crates/session/src/events.rs::Monitor` rather than copying GPL code.
After `Handled` and an initial `WindowsChanged`, it tracks opens/changes,
focus, closes and replacement snapshots. It ignores unrelated events and
stops on unknown window changes or inconsistent IDs. It drains pending
updates before publishing so rapid changes can coalesce. A watch is **not**
a guarantee that focus held for the interval; use the delayed check for that.

`crates/session/src/watch.rs` keeps one user-scoped connection, separate
from display rollback work. A second watch is refused. Each client request
returns one preview on a configured change or after two seconds to recheck
cached controller state and policy. No repeated `Windows` queries. At most
4,096 window keys, 512 frames and 1 MiB per observation, 256 KiB per frame.
A slow or disconnected reader cannot queue unbounded replies. Only window
keys, configured matches and the focused key survive parsing in the session
worker. Titles, PIDs and other application names are not sent to the daemon.
No window evidence is persisted or mixed into ordinary `explain`.

`ApplicationRules` provides a revision; every `ExplainApps` still checks it.
Stale policy, a long interruption, a broken event stream or a display trial
ends the watch. Start a new watch after a compositor restart to bind a new
peer and snapshot. No automatic retry, implicit focus action, activation
proposal or hardware change. The session worker does not run as root.

`nix/test-session.nix` uses the packaged CLI, user agent and controller.
The synthetic focused Writer → unconfigured focus → last Writer closed →
new focused Writer sequence produced `front` → `opened` → no matching rule
→ `front`. Ordinary status stayed independent. The guest rejected a second
watch, dropped the first on compositor exit, verified a different PID with
unchanged outputs and started a fresh watch. Policy change and display trial
terminated later watches. The three subscriptions added no `Windows` requests
or display commands. Full display snapshot rollback, interrupted trial refusal
and timeout restoration still passed. This is not live Niri or GUI evidence.

## One-use workload restore

The original Desk guest had only `cooling factory balanced --apply` after
release. That was a new request, not rollback of the preceding transaction,
and would not restore a user's custom curve. `server/tests/activation.rs`
reproduced the missing offer. [Q194](../architecture/decisions.md#q194--per-domain-rollback)
requires domain-specific recovery. Only the already supported manual platform
and cooling workload is eligible. Release, pause, unplug, expiry and undoing
a *policy edit* still do not apply a restore.

`Controller::activate` retains one volatile offer after a changed, verified
transaction. No-op activation does not overwrite the existing offer. The
receipt ID identifies the offer, not permission to write. `tufctl explain`
and Quick Settings show availability. Preview using `tufctl workload restore
RESTORE_ID` (no `--apply`). Review the previous profile, both fan enables,
temperatures and raw PWM values. An explicit `--apply` or a second GUI
confirmation submits the complete offer. It is not a CPU, GPU, charge or
display transaction and does not modify the manual selection or saved policy.

`automation/restore.rs` rechecks the AC source, freshness, revision, session
conflicts, observed target and verified journal under the existing locks.
The server takes the original snapshot from its own offer, not the client.
No restore survives daemon restart or wake; another direct cooling request,
source change, lost ownership, drift or a changed policy can invalidate it.
If the ID is missing or stale, inspect current settings and recovery state.
Never copy back a journal or automatically retry. An offer is consumed before
attempting the transaction, not recreated from a journal after interruption.

`State::restore_target` permits factory cooling or a pair of custom fans
that round-trip through validated policy curves to exactly the original PWM
values. Mixed enables, unsafe points and lossy conversion are not accepted.
`Paths::apply_thermal` checks boot, source, journal, device identity, current
readback and the full resolved target including inactive tables before
writing. The same two-fan transaction, failure recovery and pending journal
rules apply. Matching final settings are not verified physical fan response.

Tests cover factory and custom snapshots, changed ID or target, one-use
replay, wake, restart, boot change, source loss, benchmark marker, stale
revision, incomplete journal and drift. Quick Settings permission tests use
both cache ages and the exact offer. `test-cpu` exercises the packaged CLI
preview, busy lock, released selection, restore and replay refusal without
SMU activity. No live activation, restore or GUI clicks.
