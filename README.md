# Sweep

An open-source cleaner and system utility for macOS. Free, no telemetry, no account, no scare tactics.

> **Status: pre-alpha.** Sweep can look at your disk but **cannot delete anything yet**. There is no release to download.

## The safety promise

1. **A scan only reads.** It never changes, moves or deletes anything, and never starts another program.
2. **Every item has a tier and a reason.** You see what it is, how big it is and what removing it costs you.
3. **Some places are off limits, always.** System files, credentials, iCloud and your documents are blocked in [one central path guard](core/sweep-core/src/guard.rs) that no rule can override.
4. **Unknown is never "empty".** If Sweep cannot look somewhere, it says so.
5. **Honest about undo.** Files will go to the Trash and can be put back. Space returns once you empty the Trash. Commands such as `brew cleanup` delete immediately, and Sweep labels them "not undoable".

| Tier | Meaning | Selected for you? |
|---|---|---|
| 1 Safest | Rebuildable, not in use, and measured on a real Mac | Yes |
| 2 Check first | Probably fine, but look at it | No |
| 3 Personal | Your data. Review only | Never |
| 4 Keep | Shown so you know why it stays | Never |

No rule has been measured on a real Mac yet, so nothing is in tier 1 today. [You can help with that.](CONTRIBUTING.md#verify-a-rule-on-your-mac)

## Try it

You need [Rust](https://rustup.rs).

```sh
cd core
cargo run --release -- scan            # your home folder
cargo run --release -- scan --items    # list every item
cargo run --release -- scan --json     # for scripts
```

The app needs a Mac with Xcode 16 or later and [XcodeGen](https://github.com/yonaskolb/XcodeGen):

```sh
scripts/build-ffi.sh
cd app && xcodegen && open Sweep.xcodeproj
```

## What is in here

| Folder | Contents |
|---|---|
| [`core/`](core) | Rust engine (`sweep-core`), the `sweep` command, and the Swift bindings (`sweep-ffi`) |
| [`app/`](app) | SwiftUI app for macOS 14 and later |
| [`helper/`](helper) | Placeholder for the privileged helper |
| [`rules/`](rules) | What can be cleaned, as YAML files anyone can add to |
| [`docs/`](docs) | Plan, decisions and formats |

The engine builds and tests on Linux too. Only the app and the process checks need macOS.

## Contributing

Rules are the easiest way in, and need no code. See [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems as described in [SECURITY.md](SECURITY.md).

## Licence

Code: [Apache-2.0](LICENSE). Everything in `rules/`: [CC0](rules/LICENSE), so other tools can use the rules too.
