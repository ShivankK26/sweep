# Sweep rules

Each file in `catalog/` describes one thing that takes up space: where it is, how safe it is to remove, and what that costs. The rules are [CC0](LICENSE), so any tool may use them.

Every rule needs a fixture with the same name in `fixtures/`. CI builds a fake home folder from it and checks that the rule matches exactly the listed items.

```yaml
# catalog/xcode.derived_data.yaml
id: xcode.derived_data            # same as the file name
app: {name: Xcode, bundle_ids: [com.apple.dt.Xcode]}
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
expect:
  tier: 2                         # an unverified tier 1 rule acts as tier 2
  items: [Library/Developer/Xcode/DerivedData/App-abc]   # nothing else may match
```

## Fields

| Field | Meaning |
|---|---|
| `id` | `app.what_it_is`, lower case |
| `app` | `name`, and optionally `bundle_ids`, `team_id`, and `detect` with `paths_exist` or `commands` (not used yet) |
| `tier` | `1` safest, `2` check first, `3` personal, `4` keep |
| `targets` | Where to look, see below |
| `never_touch` | Globs. An item that matches, is inside, or contains one is never offered |
| `size` | `upper_bound: true` if the action may free less than measured. `method: command` is reported as unmeasured for now |
| `in_use` | `processes` (exact executable names), `lock_files` (globs), `command` (not run yet, so the answer is "unknown") |
| `action` | `type` is `trash`, `native_command`, `review_only` or `open_ui`. Also `requires_confirmation` (default true), `requires_admin`, `quit_and_relaunch` |
| `rebuild` | `cost` is `none`, `low`, `medium`, `high` or `irreplaceable`. `notes` says what happens |
| `explanation` | What it is, in plain words |
| `warning` | What could annoy the user (optional) |
| `references` | `https://` links |
| `verified` | `macos`, `app_version`, `measured_bytes`, `date`. Proof that someone tried it on a real Mac |

### Targets

| Field | Meaning |
|---|---|
| `path` | Starts with `~/` or `/`. `*`, `?` and `[..]` match within one folder name. `{a,b}` lists alternatives. Use `/private/var`, not `/var` |
| `search` | `file` (default): the path itself. `children`: each direct child. `glob`: each match. `walk`: each file below it |
| `min_depth`, `max_depth` | For `walk`. 1 is a direct child |
| `include`, `exclude` | Regexes on the path relative to `path`, or on the name for `file` and `glob` |
| `min_age_days` | Only items with no newer content |

## What the validator refuses

- Unknown fields, so a typo cannot remove a protection
- Anything the engine's path guard blocks
- "Everything" in a folder that many apps share, such as `~/Library/Caches`
- Tier 1 with a high rebuild cost or admin rights, and actions on tier 3 or 4
- An owner command without a dry run or without confirmation, and shells or tools like `rm` as a command

## Good to know

- **"It is in a cache folder" is not evidence.** Playwright runs its browsers from `~/Library/Caches`. Say why the data can be rebuilt.
- If two rules match the same place, the one with the higher tier wins. Use a tier 4 rule to protect something from all others.
- Scripts show up under their interpreter: `npm` runs as `node`, `brew` as `ruby`.

## Credits

The starter rules follow [`docs/RULES-CATALOG.md`](../docs/RULES-CATALOG.md) and the documentation linked in each rule. No rule file was copied from another project. The principle that a folder a tool runs from is not a cache comes from [Mole](https://github.com/tw93/Mole).
