# TUF Control

[![CI](https://github.com/yeetologist/tuf-control/actions/workflows/ci.yml/badge.svg)](https://github.com/yeetologist/tuf-control/actions/workflows/ci.yml)

Experimental native Rust/GPUI workload manager targeting the ASUS TUF A15 FA507UI with Ryzen 9 8945H on x86_64 NixOS. Not affiliated with ASUS. Other hardware is unsupported. Not a replacement for firmware thermal protection. Test changes individually and save work first: unstable settings can freeze the machine or cause data loss.

## Install

Add `inputs.tuf-control.url = "github:yeetologist/tuf-control";` and `inputs.tuf-control.inputs.nixpkgs.follows = "nixpkgs";` to your flake, pass inputs to your module and pin `flake.lock`.

```nix
{ inputs, ... }: {
  imports = [ inputs.tuf-control.nixosModules.default ];
  services.power-profiles-daemon.enable = false;
  services.tuf-control = {
    enable = true;
    users = [ "your-user" ]; # trusted users only
    takeOwnership = true;
  };
}
```

Back up `/etc/asusd`, `/etc/lact` and `/var/lib/tuf-control` first. Ownership disables ASUS automatic platform changes and linked EPP in an existing asusd.ron on startup. Start with ASUS power tuning and LACT automatic switching disabled. A reboot or service restart may be needed for asusd to pick up changes. Do not run multiple power managers. The module installs RyzenAdj, ryzen_smu, asusd, supergfxd, LACT, the CLI and GUI. GPU drivers, desktop and Niri are host responsibilities. Group membership takes effect at login. Trusted group members can change system-wide hardware settings, including negative CO. Never run the GUI as root.

## Workloads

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

## Recovery

The daemon writes the CPU limits once and checks them up to four times, waiting 400, 200, 400 and 600 ms before successive reads. It aborts on a power source or platform change, unexpected boost, or a read error. A second verification after setting boost must pass before a negative CO request. The Monitor values are snapshots, not a continuous guarantee.

A successful fallback leaves boost off, requests CO 0 and pauses automatic restore until a successful manual apply or recovery. Review the failure in the GUI or `tufctl status --json` before retrying. A failed fallback or interruption still requires recovery. Older daemons only stored a generic interruption marker; use the journal for the original failure.

`tufctl recover safe` disables profile automation, requests CO 0 and boost off, and disables custom fans for the current mode. `tufctl recover restore` also attempts to restore the first CPU snapshot of this boot on the original supply. Neither resets all firmware settings or undoes LACT settings. Rollback is best effort. Interrupted transactions block automatic reapplication. After an unclean shutdown with a pending undervolt marker, negative CO is locked. For emergency boot mask `tuf-restore.service` via `systemd.mask=tuf-restore.service`; mask `lactd.service` separately if necessary. Use the previous NixOS generation if needed. Inspect `journalctl -b -u 'tuf-controld@*' -u tuf-restore`.

## Development

`nix develop`, then `cargo test --locked --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `nix flake check`. Tests use no hardware writes. The GUI launcher prefers Radeon Vulkan on Wayland; `TUF_RENDERER=software` selects lavapipe when available. Release archives are dynamic Linux binaries, not standalone installers. MIT for original code; dependencies retain their own licenses. The compatibility crate re-exports modern xattr for GPUI.
