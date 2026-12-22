# TUF Control — agent guide

## Boundary and resume

- Goal: one Rust control center for the ASUS TUF A15 FA507UI (Ryzen 9 8945H) on x86_64 NixOS. TUF Control owns policy; drivers, firmware and retained backends execute it. Never bypass firmware protections or claim support for untested hardware.
- Start with `git status`, `HANDOFF.md`, `CONTROL_MAP.md`, `README.md`, the relevant crates and `nix/module.nix`. Check the deployed version before attributing live behavior to this checkout. Preserve user changes. Continue independent work if blocked; don't reopen accepted decisions without new evidence.
- When present, `../tuf-control-sources/` contains read-only upstream references. Its `README.md` records revisions; `audit/` contains observations, not a live inventory. Check each source's license and attribution requirements before reuse. Keep original TUF Control code MIT.
- Keep changes in this repository unless explicitly asked to modify the host or another project. Commit each completed small, coherent change promptly with a separate Conventional Commit; do not accumulate unrelated work into one large commit. Push verified commits to the working branch and use `gh-yeet` for GitHub CLI operations. Never force-push or merge automatically.
- After pushing a branch, do not wait or poll for GitHub Actions/CI to finish. Report the push and continue with the task; the user will report a CI failure or other problem when one needs attention. Do not repeatedly rerun or investigate CI failures unless the user asks or provides the failure.
- Proceed autonomously by default, including implementation, documentation, synthetic and VM tests, CI configuration, commits and pushes. Do not ask the user to run commands, inspect files or approve ordinary work. Report checkpoints and continue without waiting for a reply.
- **Prevent tool loops.** Every call must advance the task. Reuse successful results unless a relevant change or a specific verification requirement justifies a fresh check. If two equivalent checks return the same result without advancing the task, stop repeating them, even with different wording or extra commands. Change approach or move to the next independent task. If blocked, explain the concrete blocker instead of polling.
- Read-only checks have standing authorization, including live physical device reads, telemetry, baselines and independent readback. Proceed without asking, even if reading a device may briefly wake it. Prefer cached or non-waking observations and report any observed power-state changes.
- pkexec worked! ✅ I'll use it for privileged desktop operations going forward. Use the desktop authentication prompt for the approved command only; authentication does not replace explicit authorization.
- Ask only when a physical operation requires fresh authorization or hands-on participation. Name the exact action and why it is needed. Get explicit approval before hardware writes, service or boot changes, reboot, logout, live tuning, rollback, MUX switching or stress tests. A tool that changes settings or starts a service is not read-only, even if labelled “inspect”.

## Choosing work

**Every migration task must fix an observable defect, enable a required feature, improve measured performance, or satisfy a necessary architectural dependency. Otherwise, defer it.**

- Before starting or delegating, name the affected workflow or dependency and how to verify success. Give delegated agents this guide and relevant entry points. A coding task does not authorize live changes.
- Prioritize safe recovery, correct hardware state and exclusive ownership over removing dependencies. Establish reliable event handling, capability detection and verification before retiring a backend. Don't reimplement drivers or unrelated upstream features.
- Keep policy in `crates/core`, hardware access in `crates/hardware`, privileged orchestration in `crates/daemon`, and the shared wire contract in `crates/protocol`. Keep `crates/cli` and `crates/gui` consistent. Never run the GUI as root.

## Reference-first migration

**Read the reference → trace observable behavior → implement in Rust → verify against the reference → optimize only with measurements.**

- Trace callers, defaults, configuration, startup, power events, resume, shutdown and recovery. Identify every writer, including services that restore settings when automatic switching is disabled. Record the baseline before changing behavior.
- Aim for one writer per capability. If competing writes can't be excluded, report shared or unmanaged state. Don't race an external daemon with repeated writes. Retain the working backend until its replacement has verified behavior and a rollback path.
- Test the path the application actually uses. Cite reference and Rust paths or symbols, matched inputs, results and remaining differences. A successful command, a sysfs file's existence or a passing unit test does not prove hardware support.
- Preserve behavior, not upstream structure. Document deliberate differences, their reason, impact and regression check. Preserve existing user-visible semantics unless an accepted decision calls for a change. Never weaken safety for parity or speed.
- Before optimizing, capture a comparable baseline. Report workload, power source, platform and GPU mode, settings, correctness checks and before/after measurements, including regressions. Keep experiments separate from defaults.

## Hardware safety and evidence

- Default to offline tests with synthetic inputs, fake backends and isolated temporary state. Never use personal configuration as a test fixture. Never commit credentials, unsanitized recordings, machine backups, caches or builds.
- Check what inspection tools actually do, including any SMU commands. Before a reset or takeover, verify a private backup, identify a recovery path and preserve unrelated settings. Never replay boot-specific recovery markers as configuration.
- Distinguish configured, requested and observed state. For an approved live change, capture the baseline, change one control, read back independently, restore and verify restoration. Report unsupported, unavailable and unverified values honestly. Curve Optimizer acknowledgement is not voltage readback.
- Keep firmware defaults, managed workloads, conservative recovery and restoring a snapshot distinct. Preserve opt-ins for undervolting and automatic restoration. Never silently switch the MUX, terminate applications or bypass interruption markers.

## Engineering

- Smallest complete diff. Reuse existing modules and compatible maintained crates. Prefer pure Rust and typed errors. Avoid speculative abstractions. Leave generated files to their generators.
- Inherit workspace lints; never loosen or override them. No unsafe code, production `unwrap`/`expect`/`panic`, `todo!`, `unimplemented!` or `unreachable!`. Keep Rust functions under 100 lines.
- Follow `.github/check-source.py`: keep rationale in documentation, not handwritten code comments. Preserve required notices and shebangs. Do not alter checks or expected results merely to get a pass.

## Verification and handoff

Run applicable CI checks from the repository root before committing:

```sh
python3 .github/check-source.py
nix develop -c cargo fmt --all -- --check
nix develop -c cargo clippy --locked --workspace --all-targets -- -D warnings
nix develop -c cargo test --locked --workspace
nix develop -c cargo build --release --locked --workspace
nix flake check --print-build-logs
nix build .#tuf-control .#tufctl .#tuf-controld
```

Report final Clippy and test result lines when run. Separate offline, integration and live evidence. At checkpoints, record what changed, skipped checks, remaining differences, temporary system changes and the next recovery or verification step. A passing build is not hardware validation.
