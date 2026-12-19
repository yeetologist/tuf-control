# Development handoff

Start with `git status`, [AGENTS.md](AGENTS.md), [control map](CONTROL_MAP.md) and [roadmap](docs/architecture/roadmap.md). See the [decision register](docs/architecture/decisions.md) for accepted Q1–282 and [glossary](GLOSSARY.md) for terminology. The register preserves design context; proposed interfaces and example measurements are not implementation claims.

## Phase 0 and first M1–M3 slice

Branch `central-control` starts at `06788a0` (local main one commit beyond the host lock at `bcb8917`). Source check, formatting, strict Clippy and 15 workspace tests passed before implementation. At that starting revision, CLI/GUI directly invoked ASUS helpers and the socket service could modify recovery markers during status. The old power timer hit its systemd start limit. See [baseline](docs/evidence/fa507ui-baseline.md). Private backups are outside Git. Recheck deployment before testing; no assumption that the temporary masks persist.

Implemented through `5a9acca`: passive discovery, bounded persistent service, serialized and journaled native threshold changes, previous-limit restore, CLI, GPUI, two test specialisations. [Verification and live gate](docs/evidence/controller.md): 43 Rust tests, strict Clippy, release, flake, package and two VM scenarios passed. Built against the separate host checkout using an ephemeral override, not activated or installed. No host repo edits or lock update. The old pinned host still runs its existing clients until deployment.

Next live gate: obtain authorization for a boot into the built `tuf-managed` environment and a scoped battery-only read/set/verify/restore session. Reconfirm loaded version, ownership, identity and threshold, stop on mismatch. No CPU or GPU experiments. Never treat the manually measured 80→100 threshold as evidence of controller recovery. Other open work: event coalescing and resume, cross-boot recovery review, persistent charging preferences/one-shot expiry, independent recovery tool/boot and full capability registry. Keep other capabilities unowned.

## Development boundaries

Use local commits only; do not publish or merge. Preserve unrelated edits in the separate host repository. Builds, simulated tests and relevant passive inspection are allowed. Obtain approval for a scoped live session, activation, changes to services/boot or reboot; credential availability is not authorization. Never record credentials in this project.
