# `undust report`

One read-only look at the whole Mac. It says how much space is free, what the most important finding is, and then lists everything it found by tier, the largest first.

```sh
undust report                      # the 12 largest of each tier
undust report --all                # everything, and what each finding consists of
undust report --section docker     # one section, completely. Can be repeated
undust report --read-profiles      # also looks into browser profiles
undust report --json               # everything, for scripts
```

It takes longer than `undust scan`, because it measures the whole home folder. Colors are only used in a terminal, and not if `NO_COLOR` is set.

## What it looks at

The sections follow the categories in [skill-categories.md](reference/skill-categories.md). The 14th of them is the report itself.

| `--section` | What is in it |
|---|---|
| `measure` | The largest folders, "System Data", files of apps that rules know, and large folders that no rule knows |
| `snapshots` | Local snapshots of Time Machine, and those of macOS updates |
| `browsers` | For each profile: caches, offline data and databases by website, extensions and their data, and the sizes of what has to stay |
| `stores` | Package stores, installed versions of languages, and other developer tools |
| `builds` | What builds made, in Xcode and in projects, and archives |
| `docker` | Build cache, images, containers and volumes, and the disks of virtual machines |
| `simulators` | Runtimes and devices, with their names and last use |
| `updaters` | Downloads of updates: which are installed by now, and which are not |
| `startup` | Launch agents and daemons, and whether launchd has them loaded |
| `leftovers` | Files of apps that are gone |
| `activity` | Programs that use something in this report: who started them, where they work, and their ports. One line for each place, however many programs use it |
| `media` | Photo, film and music libraries, cloud folders, backups, attachments, databases and keys |
| `agents` | Chats, caches, versions and work trees of coding agents, and AI models |

## What it never does

- **It changes nothing.** A suggested command such as `undust clean --rule npm.cache` only shows a preview as well. Nothing of tier 3 or 4 has a command.
- **It shows no** arguments of programs, web addresses, history, cookies or passwords. Of websites it shows the name of the host, and only with `--read-profiles`.
- **It deletes no snapshot** and suggests to delete none.

### What it asks other programs

Only these commands, which list something. If one of them is not there or does not answer, the section says so and goes on.

| Command | For |
|---|---|
| `tmutil listlocalsnapshots /` | Snapshots |
| `docker context inspect`, `docker system df` | Docker. The second only if the engine is on this Mac |
| `xcrun simctl list -j`, `xcrun simctl runtime list -j` | Simulators |
| `launchctl print gui/<user>`, `user/<user>` and `system` | Startup items. Only names, process numbers and "disabled" are kept |
| `git ls-files` | Whether git tracks a build output, as in `undust purge` |

## JSON

`report_version` goes up if a change could break a script. New fields can appear without that. A test compares the format with [a snapshot](../core/undust-core/src/report/snapshots/report.json).

| Field | Meaning |
|---|---|
| `report_version` | 1 |
| `home` | The home folder |
| `disk` | `total_bytes`, `free_bytes`, and `purgeable_bytes`: what macOS could free by itself. `null` if unknown |
| `main_finding` | One or two sentences for people |
| `cleanable_bytes` | What Undust could clean if the user wants all of it |
| `tiers` | All four, each with `tier`, `label`, the number of `findings`, and their `bytes`. Large folders that no rule knows are only to look at, so they are not in those two but in `unknown_folders` and `unknown_bytes`, and the text has a line of their own for them |
| `findings` | See below. By tier, then the largest first. Those of unknown size come last |
| `overview` | `folders` with `path`, `bytes`, `complete` and the largest `folders` in them, and `system_data`. `null` without the section `measure` |
| `sections` | `id`, `title`, `status` (`checked`, `partly` or `skipped`), `notes`, and the number of `findings` |
| `full_disk_access` | `granted`, `not_granted` or `unknown` |
| `skipped_areas` | What is missing only because Full Disk Access is |
| `unmeasured` | What else could not be read: `path` and `reason`. At most 200 |
| `browser_profiles_read` | Whether `--read-profiles` was there |
| `changed_anything` | Always `false` |

A finding:

| Field | Meaning |
|---|---|
| `id` | Unique in a report, and the same in the next one: the id of a rule, or the section and a name |
| `section`, `title` | |
| `path` | `null` if it is in several places, or no file |
| `items` | How many files, folders or other things it is about |
| `bytes` | Space on the disk. For tiers 1 and 2, what removing it gives back. `null` if unknown. `undust scan` shows the same: if hard links or clones elsewhere share much of it, as with pnpm's store, `reason` says how much it takes up on the disk |
| `estimate` | Whether `bytes` is anything but exact |
| `accuracy` | `exact`, `at_least` (parts could not be read), `at_most` (the tool may leave some of it), `about` (rounded by another program, or changing right now) or `unknown` |
| `tier` | 1 to 4 |
| `declared_tier` | What it will be once somebody has [measured it on a Mac](../CONTRIBUTING.md#verify-a-rule-on-your-mac). Until then, tier 1 counts as 2 |
| `owner` | `name` and `bundle_id` of the app, or `null` |
| `in_use` | `status` is `yes` with `evidence`, `no`, `unknown` with a `reason`, or `not_applicable` |
| `reason` | One line |
| `suggestion` | `action` is `run` with a `command`, `review_only` or `keep` |
| `part_of` | The `id` of the finding that already counts these bytes, or `null`. They are in no total again |
| `parts` | The ten largest things in it, with `name` and `bytes`. `more_parts` says how many more there are |
