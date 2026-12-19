# Development handoff

Start with `git status`, [AGENTS.md](AGENTS.md), [control map](CONTROL_MAP.md) and [roadmap](docs/architecture/roadmap.md). See the [decision register](docs/architecture/decisions.md) for accepted Q1–282 and [glossary](GLOSSARY.md) for terminology. The register preserves design context; proposed interfaces and example measurements are not implementation claims.

## Phase 0

Branch `central-control` starts at `06788a0` (local main one commit beyond the host lock at `bcb8917`). Source check, formatting, strict Clippy and 15 workspace tests passed before implementation. Existing CLI/GUI directly invoke ASUS helpers; the socket service can modify recovery markers during status. The old power timer hit its systemd start limit. See [baseline](docs/evidence/fa507ui-baseline.md). Private backups are outside Git. Recheck deployment before testing; no assumption that the temporary masks persist.

Next: isolate observation from legacy state and helpers, build a bounded persistent controller, add native battery with rollback and offline tests. Keep other capabilities unowned. Use local commits only; do not publish or merge. Preserve unrelated edits in the separate host repository. Builds, simulated tests and relevant passive inspection are allowed. Obtain approval for a scoped live session, activation, changes to services/boot or reboot; credential availability is not authorization. Never record credentials in this project.
