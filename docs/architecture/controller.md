# Controller architecture — target, not current deployment

The [decision register](decisions.md) defines the behavior. [Roadmap](roadmap.md) orders delivery. Check [current evidence](../../CONTROL_MAP.md) before assuming a feature is usable.

```text
GPUI / quick panel       CLI / shell         session agent (Niri)
           \                  |                    /
             versioned bounded local requests/events
                              |
                       system controller
     observations -> resolve policy -> plan -> preflight -> journal
          ^                                                   |
          |               single writer                       v
          +--- reconcile <- verify <- execute <- authorize & lock
                                | failure
                    rollback or conservative recovery
```

- The machine gates capabilities by model, power source, ownership, backend availability, observation freshness and demonstrated restoration. A supported API is not evidence of a successful write. Discover without waking a suspended GPU or invoking SMU helpers.
- Firmware constraints, recovery and exclusive sessions outrank manual overrides. Manual choices outrank command sessions and automation; stable priorities select one workload. Resolve presets and power variants into an immutable active snapshot. Re-evaluate restrictions on resume; never blindly replay experimental settings.
- Separate requested settings, observed values, evidence, saved policy, drafts and transactions. Preserve means leave a value alone now; unmanaged means no authority; stock means release custom tuning. Saving is not applying. Imports never grant permissions.
- Preflight required components before writes. Coordinate platform → cooling → CPU → GPU and verify dependencies after invalidating changes. Record per-stage results and fail closed when recovery is incomplete. Safety requests outrank queued changes but never create a second writer.
- Bounded client reads must stay responsive during writes. Observe system events, coalesce changes and use slow fallback sampling. No command strings or arbitrary privileged file paths in the protocol. Desktop actions remain in the user session.
- Keep the existing backend for each unmigrated domain isolated in the legacy deployment. No desktop, device, package or service takeover follows from installing a client. Test migrated behavior with fakes, then in an isolated generation, then in separately authorized hardware sessions.
