# Development handoff

Start with `git status`, [AGENTS.md](AGENTS.md), [control map](CONTROL_MAP.md) and [roadmap](docs/architecture/roadmap.md). See the [decision register](docs/architecture/decisions.md) for accepted Q1–282 and [glossary](GLOSSARY.md) for terminology. The register preserves design context; proposed interfaces and example measurements are not implementation claims.

## Phase 0 and first M1–M3 slice

Branch `central-control` starts at `06788a0` (local main one commit beyond the host lock at `bcb8917`). Source check, formatting, strict Clippy and 15 workspace tests passed before implementation. At that starting revision, CLI/GUI directly invoked ASUS helpers and the socket service could modify recovery markers during status. The old power timer hit its systemd start limit. See [baseline](docs/evidence/fa507ui-baseline.md). Private backups are outside Git. Recheck deployment before testing; no assumption that the temporary masks persist.

Implemented through `5a9acca`: passive discovery, bounded persistent service, serialized and journaled native threshold changes, previous-limit restore, CLI, GPUI, two test specialisations. [Verification and live gate](docs/evidence/controller.md): 43 Rust tests, strict Clippy, release, flake, package and two VM scenarios passed. Built against the separate host checkout using an ephemeral override. No host repo edits or lock update.

On 2026-12-19 the approved `tuf-managed` temporary activation and [physical threshold test](docs/evidence/controller.md#physical-battery-test--2026-12-19) passed: 100→80, daemon restart, restore to 100 verified independently. Managed was left active via `test`; normal boot default remains generation 65. Recheck the current generation and units before assuming anything about the running system. No standing live-test approval.

[Physical UPower handoff](docs/evidence/controller.md#physical-upower-handoff--2026-12-19) passed on AC with the updated temporary Managed activation. Before rediscovery the controller reported shared and read-only. The battery udev refresh and UPower restart removed threshold support without changing its saved preference or losing telemetry. Native 100→80→100 readbacks passed. After another UPower restart the threshold remained 100%. Both services were active; normal boot is still generation 65, which may reapply older preferences. No standing live-test approval.

[One-time full charge](docs/evidence/controller.md#one-time-full-charge) and drift protection through `e80f3b6` were temporarily activated. The [physical barrel-adapter trial](docs/evidence/controller.md#physical-one-time-charge-and-barrel-adapter--2026-12-19) passed: saving 80% did not apply it, controller restart preserved the deadline, cancellation and unplug each restored 80%, and reconnection did not change it. The session ended with the original hardware threshold explicitly restored to **100%**, **80% saved** in TUF Control, no active override, `verified` journal, previous 80%, no interruption. Do not confuse the saved value with the live threshold. Verify current deployment before relying on it. No outstanding physical steps or standing live-test approval.

Implemented standalone `tuf-recover` (`crates/recovery`, `crates/hardware/src/recovery.rs`) and console `tuf-recovery` specialisation (`nix/recovery.nix`, `nix/recovery-package.nix`, `nix/charge-isolation.nix`, `nix/test-recovery.nix`). [Offline and VM verified](docs/evidence/controller.md#independent-recovery--tuf-recover-and-tuf-recovery): 60 Rust tests, strict Clippy, flake checks, all three VM suites and the ephemeral host build with `tuf-baseline`, `tuf-managed` and `tuf-recovery` passed. Not activated or physically booted.

Implemented M4 typed workload policy engine, legacy v1 migration and read-only execution planner (`crates/core/src/policy*`, `crates/daemon/src/controller/policy.rs`, `crates/cli/src/policy.rs`). [Offline and VM verified](docs/evidence/controller.md#typed-workloads-migration-and-execution-planner-m4): 70 Rust tests, strict Clippy, source check (longest function 84 lines), flake checks and all three VM suites passed.

Next work: M5 native ASUS platform profile and cooling verification (plus remaining M1/M3 lifecycle work: capability registry, resume handling, physical `tuf-recovery` boot when separately approved). Keep unrelated hardware domains unowned until their ownership and recovery gates pass. The user wants autonomous implementation and short instructions for physical actions.

## Development boundaries

Use local commits only; do not publish or merge. Preserve unrelated edits in the separate host repository. Builds, simulated tests and relevant passive inspection are allowed. Obtain approval for a scoped live session, activation, changes to services/boot or reboot; credential availability is not authorization. Never record credentials in this project.
