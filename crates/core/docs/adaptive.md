Offline experimental adaptive tuning evidence gate and bounded trial model.

This module is strictly offline and isolated from live hardware routing. It
evaluates fixed-policy benchmark evidence before permitting any simulated
adaptive trial and enforces bounded duration, step limits, thermal cutoffs,
stale-sensor refusal, failure quarantine and explicit reviewed recovery.

# Errors

Returns typed blockers or an error string when inputs are malformed, clocks
move backwards, prerequisites are unproven, baselines are stale or unmatched,
bounds escalate demand or unsupported controls are requested.
