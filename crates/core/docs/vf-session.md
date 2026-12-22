Exclusive V/F tuning session transition and restoration verification.

This offline model accepts only one graphics P0 offset. The before-image
must match the bound revision and contain a nonzero integer P0 observation
inside the verified range. Additional domains, mismatched configuration,
empty evidence and ambiguous zero are unsupported. Only a revoked session
can enter restoration review. A receipt is not evidence of a backend lease.

## Errors

Returns `SessionError` when an unresolved attempt exists, the session binding or
ID does not match, the monotonic lease expired, the session state is invalid,
the before-image is inconsistent, any affected domain lacks a tested recovery
route or independent observation, a proposed offset falls outside verified
limits, or independent post-apply readback fails to match the proposed offset.
