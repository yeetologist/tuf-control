# Development handoff

Start with `git status`, [AGENTS.md](AGENTS.md), [control map](CONTROL_MAP.md) and [roadmap](docs/architecture/roadmap.md). See the [decision register](docs/architecture/decisions.md) for accepted Q1–282 and [glossary](GLOSSARY.md) for terminology. The register preserves design context; proposed interfaces and example measurements are not implementation claims.

## Phase 0 and first M1–M3 slice

Branch `central-control` starts at `06788a0` (local main one commit beyond the host lock at `bcb8917`). Source check, formatting, strict Clippy and 15 workspace tests passed before implementation. At that starting revision, CLI/GUI directly invoked ASUS helpers and the socket service could modify recovery markers during status. The old power timer hit its systemd start limit. See [baseline](docs/evidence/fa507ui-baseline.md). Private backups are outside Git. Recheck deployment before testing; no assumption that the temporary masks persist.

Implemented through `5a9acca`: passive discovery, bounded persistent service, serialized and journaled native threshold changes, previous-limit restore, CLI, GPUI, two test specialisations. [Verification and live gate](docs/evidence/controller.md): 43 Rust tests, strict Clippy, release, flake, package and two VM scenarios passed. Built against the separate host checkout using an ephemeral override. No host repo edits or lock update.

On 2026-12-19 the approved `tuf-managed` temporary activation and [physical threshold test](docs/evidence/controller.md#physical-battery-test--2026-12-19) passed: 100→80, daemon restart, restore to 100 verified independently. Managed was left active via `test`; normal boot default remains generation 65. Recheck the current generation and units before assuming anything about the running system. No standing live-test approval.

[UPower coordination](docs/evidence/controller.md#upower-coordination) is implemented in source, not activated. Rust probe identified the competing 80% policy on the previous managed deployment; sysfs read 100%. The new daemon blocks set and restore if UPower can control the threshold or ownership is uncertain. The isolated NixOS rule removes only the system battery’s `CHARGE_LIMIT` hint on this board. No preference or critical action changed. Next live gate: separately approve deployment and fresh battery discovery, verify the rule and UPower telemetry before considering a new physical test. Do not enable automatic charging until then. Other open work: event coalescing and resume, cross-boot recovery review, persistent charging preferences/one-shot expiry, independent recovery tool/boot and full capability registry. Keep other capabilities unowned.

## Development boundaries

Use local commits only; do not publish or merge. Preserve unrelated edits in the separate host repository. Builds, simulated tests and relevant passive inspection are allowed. Obtain approval for a scoped live session, activation, changes to services/boot or reboot; credential availability is not authorization. Never record credentials in this project.
