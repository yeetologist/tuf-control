# TUF Control

Native Rust / GPUI control panel for the ASUS TUF A15 FA507UI on NixOS + Niri. This is hardware-specific, not a generic Ryzen utility.

## Run

`./run` starts the built application and resolves the Wayland and Vulkan libraries from `<nixpkgs>`. If the binaries are missing it builds them first. `./install-launcher` adds **TUF Control** to your user app menu; run again after moving this checkout. For source changes, rebuild both binaries together:

```sh
nix-shell --run 'cargo build --locked && cargo test --locked'
```

Requires RyzenAdj 0.19 and ryzen_smu, ASUS asusd and supergfxd, plus Niri. The small compat crate re-exports modern xattr because the older version pulled by GPUI expects a removed libc constant.

## CPU service (NixOS)

The TUF host imports a reviewed copy of `nix/module.nix` and adds the desktop user to `tuf-control`. After changing daemon code or shared limits, run `./sync-nix`, review the resulting changes under `~/nixos-config/hosts/tuf/tuf-control`, then rebuild the host (`up`). Include new files in the flake Git tree. The system never runs the development binary with privileges. Log out fully and back in or reboot to pick up group membership. Restart the GUI after upgrades.

Verify `systemctl is-active tuf-controld.socket` and `id -nG`. It is normal for no daemon process to exist between requests. For failures check `journalctl -b -u 'tuf-controld@*'`. The systemd-owned `/run/tuf-control.sock` (root:tuf-control, 0660) accepts one bounded request per connection. Any process running with this group can change CPU settings within the enforced limits; grant membership only to trusted users. GUI confirmations are not an authorization boundary. No sudo or Polkit prompt is used for CPU actions.

Read-only service check:

```sh
python3 -c 'import socket; s=socket.socket(socket.AF_UNIX); s.connect("/run/tuf-control.sock"); s.sendall(b"ping"); s.shutdown(socket.SHUT_WR); print(s.recv(128))'
```

## Profiles

| CPU draft | STAPM | Slow PPT | Fast PPT |
|---|---:|---:|---:|
| Eco | 15 W | 15 W | 20 W |
| Daily | 20 W | 20 W | 25 W |
| Compile | 25 W | 25 W | 30 W |
| Render | 30 W | 30 W | 35 W |

All initial drafts use boost off, experimental CO −30 and 93 °C. These are suggestions, not live readbacks. The top strip shows live sensor data: APU PPT is the AMD hwmon reading, **not** battery discharge or CPU-only RAPL. GPU mode is queried separately. No NVIDIA polling via nvidia-smi.

1. Choose a slot. Click a track or use +/−. Limits stay ordered. **Defaults** loads the built-in draft. **Save preset** writes the four slots to `$XDG_CONFIG_HOME/tuf-control/profiles.json` (usually `~/.config/tuf-control/profiles.json`). It does not apply them.
2. **Apply CPU** sends only the CPU draft, to the socket-activated Nix store build of `tuf-controld`. Never run the GUI as root. No credentials are stored. The helper validates the model, limits and boost flag, checks limit readback, and tries to roll back failures. RyzenAdj cannot read the existing CO offset: CO is always explicitly requested, not independently verified.
3. **CO 0 + boost off** leaves wattage and temperature limits alone. **Restore originals** restores the limits and boost state captured before the first apply this boot and resets CO to zero. Use the same charger and platform profile. The check distinguishes battery, online UCSI USB-C and other AC, not charger wattage. The snapshot in `/run/tuf-control-original` is removed on successful restore or reboot. This is not a firmware reset.
4. Display, graphics and battery actions are separate from CPU presets. Panel buttons discover the active eDP output through Niri at 2560×1440. GPU changes can disconnect external displays or require manual logout/reboot. Charge limit uses asusctl and may persist.

**Stability:** negative CO values are experimental and require confirmation. Save your work first; a freeze may prevent cleanup. Closing this window does not undo active settings. Automation is opt-in. Firmware may override settings. Avoid running benchmarks or other power managers that write CPU settings simultaneously.

## CPU automation

Run `up` after syncing the module, then restart the GUI. The selected slot is remembered locally; the system-wide policy is stored separately under `/var/lib/tuf-control` by the service. No GUI or logged-in session is needed for CPU restoration. Display, battery threshold and graphics mode are not part of this policy.

- **Off → Save automation** clears the policy without changing the active CPU settings. **CO 0 + boost off** and **Restore originals** also disable automation before attempting their hardware actions.
- **Last applied → Apply & remember** applies the current draft now (including its CO) and records subsequent successful CPU applies. **Restore CO** only controls future restores.
- **By power source → Save automation** snapshots the saved slots, not unsaved edits. Click each source to cycle slots. Defaults: battery Eco, online USB-C Daily, other AC Compile. Save automation again after changing saved presets. USB-C depends on firmware UCSI reporting, not wattage detection. The saved mapping runs at boot, resume and power events, not immediately. Use Apply CPU to change current settings now.
- **Restore CO** defaults off (restores use CO 0). Turn it on and confirm to restore the selected offsets. After an unclean shutdown with a pending negative CO marker, the next restore disables automatic CO. This is a precaution, not proof of stability or protection against every freeze. A failed hardware restore disables automation and attempts CO 0 with boost off. Check `journalctl -b -u tuf-restore.service`. To bypass restoration during recovery, append `systemd.mask=tuf-restore.service` to the kernel command line for one boot, then disable automation in the GUI.

## Wayland renderer

Use `./run` or the desktop shortcut, not the raw binary. On this TUF, NVIDIA 615 with GPUI 0.2 stopped presenting after startup despite receiving input. The launcher prefers the Radeon Vulkan driver for this window, even in MUX dGPU mode, with Mesa software rendering when the AMD node is absent. It does not change the system GPU mode. `TUF_RENDERER=software ./run` forces software rendering; `TUF_RENDERER=native ./run` leaves selection to Vulkan. Explicit Vulkan driver environment overrides take priority.
