# M8 supervised acceptance log — FA507UI.313

This is an itinerary, not boot or hardware authorization. One supervised
session, seven planned restarts from the desktop, with a check-in at each
boot. Prefer the managed controller for the two MUX requests **only** after
its candidate, receipt reconciliation and independent fallback are reviewed.
Otherwise stop and report the exclusion before starting. BIOS is the fallback,
not a substitute for controller evidence. The [Eco and recovery checks](graphics.md#one-six-stage-session-boundary)
still apply. No automatic progression. Never repeat an interrupted request.

| Round | Environment | Evidence required before leaving |
|---|---|---|
| 0 | Original Dedicated desktop | Read-only baseline, private backup and fallback review before arming |
| 1 | Managed Dedicated console | Pinned backend, zero graphical sessions, owner checks, explicit Hybrid staging and pending receipt |
| 2 | Managed Hybrid | Verify physical route, both drivers, audio, power and first MUX journal; review before archive |
| 3 | Isolated AMD console | PCI return, live Eco return, then optional Eco hold, each independently reviewed and authorized |
| 4 | Isolated AMD after reboot | Observe persistence before any change. Fresh enable-only recovery if needed; never force Dedicated |
| 5 | Managed Hybrid | Compare to 2, review recovery records, then separately approve Dedicated staging |
| 6 | Managed Dedicated | Verify route, drivers, second journal and comparison to 1; review before archive |
| 7 | Original six-mask desktop | Compare to 0, verify cleanup, original boot default and any outstanding recovery |

At each check-in, capture the observed mode, differences, failed or skipped
checks, temporary changes, recovery status and next safe step. Append a
sanitized entry and commit it on `m8-graphics` before moving on, including
when a step stops. Push each verified commit when connected. Keep raw boot IDs,
journals, private backups and identifiers off Git. A commit never grants a
permit. Never delay urgent recovery to finish a commit. Audibility needs a
person. Playback, suspend, stress and tuning require separate approval; no
V/F writer is available. No automatic logout, reboot or additional trial.

## Round 0 — preliminary desktop readback

Running, booted and selected system profiles matched generation 66. The
installed daemon is the generation 66 build, not this branch. Six boot masks
(asusd, asus-shutdown, lactd, tuf-initialize, tuf-restore and tuf-power.timer)
were present. AC online, threshold 80%. Both firmware views: MUX 0, disable 0.
NVIDIA eDP-1 and DP-1 connected and enabled; NVIDIA framebuffer. AMD 1022:14ed
upstream bridge and bus 01 present. All six sampled PCI functions used `auto`.
NVIDIA 2860 active on nvidia; 22bd suspended on snd_hda_intel, playback
3/7/8/9. AMD 1900 active on amdgpu; peers 1640 and 15e3 suspended on
snd_hda_intel, playback 3 and playback/capture 0 respectively. Registration
is not playback. No hardware or host changes. No new boot entry or consent.
Next: prepare and rehearse fallback and Managed MUX reconciliation offline;
refresh the baseline and check private recovery state before live admission.

## Round 0 — offline admission checkpoint

This is **not** a boot receipt. The simulated integration with central-control
`3cd2a99` passed source, format, strict Clippy, 295 workspace tests, 44
overlapping guest tests, release, flake and package checks. Ten distinct VM
suites passed: controller, graphics, supergfx-switch, supergfx-return, pair,
recovery, guarded-pci, audio-isolation and both source-mode MUX consoles.
The combined daemon and recovery executable were checked in four offline
images: Managed Dedicated, Managed Hybrid, normal isolated recovery and
AMD-only isolated trial. All match the running kernel and six masks; the
AMD candidate has its own initrd and NVIDIA driver exclusion. The normal
recovery and Managed candidates match the generation 66 initrd and modules.

`nix/mux-console.nix` is opt-in, separate from normal deployment. Both
Managed images require their own kernel flag, boot to a text console, mask
competing writers and leave the pinned backend stopped until explicit
start. The daemon has protected kernel tunables. The staging unit sees a
source-specific immutable configuration over `/etc/supergfxd.conf` only
inside its namespace, and read-only sysfs except for the WMI MUX attribute.
The VMs checked mount permissions, refusal of the opposite firmware state,
unchanged unrelated host configuration and one synthetic switch each.
Review both directions using [the post-boot procedure](graphics.md#reviewed-mux-return).

Desktop readback still matched round 0 (AC, 80%, Dedicated, both displays,
NVIDIA audio suspended). No live actions. Non-interactive sudo was unavailable;
private journals, boot entries, backup and rollback are **not** verified for
this attempt. No trial entry, helper or permit installed. Do not reboot for
this session yet. Next: authorized private preflight, independent fallback
review and fresh backup before staging any temporary boot changes. A failed
flag clear is not covered by the VM success case. Stay on AMD, stop and
review rather than retry, rescan globally or force Dedicated.

## Round 0 — privileged read-only preflight

Desktop authentication via `pkexec` succeeded. Generation 66 was running,
booted and selected by the system profile; AC online, FA507UI.313, both
firmware views Dedicated with dGPU enabled. No listed interruption markers,
MUX permit or attempt, prior PCI recovery directory or old helper found.
Journal stages: battery verified (no full-charge record), CPU and powerd
restored, cooling, brightness and overdrive verified, RGB accepted only.
These are recorded stages, not fresh hardware readback of each setting.

The default 66, selected six-mask return and fallback 65 kernel and initrd
matched their store files. The selected entry masks matched the six running
masks. No EFI default or one-shot override detected. `bootctl` warned about
existing generation version strings but accepted the entries. No boot test,
backup, GC root, service or hardware change. Next: obtain explicit permission
for a private backup, temporary boot preparation and cleanup. Recheck before
arming; keep MUX and PCI/firmware requests separately gated at each round.

## Round 0 — armed for Round 1

The operator authorized a fresh private backup, temporary boot preparation,
GC roots, seven supervised restarts and cleanup. No MUX, PCI, firmware,
tuning, stress, playback or suspend operation is authorized by this step.
The user initiates the reboot after saving work. Do not run an old helper.

- Verified 25 private archive entries against the original state and 13
  original loader files against checksums. Original default: generation 66,
  no EFI default or one-shot override. Fallback 65 and six-mask return 66
  verified. No boot-specific markers may be replayed from the backup.
- Revalidated the four combined images. Tested menu generation, refusal of
  an incorrect default and refusal to overwrite existing files offline.
  Added four temporary GC roots, a separate AMD initrd, and **only** the
  SAFE and DEDICATED entries. Hybrid and AMD entry definitions are in the
  private plan, not selectable yet. Publish only after the appropriate
  checks. The original entries and loader configuration remain unchanged.
- Independent root readback confirmed the archive, original boot hashes,
  kernel and initrd pairs, GC roots, entry contents and both EFI variables.
  `tuf-m8-safe-66.conf` is the temporary default; the next boot only is
  `tuf-m8-dedicated-66.conf`. Running `tuf-return-66.conf`, AC, firmware 0/0,
  NVIDIA display active, NVIDIA audio suspended. No reboot, service start,
  GPU write, permit or pending M8 transaction in this round.
- Resume using the ignored local `target/m8/round0-preflight/live/` in the
  **central-control worktree**. `backup.result` points to the private archive;
  its `plan/paths` maps entry names, closures and GC roots. Keep all private
  files off Git. At cleanup verify the saved manifest before removing only
  owned temporary entries, initrd, overrides and roots; retain the archive.
- Round 1: keep AC and the original monitor route. Check the actual boot,
  consumed one-shot, SAFE fallback, service isolation, firmware, both routes,
  PCI/audio and no graphical sessions. The patched backend starts only by
  explicit request. Obtain separate consent before service start and staging
  Hybrid. No automatic advance. If SAFE boots instead, stop there and review.

## Round 1 — Managed Dedicated, before backend start

The selected `tuf-m8-dedicated-66.conf` boot and running closure match the
planned Dedicated image. The one-shot was consumed; `tuf-m8-safe-66.conf`
remains the EFI default. System profile 66, all four GC roots, six original
masks and 14 console writer exclusions confirmed. Managed controller running
from the combined package; no pending graphics job. The pinned Dedicated
backend is configured but **has not started**. No live service or hardware
request made during inspection.

AC, FA507UI.313, WMI and Armoury MUX/disable 0/0. NVIDIA fb0, eDP-1 and DP-1
connected and enabled (2560×1440 at approximately 165 and 180 Hz respectively).
Bridge 1022:14ed, secondary/subordinate 01/01, only 2860 and 22bd present.
NVIDIA active on nvidia, audio suspended on snd_hda_intel with runtime link 1
and playback 3/7/8/9. Both AMD HDA peers suspended with unchanged endpoints.
AMD GPU active, power control `on` versus desktop `auto`; threshold 100%
versus desktop 80%. Compare again on return, do not normalize. PCI INT A
routing messages on 00:08.2 and the two NVIDIA SBIOS query warnings also
occurred on the preceding desktop boot. No observed Xid or GPU reset.
Private 45-function PCI, route, audio and controller snapshots are under
`live/round1` in the ignored preparation directory from Round 0.

**Hold before switching.** Despite multi-user.target and no display manager,
the installed Zsh login profile executes `niri-session` on tty1. Logind and
both packaged `tufctl gpu status` samples show one Wayland session and
`can_switch=false`. The backend is absent too, so this is not a single-cause
refusal test. Switching VTs alone leaves the session online. Save work and
log out of Niri normally, then use tty2 for the rest of this boot and for
future text-only logins. Verify zero graphical sessions before separately
approved backend start and MUX staging. No reboot or BIOS change needed now.

### Round 1 — first tty2 check, same boot

TTY2 is the active text login and hosts the conversation. TTY1 remains an
**online** Wayland user session with Niri and Xwayland running. Both fresh
controller reads still count one graphical session. The 45 PCI rows, PCM
registrations, both NVIDIA routes, firmware 0/0 and SAFE fallback match the
pre-switch observations. No new one-shot, backend start or MUX request.
Leave tty2 logged in, save desktop work and quit Niri from the graphical
session. Return to the existing tty2 session without logging back into tty1.
Check for zero graphical sessions before proceeding.

### Round 1 — tty2 after normal logout

Same Managed Dedicated boot. Logind reports only the tty2 user login and
the user manager. Niri and graphical-session.target are inactive. Wayland
socket files remain but there are no Wayland or X11 listeners. Both packaged
GPU samples count zero graphical sessions; the session count is the only
change from the first sample after excluding AMD sensor readings. The 45 PCI
rows, PCM registrations, framebuffer, eDP-1 and DP-1 still match. AC online,
firmware 0/0, no queued graphics jobs, SAFE default, no EFI one-shot.

The installed staging source matches the patched readback and permit code.
The service is inactive with the Dedicated configuration and no restart;
`can_switch=false` is expected. No service start, MUX request or boot change.
Next: ask the operator to authorize and start only the pinned supergfxd unit
on this text console. Verify the live D-Bus owner, service identity, device
and session state before requesting separate approval to stage Hybrid.

### Round 1 — pinned backend started, no MUX request

The operator authorized starting `supergfxd.service` only. The service
started once on the same Managed Dedicated boot, without a restart. The
unique root D-Bus owner matched the systemd main PID and cgroup. Independent
readback matched the pinned FA507UI executable and immutable Dedicated
configuration. The service sees read-only `/sys`, a writable WMI MUX
attribute and a read-only configuration mount. No permit, attempt, unresolved
MUX journal or checked legacy, benchmark or PCI interruption marker present.

Both packaged controller samples reported Nvidia, configured and reported
AsusMuxDgpu, no pending target, action Nothing, zero graphical sessions,
no service jobs and `can_switch=true` for Hybrid only. Both firmware views
remain 0/0. The 45 PCI rows, runtime policies, audio registrations, framebuffer
and both NVIDIA routes match the earlier sample. NVIDIA active, audio
suspended, runtime dependency enabled. No observed power transition. No NVML
helper start, MUX request, PCI operation, boot selection change or reboot.

SAFE remains the default with no one-shot. Next: explicit authorization for
one controller request to stage Hybrid. Verify the attempt and consumed
permit, pending target and both firmware views before selecting the Hybrid
boot. No blind retry. Physical panel routing must be checked after reboot.

### Round 1 — Hybrid requested once, outcome unresolved

The operator authorized one controller Dedicated → Hybrid request. Before
it, both firmware views were 0/0, both NVIDIA displays enabled, AC online,
zero graphical sessions, pinned owner stable and Hybrid the sole eligible
target. Verified backup, loader hashes, all four roots, kernels and initrds.
No prior marker. At 12:42:12 WIB on 2026-12-22 the packaged `tufctl gpu
switch hybrid --confirm --json` returned exit 1, `MUX staging unverified`.
**Do not retry.** The pinned service logged one `AsusMuxIgpu` write of 1,
then `FA507UI staging refused`. The permit was consumed. The private runtime
attempt matches this boot, owner and Hybrid. The persistent journal matches
this boot, source AsusMuxDgpu, target Hybrid and stage attempted. Preserve it.

The `special_asus.rs::asus_gpu_toggle` log confirms `write_all` returned Ok,
not the value of a subsequent read. Linux `asus-wmi.c::gpu_mux_mode_store`
checks setter acknowledgement; `gpu_mux_mode_show` reads device state.
`nix/supergfxctl/staging.rs::stage` requires `verify(target)` before setting
pending state. Both immediate and later WMI and Armoury reads stayed 0/0;
`PendingMode` 6 (none), `PendingUserAction` 4 (Nothing), `Mode` unresolved.
Armoury's `pending_reboot` was 0; its flag is set by its own store path, not
by the WMI store used here. No proof of either rejection or deferred success.
No switch receipt. The controller blocks switching and reports backend data
unavailable; the service itself is still running under the same bus owner.
All 45 PCI rows, PCM registrations, runtime states and both NVIDIA routes
matched the baseline. No dGPU, PCI, BIOS or additional MUX request.

**Recovery observation next, not a Managed Hybrid assumption.** No boot
selection changed. EFI default `tuf-m8-safe-66.conf`, no one-shot, normal
kernel/initrd/modules, 16 writer masks and protected recovery tool checked.
Leave AC and monitor connected. Boot SAFE normally without BIOS edits. Use
tty2 before login. Capture both firmware views, PCI bindings, framebuffer,
physical routes, endpoints and prior-boot journal before any other action.
If Hybrid appeared, preserve this as evidence of deferred readback; Managed
review still requires a separate matching boot. If still Dedicated or split,
stop and reassess without clearing the journal. Private evidence under
`live/round1/request-hybrid` in the ignored Round 0 preparation directory.

## Round 2 — SAFE boot confirms Hybrid after one controller request

Direct successor of Round 1, booted into the verified normal SAFE image on
tty2. Prior logs show one acknowledged WMI write of 1 followed by staging
refusal. The private 0600 single-link journal matches the preceding kernel
boot, source AsusMuxDgpu, target Hybrid and stage attempted. No repeat or
BIOS action requested. No controller or backend running on this boot; all
16 writer and 18 audio masks effective, no graphical login, AC online.

The two firmware views now agree on **MUX 1, disable 0**. AMD owns fb0 and
connected/enabled eDP-2. NVIDIA eDP-1 is disconnected/disabled. DP-1 is
connected but disabled on NVIDIA in this text environment. Two privileged
packaged inspections reported `hybrid_bindings_observed`, `pair_observed`,
runtime link enabled, no observed NVIDIA audio clients and playback endpoints
3/7/8/9. All 45 PCI identity/class/driver/power control rows and PCM listings
match Round 1. NVIDIA display active, audio suspended. The same two SBIOS
query warnings occurred; no observed Xid, reset or AER error. Threshold 100%.

This is physical evidence of the requested Dedicated → Hybrid outcome on
the next boot, **not** an immediate staged receipt. The VM's immediate
read-after-write assumption does not hold for this transition. Follow up
with an offline deferred-readback regression; never infer success from write
acknowledgement or relax the post-boot checks. Reverse direction untested.

The original menu hashes and backup were verified. Published the prepared
`tuf-m8-hybrid-66.conf` and independently verified its EFI one-shot, SAFE
selected and default, AMD entry withheld. No reboot, GPU request, service
start or journal clearance. Private samples under `live/round2.*` alongside
the previous baseline. The SAFE observation adds one restart to the original
plan (eight expected in total if no further recovery detours). Next: **Round
3 Managed Hybrid** on tty2, monitor and AC still connected. Compare against
this boot. Verify the panel with the operator and obtain approval before
starting the pinned Hybrid backend and reviewing the originating attempt.
No PCI or firmware leg until the review succeeds.

## Round 3 — Managed Hybrid before journal review

The three consecutive boot IDs matched Round 1 Dedicated, Round 2 SAFE and
Round 3 Managed Hybrid. Hybrid one-shot consumed, SAFE remains default.
Verified the running and booted Hybrid closure, generation 66 profile,
private backup hashes, original menu, three temporary entries and four GC
roots. AMD entry withheld. Tty2, zero graphical sessions, 14 competing units
masked and inactive, Managed controller running, patched backend inactive.

Both firmware views report MUX 1 and disable 0. AMD fb0 and enabled eDP-2;
NVIDIA DP-1 connected but disabled. All 45 PCI identity, class, binding and
power policy rows, connector states, framebuffer and PCM registrations match
Round 2. NVIDIA display active, audio suspended, runtime dependency enabled.
Two packaged controller reads matched the SAFE graphics inventory excluding
variable sensor data. The same two NVIDIA SBIOS warnings recurred, without
observed Xid, GPU reset or AER error. AC online, threshold 100%.

The original private journal matches Round 1, Dedicated → Hybrid, attempted.
No current permit, new attempt or competing recovery marker observed. No
service start, archive, hardware request or boot change in this checkpoint.
Await operator confirmation of laptop panel usability and permission to
start the pinned Hybrid service. Verify owner, bindings, routes and idle
mode before explicit controller review. Do not stage another MUX request.

### Round 3 — Hybrid journal reconciled

The operator confirmed the internal display and authorized starting the
pinned backend and reviewing the original attempt. One service start, no
restart. Root D-Bus owner matched the systemd PID, cgroup, pinned executable
and read-only Hybrid configuration. Backend 5.2.7 reported Nvidia, configured
and reported Hybrid, no pending target or action. Both firmware interfaces
read 1/0. Two controller samples reported zero graphical sessions and no
service jobs. Switching remained blocked until review. The 45 PCI rows,
panel, external routes, framebuffer, PCM registrations and runtime states
matched the pre-start readings; no power state change observed.

The packaged privileged `gpu review-mux` for Hybrid matched the original
Round 1 boot. Receipt: archived true, source AsusMuxDgpu, target Hybrid,
hardware_write false. The archived 0600 record matched the original bytes;
no unresolved name, current permit or attempt remained. The only controller
status changes apart from sensors were switch eligibility and the sole
available target, Dedicated. **No new switch was requested.** This verifies
reconciliation, not the missing immediate staging receipt or reverse path.

AMD candidate and SAFE fallback checks passed, including 34 candidate masks,
backup, menu hashes and the separate initrd. The read-only preflight withheld
AMD selection: NVIDIA DP-1 still connected, disabled. No one-shot. Await
physical cable disconnection and operator confirmation that the laptop panel
remains readable. Recheck external routes and AC before selecting AMD once.
The ignored `live/round3.*/amd-next` selector has separate check and arm
modes. No PCI, firmware or tuning operation authorized by journal review.

### Round 3 — AMD console armed for Round 4

The operator disconnected the external cable. Only NVIDIA DP-1 changed,
from connected/disabled to disconnected/disabled. All ten external DP/HDMI
connectors are disconnected and disabled. AC online, tty2, no graphical
sessions, AMD eDP-2 connected/enabled and AMD fb0. Audio registrations and
runtime dependency unchanged; NVIDIA display active, audio suspended.
Both firmware views still 1/0. Hybrid backend idle, no service jobs.

Published the prepared AMD entry and selected `tuf-m8-amd-66.conf` once.
Independent readback confirmed the one-shot, SAFE default, current Hybrid
selection, original loader checksums, backup, four entries, GC roots and
kernel/initrd pairs. No new MUX attempt, PCI operation, dGPU disable, trial
permit or automatic reboot. The next boot excludes NVIDIA display drivers;
it is **not** Eco. Keep AC connected and the external cable unplugged.

Round 4: use tty2 before login. Check selected and booted closure, one-shot
consumption, SAFE default, isolation, firmware, AMD panel, PCI pair, peers,
HDA endpoints, clients and runtime link. Obtain separate approval before
any PCI removal or firmware trial. On unexpected boot or black screen, do
not repeat AMD; use SAFE for observation without changing BIOS.

## Round 4 — isolated AMD baseline before any PCI request

Boot history matches the preceding three rounds. Selected and booted the
planned AMD trial image on tty2; no graphical login, one-shot consumed,
SAFE default. Generation 66 profile unchanged. Backup, original loader
hashes, four boot entries, kernels, initrds and GC roots verified. The
reviewed Round 1 MUX record matches. No pending trial or permit observed.
All 16 hardware writer and 18 audio units masked and inactive, no audio or
controller sockets observed, NVIDIA display modules and alternatives absent.

AC, FA507UI.313, threshold 100%. Both firmware views 1/0: **Hybrid, not
Eco**. AMD owns fb0 and the only connected, enabled panel (now eDP-1);
all eight exposed external DP connectors disconnected and disabled. The
only changed PCI row of 45 versus Managed Hybrid was the intended unbound
NVIDIA display with runtime policy `on` instead of `auto`, still active.
NVIDIA HDA bound and suspended with runtime link 1; all PCM listings match
Round 3. Three privileged `tuf-recover inspect` samples reported pair_observed
for both branch and AMD console, playback 3/7/8/9 and no observed NVIDIA
audio clients. `bindings_unconfirmed` is expected without the display driver.
The known PCI INT A messages for 00:08.2 recurred, not the NVIDIA bridge.

Private before-state and PCI/ALSA node comparison under the ignored
`live/round4.*` directory. Inspection only; no trial directories, consent,
PCI or firmware writes or boot changes. Await operator panel confirmation
and separate authorization for the PCI-only leg. Revalidate via preview
before issuing any one-use permit. Check both devices, power policies,
endpoints, peers and panel after return. Stop on uncertainty; no automatic
retry, firmware leg or global rescan.

### Round 4A — physical PCI-only return verified

Operator confirmed panel usability and authorized one PCI-only cycle. On the
same isolated AMD boot, `preview-pair` matched independently sampled boot,
bridge, bus, display, HDA and three request endpoint identities. With AC and
SAFE confirmed, the packaged `trial-pair` consumed one private permit. Exit
2: scoped scan, pair observed, peers unchanged, firmware cycle false, review
required. No global rescan, MUX write, firmware disable, module unload, GPU
reset, reboot or retry. The system remains Hybrid, not Eco.

Independent kernel events (seconds since boot) showed NVIDIA HDA unbind and
removal at 284.100, unbound display removal at 284.332, display then HDA
addition at 286.724, and HDA bind. No other PCI events in the trace. Both
PCI objects and the NVIDIA sound card had new inodes. Device IDs, assigned
BAR/ROM ranges and IOMMU group matched boot observations. All other 43 PCI
nodes, drivers and power policies, including the bridge and both AMD HDA
peers and their sound nodes, matched. AMD eDP-1, fb0 and connector states
matched before and after. Both firmware views remained MUX 1 / disable 0.

The same `GPU sound probed, but not operational` warning as in the earlier
HDA trial occurred once during teardown, before rediscovery. The kernel
then recorded the audio D0 dependency and four new HDMI/DP inputs. Three
privileged inspections matched baseline: unbound active display, suspended
snd_hda_intel audio, playback 3/7/8/9, runtime link enabled, no observed
clients. No playback, NVIDIA display binding or physical power-off claim.

Checked the consumed claim against the preview and intent and the returned
receipt against the new live identities. Keep `/var/lib/tuf-recover-pair`
and `/run/tuf-recover-pair` intact. No review marker or further permit
issued. Private evidence in `live/round4.*/4a-*`. SAFE default, no one-shot.
Next: confirm the panel is still usable and obtain **separate** approval
for the single same-boot firmware cycle. Revalidate peers and receipt before
recording review. On any uncertainty stop without retrying or forcing the MUX.

### Round 4B — live disable observed, PCI return failed; SAFE recovery next

Operator confirmed the panel and authorized **one** live cycle, not an Eco
hold. All PCI and sound nodes matched the 4A return. Recorded the reviewed
4A receipt and validated the packaged firmware preview against this boot,
bridge, bus, functions and request endpoints. One `trial-firmware` consumed
one distinct permit and persisted its intent. Exit 1 after about 96 seconds:
`firmware attempt incomplete; do not retry; inspect firmware and devices:
AMD console or PCI checkpoint changed`. No successful return receipt. No
retry, extra rescan, emergency enable, journal clearance, MUX change, boot
configuration change or persistent Eco trial.

Independent sysfs notification observer (monotonic seconds): initial 490.636
both disable views 0, pair present; at 494.389 both 1, pair absent; at
515.025 both 0, pair still absent. Bridge present and AMD panel enabled at
all three observations. Kernel events: HDA removed 491.570, display removed
491.783, no PCI additions during capture. HDA teardown warning recurred.
Bridge reported Link Down and repeated Card present / No link. Two ACPI
`AE_NOT_FOUND` sequences named PEGP.EDP1 and BRTN during the disabled
interval. Cause not established. The normal scoped return path did not
restore the pair. A cleared flag is not proof of power or PCI return.

Post-check: both firmware interfaces 1/0, `tuf-recover inspect` reported
`empty_flag_clear`, `empty_observed`, `incomplete_pci_pair`. AMD eDP-1 and
fb0 active on AC. Both NVIDIA functions and their audio endpoints missing;
all 43 other PCI nodes and AMD audio nodes unchanged. Firmware claim matches
intent and preview, no `firmware.observed`. Keep `/var/lib/tuf-recover-pair`
intact. Private evidence under the ignored `live/round4.*/4b-*`.

**Stop the trial sequence.** SAFE is the effective next boot: original
hashes, SAFE kernel/initrd, GC root, 16 writer masks, EFI default and no
one-shot verified. Use a normal supervised restart into SAFE, not AMD again.
Remain on AC, external monitor disconnected, no BIOS edits. On tty2 verify
boot succession, flags, bridge, both functions, drivers, PCM, link and
panel independently before deciding any recovery. Do not issue another
enable when the flag is clear. No force to Dedicated or automated replay.

### Round 4B — operator clarification on brightness

The operator reports pressing the brightness keys during the trial. The
panel remained usable but appeared stuck at maximum brightness. Both
`PEGP.EDP1` / `BRTN` / `_Q18` errors (505.400 and 506.050 seconds) are
consistent with those key presses. The first PCI Link Down and No link
(494.215 and 495.352) preceded them; no evidence establishes that the keys
caused the failed PCI return. Treat the observations separately.

On tty2 after the attempt the sole registered backlight was
`nvidia_wmi_ec_backlight`. Requested and reported actual brightness were
both 20 of 200 despite the operator's visual observation. This is not a
luminance measurement. AMD skipped its own backlight registration on this
boot and both preceding Hybrid boots. The Niri brightness shortcuts were
not running. No brightness setting was written or key test requested.

SAFE recovery remains next. Compare the backlight provider and readings
with the visible result after restart, separately from checking both NVIDIA
functions. No PCI retry, firmware change or interruption marker clearance.

## Round 5 — reboot restored the NVIDIA pair, live cycle still failed

SAFE on tty2 immediately followed the failed 4B boot. Five consecutive boot
IDs match the round log. Normal SAFE kernel and image, generation 66 profile,
AC, monitor disconnected, 16 hardware writer and 18 audio masks effective.
SAFE remains the default; no one-shot. Original menu, backup, four temporary
entries, GC roots and kernel/initrd files verified. No recovery write, rescan,
service start, boot change or journal modification during this checkpoint.

Both NVIDIA functions enumerated at about 1.11 seconds into boot. The link
was x8 at 2.5 GT/s when sampled. Display 2860 active on nvidia, audio 22bd
suspended on snd_hda_intel. Resource ranges and audio power dependency match
prior normal Hybrid boots. All 45 PCI rows, framebuffer, disconnected-monitor
routes and PCM registration match Round 3. Independently matched the 43
neighbors against the private pre-trial record, excluding boot-specific
inodes. Three privileged inspections confirmed `hybrid_bindings_observed`,
`pair_observed`, link true, endpoints 3/7/8/9, no observed audio clients.
Both firmware views 1/0. AMD eDP-2 and fb0 active. No observed recurrence of
PCI No link, Xid, AER error or GPU reset. Known SBIOS warnings recurred.
This establishes reboot recovery, not a successful live return or playback.

Backlight remains `nvidia_wmi_ec_backlight`, requested and reported actual
20/200. One `PEGP.EDP1` / `BRTN` / `_Q17` error at 42.132 seconds, **with
both NVIDIA functions already present**. Missing PCI devices are therefore
not necessary for that error. Visible brightness and key behavior have not
yet been confirmed for this boot. No brightness change requested.

The four private trial files are intact. Both intents match the preceding
boot and previews; the successful PCI-only observation matches the firmware
starting identities. No `firmware.observed`, Eco attempt or remaining runtime
permit. The live failure must never be converted to a successful receipt.
Keep the interruption record until explicit review. No retry or persistence
trial. Next: confirm panel usability and brightness, review the recovered
failure before any return path. Local evidence under `live/round5.*`.

### Round 5 — normal visible level, brightness keys ineffective on tty2

The operator reports that the panel looks normal again after the SAFE
restart but the brightness keys still do not change it. The same 20/200
requested and actual reading accompanied two different visible levels in
Rounds 4B and 5. Do not infer brightness from that reading alone.

The installed Niri bindings for `XF86MonBrightnessUp` and `Down` launch
`panel-brightness`, which selects the active eDP output via Niri and asks
Noctalia to adjust it. Neither desktop component is running on tty2. The
three loaded acpid rules cover AC, lid and power only. The ASUS WMI vendor
hotkey path is conditional on `acpi_backlight_vendor`; the registered
provider here is `nvidia_wmi_ec_backlight`. The ACPI BRTN abort recurred
with both NVIDIA functions present. These observations explain why desktop
handling is absent, not whether key events reach Linux or direct brightness
control works. No hotkey capture, brightness write, service change or reboot.
Retest normal desktop controls separately after restoration. Keep the
transient maximum-level report separate from the console key limitation.

### Round 5 — reviewed failed live return and armed Managed Hybrid

The operator authorized review, preservation and the Managed Hybrid one-shot.
The installed recovery CLI has no PCI trial archive command. A supervised,
session-specific review under the hardware lock checked the exact original
four files, previous-boot identity, claim chain, all 43 neighbors and fresh
`hybrid_bindings_observed` with both drivers and endpoints. No active writers
or concurrent transaction. The temporary archive procedure was checked on
synthetic data for same-boot refusal, wrong digest, destination collision,
unexpected success record and replay.

Retained the original directory by a no-overwrite same-filesystem move into
`round4b-failed-recovered/original` under the private Round 0 backup, after
verifying a separate copy there. Independently verified both against all
four pre-archive hashes. A separate review records **failed live return,
Hybrid bindings observed after reboot**, no Eco hold, no `firmware.observed`.
Retain this archive through cleanup. Not permission to retry. No PCI, MUX,
brightness or dGPU write, service start, firmware retry or automatic reboot.

After checking the backup, menu, image roots, normal kernel/initrd pairs,
panel and AC, selected the existing Managed Hybrid entry for one boot.
Independent EFI readback: SAFE selected and default, Hybrid one-shot. Both
firmware views 1/0; AMD eDP-2 active, NVIDIA active, audio suspended. Next:
Round 6 on tty2 with AC connected and monitor disconnected. Compare to
Round 3 after unplug and Round 5. Obtain authorization for the pinned
backend start, then for any Dedicated request. Do not confuse an immediate
readback mismatch with proof of rejection or permission to repeat a write.

## Round 6 — Managed Hybrid recovery baseline

Six consecutive boot records match. Selected and running the planned Managed
Hybrid closure on tty2; generation 66 profile unchanged, one-shot consumed,
SAFE default, AC online, monitor disconnected. All 14 competing units masked
and inactive. Managed controller active, pinned Hybrid backend configured but
inactive. Two packaged observations reported zero graphical sessions, no
pending graphics job and switching unavailable before backend start.

Both firmware views 1/0. All 45 PCI inventory, driver and power policy rows,
PCM listings, fb0 and connector states matched Round 3 after unplug and
Round 5 SAFE. AMD eDP-2 active, NVIDIA display active on nvidia, audio
suspended on snd_hda_intel, playback 3/7/8/9 and runtime link present. Link
x8 at 2.5 GT/s when read. Known two NVIDIA SBIOS query warnings recurred;
no observed link loss, Xid, reset or AER error. Threshold 100%, backlight
20/200 reported; visual brightness not inferred. No playback test.

Verified both copies of the failed 4B archive against the pre-archive hashes,
separate reboot recovery outcome, backup, loader files, four entries, roots
and kernel/initrd pairs. No listed active interruption marker or permit.
No service start, MUX request, firmware write or boot change. Next: confirm
panel usability and obtain permission to start the pinned Hybrid backend;
verify owner and eligibility before separately requesting Dedicated. No Eco
retry. Keep SAFE default and preserve the archive through cleanup.

### Round 6 — Hybrid backend started, Dedicated eligible

The operator authorized backend start and eligibility checks only. One start
of the pinned Hybrid service, no restart. The unique root D-Bus owner matched
the systemd PID and cgroup. The executable, read-only source configuration,
read-only sysfs and writable MUX attribute matched the reviewed deployment.
Both copies of the failed 4B records remained intact. No outstanding MUX
permit, attempt, or checked interruption marker.

Two packaged observations: Nvidia 5.2.7, reported and configured Hybrid,
no pending action, graphical sessions or graphics service jobs. Dedicated
was the only eligible target, with no preview blockers. Both firmware views
remained 1/0. All 45 PCI rows, power policies, connector routes, framebuffer
and PCM registrations matched the pre-start readings. NVIDIA display active,
audio suspended, runtime link present. AMD eDP-2 enabled, AC connected, all
external ports disconnected. No MUX request, PCI operation or boot selection
change. SAFE remains default. Separate authorization required for a single
Dedicated request. Do not retry on an inconclusive immediate readback.

### Round 6 — Dedicated requested once, not yet verified

The operator authorized one Hybrid → Dedicated controller request. Before
it, both firmware views were 1/0, the AMD panel was enabled, AC online,
monitor disconnected and zero graphical sessions. Dedicated was the only
eligible target. Verified the pinned backend, private backup and 4B failure
archive, original loader hashes, four images and absence of prior attempts.

The packaged `tufctl gpu switch dedicated --confirm --json` exited 1 with
`MUX staging unverified`. The same root D-Bus owner logged one acknowledged
WMI write of 0, followed by `FA507UI staging refused`. Immediate and later
WMI and Armoury reads still showed 1/0. The consumed permit matched this
boot, owner and target; the 0600 persistent attempt matched Hybrid →
AsusMuxDgpu. No remaining permit, pending mode or pending action. `Mode`
reported an unresolved attempt and the controller blocked further switching.
No retry, service restart, PCI operation, Eco attempt or boot selection change.

All 45 PCI rows, framebuffer, PCM and connector states matched the pre-write
baseline. AMD eDP-2 remained enabled, NVIDIA display active and audio
suspended. The pattern resembles Round 1 but cannot establish the post-boot
result. The private attempt copy and logs are under the ignored Round 6
`request-dedicated` directory. Preserve the original unresolved journal.

**Round 7: SAFE observation, not assumed Dedicated.** Verified the rooted
normal SAFE kernel/initrd, 16 writer masks and effective EFI default without
a one-shot. Keep AC connected and the external monitor disconnected, use
tty2 without BIOS edits. Compare boot succession, MUX and disable flags,
panel, framebuffer, drivers and audio first. If Dedicated is observed, a
matching Managed Dedicated boot is needed for guarded journal review before
the six-mask desktop return. This would mean nine restarts in total rather
than eight. On disagreement stop; do not force Dedicated or repeat the write.

## Round 7 — SAFE confirms Dedicated after one controller request

All seven boot IDs agree with the saved sequence. Round 6 is the direct
predecessor. Its journal shows one acknowledged write of MUX 0 followed by
staging refusal, not a successful staging receipt. The private unresolved
record matches the saved Round 6 attempt byte for byte, with the correct
origin, Hybrid source and AsusMuxDgpu target. No repeat request.

SAFE booted on tty2 with AC online, 16 writer masks and 18 audio masks.
Both firmware views report MUX 0, dGPU disable 0. NVIDIA owns fb0 and the
connected, enabled eDP-1; AMD eDP-2 is inactive. Three privileged inspections
agreed on Dedicated, the PCI pair, audio runtime link, playback 3/7/8/9 and
no observed audio clients. NVIDIA display active, audio suspended. All 45 PCI
rows, framebuffer and PCM registrations match Round 1. Excluding variable
sensor data, only the intentionally disconnected NVIDIA DP-1 differs in the
graphics comparison. Backlight provider changed to nvidia_0, reading 15/100;
no visual brightness inference. The two known SBIOS warnings recurred; no
observed link loss, reset, Xid or AER error.

Both controller directions now have one physical example of the source MUX
persisting on immediate readback and the target appearing after reboot. Keep
acknowledgement distinct from confirmed routing. No retry or relaxation of
verification. Round 4B is still a failed live return with reboot recovery.

Verified the original menu, archived failure records, four image roots and
kernel/initrd pairs. The Dedicated one-shot guard passed in check-only mode.
Private samples and selector are under the ignored `live/round7.*` directory.
SAFE remains selected and default, no one-shot. No boot change, service start,
archive or GPU request this round. The seven originally approved restarts are
complete. Before extending to rounds 8 and 9 obtain approval for Managed
Dedicated reconciliation and six-mask desktop return. Keep the monitor
disconnected until the Dedicated login check. Preserve the Round 6 attempt.

### Round 7 — Managed Dedicated one-shot armed

The operator approved two additional supervised boots (Rounds 8 and 9),
temporary boot selections, the pinned Dedicated service start, guarded
Round 6 journal review and final cleanup. No further MUX writes, PCI removal,
Eco requests or automatic reboot. Rechecked SAFE isolation, AC, tty2, both
firmware views 0/0, NVIDIA fb0 and eDP-1, disconnected external outputs,
all PCI rows and PCM registrations. No observed power-state changes.

After the guard verified the prior boot attempt and separate failed 4B
archive, selected `tuf-m8-dedicated-66.conf` once. Independent EFI readback
confirmed SAFE current and default, Managed Dedicated one-shot. Original
loader checksums, both recovery copies and the unchanged Round 6 journal
verified. No service start or archive action on SAFE.

Next: boot normally on AC with the monitor still unplugged. Use tty2 before
login. Verify Managed Dedicated, one-shot consumption, panel and both drivers,
then start only the pinned backend and verify the live owner and bindings.
Confirm panel usability and reconnect the original NVIDIA monitor route for
comparison before guarded review. Review the **Round 6** attempt (two boots
back after SAFE), not a new request. Keep SAFE until the original six-mask
return is verified. Preserve the private backup, failure records and both
reviewed MUX journals through cleanup. Push local commits when authenticated.

## Round 8 — Managed Dedicated reconciliation passed

The eighth boot is the planned Managed Dedicated closure: generation 66,
Dedicated image, tty2, AC, external cable still disconnected, zero graphical
sessions. One-shot consumed; SAFE remains default. Firmware views 0/0,
NVIDIA fb0 and eDP-1 active, all 45 PCI rows, audio registrations, PCM
endpoints and runtime policies match Round 1. No Xid, AER, reset or link
loss. The known NVIDIA SBIOS warnings recur; backlight provider is nvidia_0
with 15/100 reported.

Pinned Dedicated backend started once and matched the root D-Bus owner,
service PID, executable, immutable Dedicated configuration and restricted
mounts. Two observations reported Nvidia, Dedicated, no pending action,
zero graphical sessions and no transaction. The root-only `review-mux`
request matched the Round 6 originating boot and archived exactly the
original Hybrid → Dedicated attempt. Receipt: archived true, source Hybrid,
target AsusMuxDgpu, hardware_write false. Archive is 0600 and no-clobber;
unresolved journal, permit and attempt names are gone. Firmware remains 0/0
and no new graphics write occurred. Both physical MUX directions now have
verified post-reboot routing and guarded reconciliation.

No failed Eco record was altered; the private Round 4B failure archive and
both copies remain checksummed. No PCI or firmware operation in this round.
Next: reconnect the monitor to its original NVIDIA USB-C port, wait for DP,
verify the route, then prepare the original six-mask desktop as the one final
boot. Keep tty2 and AC until the route check. Do not use the desktop or start
Niri on tty1 yet.

### Round 8 — original external monitor route restored

The operator reconnected the monitor to its original port. Dedicated firmware
0/0, NVIDIA fb0, eDP-1 and DP-1 connected/enabled. AMD eDP-2 disconnected.
The only difference from the saved Dedicated console route is the expected
DP-1 hotplug change; all 45 PCI rows, audio PCM, framebuffer, eDP route and
runtime policy remain stable. Backend is active and idle, zero graphical
sessions and no pending job. Battery threshold remains the console value
100%; backlight reports nvidia_0 15/100. No graphics write or reboot.

Final six-mask desktop preparation is next. Preserve the SAFE default until
the existing generation-66 return is selected for one boot. Cleanup must
verify the private backup, loader hashes, all four roots, the two reviewed
MUX records and the failed-live archive before removing only owned temporary
entries, trial initrd and roots. Reconnect monitor evidence is complete.

## Round 8 — final six-mask desktop armed

Dedicated route and the original external DP-1 route are both connected and
enabled after monitor reconnection. PCI, audio, framebuffer and firmware
remain stable. The operator-approved final desktop selection passed the
private backup, loader hash, four image/root, recovery archive and original
six-mask entry checks. EFI readback: `tuf-m8-safe-66.conf` default,
`tuf-return-66.conf` one-shot, Dedicated entry selected. No new hardware
write, MUX request or service transition. The one-shot is the only pending
boot action; cleanup waits until the desktop is independently compared.

## Round 9 — original six-mask desktop returned

The final one-shot boot selected the existing `tuf-return-66.conf` entry and
returned generation 66. TTY1 Niri and the graphical session are active;
PipeWire and WirePlumber are active. Both NVIDIA eDP-1 and DP-1 are
connected and enabled, NVIDIA fb0 is primary, and the external monitor is
back on the original route. Firmware reads 0/0. The final PCI inventory is
present and the expected NVIDIA audio endpoints are registered. AC is online
and the desktop charge threshold is 80%.

One console-to-desktop comparison was attempted with a wrong relative path
and produced no hardware change; the final private snapshot is instead under
`live/round9.*/final/`. Kernel logs show no Xid, AER or GPU-reset event in
this final boot. The NVIDIA SBIOS warnings remain the known observation.
Backlight is `nvidia_0` with 15/100 reported. Brightness is visually back to
normal, while TTY2 has no Niri/Noctalia brightness handler; desktop key
behavior is recorded as a separate limitation and was not modified.

The original generation 66 entry, generation 65 fallback, private backup,
failed-live archive, both reviewed MUX records and four temporary image roots
remain protected until cleanup. No cleanup has occurred in this checkpoint.
Next: use the root-only cleanup guard to restore the original default and
selected entry, confirm no one-shot, remove only owned temporary entries,
AMD initrd and GC roots, verify the original loader hashes and retained
private archive, then report the final state.

## Round 9 — cleanup complete

Final six-mask desktop is healthy: tty1 Niri, graphical session, PipeWire
and WirePlumber active; generation 66 running, booted and system profile
match; AC online and charge threshold 80%. Dedicated firmware 0/0, NVIDIA
fb0/eDP-1/DP-1 connected and enabled, AMD panel inactive, all 45 PCI rows
and audio registrations present. No failed units or observed Xid, AER,
reset or link-loss event. Backlight reports nvidia_0 15/100; desktop visual
level is normal. The TTY-only brightness limitation and ACPI event remain
recorded separately.

Cleanup initially preserved a stale one-shot because `bootctl list` exposed
an additional loader record. A privileged independent read found default
nixos generation 66 and selected `tuf-return-66.conf`, all session-owned
entries, AMD initrd and four GC roots absent, and the failure archive intact.
The stale one-shot was then explicitly cleared. Final EFI readback has no
one-shot, default generation 66 and selected TUF RETURN 66. Original return
entry and loader hashes match the private backup. No host service or hardware
state was changed during cleanup beyond owned boot metadata and owned files.
The private backup and `round4b-failed-recovered` archive remain retained.
