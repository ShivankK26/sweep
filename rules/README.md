# Undust rules

Each file in `catalog/` describes one thing that takes up space: where it is, how safe it is to remove, and what that costs. The rules are [CC0](LICENSE), so any tool may use them.

The YARA rules of the malware scan are something else. They are in [`yara/`](yara/README.md).

Every rule needs a fixture with the same name in `fixtures/`. CI builds a fake home folder from it and checks that the rule matches exactly the listed items.

```yaml
# catalog/xcode.derived_data.yaml
id: xcode.derived_data            # same as the file name
app: {name: Xcode, bundle_ids: [com.apple.dt.Xcode]}
category: developer
tier: 1
targets:
  - {path: "~/Library/Developer/Xcode/DerivedData", search: children}
never_touch: ["~/Library/Developer/Xcode/Archives"]
in_use: {processes: [Xcode, xcodebuild, SWBBuildService]}
action: {type: trash}
rebuild: {cost: low, notes: "Indexes and build products are rebuilt on the next build"}
explanation: "Intermediate build output and indexes. Safe to delete while Xcode is idle."
```

```yaml
# fixtures/xcode.derived_data.yaml
files:                            # size (bytes) and age_days are optional
  - {path: Library/Developer/Xcode/DerivedData/App-abc/Build/app.o, size: 20000}
  - {path: Library/Developer/Xcode/Archives/2026-01-01/App.xcarchive/Info.plist}
  - {path: Library/Keychains/x}
expect:
  tier: 2                         # an unverified tier 1 rule acts as tier 2
  items: [Library/Developer/Xcode/DerivedData/App-abc]   # nothing else may match
  denied: [Library/Keychains/x]  # optional: neighbours the path guard itself must refuse
```

In a fixture, `system/` stands for the whole disk: `system/Library/x` is `/Library/x`. The tests look for paths outside of the home folder there, never on the real disk.

## Fields

| Field | Meaning |
|---|---|
| `id` | `app.what_it_is`, lower case |
| `app` | `name`, and optionally `bundle_ids`, `team_id` |
| `category` | `browsers`, `developer`, `ai_models` or `system`. Only for grouping |
| `tier` | `1` safest, `2` check first, `3` personal, `4` keep |
| `targets` | Where to look, see below |
| `never_touch` | Globs. An item that matches, is inside, or contains one is never offered |
| `size` | `upper_bound: true` if the action may free less than measured. `method: command` asks the owner tool with `command` and reads the answer with `parse` (`docker_build_cache` or `simctl_unavailable`). A scan starts no programs, so there it is unmeasured |
| `in_use` | `processes` (exact executable names), `lock_files` (globs), `command` (not run yet, so the answer is "unknown") |
| `action` | `type` is `trash`, `native_command`, `review_only` or `open_ui`. Also `requires_confirmation` (default true), `requires_admin`, `quit_and_relaunch` |
| `tool` | Only for `native_command`, see below |
| `rebuild` | `cost` is `none`, `low`, `medium`, `high` or `irreplaceable`. `notes` says what happens |
| `explanation` | What it is, in plain words |
| `warning` | What could annoy the user (optional) |
| `references` | `https://` links |
| `verified` | `macos`, `app_version`, `measured_bytes`, `date`. Proof that someone tried it on a real Mac |
| `disabled` | Why the rule is turned off (optional). The kill switch for a rule that turned out to be wrong: it then only shows what it finds, like tier 3, and never moves or runs anything. Add a fixture that shows the wrong match with it. On one Mac, `undust rules disable <id>` does the same at once |

### Targets

| Field | Meaning |
|---|---|
| `path` | Starts with `~/` or `/`. `*`, `?` and `[..]` match within one folder name. `{a,b}` lists alternatives. Use `/private/var`, not `/var` |
| `search` | `file` (default): the path itself. `children`: each direct child. `glob`: each match. `walk`: each file below it |
| `min_depth`, `max_depth` | For `walk`. 1 is a direct child |
| `include`, `exclude` | Regexes on the path relative to `path`, or on the name for `file` and `glob` |
| `min_age_days` | Only items with no newer content |
| `keep_newest` | For `glob` and `children`. Of the items in one folder, the newest version is never offered, and neither is one that a link in the same folder (such as `Versions/Current`) leads to. If one name there is no version, nothing in that folder is offered |
| `keep_linked_from` | With `keep_newest`: links such as `~/.local/bin/tool` that lead to the version in use, which is then kept too |

[How paths expand](../docs/RULES-CATALOG.md#how-paths-expand) has patterns for containers, versions and browser profiles, and explains how to find out why a rule matches nothing.

### Owner commands

Some tools clean up best by themselves. Their commands delete immediately and cannot be undone, so they need more:

```yaml
# catalog/go.build_cache.yaml
targets:
  - {path: "~/Library/Caches/go-build", search: file}   # what is measured, and all it may touch
tool:
  name: go                              # looked for in $PATH and the usual places
  version_command: [go, version]
  versions: ">=1.11, <2"                # versions someone has checked
  locations:
    - {command: [go, env, GOCACHE]}     # must be one of the targets, or inside
action:
  type: native_command
  command: [go, clean, -cache]
  dry_run_command: [go, clean, -n, -cache]   # if the tool has one
  undoable: false
```

| Field | Meaning |
|---|---|
| `tool.locations` | Each `command` prints the folder the tool works in, `subfolder` is the part it deletes. Needed if the rule has `targets` |
| `tool.checks` | `command`, a regex `pattern` for its answer, and what it means `otherwise` |
| `action.dry_run_paths` | A regex for the lines of the dry run, with the path as its only group. The path guard checks each of them |
| `action.undoable` | Always `false` |

Every command has to be in the list in [`tool.rs`](../core/undust-core/src/tool.rs), word for word. A new one needs a change there.

## What the validator refuses

- Unknown fields, so a typo cannot remove a protection
- Anything the engine's path guard blocks
- "Everything" in a folder that many apps share, such as `~/Library/Caches`
- Tier 1 with a high rebuild cost or admin rights, and actions on tier 3 or 4
- An owner command that is not in the list, does not say `undoable: false`, or does not need confirmation

## Good to know

- **"It is in a cache folder" is not evidence.** Playwright runs its browsers from `~/Library/Caches`. Say why the data can be rebuilt.
- If two rules match the same place, the one with the higher tier wins. Use a tier 4 rule to protect something from all others.
- Scripts show up under their interpreter: `npm` runs as `node`, `brew` as `ruby`.

## Credits

The starter rules follow [`docs/RULES-CATALOG.md`](../docs/RULES-CATALOG.md) and the documentation linked in each rule. The places of the app cache, user and system rules come from [Mole V1.42.0](https://github.com/tw93/mole/tree/V1.42.0) by tw93, under the [MIT licence](../NOTICE), and each rule links to the file. No rule file was copied from another project. The principle that a folder a tool runs from is not a cache comes from [Mole](https://github.com/tw93/Mole).
