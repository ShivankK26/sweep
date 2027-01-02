# Safety cases

Other Mac cleaners have deleted what their users could not get back. Before Undust is announced anywhere, each of these public reports was read (the issue text only) and checked against Undust: what went wrong, whether Undust could do the same, and what now stops it. How the protections work is in [DECISIONS.md](DECISIONS.md#pre-launch-safety-hardening).

Undust's starting point: it never deletes a file itself. Everything it cleans is moved in one step (a rename) and written to the undo journal first. Only owner commands such as `brew cleanup` delete, and they are labelled as not undoable.

Since the pre-launch work, everything Undust moves waits 7 days in a quarantine folder that only Undust uses, before it goes on to the Trash of macOS. An undo therefore still works when the user or another cleaner empties the Trash right after a cleanup (Mole's `mo clean` empties it by default).

## Mole #823: `mo clean` deleted Claude Code's memory

**What happened.** A routine clean removed the `memory/` folders inside `~/.claude/projects/*/` in eight projects (the notes Claude Code keeps about each project) and the whole `~/.claude/plugins/cache`. The files were unlinked, not moved to the Trash, so nothing could be restored. With the plugin cache gone but `installed_plugins.json` still naming it, Claude Code's hooks crashed.

**Could Undust do it before this work?** Not with its rules as they were: `~/.claude/projects` and `sessions` were tier 3 (only shown), skills and plugins tier 4, and the Claude Code cache rule had a `never_touch` list. But only the rules said so. One wrong rule, or a future rule for the plugin cache, could have reached them.

**Now.** The path guard allows only named caches and logs below the folders of AI agents (`guard/agents.rs`). `projects`, `sessions`, `memory`, `skills` and `plugins` can never move, whatever a rule says, and the catalog check refuses a cleaning rule that points there. `tests/agent_layouts.rs` cleans a realistic `~/.claude` with every rule and checks that the memory is untouched.

## Mole #993: uninstalling Claude.app deleted `~/.claude`

**What happened.** The uninstaller guessed an app's data folders from its name (`~/.<name>`, `~/.config/<name>`, `~/.local/share/<name>`). On the usual case-insensitive disk, "Claude" matched `~/.claude`, the home of the unrelated Claude Code command line tool, and uninstall mode skipped the protection list. The same happened to OpenCode's data. A user who had not updated lost `~/.claude` the same way months after the fix.

**Could Undust do it?** No. Undust's uninstaller only looks in `~/Library` and the shared `/Library` folders, never at folders in the home folder named after the app, and a match by name alone is never preselected.

**Now.** Even so, nothing below `~/.claude`, `~/.agents`, `~/.codex`, OpenCode's folders or the Claude app's data (other than its web caches) can move during an uninstall: every move goes through the same allowlist.

## Mole #1122 (Windows): the home folder was not protected

**What happened.** The protected list held folders inside the home folder but not the home folder itself, so a cleanup pointed at the home folder passed the check and deleted it child by child. It stopped halfway; 21 skills in `~/.agents/skills` were gone, and the log only recorded one failure.

**Could Undust do it?** No. The path guard refuses the home folder, every folder that contains a protected one, and every ancestor of the home folder. A move is a single rename, so it either happens completely or not at all, and each one is in the journal before it happens.

**Now.** `~/.agents` and everything in it is on the list of agent folders where nothing changes.

## Pearcleaner #616: an item in the Trash that can never be deleted

**What happened.** Uninstalling Logic Pro also matched a QuickLook container of macOS and moved it to the Trash. macOS protects that container, so nothing (Finder, `sudo rm`, a restart) can delete it there, and the Trash can never be emptied again.

**Could Undust do it?** Less likely: Undust does not look for leftovers of Apple's apps, matches by bundle id, and skips an item it cannot read completely. But nothing explicitly checked for protected containers, foreign owners or protection attributes before a move.

**Now.** A last look before every move (`preflight.rs`) keeps an item where it is if it, or anything in it, belongs to another user, carries an immutable, restricted or data-vault flag, or has `com.apple.rootless` or `com.apple.macl`; if anything in it cannot be looked at (which is how macOS answers for what it protects); or if it is the container of one of Apple's own programs. Uninstall leftovers are also never preselected any more, so a wrong match has to be picked by hand before it can move.

## When a rule turns out to be wrong

None of the cases above could be stopped quickly: every user had to update first. Undust has two switches for a rule that matches the wrong thing, and neither needs a network. `undust rules disable <id>` stops it on one Mac at once, and `disabled: <why>` in the rule stops it for everyone with the next release while the rule keeps showing what it finds. Either way the rule cannot move or run anything any more. See [DECISIONS.md](DECISIONS.md#a-kill-switch-for-rules-without-a-network).
