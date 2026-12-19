# Own policy, not every driver

A single persistent system controller resolves intent and serializes hardware changes, with unprivileged GUI, CLI and desktop clients. Replacing every daemon at once would lose functioning recovery paths; migrate per capability only after verification and restoration, and never run two independent writers for the same capability. Firmware protections remain authoritative.
