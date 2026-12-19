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

## Host build, not activation

A local flake override plus `extendModules` evaluated and built the host's legacy parent with `testBoots = true`, without changing its lock file. Both test specialisations contain `tuf-controld.service`, supergfxd and NVIDIA powerd units but no legacy TUF startup, timer, socket or restoration, asusd, asus-shutdown or lactd. The parent retains the old stack. A unit's existence does not prove runtime activity. No bootloader change or generation switch.

To reproduce from the product checkout with a compatible host flake and its `tuf` output, set `HOST_FLAKE` to the host flake directory. This builds without switching or creating a boot entry:

```sh
drv=$(nix eval --raw --no-write-lock-file \
  --override-input tuf-control "git+file://$PWD" \
  "$HOST_FLAKE#nixosConfigurations.tuf" \
  --apply 'host: (host.extendModules {modules = [{services.tuf-control.testBoots = true;}];}).config.system.build.toplevel.drvPath') &&
nix build --no-link --print-out-paths "$drv^out"
```

## Next live gate — not run

1. Obtain explicit approval for deployment and separately for the threshold experiment. Preserve the original generation and verify backups. Check the actual active service, build, battery identity, writable threshold and absence of external writers. Stop on missing or conflicting observations.
2. With stable AC and an initial 100% threshold, use the matching CLI to request 80%, read the same battery's `charge_control_end_threshold` independently and inspect `tufctl battery status --json`. If initial conditions differ, reassess before writing.
3. Restore the previous 100% via `tufctl battery restore` within the same boot. Independently read back the threshold again. On failure retain the journal, stop further changes and review the original value and observed state. Do not blindly replay a snapshot after a reboot.
4. Record results without machine identifiers. No CPU, GPU, cooling, application benchmarks or automated replay in this session. Test resume and physical supply transitions separately.
