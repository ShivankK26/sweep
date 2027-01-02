# Undo journal format (v1)

> Code: [`core/undust-core/src/journal.rs`](../core/undust-core/src/journal.rs) (format and file), [`undo.rs`](../core/undust-core/src/undo.rs) (undo and recovery), [`history.rs`](../core/undust-core/src/history.rs) (the list of cleanups).

The journal is an append-only [JSON Lines](https://jsonlines.org) file, one event per line: `~/Library/Application Support/Undust/journal.jsonl`. The path guard protects its folder, so no rule can clean it.

## Fields

| Field | Meaning |
|---|---|
| `v` | Format version, currently `1`. A reader refuses versions it does not know. |
| `id` | Unique id of this entry. |
| `run_id` | Shared by everything that belongs to one cleanup or uninstall, including later undos of it. Starts with `r`. |
| `at_unix_ms` | Time in milliseconds since 1970 (UTC). |
| `rule_id` | The rule that led to the action. `space_lens` if the user picked the item in Space Lens, `picked:duplicates`, `picked:large_files` or `picked:installers` if they picked the file from one of those lists. `optimize:` and the name of the task for `undust optimize`. For an uninstall `uninstall:` and the app's bundle id, or its name if it has none. `free_memory` for Free Up Memory. |
| `tier` | The tier the item had at that time (1–4). |
| `undoable` | Derived from the event. A reader refuses an entry where it does not match. |
| `event` | What happened, see below. |

## Events

| `event.type` | `undoable` | Written |
|---|---|---|
| `trash_intent` | `false` | **Before** a file is moved, so a crash cannot leave an unrecorded change. |
| `trashed` | `true` | After the move, with the path the Trash gave the item (it renames on conflicts). |
| `trash_failed` | `false` | If the move failed or never happened. |
| `command_intent` | **always `false`** | **Before** an owner command such as `brew cleanup` starts, with the program and its version. Also before each command of `undust optimize`. Those are part of macOS, so `version` is empty. |
| `command_ran` | **always `false`** | After it ended, or could not be started. Owner commands delete immediately. `freed_bytes`, `exit_code` and `error` are `null` if there is nothing to say. |
| `process_intent` | **always `false`** | **Before** Free Up Memory asks a process to end, with its name and number. |
| `process_ended` | **always `false`** | After it ended, or did not. Nothing was deleted, but the process is gone. `kind` is `restart_app`, `stop_server`, `quit_helper` or `shut_down_simulator`, and `error` says why it still runs. |
| `restored` | `false` | After a `trashed` item was put back, or found to be back already. |
| `released` | `false` | After a `trashed` item went on from Undust's quarantine to the Trash, with `trashed_id` and its new `trashed_path`. Undo then looks for it there. |

```json
{"v":1,"id":"e2","run_id":"r1","at_unix_ms":1800000000000,"rule_id":"xcode.derived_data","tier":1,"undoable":true,"event":{"type":"trashed","intent_id":"e1","original_path":"/Users/alex/a","trashed_path":"/Users/alex/.Trash/a","allocated_bytes":4096,"item":{"inode":4711,"created_unix_ms":1700000000000}}}
```

```json
{"v":1,"id":"e2","run_id":"r1","at_unix_ms":1800000000000,"rule_id":"xcode.derived_data","tier":1,"undoable":false,"event":{"type":"command_ran","intent_id":"e1","command":["go","clean","-cache"],"exit_code":0,"freed_bytes":4096,"error":null}}
```

```json
{"v":1,"id":"e2","run_id":"r1","at_unix_ms":1800000000000,"rule_id":"free_memory","tier":2,"undoable":false,"event":{"type":"process_ended","intent_id":"e1","kind":"stop_server","name":"vite (node)","pid":5531,"footprint_bytes":157286400,"error":null}}
```

`item` recognises the item again: its inode number and creation time stay the same when it moves and when the Mac restarts. The name in the Trash alone is not enough, because the Trash may have been emptied and the name used again. `created_unix_ms` is `null` on file systems that do not record it.

## How it is used

1. **Announce first.** The intent is appended and synced to the disk before anything moves. If that fails, nothing moves and the cleanup stops.
2. **Interrupted moves are settled** at the start of the next cleanup or undo. An intent without a matching `trashed` or `trash_failed` means Undust was interrupted. It looks for the item in its old place, then in the Trash, and records what it finds. If the Trash cannot be read, the intent stays open and the user is told. For an interrupted command nobody knows how far it came, so its `command_ran` says that and has no `freed_bytes`. The same goes for `process_ended`.
3. **Looking changes nothing.** `undust history`, `undust undo --dry-run` and the app's History screen read the journal without locking or writing it. They run the same checks as an undo. An interrupted move is shown with the id of its `trash_intent`, and an undo accepts that id.
4. **Undo never replaces or guesses.** It needs the same item (see `item`) in the Trash, a free old place, and a path guard that accepts that place. For `picked:` entries that is the guard for files the user picked, which allows single files in Documents and similar folders. The paths in the journal are not trusted: anyone who can write the file could change them.
5. **Undo needs no announcement.** If it is interrupted, the item is back in its old place with the same `item`, and the next undo records that.
6. **Damaged lines are skipped, counted and reported**, never removed. A last line that was cut off is ended before the next entry. A line from a newer format makes Undust refuse the whole journal.
7. **One Undust at a time.** The file is locked during a cleanup or undo.
8. Freed space only returns once the Trash is emptied. The UI and CLI must say so.
9. The journal holds file paths, which are private. It stays on the Mac and only the user can read it.
10. **The quarantine.** `trashed_path` is first a place in `~/Library/Application Support/Undust/Quarantine`, a folder only Undust uses and the path guard keeps every rule out of, so that undo still works after the Trash was emptied. Items on another disk go straight to the Trash. At the start of every cleanup and undo, items older than 7 days go on to the Trash, and the oldest go earlier while the quarantine holds more than 20 GB; `undust quarantine --release --yes` sends everything on at once. Each move is a `released` entry. Nothing in the quarantine is ever deleted. If Undust stops between the move and the entry, the next cleanup finds the item in the Trash by its `item` and writes the entry then. An older Undust counts `released` lines as damaged and skips them.

## Sweep is now Undust

Undust was called Sweep until 0.2.0, and kept this journal and its quarantine in `~/Library/Application Support/Sweep`.

- **The folder moves once, by itself.** The first `undust` command, or the app, renames `~/Library/Application Support/Sweep` to `~/Library/Application Support/Undust` in one step, with everything in it, and says so. Nothing in it is copied, changed or deleted. The items keep their inode and creation time, which is how undo recognises them (`item`).
- **The journal is not rewritten.** Its old lines keep the paths Sweep wrote. When Undust reads the journal, a `trashed_path` inside the old folder counts as the same place inside the new one (`core/undust-core/src/renamed.rs`). So `undust undo`, `undust history` and `undust quarantine` work for what Sweep moved: from the quarantine, and from the Trash if it went on there.
- **If both folders exist,** for example because an old `sweep` ran again after `undust`, neither is touched and every command says so. What Sweep moved stays in the old folder. Put it back with that old `sweep` (`sweep undo`), then remove the old folder yourself, or move what you need from `~/Library/Application Support/Sweep/Quarantine` by hand. The same goes when the old folder is a link, a file, or belongs to another user.
- **The path guard protects both folders,** so no rule can clean either.

### Switching from Sweep

With Homebrew, from the old tap (`shivankk26/sweep`), the clean way is a new install from the new tap:

```sh
brew uninstall sweep
brew untap shivankk26/sweep
brew install shivankk26/undust/undust
undust --version          # undust 0.2.0
```

`brew update && brew upgrade` also works: the tap renames the formula `sweep` to `undust` (`formula_renames.json`). Homebrew's trust does not follow a rename, so it may ask you to run `brew trust --formula shivankk26/sweep/undust` first.

With the installer, run it again and remove the old program:

```sh
curl -fsSL https://raw.githubusercontent.com/ShivankK26/undust/main/scripts/install.sh | sh
rm ~/.local/bin/sweep
```

An old `~/.local/bin/sweep` can come first in your `PATH` and start instead of the Homebrew copy, so remove it either way. `command -v sweep` should print nothing afterwards.
