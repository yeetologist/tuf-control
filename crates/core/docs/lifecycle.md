Evaluate one deterministic step of the opt-in automatic workload activation and
end-of-override restoration lifecycle. Real hardware writes remain opt-out by
construction in shadow mode and require all coordination, recovery and live
gates to be verified before any future execution path can authorize a write.

# Errors

Returns an error if the underlying policy store or automation session rejects
the supplied evidence, workload reference or policy state.
