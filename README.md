# TUF Control

[![CI](https://github.com/yeetologist/tuf-control/actions/workflows/ci.yml/badge.svg)](https://github.com/yeetologist/tuf-control/actions/workflows/ci.yml)

Experimental native Rust/GPUI workload manager targeting the ASUS TUF A15 FA507UI with Ryzen 9 8945H on x86_64 NixOS. Not affiliated with ASUS. Other hardware is unsupported. Not a replacement for firmware thermal protection. Test changes individually and save work first: unstable settings can freeze the machine or cause data loss.

## Central controller (development branch)

Read [the control map](CONTROL_MAP.md) before deploying. This is an incremental migration, **not a complete replacement for the legacy workload manager**. The central GUI and CLI currently expose passive power and cooling observations plus an opt-in native charge limit. No central mode starts the legacy tuning stack, edits vendor settings, applies a workload or resets hardware on boot.

Pin the desired revision and import `inputs.tuf-control.nixosModules.default`. For a new observation-only install:

```nix
services.tuf-control = {
  enable = true;
  mode = "observe";
  users = [ "your-user" ];
};
```

Log in again for group membership. Run `tuf-control` unprivileged, or use `tufctl status --json`, `tufctl capabilities`, `tufctl battery status`. Readbacks are cached; check `age_ms`. `inspect` in central modes reads the same passive snapshot, not the legacy SMU/LACT probes. Unsupported or missing values are not zero. Multiple online inputs do not prove charger wattage.

| `mode` | Behavior |
|---|---|
| `observe` | Default when `takeOwnership` is false. Read-only, other host services may still tune hardware. |
| `baseline` | Read-only with assertions against known competing services. Does not reset firmware or prove a stock machine. |
| `managed` | Experimental battery threshold only; requires asusd and TLP disabled and no other charge writers. Only a requested one-time full charge restores automatically, within the same boot. |
| `recovery` | Console boot (`multi-user.target`) with `tuf_control.recovery=1`, all tuning daemons masked and only the standalone `tuf-recover` tool installed. |
| `legacy` | Existing workload stack below. Selected implicitly by `takeOwnership = true` for compatibility. |

Set `services.tuf-control.testBoots = true` to build three opt-in NixOS specialisations: `tuf-baseline`, `tuf-managed` and `tuf-recovery`. Baseline and Managed exclude asusd, TLP, LACT, GameMode, power-profiles-daemon, auto-cpufreq and the legacy TUF initialization, timer and restore services while inheriting the parent graphics setup. `tuf-recovery` boots to `multi-user.target` with `tuf_control.recovery=1`, masks all TUF and competing tuning services (including supergfxd and `nvidia-powerd`), omits `tuf-controld` and the GUI, and provides only the standalone `tuf-recover` executable (`tuf-recover inspect`, or `sudo tuf-recover safe` in the recovery boot to disable CPU boost and release custom fan curves without editing saved state or recovery markers). This option does **not** change the parent mode. Review the [evidence and procedures](docs/evidence/controller.md) before using any boot.

**UPower coordination:** On FA507UI boards, `managed`, `baseline` and `recovery` with UPower enabled remove the `CHARGE_LIMIT` udev property for system batteries after the hardware database imports it. This leaves UPower installed for telemetry and critical battery handling. No UPower preference is edited. `observe` and `legacy` do not install this rule. UPower caches capabilities: switching a running system may not be enough. Prefer a fresh isolated boot and check `tufctl battery status --json` before trusting the handoff.

The daemon queries the matching battery on the system bus, without activating UPower, on each sample and before set or restore. See `upower.state`:

| State | Meaning |
|---|---|
| `competing` | UPower advertises charge control. Even if currently off, it could be re-enabled. Owner is `shared`; native writes blocked. |
| `unavailable` | UPower is expected but not running, the bus failed, or the battery could not be matched. Owner is `unknown`; native writes blocked. |
| `no_control` | UPower reports no threshold support. `saved_enabled` is a saved preference, not physical control. |
| `absent` | UPower is neither running nor D-Bus activatable and is not expected by the module. |

Only the last two states allow a managed transaction, subject to the other checks. This is a preflight check, not a lock on all other programs. Resolve ownership before retrying a blocked restore; do not delete the journal. Returning to the ordinary boot may restore UPower’s previous policy. See [evidence](docs/evidence/controller.md#upower-coordination).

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

Saving, migrating, importing or restoring a policy revision never writes to hardware and never activates automation or experimental undervolt permissions. Charge scheduling and hardware writes outside battery thresholds are [planned](docs/architecture/roadmap.md), not active in central modes yet.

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

Run `nix build --no-link .#test-controller .#test-upower .#test-recovery` for the isolated NixOS VM tests (KVM required). `nix develop`, then `cargo test --locked --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `nix flake check`. Tests use no hardware writes. The GUI launcher prefers Radeon Vulkan on Wayland; `TUF_RENDERER=software` selects lavapipe when available. Release archives are dynamic Linux binaries, not standalone installers. MIT for original code; dependencies retain their own licenses. The compatibility crate re-exports modern xattr for GPUI.
