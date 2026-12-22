# M8 worktree handoff (`m8-graphics`)

Based on `5b0c2ba` alongside `central-control`. Use `HANDOFF.md` on the target
for the deployed state. This branch has not been deployed. Do not treat VM
receipts as physical approval or a reason to schedule another reboot.

## Review follow-up

- `24ba416`: enable-only recovery now pins an empty FA507UI bridge and bus
  before the request and checks both firmware flags independently from PCI
  rediscovery. Shared single-use permit checks. Recovery, guarded PCI and
  supergfx return VMs passed; 233 workspace and 44 overlapping guest tests.
- Managed switching is default off. Both directions require the pinned staging
  executable, root bus owner and systemd identity, matching firmware, no
  interrupted benchmark or legacy transaction, and a corroborated pending
  target and attempt. `test-graphics`, `test-supergfx`, `test-supergfx-switch`
  passed, including the false backend and interrupted benchmark cases. 234
  workspace tests. The normal recovery consoles mask these services.
- V/F is an **offline model and read-only journal guard**, not a deployed
  lease or durable write transaction. Only P0 offset proposals with matching
  revisions and nonzero independent before-evidence are modeled. Production
  inspects private journals; save/archive are test fixtures only. No LACT
  write or auto-rollback is exposed; backend exclusivity remains unproven.

## Physical boundary

No host changes. The guarded QEMU PCI implementation does not apply to the
physical pair. See `docs/evidence/graphics.md` for the single pooled session
constraint. Do not arm a partial trial, automatically merge, or assume the
previous five-console route proves Integrated persistence. Recheck the
combined tree against the current central branch before any merge decision.

## Pooled trial candidate

