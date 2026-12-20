Access the FA507UI ACPI profile or pinned ASUS curve interface. Only the
serialized managed transaction may write. Staging does not enable a curve.

# Errors

Returns an error on unsupported, missing, changed or invalid attributes or I/O
failure. Writes are sequential; the caller must verify both fans and recover
from partial changes. Driver readback does not prove physical fan response.
