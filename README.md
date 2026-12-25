# Sweep

An open-source cleaner and system utility for macOS. Free, no telemetry, no account, no scare tactics.

> **Status: pre-alpha.** Sweep can look at your disk, move caches and junk to the Trash, and run the cleanup commands of tools such as Homebrew, all from the command line. The app only looks. There is no release to download.

## The safety promise

1. **A scan only reads.** It never changes, moves or deletes anything, and never starts another program.
2. **Every item has a tier and a reason.** You see what it is, how big it is and what removing it costs you.
3. **Some places are off limits, always.** System files, credentials, iCloud and your documents are blocked in [one central path guard](core/sweep-core/src/guard.rs) that no rule can override.
4. **Unknown is never "empty".** If Sweep cannot look somewhere, it says so.
5. **Honest about undo.** Files go to the Trash and `sweep undo` puts them back. Space returns once you empty the Trash. Commands such as `brew cleanup` delete immediately and nothing can undo them. Sweep labels them "not undoable" and only runs them if you allow it with a flag of its own.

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

cargo run --release -- clean --tier 2         # preview, changes nothing
cargo run --release -- clean --tier 2 --yes   # move it to the Trash
cargo run --release -- undo last              # put it all back
cargo run --release -- undo --list            # what can be put back
```

`clean` checks every item again right before it moves. It skips anything that changed since the scan, is in use, or might be. Tiers 3 and 4 can never be cleaned. Cleaning needs a Mac: elsewhere Sweep cannot tell what is in use, so it moves nothing.

The app needs a Mac with Xcode 16 or later and [XcodeGen](https://github.com/yonaskolb/XcodeGen):

```sh
scripts/build-ffi.sh
cd app && xcodegen && open Sweep.xcodeproj
```

### Commands of other tools

Homebrew, npm, pnpm, pip, Go, Docker and Xcode's simulators have cleanup commands of their own. The preview shows what would run, and what the tool itself says about it. They delete immediately, so `--yes` is not enough:

```sh
cargo run --release -- clean --rule homebrew.cache                          # preview
cargo run --release -- clean --rule homebrew.cache --yes --allow-commands   # run it, no undo
```

Sweep runs a command only if the tool has a version the rule was written for, works in the folder the rule names, and is not in use.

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
