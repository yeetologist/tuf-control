# M8 worktree handoff (`m8-graphics`)

Based on `5b0c2ba` alongside `central-control`. Use `HANDOFF.md` on the target
for the deployed state. This branch has not been deployed. Do not treat VM
receipts as physical approval or a reason to schedule another reboot.

## Review follow-up

- `24ba416`: enable-only recovery now pins an empty FA507UI bridge and bus
  before the request and checks both firmware flags independently from PCI
  rediscovery. Shared single-use permit checks. Recovery, guarded PCI and
  supergfx return VMs passed; 233 workspace and 44 overlapping guest tests.
- Managed switching is default off. Both directions require the pinned staging
  executable, root bus owner and systemd identity, matching firmware, no
  interrupted benchmark or legacy transaction, and a corroborated pending
  target and attempt. `test-graphics`, `test-supergfx`, `test-supergfx-switch`
  passed, including the false backend and interrupted benchmark cases. 234
  workspace tests. The normal recovery consoles mask these services.
- V/F is an **offline model and read-only journal guard**, not a deployed
  lease or durable write transaction. Only P0 offset proposals with matching
  revisions and nonzero independent before-evidence are modeled. Production
  inspects private journals; save/archive are test fixtures only. No LACT
  write or auto-rollback is exposed; backend exclusivity remains unproven.

## Physical boundary

No host changes. The guarded QEMU PCI implementation does not apply to the
physical pair. See `docs/evidence/graphics.md` for the single pooled session
constraint. Do not arm a partial trial, automatically merge, or assume the
five-console route proves persistence across an Integrated boot. Recheck the
combined tree against the current central branch before any merge decision.
