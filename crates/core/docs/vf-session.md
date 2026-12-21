Exclusive V/F tuning session transition and restoration verification.

## Errors

Returns `SessionError` when an unresolved attempt exists, the session binding or
ID does not match, the monotonic lease expired, the session state is invalid,
the before-image is inconsistent, any affected domain lacks a tested recovery
route or independent observation, or a proposed offset falls outside verified
limits.
