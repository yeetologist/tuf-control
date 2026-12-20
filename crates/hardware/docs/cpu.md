Use the FA507UI AMD P-State interface or the explicitly configured `RyzenAdj`
backend. Only the serialized managed controller may request changes. Reading
limits is an active SMU operation. CO success is acknowledgement only.

# Errors

Fails on incomplete policies, invalid data, unsupported backend, failed command,
missing acknowledgement, I/O error or mismatched readback. A write may be partial.
