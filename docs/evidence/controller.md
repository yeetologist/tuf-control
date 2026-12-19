# Central controller checkpoint — 2026-12-19

## What passed

Source check, `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `cargo build --release --locked --workspace`, `nix flake check --print-build-logs` and `nix build --no-link .#tuf-control .#tufctl .#tuf-controld` passed. Cargo warns about future incompatibility in transitive `proc-macro-error2` 2.0.1. Final Rust check excerpts (separate package results in workspace order):

```text
Finished `dev` profile [unoptimized] target(s) in 0.18s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

`nix build --no-link .#test-controller` ran the actual packaged service and CLI in two isolated NixOS VMs (see `nix/test.nix`):

- Observation: group access succeeds, outsider denied, writes and legacy recovery refused, restart succeeds, no managed journal or legacy socket.
- Managed: synthetic model, CPU and battery files bound only into the VM service. A trusted user changed 100→80, the VM independently read the file, restarted the controller, checked the previous threshold and restored 100. A second undo was rejected. This is not a physical battery test.
- `crates/daemon/src/server/tests.rs` exercises cached reads under contention, invalid persistence, partial writes, failed verification, interruption, boot mismatch and restore. `crates/hardware/src/{battery,discovery}.rs` test dynamic identity and unknown readings. GPUI state logic tested; visual behavior not verified.

## Host build before the physical test

A local flake override plus `extendModules` evaluated and built the host's legacy parent with `testBoots = true`, without changing its lock file. Both test specialisations contain `tuf-controld.service`, supergfxd and NVIDIA powerd units but no legacy TUF startup, timer, socket or restoration, asusd, asus-shutdown or lactd. The parent retains the old stack. A unit's existence does not prove runtime activity. This build step did not change the bootloader or activate a generation.

To reproduce from the product checkout with a compatible host flake and its `tuf` output, set `HOST_FLAKE` to the host flake directory. This builds without switching or creating a boot entry:

```sh
drv=$(nix eval --raw --no-write-lock-file \
  --override-input tuf-control "git+file://$PWD" \
  "$HOST_FLAKE#nixosConfigurations.tuf" \
  --apply 'host: (host.extendModules {modules = [{services.tuf-control.testBoots = true;}];}).config.system.build.toplevel.drvPath') &&
nix build --no-link --print-out-paths "$drv^out"
```

## Physical battery test — 2026-12-19

**Passed: explicit set, same-boot service restart and explicit restore. Exclusive ownership not established.** Tested the branch at `e9874d5` (application and module through `5a9acca`) on the FA507UI / Ryzen 9 8945H. Verified private backups, dry-activated, then used `switch-to-configuration test` on `tuf-managed` from the isolated boot. No reboot, profile installation or bootloader change. Generation 65 remains the normal boot default. GameMode was absent from the temporary environment. The running CLI and daemon resolved to the same package. The legacy socket was inactive, asusd/ASUS shutdown/LACT and legacy automatic units masked, TLP absent. NVIDIA powerd and supergfxd remained active.

The CLI reported `managed`, `supported: true`, conventional AC online, both UCSI inputs offline, BAT1 present and no prior transaction. The battery was already full. No CPU, GPU or cooling tuning requested.

| Step | Daemon evidence | Independent BAT1 `charge_control_end_threshold` |
|---|---|---:|
| Initial | 100%, no interruption | 100% |
| Unprivileged `tufctl battery set 80` | changed, verified, previous 100% | 80% immediately and 2 seconds later |
| `systemctl restart tuf-controld.service` | new process, verified journal, previous 100%, no interruption | 80% |
| Unprivileged `tufctl battery restore` | changed, verified, previous 80% | 100% |
| After another sampling interval | restored journal, no pending undo, no interruption | 100% at 6 seconds and on final recheck |

These are threshold readbacks, not proof of charging cutoff under load, forced discharge, crash rollback or persistence across suspend, power changes or reboot. Raw logs remain outside Git.

### Additional writer: UPower

UPower 1.91.5 reported `ChargeThresholdEnabled=true`, configured start/end 75/80 and end-only settings support. The udev property was `CHARGE_LIMIT=75,80`; the actual end threshold read 100% before and after this test. No start threshold was exposed in sysfs. `src/up-device-battery.c` restores enabled thresholds when a battery becomes present (lines 470–493, 538–552) and handles explicit `EnableChargeThreshold` requests (661–722). This does not imply a continuous write on every refresh. Its process stayed unchanged during the trial; no competing write was observed. We did not change UPower preferences or restart it.

The controller’s `owner` currently describes the requested deployment, not proven exclusivity. Before automatic restoration or permanent takeover, detect and coordinate UPower threshold policy, preserve its telemetry and critical battery handling, and verify behavior across restarts and power events in separately approved sessions.
