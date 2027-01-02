# Undust

An open-source cleaner and system utility for macOS. Free, no telemetry, no account, no scare tactics.

> **Status: pre-alpha.** From the command line, Undust can look at your disk, move caches and junk to the Trash, run the cleanup commands of tools such as Homebrew, show what uses your memory and free some of it, uninstall apps with the files they leave behind, list what starts by itself on your Mac, look for malware, find newer versions of your apps, and show what apps and browser extensions may do. The app can scan for caches and junk, show what takes up space, list developer caches and AI models, find duplicates and large files, move what you choose to the Trash, uninstall apps, and restore all of that. Its icon in the menu bar shows how busy your Mac is. It can look by itself on a schedule and tell you what it found. The `undust` command is there to [try](#try-it) as a test build. The app has to be built from source.

## The safety promise

1. **A scan, audit or memory check only reads.** It never changes, moves or deletes anything, never starts another program, and sends nothing anywhere. Only `undust report` asks other programs such as Docker, and [only for lists](docs/REPORT.md#what-it-asks-other-programs). Freeing up memory is a step of its own that you start.
2. **Every item has a tier and a reason.** You see what it is, how big it is and what removing it costs you.
3. **Some places are off limits, always.** System files, credentials, browser profiles, iCloud and your documents are blocked in [one central path guard](core/undust-core/src/guard.rs) that no rule can override. The one exception is a single duplicate, large file or installer that you pick yourself, and that has [a stricter guard of its own](core/undust-core/src/guard/picked.rs).
4. **Unknown is never "empty".** If Undust cannot look somewhere, it says so.
5. **Honest about undo.** Files go to the Trash and `undust undo` puts them back. Space returns once you empty the Trash. Commands such as `brew cleanup` delete immediately and nothing can undo them. Undust labels them "not undoable" and only runs them if you allow it with a flag of its own. Ending a process cannot be undone either, nor can the repairs of `undust optimize`.

| Tier | Meaning | Selected for you? |
|---|---|---|
| 1 Safest | Rebuildable, not in use, and measured on a real Mac | Yes |
| 2 Check first | Probably fine, but look at it | No |
| 3 Personal | Your data. Review only | Never |
| 4 Keep | Shown so you know why it stays | Never |

No rule has been measured on a real Mac yet, so nothing is in tier 1 today. [You can help with that.](CONTRIBUTING.md#verify-a-rule-on-your-mac)

## Try it

On a Mac with macOS 14 or later, Apple silicon or Intel. With [Homebrew](https://brew.sh):

```sh
brew install shivankk26/undust/undust
```

That one line works on a new Mac: it adds the tap and, because it names the formula in full, trusts only that formula, which Homebrew 6 and later [ask for](https://docs.brew.sh/Tap-Trust) with taps outside Homebrew. Later versions come with `brew upgrade undust`. With the short name, trust the formula first:

```sh
brew tap shivankk26/undust
brew trust --formula shivankk26/undust/undust
brew install undust
```

Or without Homebrew. This puts one file, `undust`, into `~/.local/bin`, after checking its SHA-256, and needs no password. [Read the script](scripts/install.sh) first if you like:

```sh
curl -fsSL https://raw.githubusercontent.com/ShivankK26/undust/main/scripts/install.sh | sh
```

**Undust was called Sweep** until 0.2.0. If you have `sweep`, see [switching from Sweep](docs/UNDO-JOURNAL.md#switching-from-sweep). What Sweep moved can still be put back with `undust undo`.

A first safe run. **Only the menu moves anything, and only after you press `y`:**

```sh
undust doctor           # may Undust look everywhere? If not, how to allow it
undust scan             # what exists on this Mac: one line per tier and its largest items
undust                  # the menu: Clean, Purge, Uninstall, Status and more
undust status           # live: processor, memory, disk, network and battery
undust report           # the whole Mac at a glance, ranked by tier
undust clean --tier 2   # preview of a cleanup with the "check first" items; --yes moves them
undust undo last        # puts back what the last cleanup moved to the Trash
```

- **Nothing goes without your word.** `clean` and `purge` only show a preview until you add `--yes`, or choose from a list with `undust purge --pick`. In a terminal, `purge --yes` asks once more before it moves more than 5 GB, unless you named the folders with `--root`. `installers` needs `--clean`, and then asks. Tiers 3 and 4 are never cleaned, whatever you add.
- **Files go to the Trash,** and `undust undo last` puts them back. Only the [commands of other tools](#commands-of-other-tools) delete immediately, and they need `--allow-commands` as well.
- **Full Disk Access.** Without it Undust skips what macOS keeps private and says so. `undust doctor` tells you where to turn it on for your terminal app (System Settings → Privacy & Security → Full Disk Access). It only lets Undust look. What it may clean stays the same.
- **Not signed by an Apple Developer account,** because the project has none. The builds are signed ad hoc. macOS blocks such a program only if a browser downloaded it. Homebrew and the installer do not use one, and the installer removes that quarantine mark from `undust`, from no other file. If you download the archive from the [releases](https://github.com/ShivankK26/undust/releases) yourself, compare its SHA-256 and then run `xattr -d com.apple.quarantine undust`.
- **Updates:** `undust update` installs the newest release after checking its SHA-256, and `undust update --check` only looks. Test builds count only with `--pre`. If Homebrew installed Undust, it tells you to run `brew upgrade undust` instead. It goes online only when you run it, and sends nothing about you or your Mac.
- **Another version or folder:** put `UNDUST_VERSION=v0.1.0-alpha.1` or `UNDUST_INSTALL_DIR=/usr/local/bin` in front of `sh`, not of `curl`. The old names `SWEEP_VERSION` and `SWEEP_INSTALL_DIR` work until 0.3.0.
- **To remove Undust,** run `brew uninstall undust`, or delete `~/.local/bin/undust`. Its history of cleanups is in `~/Library/Application Support/Undust`.

## In the terminal

Type `undust` without anything after it. A menu opens: Clean, Purge, Uninstall, Installers, Optimize, Report, Lens, Memory and Status.

- **Keyboard only,** so it works over SSH: arrows or `j`/`k` to move, a number to open, `→` to see the paths of a rule, `Space` to check a path or a whole rule, `a` for all, `Enter` to review, `Esc` to go back, `q` to quit.
- **The lists go from tier to rule to path.** Tier 1 is checked for you. Tiers 3 and 4 are shown, and can never be checked. What has to stay says why.
- **Nothing moves without a yes.** `Enter` shows what would go and its size. Only `y` on that screen moves it to the Trash. The last screen says what moved, what stayed and why, and that the space comes back when you empty the Trash. `undust undo last` puts it back.
- **The same as the commands.** Every list and every move is the one of `undust clean`, `purge`, `uninstall`, `installers` and `optimize`. Commands of other tools, such as `brew cleanup`, never run from the menu.
- Optimize hands the terminal back while it runs, because `sudo` may ask for your password.
- `NO_COLOR` turns the colours off. With `TERM=dumb`, in a pipe or in a script, `undust` prints the help as before.

```sh
undust status                  # live, like 'mo status': bars and sparklines for processor, memory, disk, network and battery, and the busiest processes
undust status --once           # one look in words
undust status --once --json    # one look for scripts, the fields of 'undust stats --json' and more
```

## All commands

From source, with [Rust](https://rustup.rs). With the test build, write `undust` for `cargo run --release --`.

```sh
cd core
cargo run --release -- scan            # what exists in your home folder, by tier
cargo run --release -- scan --all      # every rule with its largest items, the notes, and the rules that found nothing
cargo run --release -- scan --items    # every rule and every item
cargo run --release -- scan --unknown-min 1GB   # unknown folders from this size on, not 200 MB
cargo run --release -- scan --json     # for scripts

cargo run --release -- report                     # everything at a glance, ranked by tier
cargo run --release -- report --read-profiles     # also what websites and extensions store in your browsers
cargo run --release -- report --section docker    # one section, with all of it; --json for scripts

cargo run --release -- lens                      # what takes up space, as a tree
cargo run --release -- lens ~/Library --depth 3  # any folder; --top 20 shows more, --json everything
cargo run --release -- kept                      # Messages, Mail and macOS itself: only sizes

cargo run --release -- dev                       # developer caches by app, and tools that clean up by themselves
cargo run --release -- dev --dry-run --tier 2    # preview; takes the options of 'clean'

cargo run --release -- models                    # AI models with their size and when they were last opened
cargo run --release -- models remove <id>        # preview; --yes moves it to the Trash

cargo run --release -- dupes ~/Documents ~/Downloads                 # files with the same content
cargo run --release -- dupes ~/Documents ~/Downloads --keep newest   # preview; --yes moves the other copies to the Trash
cargo run --release -- large ~ --min-size 500MB                      # large files
cargo run --release -- large ~ --older-than 1y                       # files you did not use for a year
cargo run --release -- large ~ --pick ~/Movies/old.mov               # preview; --yes moves it to the Trash

cargo run --release -- purge                      # node_modules, target, build and so on in your projects
cargo run --release -- purge --root ~/clients     # look there too, from now on
cargo run --release -- purge --pick               # choose from a list what moves to the Trash
cargo run --release -- purge --yes --older-than 90d   # everything of projects not used for 90 days

cargo run --release -- installers                 # .dmg, .pkg, .zip, .xip and .ipsw, and whether this Mac has what is in them
cargo run --release -- installers --clean         # choose from a list what moves to the Trash
cargo run --release -- installers --clean --yes   # only what is installed already, without asking

cargo run --release -- optimize                   # repairs such as flushing the DNS cache; shows what would run
cargo run --release -- optimize --run --task dns  # run one; asks first, and cannot be undone

cargo run --release -- mem             # what uses the memory
cargo run --release -- mem --watch     # keep looking, finds growing apps and idle servers
cargo run --release -- mem free        # preview of what could be ended to free up memory
cargo run --release -- stats           # how busy processor, memory, disk and network are
cargo run --release -- status          # the same live, with the battery and the busiest processes

cargo run --release -- clean                  # preview of the default selection, changes nothing
cargo run --release -- clean --tier 2         # preview with tier 2 selected
cargo run --release -- clean --tier 2 --yes   # move it to the Trash
cargo run --release -- undo last              # put it all back
cargo run --release -- undo --list            # what can be put back

cargo run --release -- history                # past cleanups, newest first
cargo run --release -- history <id>           # every item of one, and where it is now
cargo run --release -- undo <id> <item>...    # put back only some items; --dry-run to look first

cargo run --release -- uninstall --list             # installed apps
cargo run --release -- uninstall <app> --dry-run    # what belongs to an app, and how sure Undust is
cargo run --release -- uninstall <app> --yes        # move it to the Trash
cargo run --release -- uninstall --orphans          # files of apps that are gone

cargo run --release -- updates                # installed apps, and what the last check found
cargo run --release -- updates --online       # go online and look for newer versions; installs nothing

cargo run --release -- audit           # what starts by itself, and who signed it
cargo run --release -- malware scan              # look for malware and adware; --path looks at one file or folder
cargo run --release -- malware remove <path>     # preview; --yes moves it to the Trash
cargo run --release -- malware rules             # what it looks for, and how old the rules are
cargo run --release -- extensions --read-profiles   # browser extensions and what they may do
cargo run --release -- privacy                      # app permissions, and traces such as the download history
cargo run --release -- privacy remove <id>          # preview; --yes moves that one to the Trash
cargo run --release -- schedule show             # when the app looks by itself, and what it found
cargo run --release -- schedule set weekly --on monday --at 10:00
cargo run --release -- schedule run-now          # the same look right now
cargo run --release -- doctor          # may Undust look everywhere? what does it skip?
cargo run --release -- coverage        # how much of what it should find Undust does find; --gaps lists the rest
cargo run --release -- update          # install the newest release; --check only looks, --pre takes test builds
```

`clean` checks every item again right before it moves. It skips anything that changed since the scan, is in use, or might be. Tiers 3 and 4 can never be cleaned. `scan` and `clean` show the same tiers and the same default selection as Smart Scan in the app, also in the `preview` part of their `--json` output. Cleaning needs a Mac: elsewhere Undust cannot tell what is in use, so it moves nothing.

`scan` lists only paths that exist, with their size, when they were last used and whether something uses them now. It also lists large folders that no rule knows, with the app they seem to belong to. Those are only to look at: no option of `clean` takes them.

`lens` measures any folder and only looks. The parts add up: a file with several hard links, or data that APFS clones share, counts where it comes first. For everything that Undust would never move to the Trash, it says why.

`kept` shows how large the places are that Undust never cleans, such as attachments in Messages and the temporary files of macOS, and what you can do about them yourself.

`dupes` and `large` look at your own files. They leave out hidden folders, `~/Library`, and what belongs to an app, such as a photo library. Of duplicates one copy always stays. Clones and hard links share their storage, so Undust says that removing them gives nothing back.

`purge` looks for what build tools leave in your projects: in `~/code`, `~/Projects`, `~/Developer`, `~/src`, `~/work`, `~/dev`, `~/GitHub` and the folders you add with `--root`. A folder called `build` counts only next to a file such as `package.json` that says which tool made it. It stays if git tracks files in it, if the project was used in the last 7 days, or if a program works in the project right now. Everything goes to the Trash. Your tools make it again, but that takes time.

`installers` looks into `~/Downloads`, `~/Desktop`, `~/Documents` (not the folders in it) and the downloads of Mail. It reads what an archive or package says about itself and compares that with your apps and with what macOS noted about installed packages. For a disk image it has only the name to go by. What you have in the same version or a newer one is tier 1, everything else tier 2. It keeps unfinished downloads, open disk images, and images that can be written to, because those may hold your own files.

`optimize` runs commands of macOS that repair or empty something macOS makes again: the DNS cache, the list of apps behind "Open With", Quick Look, the maintenance scripts and, only if you name them, font caches and the Spotlight index. It frees next to nothing, so run it only if something is wrong. [What each task does, and what was left out.](docs/OPTIMIZE.md)

`uninstall` takes the app and the files with its exact bundle id. Files that only share the developer or the name are listed with the reason, and stay unless you name them with `--include`. Quit the app first. Apps made by Apple stay, and so do apps that need an administrator, such as those from the App Store.

`audit` lists login items, launch agents and daemons, and system and kernel extensions, with a reason for everything that deserves a look. It turns nothing off. Without Full Disk Access it may not see login items, and then it says so. Its `--json` output contains the arguments of programs, which can include passwords, so look at it before you share it.

`malware scan` runs [YARA](https://virustotal.github.io/yara-x/) rules over startup items and what they start, the programs in your applications folders, browser extensions and downloads. It uses [Undust's own rules](rules/yara) and, on a Mac, Apple's XProtect list. Together with the signature that makes a level: *Known threat*, *Suspicious*, *Review* or *Info*, always with the reasons. It is a second opinion and no protection: it runs when you ask, matches can be wrong, and new malware can be missed. `malware remove` takes only what the scan offers. A launch agent is turned off by moving its settings file to the Trash, and what runs already stops at the next logout. What Apple made, what belongs to all users, and your documents always stay.

`updates` and `update` are the only commands that go online: `updates` only with `--online`, and `update` only for Undust's own releases on GitHub. `updates` asks the App Store about the apps from there, reads the update feeds that apps name, and downloads Homebrew's list of all apps. [What each of them learns.](docs/DECISIONS.md#app-updates-browser-extensions-and-privacy-p2-04) Undust shows where to get a new version of an app, and downloads and installs no app. What `update` sends is [described here](docs/DECISIONS.md#shipping-v010-p3-10).

`extensions` lists the extensions of Safari, Firefox, Chrome and the browsers built on it, with their permissions, size and origin. They are in your browser profiles, so Undust looks only if you add `--read-profiles`. `audit` takes the same option. `privacy` shows which apps may use the camera, the microphone or the screen, which needs Full Disk Access. It also lists the download history, shell histories and other traces. Removing those is tidying, not protection. No cleanup ever takes them: you name each one, and it goes to the Trash.

`schedule` lets the app look by itself every day, week or month: how much could be cleaned, whether the disk is almost full or the memory runs out, and for malware if you choose that. Such a check only looks. It never cleans anything, and a notification tells you if there is something to see. It works while the Undust app is open, also with only its icon in the menu bar. A check that was missed is made up for once.

`coverage` is about Undust and not about your Mac. The aim is to find everything that [Mole](https://github.com/tw93/mole) V1.42.0 cleans and everything that a careful audit looks at. Today most of that is still missing:

| List | Entries | Found | In part | Missing |
|---|---|---|---|---|
| What Mole V1.42.0 cleans or shows | 755 | 31 | 18 | 706 |
| What an audit has to look at | 64 | 28 | 7 | 29 |

As of 27 December 2026. `undust coverage` has the current numbers, and [COVERAGE.md](docs/COVERAGE.md) has every entry with the rule that finds it, or what a rule for it has to look out for.

Without Full Disk Access, Undust works in *partial mode*: it skips what macOS keeps private, such as the data of sandboxed apps, and lists what it skipped. `doctor` shows whether that is the case and how to change it. The permission only lets Undust look. What it may clean stays the same.

The app needs a Mac with Xcode 16 or later and [XcodeGen](https://github.com/yonaskolb/XcodeGen):

```sh
scripts/build-ffi.sh
cd app && xcodegen && open Undust.xcodeproj
```

### Free up memory

```sh
cargo run --release -- mem free --watch 15             # look for 15 minutes, then show a preview
cargo run --release -- mem free --watch 15 --quick     # end what Undust selects, without a preview
cargo run --release -- mem free --only <id> --yes      # end only this one
```

It ends development servers that nobody uses, helpers whose app is closed, and booted simulators, and restarts apps whose memory keeps growing. Undust leaves alone whatever it does not know enough about, and says why. An app is only restarted if it says itself that all its documents are saved. Nothing is ever forced to end: a process that wants to stay does. System processes, those of other users, terminals and what runs in the front of one are off limits.

Simulators are shut down by Xcode's `simctl`, so they also need `--allow-commands`. In the app, the same is on the Memory screen and in the menu bar. It can also act by itself when the memory runs out, but only if you turn that on.

### Commands of other tools

Homebrew, npm, pnpm, pip, Go, Docker and Xcode's simulators have cleanup commands of their own. The preview shows what would run, and what the tool itself says about it. They delete immediately, so `--yes` is not enough:

```sh
cargo run --release -- clean --rule homebrew.cache                          # preview
cargo run --release -- clean --rule homebrew.cache --yes --allow-commands   # run it, no undo
```

Undust runs a command only if the tool has a version the rule was written for, works in the folder the rule names, and is not in use.

### AI models

`models` lists the models of Ollama, LM Studio and Hugging Face one by one, and starts no program for that. No cleanup ever takes a model: you name each one you want to remove. Models of LM Studio and Hugging Face go to the Trash. Ollama's models share files, so only `ollama rm` can take one out. It deletes immediately, so it needs `--yes --allow-commands`, and Ollama has to be running.

## What is in here

| Folder | Contents |
|---|---|
| [`core/`](core) | Rust engine (`undust-core`), the `undust` command, and the Swift bindings (`undust-ffi`) |
| [`app/`](app) | SwiftUI app for macOS 14 and later |
| [`helper/`](helper) | Placeholder for the privileged helper |
| [`rules/`](rules) | What can be cleaned, as YAML files anyone can add to, and the YARA rules of the malware scan |
| [`docs/`](docs) | Plan, decisions, coverage and formats |

The engine builds and tests on Linux too. Only the app, the in-use checks, the audit and signatures need macOS.

## Contributing

Rules are the easiest way in, and need no code. See [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems as described in [SECURITY.md](SECURITY.md).

## Licence

Code: [Apache-2.0](LICENSE), with material from other projects listed in [NOTICE](NOTICE). Everything in `rules/`: [CC0](rules/LICENSE), so other tools can use the rules too.
