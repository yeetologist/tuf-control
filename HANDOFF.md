# Development handoff

Start with `git status`, [AGENTS.md](AGENTS.md), [control map](CONTROL_MAP.md) and [roadmap](docs/architecture/roadmap.md). See the [decision register](docs/architecture/decisions.md) for accepted Q1–282 and [glossary](GLOSSARY.md) for terminology. The register preserves design context; proposed interfaces and example measurements are not implementation claims.

## Phase 0 and first M1–M3 slice

Branch `central-control` starts at `06788a0` (local main one commit beyond the host lock at `bcb8917`). Source check, formatting, strict Clippy and 15 workspace tests passed before implementation. At that starting revision, CLI/GUI directly invoked ASUS helpers and the socket service could modify recovery markers during status. The old power timer hit its systemd start limit. See [baseline](docs/evidence/fa507ui-baseline.md). Private backups are outside Git. Recheck deployment before testing; no assumption that the temporary masks persist.

Implemented through `5a9acca`: passive discovery, bounded persistent service, serialized and journaled native threshold changes, previous-limit restore, CLI, GPUI, two test specialisations. [Verification and live gate](docs/evidence/controller.md): 43 Rust tests, strict Clippy, release, flake, package and two VM scenarios passed. Built against the separate host checkout using an ephemeral override. No host repo edits or lock update.

On 2026-12-19 the approved `tuf-managed` temporary activation and [physical threshold test](docs/evidence/controller.md#physical-battery-test--2026-12-19) passed: 100→80, daemon restart, restore to 100 verified independently. Managed was left active via `test`; normal boot default remains generation 65. Recheck the current generation and units before assuming anything about the running system. No standing live-test approval.

[Physical UPower handoff](docs/evidence/controller.md#physical-upower-handoff--2026-12-19) passed on AC with the updated temporary Managed activation. Before rediscovery the controller reported shared and read-only. The battery udev refresh and UPower restart removed threshold support without changing its saved preference or losing telemetry. Native 100→80→100 readbacks passed. After another UPower restart the threshold remained 100%. Both services were active; normal boot is still generation 65, which may reapply older preferences. No standing live-test approval.

Next: build persistent charging preferences and bounded one-time full charging with fake-event, ownership-conflict and recovery tests before requesting any more live validation. Do not conflate the current 100% test reference with the user's previous 80% preference. Other open work: event coalescing and resume, cross-boot recovery review, independent recovery tool/boot and full capability registry. Keep other capabilities unowned.

## Development boundaries

Use local commits only; do not publish or merge. Preserve unrelated edits in the separate host repository. Builds, simulated tests and relevant passive inspection are allowed. Obtain approval for a scoped live session, activation, changes to services/boot or reboot; credential availability is not authorization. Never record credentials in this project.
