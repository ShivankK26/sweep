# Addendum: decisions made after PLAN.md was written (these override PLAN.md)

## Name and licence
- App name: **Sweep**. Repo: github.com/ShivankK26/sweep (public, Apache-2.0).
- Rules catalog stays CC0 (folder `rules/` with its own LICENSE for now; can split into its own repo later).

## RAM / memory cleaner: IN SCOPE (removed from anti-features)
One-click "Free Up Memory" on the Memory screen and in the menu bar:
1. `purge` of inactive memory through the privileged helper (helper job #6).
2. Restart leaking apps, only those with no unsaved work.
3. Stop idle dev servers and simulators.
4. Quit helper processes orphaned by apps that are closed.
- Preview first by default; optional quick mode (no preview) and auto mode (runs when memory pressure turns red).
- Result shows memory pressure and swap before and after.
- Phase 1: basic purge button. Phase 2: full version.

## Trash wording fix
"Everything goes to Trash" is not true for package-manager commands (`brew cleanup`, `npm cache clean`, `docker system prune`, etc.): they delete immediately.
- File cleanups: move to Trash / quarantine + undo journal.
- Command cleanups: clearly labelled "not undoable" in the preview and in History.
- UI must say freed space only returns once the Trash is emptied.

## UI reference
The 9 screens from the design mock: Smart Scan, Space Lens (sunburst), Developer, AI Models, Uninstaller, Memory (Free Up Memory), Menu bar, Security Audit, History & Undo. Dark "Liquid Glass" style, shared state across screens.

## Phase 0 decisions

- **Unverified tier 1 rules act as tier 2.** The plan says a rule cannot ship as tier 1 without measured bytes. No rule has been measured on a Mac yet, so the engine lowers them itself instead of trusting reviewers to notice.
- **The guard also covers** credentials (`~/.ssh`, Keychains, …), the user's documents, mail and messages, other users' homes, and any folder that *contains* a protected one. `~/Desktop`, `~/Documents`, `~/Movies`, `~/Music` and `~/Pictures` are blocked completely. Large & Old Files and the `node_modules` finder will need a separate, explicit way to act on files the user picked there.
- **Overlapping rules: the more protective tier wins.** This replaces the shared filter table from RULES-CATALOG.md: one tier 4 rule protects a place from every other rule.
- **`$ENV` and `${cmd:…}` in rule paths are refused for now.** Running commands during a scan would break "a scan only reads". A cache in a custom place is therefore missed, not guessed.
- **pnpm's store is review only.** `pnpm store prune` has no dry run, and every owner command must have one.
- **Yarn 1's cache goes to the Trash** instead of through `yarn cache clean`, because that keeps it undoable.
- **iOS DeviceSupport is left out** until Sweep can tell which versions are still in use.
- **XcodeGen, not a Swift package,** for the app. [Reasons](../app/README.md).
- **Scanning is single-threaded** and APFS clones are not detected yet. Both belong to the `getattrlistbulk` scanner in Phase 1.

## Phase 1 decisions

### Trash and undo (P1-01)

- **Foundation's `trashItem`, not Finder via Apple Events.** PLAN.md preferred Finder because it always sets up "Put Back". That needs an extra permission prompt and a running Finder. With `trashItem`, Finder's "Put Back" may be missing on some macOS versions; `sweep undo` does not depend on it.
- **Tier 1 is the default selection** of `sweep clean`. Tier 2 needs `--tier 2` or `--rule`. No rule is verified yet, so a plain `sweep clean` offers nothing today.
- **`sweep clean` always scans with every built-in rule** and has no `--rules` or `--root`. Fewer rules would mean fewer protective tier 4 rules.
- **"Unknown" means skip, for every tier.** Linux cannot check for open files, so the CLI cleans nothing there. Tests use a made-up answer.
- **Only the user's own processes are checked for open files.** macOS hides those of root and other users.
- **An item that changed in any way since the scan is skipped**, even if only a file time changed. So is one that could not be read completely.
- **Not with sudo.** Items would land in root's Trash and the user could not undo. Sweep refuses to clean or undo in a home folder of another user.
- **No copying between disks.** If the Trash is on another disk the move fails and the item stays.
- **All code that changes the disk is in `disk.rs`**, plus the one Foundation call in `trash.rs`. Clippy bans such calls elsewhere.
