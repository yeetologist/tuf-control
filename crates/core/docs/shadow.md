Step the synthetic shadow execution harness for one deterministic event.
Records shadow-only state transitions without starting monitors or authorizing
real hardware writes.

# Errors

Returns an error if the underlying policy store, session or lifecycle engine
rejects the supplied input or action.
