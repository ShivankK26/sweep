# `undust optimize`

Repairs that macOS has commands for. None of them is a cleanup: they free next to nothing, and they help only if something is wrong. Undust therefore only shows them, until you add `--run`. Then it asks before each one. `--yes` leaves out the questions.

- **Nothing can undo them.** Each command is in `undust history`, marked "not undoable".
- **`sudo` runs only where macOS needs it,** and Undust says so first. `sudo` asks for the password itself, in the terminal. Undust never sees it. Do not run Undust itself with `sudo`: it refuses.
- **The commands are fixed.** They are written in [`tool.rs`](../core/undust-core/src/tool.rs) with their whole path, and no rule or option can add one or change it.

## Tasks

| Task | Runs | Administrator | Helps if | What to expect |
|---|---|---|---|---|
| `dns` | `sudo dscacheutil -flushcache`, `sudo killall -HUP mDNSResponder` | yes | A website moved, and only this Mac does not find it | Takes a second |
| `launch-services` | `lsregister -gc`, `lsregister -r -f -domain local -domain user -domain system` | no | "Open With" shows apps twice or apps that are gone | Up to a few minutes |
| `quick-look` | `qlmanage -r cache` | no | Previews and thumbnails are wrong | Finder makes thumbnails again |
| `fonts` | `atsutil databases -removeUser` | no | Text is garbled, or a new font does not show up | Log out afterwards. macOS forgets which fonts were turned off, font libraries, and fonts outside of the usual folders. **Runs only with `--task fonts`** |
| `periodic` | `sudo periodic daily weekly monthly` | yes | The Mac is never on at night | Up to a few minutes. Rotates logs and removes old temporary files of the system |
| `spotlight` | `sudo mdutil -E /` | yes | Spotlight does not find files that are there | Hours in the background. **Runs only with `--task spotlight`** |
| `dock` | `killall Dock` | no | The Dock or Launchpad shows wrong or missing icons | The Dock disappears for a moment and starts again. Windows stay open |
| `memory` | `sudo purge` | yes | You want to measure how fast something starts without cached files | Up to a minute in which the Mac may not react. macOS fills the memory again soon, so it frees nothing for long. **Runs only with `--task memory`** |

A task whose program is missing is shown with that reason. macOS 26 has no `periodic` any more.

## Settings files that cannot be read

Without `--run`, `undust optimize` also names the files in `~/Library/Preferences`, its `ByHost` folder and `~/Library/Application Support/com.apple.sharedfilelist` that are not a valid property list. Mole deletes them. Undust only names them: that a file cannot be read is no proof that it is useless, and the app may still have its settings in memory. Remove one yourself only if its app misbehaves. Nothing in them is kept or printed.

## Compared with Mole

The list started as the 22 tasks of `mo optimize` in [Mole V1.42.0](https://github.com/tw93/mole/tree/V1.42.0) by tw93 ([MIT](../NOTICE)). `undust optimize --left-out` prints the second table.

| Task in Mole | In Undust |
|---|---|
| `system_maintenance` | `dns`. Mole also shows whether Spotlight is on |
| `network_optimization` | `dns`. The same thing again |
| `cache_refresh` | `quick-look`. Mole also deletes the icon caches |
| `launch_services_rebuild` | `launch-services` |
| `spotlight_index_optimize` | `spotlight`. Mole starts it by itself if a search is slow |
| `periodic_maintenance` | `periodic`. Mole skips it if it ran in the last week |
| `dock_refresh` | `dock`. Mole runs it after the icon caches |
| `memory_pressure_relief` | `memory`, only if named. Mole runs `purge` by itself when memory is low |

| Task in Mole | Why Undust does not do it |
|---|---|
| `saved_state_cleanup` | Deletes the windows that apps would open again. That is not a repair |
| `fix_broken_configs` | Deletes settings that it cannot read. That is no proof that they are useless. Undust names them instead |
| `sqlite_vacuum` | Writes into the live databases of Mail, Messages and Safari, which the path guard refuses |
| `prevent_network_dsstore` | Changes a setting of Finder for good, and is not maintenance |
| `network_stack_optimize` | Deletes network routes, which can cut VPNs and connections |
| `disk_permissions_repair` | Changes the permissions of the whole home folder, also those that somebody set on purpose |
| `spotlight_orphan_rules_cleanup` | Rewrites settings of Spotlight in a format that Apple does not document |
| `shared_file_list_repair` | Deletes favourites of Finder and recent items if it cannot read them. Undust names them instead |
| `disk_verify` | Can freeze the Mac, and Mole has it off as well. Disk Utility does it |
| `login_items_audit` | Only a list. `undust audit` has it |
| `quarantine_cleanup` | `undust privacy` shows the download history, and moves it to the Trash if you want |
| `launch_agents_cleanup` | `undust uninstall --orphans` lists launch agents whose program is gone |
| `notification_cleanup` | Writes into a live database of macOS |
| `coreduet_cleanup` | Writes into a live database of macOS and deletes its write-ahead log, which can damage it |
