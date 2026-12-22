Single attended FA507UI recovery leg. Use only under the isolated console
lock, after boot-specific authorization and durable intent. The caller must
provide fresh independent AMD console observations. Removal order is HDA,
then unbound display. The separate firmware leg requires a reviewed PCI-only
return. `EcoHold` additionally requires a reviewed live cycle and leaves the
firmware disable asserted for a separately supervised persistence test.
It does not initiate a reboot or an automatic return. No global rescan, module unloading, MUX change or automatic retry.

## Errors

Incomplete or changed observations, a failed request, or incomplete restoration
require manual review. A failed write is not proof of an unchanged device.
