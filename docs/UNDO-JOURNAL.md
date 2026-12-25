# Undo journal format (v1)

> Status: format only. Phase 0 has no cleanup actions, so nothing writes or reads a journal yet. The types live in [`core/sweep-core/src/journal.rs`](../core/sweep-core/src/journal.rs).

The journal is an append-only [JSON Lines](https://jsonlines.org) file, one event per line. Planned location: `~/Library/Application Support/Sweep/journal.jsonl`.

## Fields

| Field | Meaning |
|---|---|
| `v` | Format version, currently `1`. A reader refuses versions it does not know. |
| `id` | Unique id of this entry. |
| `at_unix_ms` | Time in milliseconds since 1970 (UTC). |
| `rule_id` | The rule that led to the action. |
| `tier` | The tier the item had at that time (1–4). |
| `undoable` | Derived from the event. A reader refuses an entry where it does not match. |
| `event` | What happened, see below. |

## Events

| `event.type` | `undoable` | Written |
|---|---|---|
| `trash_intent` | `false` | **Before** a file is moved, so a crash cannot leave an unrecorded change. |
| `trashed` | `true` | After the move, with the path the Trash gave the item (it renames on conflicts). |
| `trash_failed` | `false` | If the move failed. |
| `command_ran` | **always `false`** | After an owner command such as `brew cleanup`. These delete immediately. |
| `restored` | `false` | After a `trashed` item was put back. |

```json
{"v":1,"id":"e2","at_unix_ms":1800000000000,"rule_id":"xcode.derived_data","tier":1,"undoable":true,"event":{"type":"trashed","intent_id":"e1","original_path":"/Users/alex/a","trashed_path":"/Users/alex/.Trash/a","allocated_bytes":4096}}
```

## Rules for the Phase 1 implementation

1. Append and `fsync` the intent before moving anything.
2. An intent without a matching `trashed` or `trash_failed` means Sweep was interrupted. Look for the item before offering anything.
3. Undo is only offered while `trashed_path` still exists and `original_path` is free. Never overwrite.
4. Freed space only returns once the Trash is emptied. The UI and CLI must say so.
5. The journal holds file paths, which are private. It stays on the Mac.
