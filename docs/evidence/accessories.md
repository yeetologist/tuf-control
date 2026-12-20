# M7 ASUS accessories — reference and safety boundary

`nativeAccessories` is off by default and requires Managed plus `nativeCooling` isolation. The backend is limited to the FA507UI Linux LED and firmware-attribute interfaces:

- brightness reads and verifies `asus::kbd_backlight/brightness` in 0–3;
- panel overdrive reads and verifies `asus-armoury/attributes/panel_overdrive` with advertised values `0;1`;
- RGB sends the kernel's six-field `kbd_rgb_mode` command (`cmd mode red green blue speed`). RGB has no physical readback and reports command acceptance plus `visual_confirmation_required`; it never claims a color was observed;
- boot/awake/sleep/shutdown RGB power-state writes are intentionally unavailable because the path is write-only and upstream behavior has independent firmware semantics.

The controller pins canonical paths and inodes, checks metadata and the LED trigger, serializes writes under the shared lock and records per-device journals. It refuses stale sequence numbers, changed devices, unsupported metadata, competing writers, invalid ranges and incomplete records. RGB uses a temporary manual request; named lighting presets are typed in the policy store but are not applied automatically by workloads. No firmware-save or shutdown write is implemented.

Reference: ASUS Linux `asusctl` 6.5.0 `rog-platform/src/keyboard_led.rs`, `asusd/src/aura_laptop`, Linux 7.3.5 `asus-wmi.c` and the `asus-armoury` firmware-attribute sources. No code copied. RGB is write-only; command acceptance and visual observations are separate.


## Manual control and recovery

Both clients build `AccessoryApply` requests with `tuf_protocol::accessory_request`. `check_accessory` verifies the observation and sequence against fresh status before writing. The GUI drops stale previews and distinguishes last request from observation. The CLI requires `--apply` for writes. `Manual` and `Preset` are distinct: even a preset named `manual` must match both policy revision and contents. Presets are stored via policy save, not automatically applied.

The daemon records intent first, verifies numeric settings twice, and exposes a one-step restore only when boot, inode and current value match a verified set. Restoration consumes that option. Unknown prior RGB cannot be reconstructed. After an incomplete transaction, inspect the relevant journal and independent device state; do not delete records or replay archived state to bypass the block.

## Offline coverage and live boundary

`crates/daemon/src/server/tests/accessories.rs` exercises the socket handler against synthetic sysfs, including stale previews, mask and lock failures, interrupted state, missing RGB, preset substitution, and one-step restoration. GUI tests cover freshness and receipt wording; CLI tests cover malformed colors, explicit apply and unsupported requests. `nix/test-accessories.nix` exercises the packaged CLI and service with synthetic files, not ASUS hardware.

Passive FA507UI inventory showed keyboard level 0 of 3, trigger `[none]`, overdrive 1, and the expected RGB command metadata. This does not prove exclusive access, actual illumination or panel response. Initial inventory was read-only. Before any approved keyboard trial check for other LED writers, record the actual level, verify the restoration path, change only that level and compare both driver readings and the user's visual report.

The host's `systemd-backlight@leds:asus::kbd_backlight.service` was active/exited, with `load` at start and `save` on stop. This is a separate lifecycle writer, not a continuous control loop. Preserve the unit and its saved preference. Do not restart it during a trial, suspend or reboot with a test setting active, or claim ownership across boot. Check its state and independent readbacks before and after the trial. A sysfs brightness readback is not an optical measurement.

The packaged accessory VM passed previews, invalid requests, group restrictions, numeric apply, restart and explicit restoration, temporary RGB encoding and missing RGB while numeric devices remain available. The initial test waited for any `error` key, which also matched successful journals containing `error: null`. The corrected test waits specifically for RGB read-only state with a string error after the simulated device removal.

## Physical keyboard brightness on AC — 2026-12-19

**Driver readback and explicit restore passed.** The user confirmed that the keyboard lit up for approximately 10 seconds and then turned off. On the FA507UI with conventional AC and Balanced platform, the approved trial used the resolved `tuf-managed` specialisation, package `nbk1da525zhv0six47jyk0iw4cdrmf3v-tuf-control-0.1.0`. Native accessories and cooling were enabled; Managed CPU and the Niri agent were disabled. Verified a private backup, previewed activation and the requested level, and checked writer isolation before applying. No reboot or change to the boot default.

At 23:53:35 WIB, `tufctl accessories brightness 1 --apply` changed level 0 to 1. Separate reads of the Linux LED brightness attribute returned 1 immediately and at +2, +5 and +9.9 seconds. At 23:53:45, `tufctl accessories brightness restore --apply` returned the same device to 0. Separate reads immediately, one second later and after returning to M5 all reported 0. These reads are independent of the daemon but use the same driver, not an optical sensor. The journal ended at sequence 2, stage `verified`, action `restore`, with no further restore offered.

