Select the only present `Battery` under a trusted Linux sysfs root (`/sys` or an
isolated test tree). Discovery does not require charge-limit support. Unlike
`AsusPower::new` in asusctl 6.5.0 (`rog-platform/src/power.rs`), it never picks
the first of several present batteries. Each operation repeats discovery and
checks the name, filesystem and inode against an open directory. Access through
`/proc/self/fd` keeps a retargeted class symlink from redirecting the operation.
This identifies a kernel device, not the physical cells behind it.

`Battery::telemetry` returns null if the device cannot be confirmed. Otherwise
unavailable attributes are individually null. `capacity_percent` is the current
charge level. `retention_percent` is the unrounded, unclamped ratio of
`charge_full_uah` to `charge_full_design_uah` times 100, unavailable for zero
design capacity. Energy and charge units are never mixed. `current_now_ua`
keeps the reported sign. Like `AsusPower::read_direct_or_charge_based`, the
power calculation prefers `power_now` in microwatts, falling back to current
and `voltage_now_uv`. `power_w` is the battery-side magnitude, not adapter
wattage. Read `status` separately; attributes are not an atomic sample.

## Errors

Returns an error if supplies cannot be inspected, presence is indeterminate,
or there is not exactly one present battery.