The operator added **one** iGPU-only reboot, keeping a single trip. Follow
[the six-stage plan](docs/evidence/graphics.md#one-six-stage-session-boundary).
The isolated AMD console first verifies PCI rediscovery and live Hybrid ↔ Eco
with independent review. Only then may a separate third removal hold Eco for
stage 4. Use fresh enable-only consent after verification, not an automatic
replay. Keep stages 5 and 6 for normal Hybrid and Dedicated comparisons.
The VM uses synthetic attributes; physical persistence, enable and driver
return remain unverified. No host or EFI changes. No deployment or merge.
Do not reuse old operator helpers. A missing bridge after firmware disable
blocks the current recovery path; resolve fallback before a physical trial.

## Interactive acceptance checkpoints

Resume from the latest committed [round log](docs/evidence/m8-rounds.md).
The operator requests a commit per round. The managed itinerary supersedes
BIOS as the intended primary path only if all the new gates pass before entry.
Round 0 is read-only; the session is not armed.

The [missing-bridge exception](docs/evidence/graphics.md#emergency-return-with-no-visible-bridge)
now has an isolated VM rehearsal. It is not physical recovery evidence and
never weakens ordinary `enable-dgpu`. No live request or reboot occurred.

[Post-boot review](docs/evidence/graphics.md#reviewed-mux-return) now uses
the packaged root-only CLI and pinned controller after each simulated MUX
reboot, not a test driver moving the journal. Review PCI and dGPU records
before any new staging request. No automatic clearance or live transition.

Round 0 [offline checkpoint](docs/evidence/m8-rounds.md#round-0--offline-admission-checkpoint):
`0dc2a22`, `7a563a1` and standalone Managed consoles verified against
`3cd2a99`. Four images built, not installed or protected by temporary GC
roots. Private admission still outstanding; non-interactive sudo unavailable.
No merge, host configuration change or hardware operation. Resume on this
branch and commit the sanitized result of every supervised round.

Round 0 [privileged preflight](docs/evidence/m8-rounds.md#round-0--privileged-read-only-preflight)
passed via desktop `pkexec`, superseding the sudo blocker. No backup or boot
changes yet. Stay on generation 66 until preparation is authorized and checked.

**Current: [Round 0 armed for Round 1](docs/evidence/m8-rounds.md#round-0--armed-for-round-1).**
Supersedes the unarmed notes above. EFI one-shot Managed Dedicated; temporary
normal SAFE fallback. No reboot yet. No `tuf-check` installed. No live GPU
operation authorized. Resume on `m8-graphics`, check the actual boot and
commit each round, even on a stop. Use `pkexec` on the desktop; a text console
may instead require the operator's local sudo authentication.

**Current: [Round 1 Dedicated, paused before backend start](docs/evidence/m8-rounds.md#round-1--managed-dedicated-before-backend-start).**
The one-shot was consumed. SAFE is the fallback. Tty1 launches Niri on login;
use tty2 after normal logout. Recheck the actual session count before any
request. No backend start, MUX switch or next one-shot yet. Keep AC and the
original external connection until instructed. No old helper.

**Round 1 [tty2 logout confirmed](docs/evidence/m8-rounds.md#round-1--tty2-after-normal-logout).**
Zero graphical sessions. Awaiting operator-authorized start of the pinned
Dedicated backend only. No MUX or next boot request; SAFE remains default.

**Round 1 [patched backend running](docs/evidence/m8-rounds.md#round-1--pinned-backend-started-no-mux-request).**
No pending switch. Hybrid eligible but not yet authorized. SAFE remains the
default, no next one-shot. Keep commits local until GitHub authentication
returns; push the accumulated checkpoints on this branch then.

**Current: [Round 1 MUX attempt unresolved](docs/evidence/m8-rounds.md#round-1--hybrid-requested-once-outcome-unresolved).**
One authorized write acknowledged, reads still 0/0. No receipt. No retry,
journal removal, service restart or manual BIOS change. SAFE default retained;
no one-shot. Next boot is a recovery observation on tty2, not a confirmed
Hybrid transition. No more graphics changes authorized. Local commits await
restored GitHub authentication.

**Current: [Round 2 SAFE confirmed Hybrid](docs/evidence/m8-rounds.md#round-2--safe-boot-confirms-hybrid-after-one-controller-request).**
Firmware 1/0, AMD eDP-2 and fb0, NVIDIA DP-1 connected but disabled. Hybrid
one-shot armed, SAFE default. No new switch; preserve Round 1 journal for
explicit Managed review. Next Round 3 Managed Hybrid (tty2, AC and original
monitor connection), then 4 AMD trials, 5 persistence, 6 Hybrid restoration,
7 Dedicated restoration and 8 desktop if eligible. No automatic progression.

**Current: [Round 3 Managed Hybrid before review](docs/evidence/m8-rounds.md#round-3--managed-hybrid-before-journal-review).**
SAFE comparison passed. Backend not started, Round 1 attempt preserved,
no one-shot. Await operator panel confirmation and approval for pinned
backend start and guarded journal review. Keep AC and monitor connected.

**Round 3 [Hybrid review complete](docs/evidence/m8-rounds.md#round-3--hybrid-journal-reconciled).**
Pinned backend active and idle, prior attempt archived via the controller.
Await external cable disconnection on AC before arming AMD once. SAFE
default, no one-shot yet. Keep hands-on PCI and firmware gates separate.

**Current: [Round 3 complete, AMD one-shot armed](docs/evidence/m8-rounds.md#round-3--amd-console-armed-for-round-4).**
Monitor disconnected. Next login on tty2, AC connected. SAFE default.
Round 4 is isolated AMD display in Hybrid, not Eco. No PCI or firmware
operation authorized yet. Verify the actual environment before proceeding.

**Current: [Round 4 AMD baseline verified](docs/evidence/m8-rounds.md#round-4--isolated-amd-baseline-before-any-pci-request).**
Hybrid 1/0, AMD eDP-1, NVIDIA display unbound, audio suspended. SAFE default,
no one-shot. Await operator panel confirmation and PCI-only approval. No
trial started. Keep AC connected and monitor disconnected.

**Current: [Round 4A PCI-only return verified](docs/evidence/m8-rounds.md#round-4a--physical-pci-only-return-verified).**
Both NVIDIA functions returned; retained HDA teardown warning. Stay on this
AMD boot, AC connected, monitor disconnected. Preserve intent, observation
and claim. No firmware authorization or permit yet. Confirm panel usability
and obtain separate consent for Round 4B before any further trial.

**STOP — [Round 4B incomplete, SAFE recovery next](docs/evidence/m8-rounds.md#round-4b--live-disable-observed-pci-return-failed-safe-recovery-next).**
Firmware disable 0 → 1 → 0, MUX Hybrid. Both NVIDIA PCI functions absent,
bridge present but no link. AMD panel usable. Intent retained, no receipt.
No retry or Eco hold. Round 5 is SAFE recovery observation, not persistence.
No one-shot. Keep AC connected and the external monitor disconnected.
Use tty2, no BIOS edits.

[Round 4B brightness clarification](docs/evidence/m8-rounds.md#round-4b--operator-clarification-on-brightness):
operator pressed brightness keys; panel looked stuck at maximum despite
20/200 reported. Check visible brightness and provider on SAFE along with
PCI recovery. The initial link failure preceded the brightness errors.

**Current: [Round 5 SAFE recovery confirmed](docs/evidence/m8-rounds.md#round-5--reboot-restored-the-nvidia-pair-live-cycle-still-failed).**
All 45 PCI rows and both NVIDIA drivers returned on reboot; firmware 1/0.
4B remains a failed live return. Preserve the interruption record; no retry.
Backlight reads 20/200, EDP1/BRTN recurred. Await visual confirmation and
review before further changes. AC connected, monitor off cable, SAFE default,
no one-shot. No automatic advance.

**Round 5 [visual brightness normal, tty2 hotkeys ineffective](docs/evidence/m8-rounds.md#round-5--normal-visible-level-brightness-keys-ineffective-on-tty2).**
Niri/Noctalia inactive; ACPI brightness error recurred. No brightness write.
SAFE still selected and default. Preserve the Round 4B failed-return record
pending explicit review; do not retry the firmware cycle.

**Current: [Round 5 review complete, Round 6 Hybrid armed](docs/evidence/m8-rounds.md#round-5--reviewed-failed-live-return-and-armed-managed-hybrid).**
Preserved failed 4B records and separate reboot recovery review in the
private Round 0 backup. EFI one-shot Hybrid, SAFE default. Next: tty2, AC
connected, monitor disconnected. No backend start or MUX change authorized.
Do not retry Eco. Keep the private archive through cleanup.

**Current: [Round 6 Managed Hybrid baseline verified](docs/evidence/m8-rounds.md#round-6--managed-hybrid-recovery-baseline).**
Matches unplugged Round 3 and SAFE Round 5. On tty2, AC connected and monitor
disconnected. SAFE fallback, no one-shot. Await authorized backend start;
no MUX switch yet. Preserve both recovery archive copies. Local commits await
desktop authentication.

**Current: [Round 6 pinned backend active](docs/evidence/m8-rounds.md#round-6--hybrid-backend-started-dedicated-eligible).**
Dedicated eligible, not requested. Await separate authorization. Remain on
tty2 with AC connected, monitor disconnected and SAFE default. No one-shot.

**Current: [Round 6 Dedicated request unresolved](docs/evidence/m8-rounds.md#round-6--dedicated-requested-once-not-yet-verified).**
One acknowledged write of 0, both MUX reads still 1. Attempt retained.
No retry. Round 7 SAFE next, no one-shot; AC on, monitor disconnected,
tty2. Check both firmware views and actual panel before deciding next steps.
Preserve the failed Eco archive and all unsynced local commits.

**Current: [Round 7 SAFE verifies Dedicated](docs/evidence/m8-rounds.md#round-7--safe-confirms-dedicated-after-one-controller-request).**
Both directions verified after reboot, not on immediate readback. Round 6
attempt intact. SAFE default, no one-shot. Dedicated guard checked only.
Await approval for two additional supervised boots, Managed Dedicated backend
start and review, then original desktop return. No repeat MUX or Eco request.

**Current: [Round 7 complete, Managed Dedicated armed](docs/evidence/m8-rounds.md#round-7--managed-dedicated-one-shot-armed).**
Operator approved Rounds 8–9, temporary selections, pinned Dedicated startup,
guarded review and cleanup. AC on, monitor disconnected until Round 8 checks,
tty2. No automatic reboot or new GPU write. SAFE default. Preserve Round 6
attempt for review and retain the failure archive.

**Current: [Round 8 Dedicated reconciliation passed](docs/evidence/m8-rounds.md#round-8--managed-dedicated-reconciliation-passed).**
Both controller MUX directions are physically verified and journal-reviewed.
SAFE default, no one-shot. Reconnect the original external monitor cable and
report the DP route before final desktop preparation. Preserve the Round 4B
archive. One final boot remains after route verification.

**Round 8 [monitor route restored](docs/evidence/m8-rounds.md#round-8--original-external-monitor-route-restored).**
NVIDIA eDP-1 and DP-1 active, only expected DP hotplug delta. Prepare the
final existing six-mask desktop boot. Keep SAFE until final selection,
retain the failed live archive and both MUX review records through cleanup.

**Current: [final six-mask desktop armed](docs/evidence/m8-rounds.md#round-8--final-six-mask-desktop-armed).**
Original monitor route restored. One-shot `TUF RETURN 66 - six masks`, SAFE
default. Reboot once, then resume at Round 9 for desktop comparison,
brightness verification, cleanup and final local commit/push attempt.

**Current: [Round 9 desktop returned](docs/evidence/m8-rounds.md#round-9--original-six-mask-desktop-returned).**
Original desktop active, both NVIDIA displays restored, threshold 80%.
Cleanup is the only remaining physical-session action. Preserve the failed
live archive; remove only owned temporary boot files, AMD initrd and roots.

**M8 physical session complete: [cleanup verified](docs/evidence/m8-rounds.md#round-9--cleanup-complete).**
Generation 66 six-mask desktop, Dedicated, both NVIDIA displays, AC and 80%
threshold restored. Temporary entries, AMD initrd, roots and one-shot removed;
original return entry and loader hashes verified. Private backup and failed
live Eco archive retained. Push the 23 local M8 commits when auth is
available. M8 results: MUX both directions verified after reboot; PCI removal
and scoped rediscovery passed; live disable/return failed and recovered after
reboot; brightness limitations recorded. No more physical M8 actions.