The original temporary M5 Managed deployment returned at 23:54 WIB. Generation 65 remained the boot default. The keyboard backlight service invocation and saved state were unchanged. Only `tuf-control-central/brightness.json` differed among the archived regular files. Niri output inventory, overdrive readback (1), platform, boost, cooling state and charge thresholds matched the baseline. No RGB, overdrive, screen, VRR or CPU requests were made. That first trial did not cover levels 2–3, lifecycle behavior or the GUI.

## Full keyboard brightness sequence on AC — 2026-12-19

**All four driver levels verified.** The user confirmed three distinct, progressively brighter levels (Low → Medium → High), followed by the keyboard turning off. Following a fresh private backup and previews, the same temporary Managed accessory build on conventional AC was used for 0 → 1 → 2 → 3 → 0 at 23:58 WIB. Each nonzero level lasted approximately five seconds. Separate LED sysfs reads matched immediately and at +2.5 and +4.9 seconds for each level. These are independent reads of the same driver, not optical measurements.

The final command explicitly set level 0 because a one-step restore from 3 would have selected 2. The journal ended at sequence 6, stage `verified`, action `set`, value 0. The keyboard still read 0 one second later and after returning to M5. Only the brightness journal differed among archived files. The keyboard backlight service invocation, Niri output inventory, overdrive, platform, boost, cooling state and charge thresholds matched the baseline. No RGB commands or boot changes. Lifecycle and GUI behavior remain untested.

## Static RGB sequence on AC — 2026-12-20

**Four temporary commands accepted.** The user confirmed seeing red → green → blue → white in order, followed by the keyboard turning off. This visual observation is not firmware color readback. On the verified temporary Managed accessory build, after a fresh private backup and previews, keyboard brightness was set from 0 to 2. From 00:02:29 to 00:02:49 WIB, static red (`#FF0000`), green (`#00FF00`), blue (`#0000FF`) and white (`#FFFFFF`) were requested in order for approximately five seconds each. White was the user-specified return target, not a measured prior color. The four receipts reported `command_accepted: true`, `verified: false`, `observed: null`. Separate LED brightness reads reported 2 throughout; these do not measure RGB.

Explicit brightness restore returned to 0, independently checked immediately, one second later and after returning to M5 at 00:03 WIB. The RGB journal ended at sequence 4, `accepted`, static white; brightness at sequence 8, `verified`, restore to 0. Only these two journals differed among archived files. The keyboard backlight service invocation, Niri outputs, panel overdrive, platform, boost, cooling state and charge thresholds matched the baseline. No BIOS-save, lighting power-state, animated effect or display commands. Persistence untested.

## Animated RGB on AC — 2026-12-20

**Commands accepted; the user confirmed the visible sequence matched the test.** From 00:06:44 to 00:07:30 WIB the temporary Managed accessory build requested Breathe (white), Rainbow Cycle, Rainbow Wave and Pulse (white), each at Medium speed for approximately ten seconds, followed by static white for five seconds. The driver accepted all five temporary commands, each with `verified: false` and `observed: null`. The user confirmed the four effects appeared as expected and the keyboard returned to static white before turning off. This is a visual report, not firmware RGB readback. Separate brightness reads reported 2 throughout, then 0 after explicit restore and again after returning to M5. No BIOS-save or lighting power-state command was issued.

The RGB journal ended at sequence 9, `accepted`, static white. Brightness ended at sequence 10, `verified`, restore to 0. Only these journals differed among archived files. The keyboard backlight service invocation, Niri outputs, panel overdrive, platform, boost, cooling state and charge thresholds matched the preflight baseline. Generation 65 remained the boot default. Other speeds, persistence and lifecycle behavior remain untested.

## Panel overdrive on AC — 2026-12-20

**Firmware attribute toggle and explicit restoration passed.** After verifying a private backup and previewing the change, the temporary Managed accessory build on the FA507UI (conventional AC, Balanced) reported `panel_overdrive/current_value` 1. At 00:11:33 WIB `tufctl accessories overdrive off --apply` returned verified 0. Separate reads of the ASUS Armoury attribute returned 0 immediately and at +2, +5 and +9.9 seconds. At 00:11:43 `tufctl accessories overdrive restore --apply` returned verified 1. Separate reads returned 1 immediately, one second later and after returning to M5 at 00:12:13 WIB. The journal ended at sequence 2, `verified`, action `restore`, with no further restore offered.

The reads were independent of daemon parsing, not a measurement of pixel response time, ghosting or power use. Niri output snapshots before, during and after matched (2560×1440, 165.003 Hz, VRR inactive). Keyboard brightness remained 0 at the baseline and final checks. The keyboard backlight service invocation, power source, platform, boost, cooling and charge settings matched the baseline. Only `tuf-control-central/overdrive.json` differed among the archived regular files. No reboot, change to the boot default or test of persistence across sleep or power events.
