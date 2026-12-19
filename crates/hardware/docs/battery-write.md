Request a charge limit once, without creating an attribute or persisting policy.
The caller must check the platform and ownership first, then verify separately
with `Battery::threshold`. Readback does not prove that charging has stopped.

The 40–100% range follows TUF Control, not the wider asusctl 6.5.0 setter range.
In `asusd/src/ctrl_platform.rs`, configuration reload, resume, unplug and
shutdown can also write the limit. This operation neither coordinates with
`asusd` nor retries a competing write.

## Errors

The request is outside 40–100%, the battery cannot be confirmed, or the
attribute could not be opened or written completely.
