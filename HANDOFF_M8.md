# M8 worktree handoff (`m8-graphics`)

Separate worktree (`../tuf-control-m8`, branch `m8-graphics` from `5b0c2ba`) executing full M8 offline/VM work in parallel with M9 on `central-control`. Do not edit `HANDOFF.md` in this worktree to avoid merge conflicts with M9.

## Scope and order

1. **Track 1 — Integrated/recovery offline prerequisites:** guarded enable-only firmware return action, boot-bound consent, unresolved-attempt protection, and remaining offline prep for the single pooled 5-stage physical session.
2. **Track 2 — Controller-initiated graphics switching:** guarded `Hybrid <-> AsusMuxDgpu` switching through `tuf-controld`, `tufctl`, and GPUI (default-off `graphicsSwitch` opt-in).
3. **Track 3 — LACT / V/F tuning write ownership & rollback:** exclusive backend session and per-domain recovery verification.

## Progress

- **Track 1, Slice 1 — Guarded enable-only dGPU return (`tuf-recover enable-dgpu`):** implemented `tuf_hardware::recovery::DgpuEnable` and `crates/recovery/src/dgpu.rs` with exclusive recovery gate, single-use boot-bound permit, durable unresolved-attempt journal, enable-only `0` write to `dgpu_disable` with no global PCI rescan, and honest post-write `DgpuReturn` readback. Covered by Rust unit tests and `test-supergfx-return` + `test-recovery` NixOS VMs. No host or boot changes.
- **Track 2 — Controller-initiated graphics switching (`Hybrid <-> AsusMuxDgpu`):** added default-off `services.tuf-control.graphicsSwitch`, `Request::GpuSwitch`, `crates/daemon/src/controller/graphics/switch.rs`, `tufctl gpu switch hybrid|dedicated --confirm`, GPUI switch buttons, and `test-supergfx-switch` VM. Verified with unit tests, `test-supergfx-switch`, `test-supergfx`, and `nix flake check`. No host or boot changes.
- **Track 3, Slice 1 — Exclusive V/F session & rollback state machine (`tuf_core::vf::session`):** implemented `Binding`, `BeforeImage`, `TuningSession` (`reserve`, `prepare`, `mark_applied`, `confirm`, `revoke`, `verify_restoration`, `on_restart`), and per-domain `RestorationReceipt` with fault-injection unit tests. No live LACT write endpoint enabled yet.
