# Privileged helper (placeholder)

A few jobs need root. They will live in a small daemon registered with `SMAppService` that the app talks to over XPC. **None of that exists yet.** The tool in `Sources/` prints a message and exits. The app does not contain it, register it or talk to it.

Planned jobs, and nothing else (see [PLAN.md](../docs/PLAN.md) §4 and [DECISIONS.md](../docs/DECISIONS.md)):

1. Move validated root-owned items to quarantine
2. `pkgutil --forget`
3. `launchctl bootout`
4. Thin local Time Machine snapshots
5. `sfltool dumpbtm`
6. `purge` inactive memory

## Rules before any of this is written

- No "run this command" method. One typed XPC method per job.
- Both ends check the other's code signature and Team ID. This needs the Developer ID account.
- The helper checks every path again itself, with `openat` and `O_NOFOLLOW`. It never trusts the app's check.
- A security review before the first release that contains it.

`LaunchDaemons/io.github.shivankk26.sweep.helper.plist` is a draft of the launchd file `SMAppService` will need. Nothing installs it.
