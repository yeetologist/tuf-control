# Development handoff

Start with `git status`, [AGENTS.md](AGENTS.md), [control map](CONTROL_MAP.md) and [roadmap](docs/architecture/roadmap.md). See the [decision register](docs/architecture/decisions.md) for accepted Q1–282 and [glossary](GLOSSARY.md) for terminology. The register preserves design context; proposed interfaces and example measurements are not implementation claims.

## Phase 0 and first M1–M3 slice

Branch `central-control` starts at `06788a0` (local main one commit beyond the host lock at `bcb8917`). Source check, formatting, strict Clippy and 15 workspace tests passed before implementation. At that starting revision, CLI/GUI directly invoked ASUS helpers and the socket service could modify recovery markers during status. The old power timer hit its systemd start limit. See [baseline](docs/evidence/fa507ui-baseline.md). Private backups are outside Git. Recheck deployment before testing; no assumption that the temporary masks persist.

Implemented through `5a9acca`: passive discovery, bounded persistent service, serialized and journaled native threshold changes, previous-limit restore, CLI, GPUI, two test specialisations. [Verification and live gate](docs/evidence/controller.md): 43 Rust tests, strict Clippy, release, flake, package and two VM scenarios passed. Built against the separate host checkout using an ephemeral override. No host repo edits or lock update.

On 2026-12-19 the approved `tuf-managed` temporary activation and [physical threshold test](docs/evidence/controller.md#physical-battery-test--2026-12-19) passed: 100→80, daemon restart, restore to 100 verified independently. Managed was left active via `test`; normal boot default remains generation 65. Recheck the current generation and units before assuming anything about the running system. No standing live-test approval.

[Physical UPower handoff](docs/evidence/controller.md#physical-upower-handoff--2026-12-19) passed on AC with the updated temporary Managed activation. Before rediscovery the controller reported shared and read-only. The battery udev refresh and UPower restart removed threshold support without changing its saved preference or losing telemetry. Native 100→80→100 readbacks passed. After another UPower restart the threshold remained 100%. Both services were active; normal boot is still generation 65, which may reapply older preferences. No standing live-test approval.

[One-time full charge](docs/evidence/controller.md#one-time-full-charge) and same-boot drift protection are built but not activated. The GUI and CLI separate saving from applying, and expose a bounded temporary override and cancellation. No preference was seeded or hardware changed in this development pass. ACAD/UCSI events wake the sampler via a root-only socket; timeout sampling remains a fallback. An interrupted write still needs review. Unexpected drift during the override stops it and blocks further changes on that device for this boot. Old boot or new device: no automatic replay. Recheck the running package before attempting any commands.

Next physical gate: temporary Managed deployment, saved-limit and one-time charge validation, then a supervised disconnect and reconnect of the barrel adapter. The previous test reference was 100%, not a request to erase the earlier 80% conservation preference. Keep live steps together; the user wants autonomous implementation and short instructions for physical actions. Other open work: resume, cross-boot recovery review, independent recovery tool/boot and full capability registry. Keep other capabilities unowned.

## Development boundaries

Use local commits only; do not publish or merge. Preserve unrelated edits in the separate host repository. Builds, simulated tests and relevant passive inspection are allowed. Obtain approval for a scoped live session, activation, changes to services/boot or reboot; credential availability is not authorization. Never record credentials in this project.
