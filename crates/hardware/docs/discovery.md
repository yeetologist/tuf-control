Read one observation from a sysfs root and a cpuinfo file, without running helpers.
`supported` identifies the target only; it does not verify any control or authorize a write.
Unlike `power::check_model`, discovery matches `FA507UI` as a product token and
`8945H` in CPU model-name fields, not arbitrary substrings of either file. Missing
or conflicting model readings fail closed. The reads are not atomic. Refresh after a power or platform change.

`power.ports` lists ACAD and each `ucsi-source-psy-*` supply by name, sorted, with
`online` true for `1`, false for `0` and null for missing or malformed readings.
`external` is true if any input reports online, false if ACAD and all discovered
UCSI inputs report offline, otherwise null. `source` reports:

- `multiple` for two or more online inputs, without choosing a winner;
- `unknown` for missing ACAD, incomplete enumeration or an unreadable flag unless
  multiple online inputs are already known;
- otherwise `battery` for none online, `ac` for ACAD alone or `usb_c` for one UCSI input.

Unlike `power::supply`, discovery does not prioritize USB-C. Unlike asusctl 6.5.0
(`asusd/src/lib.rs`, `is_any_external_power_online`), it does not treat an unreadable
input as offline. Online signals do not establish the effective connector, charging
state or available input power.

`platform` and `boost` are independent readings, null when unavailable. `fans` is
null without a unique ASUS custom curve interface. Discovery skips hwmon links
outside the platform tree before reading names and does not poll GPU sensors. For that interface, `cpu_enabled`
and `gpu_enabled` report custom curve mode (`1` enabled, `2` disabled, otherwise
null), not fan motion. See asusctl 6.5.0 `rog-profiles/src/lib.rs` and
`rog-profiles/src/fan_curve_set.rs` (`CurveData::write_to_device`).
