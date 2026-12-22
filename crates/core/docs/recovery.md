# Multi-domain interruption recovery (`tuf_core::recovery`)

Models durable intent, ordered verification stages, failure reconciliation and
reverse-order compensation decisions for planned platform + paired cooling + CPU
transactions without touching hardware or enabling a combined writer.

## Ordered stages (handoff to 02 and 04)

1. `Baseline` — baseline snapshots validated and recorded before any hardware write.
2. `Platform` — ACPI platform profile write (note upstream `asusctl`/`asus-wmi`:
   writing a platform profile can clear custom fan-curve activation).
3. `Cooling` — paired CPU/GPU fan-curve staging and activation.
4. `Cpu` — boost disable, CO 0 clear, EPP staging, `RyzenAdj` limits, boost, optional
   negative CO.
5. `Verification` — cross-domain readback verification and durable receipt.

## Reverse-order compensation and hard invariants

Compensation evaluates strictly in reverse domain order: `Cpu -> Cooling -> Platform`.

- Never blindly replay boot markers across a reboot (`RebootMismatch` blocks).
- Never raise CPU power limits automatically (`would_raise_power` refuses limit
  increases and selects conservative demand reduction).
- Never restore unknown Curve Optimizer offsets (`co_steps < 0` or any fault/drift
  locks CO and only requests CO 0 with no voltage readback claim).
- Never roll past unresolved controls: an `Incomplete` or `Blocked` CPU control
  blocks Cooling and Platform rollback; an `Incomplete` or `Blocked` Cooling control
  blocks Platform rollback.
- Distinguish `FullyVerified`, `RolledBack`, `Reduced`, `Partial`, `Blocked`, and
  `Incomplete` honestly.
- Re-evaluating or re-running recovery on an already-resolved or blocked record is
  idempotent and never unlocks `co_locked` or escalates from `Reduced` to
  `RolledBack`.

# Errors

Returns a `ValidationError` when a transaction record has an unsupported schema
version, missing identity fields, a non-AC power source, invalid inactive cooling
tables, out-of-range or unaligned Curve Optimizer steps, an out-of-order stage
sequence, or an inconsistent phase/receipt state. Execution and persistence
helpers propagate backend or store errors after persisting an `Incomplete` record
and locking Curve Optimizer.
