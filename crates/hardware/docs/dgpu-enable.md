For exclusive FA507UI console recovery only. Preparation pins the empty NVIDIA
branch, downstream bus and disabled WMI attribute. Verification repeats those
checks and requires both firmware views, Optimus and the enabled AMD panel.
Execution consumes the action and requests only `dgpu_disable=0`. It never
changes the MUX or requests a PCI rescan. The boolean describes stable firmware
clearance, not PCI rediscovery, binding or completed recovery.

## Errors

Refuses unsupported, conflicting or changed evidence and failed I/O. An error
after the request does not establish that the flag is unchanged. Preserve the
attempt record for independent review; never retry automatically.
