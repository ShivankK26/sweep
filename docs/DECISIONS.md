# Addendum: decisions made after PLAN.md was written (these override PLAN.md)

## Name and licence
- App name: **Undust**. Repo: github.com/ShivankK26/undust (public, Apache-2.0).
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
- **pnpm's store is review only.** `pnpm store prune` has no dry run, and every owner command must have one. *(Changed in P1-03, see below.)*
- **Yarn 1's cache goes to the Trash** instead of through `yarn cache clean`, because that keeps it undoable.
- **iOS DeviceSupport is left out** until Undust can tell which versions are still in use. *(Changed in P3-04, see below.)*
- **XcodeGen, not a Swift package,** for the app. [Reasons](../app/README.md).
- **Scanning is single-threaded** and APFS clones are not detected yet. Both belong to the `getattrlistbulk` scanner in Phase 1. *(Done in P1-02, see below.)*

## Phase 1 decisions

### Trash and undo (P1-01)

- **Foundation's `trashItem`, not Finder via Apple Events.** PLAN.md preferred Finder because it always sets up "Put Back". That needs an extra permission prompt and a running Finder. With `trashItem`, Finder's "Put Back" may be missing on some macOS versions; `undust undo` does not depend on it.
- **Tier 1 is the default selection** of `undust clean`. Tier 2 needs `--tier 2` or `--rule`. No rule is verified yet, so a plain `undust clean` offers nothing today.
- **`undust clean` always scans with every built-in rule** and has no `--rules` or `--root`. Fewer rules would mean fewer protective tier 4 rules.
- **"Unknown" means skip, for every tier.** Linux cannot check for open files, so the CLI cleans nothing there. Tests use a made-up answer.
- **Only the user's own processes are checked for open files.** macOS hides those of root and other users.
- **An item that changed in any way since the scan is skipped**, even if only a file time changed. So is one that could not be read completely.
- **Not with sudo.** Items would land in root's Trash and the user could not undo. Undust refuses to clean or undo in a home folder of another user.
- **No copying between disks.** If the Trash is on another disk the move fails and the item stays.
- **All code that changes the disk is in `disk.rs`**, plus the one Foundation call in `trash.rs`. Clippy bans such calls elsewhere.

### Scanner (P1-02)

- **Three sizes.** *Logical* is the length of the files. *Allocated* is the blocks they use. *Reclaimable* is what removing the item gives back, and is what `undust scan`, `undust clean` and the app show and sort by.
- **Too low rather than too high.** Data shared by APFS clones is reclaimable only when macOS says how many clones there are and all of them are in the same item. Otherwise only the blocks a file has for itself count. The same goes for hard links.
- **Where it can still be too high.** macOS does not say when a *changed* clone elsewhere still uses part of the data that two or more unchanged clones share, and local snapshots can keep any file's data until they expire.
- **Clone details only for files that may be clones.** macOS marks those. Asking for every file made the fast walker about five times slower. [Numbers](BENCHMARKS.md).
- **Two items that share data promise it in neither**, even if both are cleaned together. The preview is then too low.
- **A pool of plain threads, not rayon.** Two per core and at most 8, started only for items with more than 32 folders. That is about 100 lines and no new dependency.
- **A folder that `getattrlistbulk` cannot list is listed with `readdir` and `stat`.** Linux always does that. Both feed the same code, and tests compare their results.
- **Firmlinks are followed, as `du` does.** They are part of the same volume for every program. Mount points are not.
- **Other volumes are never entered in a scan.** The engine has an option for it, for Space Lens later, but no rule or command uses it.
- **A cancelled scan returns nothing.** Half a result would look like a small folder.
- **The benchmark is a Cargo bench, not a `undust bench` command.** It has to create 100,000 files, and the shipped program should not contain code for that. [Results](BENCHMARKS.md).

### Owner commands (P1-03)

- **The commands are listed in code, not only in the rules.** [`tool.rs`](../core/undust-core/src/tool.rs) has one list of commands that only ask and one of commands that delete. A rule picks from them, word for word. So a rule file cannot bring its own command, and a deleting one cannot run as part of a preview. A new tool needs a small code change.
- **A dry run is optional.** pnpm, pip and Docker have none. The preview then says that the tool cannot tell in advance. This replaces the Phase 0 decision about pnpm.
- **Two flags.** `--yes` alone never runs a command. `--allow-commands` alone only previews. The engine asks for the permission too, so the app cannot forget it.
- **Commands are never preselected**, not even in tier 1, because nothing can undo them.
- **A scan still starts no programs.** The preview of `undust clean` does: it asks the tools of the selected rules for their version, folder, size and dry run. A tool may write its own notes while it answers, as it does whenever it runs.
- **The tool has to say where it works**, and that has to be in the folder the rule names and the scan checked. A cache in a custom place is refused. If anything in the folder is protected by the guard, `never_touch` or another rule, the command does not run.
- **The path guard checks what `brew cleanup` lists in its dry run**, because it also cleans outside of its cache. It is repeated right before the real run.
- **Tools get a fresh environment.** Variables such as `GOCACHE` or `DOCKER_HOST` do not reach them. `HOMEBREW_NO_CLEANUP_FORMULAE` does, because it protects packages.
- **`brew cleanup` must not uninstall anything.** It runs `brew autoremove` by default. Undust turns that off.
- **`docker builder prune`, not `docker system prune`.** The latter removes stopped containers, which can hold data. Only an engine on this Mac, and only its own builder.
- **Yarn and Cargo stay in the Trash.** Moving a cache there can be undone, `yarn cache clean` cannot. Cargo has no stable command for it.
- **Unknown versions are refused**, also newer ones. Someone has to look at a new major version before the rule accepts it.
- **"Freed" is measured in the folders the rule knows**, or comes from Docker's own report. What `brew cleanup` removes elsewhere is not counted.
- **Ctrl-C stops the tool as well.** The journal says before a command starts that it will, so an interrupted one is on record.
- **Known gap:** a tool could still do something else than it says. Undust checks its answers, not its code.

### Memory, read-only (P1-11)

- **The same terms and units as Activity Monitor**, so people can compare: app, wired, compressed, cached. A 16 GB Mac has "16 GB", while file sizes stay decimal like in Finder.
- **Memory per process is the physical footprint**, not the resident size. It includes compressed and swapped memory.
- **Only the user's own processes are listed.** macOS hides the memory of the others without root. Undust says how many are missing.
- **A process counts for the app that started it.** A build in Terminal counts for Terminal. XPC services such as Safari's web pages are started by macOS and are listed by themselves: only a private API knows which app they work for.
- **Suspects are hints, with the evidence in words.** Any later action has to check again itself.
  - *Growing*: watched for at least 10 minutes, 100 MB and 10 % more than at the start, and the lowest value of each fifth of that time is higher than the one before. The first 2 minutes of a process do not count.
  - *Left behind*: a helper inside an app, started by nobody that still runs, while no main program of that app runs. Login items, extensions, XPC services and updaters are meant to run alone and are left out.
  - *Idle server*: a known development server that used less than 1 % of a core for 5 minutes, together with everything it started.
  - *Booted simulator*: always listed, with the memory of everything in it.
- **Growth and idleness are never guessed from one look.** `undust mem` says that they need `--watch`. The app starts watching when the Memory screen is first opened, then every 3 seconds, or every 30 while another screen is shown.
- **Arguments of programs are read only to recognise servers and simulators** and are not kept or shown, because they can contain passwords.
- **"Free Up Memory" is visible but disabled** until the privileged helper exists.
- **The two pressure values are undocumented** (`kern.memorystatus_vm_pressure_level` and `kern.memorystatus_level`). If macOS drops them, Undust shows "unknown".

### More rules (P1-04)

- **Every rule names a category:** Browsers, Developer, AI Models or System. It groups the output and says nothing about safety. It is required, so no rule ends up in the wrong group unnoticed.
- **Categories group within a tier.** Safety stays the first thing people see. Totals per category are split by tier too, because space that has to stay is not space to gain.
- **Browser profiles are on the deny list,** as `~/Library/Safari` already was. So are Safari's container, chats in LM Studio, and the keys and tokens of Docker, Gradle, Hugging Face and Ollama. The browser breakdown of Phase 2 therefore needs its own, read-only way to look at profiles. `GPUCache` and similar small caches inside a profile stay.
- **Safari is for review only.** Its cache was in the tier 4 rule. It is now tier 3 in Browsers, which Undust never cleans either, and tells the user how Safari empties it.
- **Safari's container is not looked at.** Recent versions may keep their cache there. That needs a check on a Mac (P1-16) and the user's consent.
- **Docker Desktop's logs are in `~/Library/Containers`,** the first place there that a scan reads. macOS may ask the user for permission once. Only people with Docker can see that.
- **Docker's virtual disk is tier 4.** It is shown with its size, because it is often the largest file on the disk, and nothing else may touch it.
- **JetBrains: only `index` and `vcs-log`.** Local History is in the same cache folder. According to JetBrains the file system cache (`caches`) can only be cleared together with it, so both stay.
- **JetBrains leftovers are recognised by age,** 180 days without a change, because a scan does not know which versions are installed. They hold settings and Local History, so they are tier 3.
- **Firefox's `.parentlock` is not used** to see if it runs, because Firefox leaves the file behind.
- **Caches in simulators: only those of apps,** which iOS may delete at any time too. Whole devices are not listed; `simctl` knows which are unavailable.
- **All AI models are tier 3.** Undust cannot tell a downloaded model from one the user made, and tools share files between models. Ollama's models are one item until Undust can read its lists.

### Full Disk Access and partial mode (P1-05)

- **The check opens the permission database (`TCC.db`) read-only,** reads nothing from it and closes it. macOS has no function for this. The check never causes a prompt.
- **"Operation not permitted" means the privacy permission is missing, "permission denied" means file permissions.** Only the first is reported as "needs Full Disk Access", because only there it helps.
- **Without access, known protected places are not even tried.** Looking into other apps' data makes macOS ask once per app. The list is in [`access.rs`](../core/undust-core/src/access.rs), and what macOS refuses elsewhere is added to the report.
- **A skipped place is reported as a whole,** for example `~/Library/Group Containers` (containers are checked one by one, see "Containers without Full Disk Access"), because even whether something exists in there is unknown. That can include apps the user does not have.
- **Desktop, Documents and Downloads are not on the list.** macOS asks for each of them by name, and a user may allow only one.
- **An item that contains a skipped place is incomplete,** so it is never cleaned. Partial mode can hide things but never makes more cleanable. The path guard does not know about Full Disk Access at all.
- **If the answer is unclear, Undust tries everything** and says that it does not know. It never claims access.
- **The onboarding shows once.** After that only the banner stays, with a button that leads back. Allowing access ends it. The app stores one setting for this, in its own preferences.
- **CI cannot test a real refusal.** The runners have System Integrity Protection off, and every program there can read everything. Tests make up the refusal, and debug builds can pretend with `UNDUST_PRETEND_NO_ACCESS=1`, for screenshots.
- **In a terminal the permission of the terminal app counts,** so `undust doctor` and the app can give different answers.

### Security audit (P1-13)

- **No other program is started,** although the plan names `codesign`, `spctl`, `sfltool` and `systemextensionsctl`. Signatures come from the Security framework, and the lists from the files those tools read. So "an audit only reads" stays easy to check, and the ban on starting programs has no exception.
- **`sfltool dumpbtm` is not used** because it asks for an administrator password. Undust reads the database behind it, which needs Full Disk Access. The format is undocumented; it was checked against the databases of macOS 15 and 26. Without access the report says so.
- **System extensions come from `/Library/SystemExtensions/db.plist`.** The CI Macs have no such extension, so this part is tested only with a made-up file.
- **No network, so "notarized" is yes or unknown, never no.** macOS knows this offline when the proof is attached or was looked up before. Missing proof is mentioned but does not raise the severity.
- **Only the program is checked against its signature,** not the other files of an app, because reading a large app takes long. A universal program is checked for the processor of this Mac.
- **Three calm levels.** *Warning* is for what honest software rarely does: a broken or withdrawn signature, a program in a temporary folder, a false `com.apple.` name, injected libraries, or a download from nobody known. *Review* is for what only the user can judge, like unsigned programs, scripts and leftovers. Nothing is called malware.
- **A shell signed by Apple does not make its script trustworthy.** Interpreters are recognised by name and by signature, so a renamed copy of `zsh` is still a shell. Other macOS programs that are given a file or address, like `open`, need a look too.
- **A Team ID is shown only when Apple vouches for the certificate.** Anyone can write anything into a signature.
- **Settings files are treated as hostile.** Size, nesting and expansion are limited, and paths in `/net` and `/Network` are not even looked at. This uses an unstable part of the `plist` crate, so its version is pinned to `~1.11`.
- **macOS's own items in `/System` are left out.** They are sealed, and hundreds of them would hide the rest.
- **Browser extensions are listed as not checked.** Reading browser profiles needs its own consent.
- **Nothing can be turned off yet.** That will go through the privileged helper.

### History and undo screen (P1-07)

- **The journal format did not change.** The history is worked out from it each time. Where an item is now is looked up on the disk, never stored.
- **The list and the undo share one check.** An item is shown as restorable only if the undo's own check, including the path guard, says so. The undo runs it again right before the move.
- **Skip, not rename.** If something else is in the old place, the item stays in the Trash and Undust says why. A renamed cache would be of no use to its app and only take up space.
- **All or nothing for the ids, item by item for the disk.** One unknown or already restored id stops the undo before anything moves. After that, an item that cannot go back does not keep the others from it. An empty selection is an error, never "everything".
- **The app restores exactly the items its confirmation listed,** also for a whole cleanup.
- **"No longer in the Trash" does not say why.** Undust cannot tell an emptied Trash from an item that the user moved elsewhere.
- **Sizes are what the items used on the disk,** because the journal records only that. `undust clean` shows what comes back, which can be less.
- **Owner commands are listed but greyed out.** Nothing in the engine, the command or the app can undo them.

### Space Lens (P1-08)

- **One walker.** The scanner of P1-02 now hands what it finds to a sink: one adds up an item, the other builds the tree. So Space Lens and a cleanup cannot disagree about sizes.
- **Every byte counts for one place only,** so the parts of a folder add up to it and the sunburst is honest. A file with several hard links, and data that clones share, count where they come first by path. What removing an item gives back can be less. The question before a move measures and says that.
- **Only folders are kept in memory.** Files are listed again when their folder is shown. If they changed since the scan, the folder keeps its size from the scan.
- **24 things per folder, four rings.** The rest, and what is smaller than 0.4 % of the shown folder, is one "other" piece that cannot be moved.
- **The user picks, but the limits stay.** An item has to be in the scan and pass the path guard, and must not be or contain something that a tier 4 rule keeps. Whoever calls the engine cannot get around that: the app passes a number and a name, not a path.
- **The path guard protects more now:** contacts, notes, reminders, HomeKit, the call history, and what macOS itself learns about the user, such as Siri's suggestions. No rule was ever about those, but a user could pick them.
- **Everything else works like in a cleanup:** nothing in it may be unreadable, changed since the question, or in use, and not knowing counts as in use. The journal names `space_lens` instead of a rule, and History & Undo puts the item back.
- **What needs an administrator is marked beforehand,** by asking the system whether the folder can be written to.
- **Return does not confirm a move.** Undust does not know what the item is for, so the user has to click.
- **After a move the item is taken out of the tree** without another scan. A clone or hard link that counted there does not move to its next place until then.
- **Partial mode is the same as in a scan.** Private places are not entered, not even if the user picks one of them as the folder to look at.
- **`undust lens` only looks.** `undust` moves by rule, and picking single files is for the app and Finder.
- **No treemap yet.** PLAN.md wants a switch for it. The tree already has what it needs.

### Uninstaller (P1-10)

- **Three levels, and only the first is selected for the user.** *Exact*: the exact bundle id of the app or of a helper inside it, or a launch agent that starts a program inside the app. *Related*: the Team ID, a group container, or a longer id such as `com.example.app.updater`. *Name only*: the same name. Group containers are never exact, because apps of one developer share them.
- **A file belongs to the app that fits best.** If another installed app fits better, the file is not listed. If it fits equally well, it is listed with that app's name and not selected. The same goes for a second copy of the app.
- **A helper counts only if its id begins with the app's id.** Many apps contain the same updater, and its files are not theirs.
- **Anything with `com.apple` in its id is left out,** and so are the names macOS uses for its own folders, such as `MobileSync`, where iPhone backups are. An app does not get around that by taking such a name. Apps made by Apple are listed but cannot be uninstalled, not even Xcode.
- **The path guard wins.** Browser profiles and `~/Library/Cookies` are shown as leftovers that stay. So does what a tier 4 rule protects: Docker's container with its virtual disk stays when Docker goes. These are the same limits as in Space Lens, in the same code, and they are checked again right before each move.
- **Apps the user may not move are refused.** Those from the App Store and many installers belong to root. Finder can move them; after that, Undust finds what they left. Removing them here needs the privileged helper (P1-14). Until then, `/Library/LaunchAgents` and `/Library/LaunchDaemons` are only listed.
- **The app goes first. If it stays, everything stays.** One uninstall is one run in the journal, so one undo puts all of it back. The journal format did not change: `rule_id` is `uninstall:` and the bundle id.
- **Any running program inside a bundle of the same name counts as the app,** wherever it is. macOS starts downloaded apps from a temporary folder, and a second copy uses the same files. Not knowing means no, so nothing is uninstalled on Linux.
- **The app never says "remove this path".** The engine looks for the leftovers again and accepts only paths that it found itself. One wrong path stops everything.
- **Leftovers of removed apps: only by bundle id, never selected.** Launch Services is asked too, so files of an app in Downloads or on another disk are not leftovers. A launch agent is one only if its program is gone. They can still belong to a command line tool, and Undust says so.
- **Without Full Disk Access, containers and cookies are skipped and reported,** as in a scan. The rest of an app can still be uninstalled.
- **Launch agents are not unloaded,** because Undust starts no programs for it. One whose program is gone stops working, and macOS forgets it at the next login.
- **Known gaps:** folders that a developer nests (`Application Support/Maker/App`), containers named with a UUID, iPhone apps, receipts, login items, and helpers in `/Library/PrivilegedHelperTools`. They are missed, not guessed.

### Smart Scan (P1-06)

- **One preview for the app and the command line.** [`smart_scan.rs`](../core/undust-core/src/smart_scan.rs) groups the findings by tier and category and decides what is selected. It has no walker, checks or moves of its own: it calls the scan, the plan and the cleanup that already existed.
- **Only tier 1 is selected for the user, item by item,** and only if the item could be cleaned right now. That is what `undust clean` without flags does. No rule is verified yet, so today nothing is selected.
- **A whole tier 2 category can be selected with one click.** The confirmation lists every item. Tiers 3 and 4 have no checkboxes and start closed.
- **The app names items, the engine decides.** It accepts only items that the same scan offers. One other path, and nothing moves. A selection only makes the plan smaller, so it cannot get around a check.
- **What stays says why.** An item that is in use, incomplete or not readable has a disabled checkbox with the reason. The app looks again when the user comes back to it, for example after quitting a browser.
- **Owner commands are not part of a cleanup.** Each has a button of its own. That asks the tool first, then shows its dry run, then needs a tick for "cannot be undone". The scan itself still starts no programs.
- **A command scans once more before it runs,** as in P1-03. It takes longer, but another rule may protect something in there by now.
- **Stopping a cleanup takes effect between two items.** What is in the Trash by then can be undone as usual. A stopped scan shows nothing.
- **Progress counts rules, then items.** One large folder can hold it up for a while. The size found so far is shown too.
- **`undust scan --rule` and `--rules` have no `preview` in their JSON,** because the rules that did not run might protect what the others found.

### Developer and AI Models screens (P1-09)

- **The Developer screen is Smart Scan, sorted by app.** It uses the same scan, checks, cleanup and commands, and adds none. It scans with every rule, because the protective ones limit the others.
- **Installed tools are asked right after the scan,** so their dry runs are on the screen. The user starts that scan, and the start page says so. `undust dev` starts no tool until a cleanup is previewed.
- **"Last changed" for caches, "last opened" for models.** Many programs look at a cache without needing it, so there only writing counts. A model is judged by its largest file, which is only read to run it. macOS does not note every time a file is read, so the real date can be later, and Undust says so.
- **The rules for AI models stay "review only".** No cleanup can take a model. The user picks single models instead, as in Space Lens, and only by an id that Undust's own list has given out, never by a path.
- **LM Studio and Hugging Face: the Trash,** with every check of a cleanup, because it can be undone.
- **Hugging Face's shared files go last, and only if nothing links to them any more.** Newer clients keep the files of all downloads in `hub/blobs`. Undust looks at the links again right before each move. If it is not certain who uses what, all shared files stay.
- **Ollama: `ollama rm`, not the Trash.** Ollama's models share files, and how its lists name them changed recently. A wrong guess would break another model. So Undust reads the lists only to show sizes and leaves the removal to Ollama. It cannot be undone and is labelled so.
- **`ollama rm` is the first command with a part that is not fixed:** the name of the model. It has to look exactly like a name with a tag, which can be neither an option nor a path, and it comes from Undust's list. Rule files cannot use this command.
- **Ollama has to run, and to mean the same model.** `ollama show` has to name a file of this model in the folder Undust looked at. Otherwise Ollama is set up to use another folder, and nothing happens. Undust never starts Ollama, and does not remove a model that is loaded.
- **Files that several of Ollama's models share are promised by none of them,** even if all of these go together. The question is then too low, and the result says what was really freed.
- **Looking for models reads Ollama's lists.** That is the first file content a search opens. A scan with rules still reads no contents.
- **Models in other places are missed, not guessed,** as with custom cache folders: `OLLAMA_MODELS`, `HF_HOME`, or another folder in LM Studio.

### Menu bar (P1-12)

- **Only numbers and shortcuts.** The panel opens the main window, the Smart Scan and Memory screens, and the Trash in Finder. Smart Scan is only shown, not started. Nothing in the panel can change a file, and there is no "Empty Trash": Finder has that button, and asks first.
- **No list of processes.** [`stats`](../core/undust-core/src/stats/mod.rs) asks the kernel for a few counters, so one look costs next to nothing. The memory numbers come from the same code as the Memory screen.
- **Every 2 seconds while someone can see it, every 30 seconds otherwise, never if it is turned off.** The 30 seconds keep the curves going and give the panel a number to start with. What counts is whether macOS says that the window is visible, not whether SwiftUI has created it.
- **Processor and network use are averages since the last look,** so the curves are right at both speeds. The first look has none and says so.
- **Processor use is a share of the whole processor,** at most 100 %. `undust mem` and the Memory screen show a process in percent of one core, as Activity Monitor does.
- **Counters that start again are handled.** The kernel counts processor time in 32 bits. Network counters have 64 bits, but some versions of macOS are said to hand out only the lower half. A step back that is not such an overflow counts as nothing: too low rather than too high.
- **Only `en…` and `pdp_ip…` count as network.** VPN tunnels and bridges pass on the same bytes, and would count them twice.
- **Free disk space is what is free now.** Finder adds what macOS could purge. Undust keeps the two apart, and asks for the second only every 5 minutes, because that takes another process.
- **With the icon in the menu bar, closing the window does not quit Undust.** Without it, it does, as before. The icon is on by default. Dragging it out of the menu bar is the same as turning it off.
- **Not yet:** temperatures, battery, graphics processor, alerts, use per app, a 30-day history, and starting at login. PLAN.md has most of that in Phase 2. "Free Up Memory" follows with the privileged helper.

## Phase 2 decisions

### Free Up Memory (P2-01)

- **One question for every process: is there a reason to leave it alone?** The hints of P1-11 are only the start. Undust then looks for reasons, and an answer it cannot get is one too. What stays is listed with its reason. All of this is in [`judge.rs`](../core/undust-core/src/free/judge.rs).
- **Only [`processes.rs`](../core/undust-core/src/processes.rs) can end a process or open an app,** as only `disk.rs` changes the disk. It asks an app to quit like its own menu does, and sends `SIGTERM` to everything else. It has no way to send `SIGKILL`. What does not end keeps running, and Undust says so.
- **A number does not name a process for long.** Together with the time it started it does, and Undust compares both, and the owner, right before the signal.
- **Never touched:** processes of other users and of root, programs in the folders of macOS, Finder, Dock, WindowServer, loginwindow and the like, terminals, shells, `tmux` and `ssh`, Undust, and whatever Undust was started from. The same goes for everything that a process started, because it ends with it.
- **Nothing that is the foreground job of a terminal,** although most development servers are. The user sees it there, and Ctrl-C ends it. Undust is for the ones that were forgotten: started with `&`, by an agent or an editor, or left when a terminal closed.
- **Growing apps restart only if they say themselves that everything is saved.** macOS has a second way, the "edited" mark that accessibility shows on a window. On macOS 26 that says "not edited" for a TextEdit window full of unsaved text, so Undust does not use it. It asks the app with an Apple event instead, only if the app leaves its documents to macOS (`NSDocumentClass`), and never a browser, because no document knows what was typed into a page. All other apps stay, which are most of those that leak. Quitting politely is the second net: an app with unsaved work asks the user, and Undust waits and leaves it.
- **macOS asks the user before Undust may talk to an app,** once per app. So Undust asks only for a growing app that passed every other check, and only for a preview the user wanted. The app has an entitlement for it.
- **Servers have to wait for connections of this Mac and have none.** An open page in a browser counts as use. A server that other computers can reach by the address of this Mac alone stays.
- **Helpers are matched by bundle id and Team ID.** If the app runs from another place, if another app of the same developer runs, or if a launch agent starts something in the app, the helper stays.
- **Two times.** After 5 idle minutes something is listed, after 15 it is selected. That is long enough to read a page of documentation. The app therefore watches from its start, every 30 seconds, and not only once the Memory screen was opened.
- **Only idle servers and helpers are ever selected.** Restarting an app closes its windows, so the user has to pick it. Simulators are shut down with `simctl`, and P1-03 says that commands are never selected. They need a tick in the app, or `--allow-commands`.
- **Quick mode is that selection without the preview.** It asks no app and starts no program. `--quick` is the consent, so it does not need `--yes`.
- **Automatic mode is off by default.** It is quick mode, while the pressure is critical, at most every 30 minutes, and never while the user is choosing. It sends a notification only if something ended.
- **Everything is checked again before each single process,** with a new look at the Mac. For quick and automatic mode, it also has to be something that Undust would still select.
- **No `purge`.** It needs the privileged helper (P1-14). The app and the command say so. Undust never calls `sudo`.
- **The journal has two new events,** `process_intent` and `process_ended`, still in format 1. An older Undust reports such lines as unreadable, and its undo keeps working. A new format would have taken that away.
- **The sizes are what the processes used, not what comes back.** Part of it may be shared. The result shows the pressure, the memory and the swap before and after, and says that other programs change them too.
- **Known gaps:** a server that is started again by something else comes back. Unsaved work in an app that is no document, such as a half-filled dialog, is not known to macOS either.

### Malware scan (P2-03)

- **A second opinion, not an antivirus engine.** The plan lists "own antivirus engine" and "fake malware alerts" as anti-features. So the scan runs only when asked, watches nothing, and says that rules can be wrong in both ways. It says "Nothing found", never "your Mac is clean".
- **YARA-X, pinned to `=1.25.0`** (BSD-3). All crates it brings are under permissive licences (MIT, Apache-2.0, some with the LLVM exception, BSD-3, Zlib, Unlicense, Unicode-3.0). They want their notices shipped, so **a release has to contain a list of them** (P1-15). It needs Rust 1.95 and adds roughly 25 MB to the engine before stripping.
- **Rules are interpreted, not compiled to machine code.** YARA-X normally turns conditions into machine code while it runs. The hardened runtime forbids that without an extra entitlement, which would weaken the whole app. Its interpreter (`pulley`) needs none.
- **Only the modules `hash`, `math` and `string`.** All others are parsers, and their input would be hostile files. Rules that need them are skipped and counted.
- **Our own rules, CC0, about behaviour.** 14 rules for launch items, scripts, programs and browser extensions, written from public descriptions. No collection is included: the good ones have licences that do not fit, or a different one for each rule.
- **Apple's XProtect rules are read where macOS keeps them,** the newest copy of them. They are Apple's, so they are never copied. Parts that YARA-X does not accept are reported, and the rest is used.
- **The embedded rules are masked in the program** (XOR with one byte). They contain the very texts they look for, so every scanner, Undust included, would suspect Undust. They are not secret: `undust malware rules` lists them.
- **Levels: *Known threat*, *Suspicious*, *Review*, *Info*.** Points from the best rule, a few for further ones, and points for signs from the audit such as no signature, a temporary folder or a false `com.apple.` name. A Developer ID, notarization and the App Store count in favour, but only for matches in the signed program itself, not for a script next to it.
- **Only proof makes a *Known threat*:** a rule that recognises one certain thing, so today Apple's and the EICAR test file. Weak signs never add up to it, and a good signature never takes it back, because malware has been notarized before.
- **Without a match, only strong signs are listed,** for example a withdrawn certificate. Unsigned software alone is normal, and the audit shows it.
- **What Apple signed is not scanned.** The script that Apple's shell runs is.
- **What is read:** startup items with their programs and scripts, programs next to those in `~/Library/Application Support`, the main program of each app, extensions of browsers built on Chromium, and downloads with the quarantine mark. What the path guard protects is not read, except for programs that start by themselves and the `Extensions` folders in browser profiles. The start page says so, and starting the scan is the consent that P1-13 asked for. With `--path` the user names a place, and that is read whatever it is.
- **Settings files are checked twice:** as they are, and written again in the usual form. Otherwise a command in UTF-16 or full of `&#99;` would pass unseen.
- **Commands are not understood, only searched.** Undust looks at the files outside of macOS that a command names with a full path, and at libraries that an item loads into another program. The report says that it cannot follow more. Such files are offered for removal only if a rule matches them.
- **What is not seen is reported:** the inside of archives, disk images and Firefox add-ons, files in the cloud, and everything over a limit. The limits are 32 MB per file (the beginning is checked), 20 seconds per file and set of rules, 20 minutes and 20,000 files per scan.
- **Files are copied to memory, not mapped,** because another program could shorten a mapped file and crash Undust. If a file breaks the rule engine, the others are still checked.
- **What an undo put back cannot be moved again without a new scan,** because the move changed it. The app says so.
- **Nothing is selected or moved for the user.** A removal takes only paths that the scan offers. It goes through the path guard, the tier 4 rules, the in-use check, the Trash and the journal, as in Space Lens, and is checked again right before each move.
- **Also refused:** everything in `/Library` and everything of another owner, whoever may write there, because daemons need the privileged helper (P1-14); everything that Apple signed; and programs whose signature cannot be checked, because they might be Apple's.
- **Turning off a launch agent means moving its settings file to the Trash.** Undust does not unload it, because it starts no programs for that. It stops at the next logout or restart, and Undust says so. A program that still runs counts as in use, so it stays until then.
- **Browser extensions are for review only.** The path guard protects profiles, and only the browser can remove an extension cleanly.
- **`--rules` replaces Undust's rules, not Apple's,** as with `undust scan --rules`. Rule files cannot include other files.
- **Known gaps:** Apple's rules see a file over 32 MB as if it ended there, other files inside of apps, a program that hides its texts, Safari extensions apart from their app, profiles in custom places, and rules tried only on made-up samples and on the programs of the CI machines. No rule was tried on real malware.

### Duplicates and Large & Old Files (P2-02)

**Access to files the user picked**

- **A second guard, not a hole in the first.** [`guard/picked.rs`](../core/undust-core/src/guard/picked.rs) lets single files in `~/Desktop`, `~/Documents`, `~/Movies`, `~/Music` and `~/Pictures` through. The general path guard and its deny list did not change, and rules, Space Lens and the uninstaller still use only that one.
- **It is stricter everywhere else.** Only the home folder and other disks. Nothing in `~/Library` or `~/Applications`, nothing hidden, nothing in Dropbox and other synced folders, no other user, nothing inside a package such as a photo library, a Git repository, `node_modules` or an app, and nothing named like a key or a password store.
- **One permission per file.** The engine makes it only for a path from a list that it returned itself, and one wrong path refuses the whole request. It is for a file, never for a folder, so nothing can come along unseen. It cannot be copied and is used up by the move. No rule can ask for one.
- **Everything is checked again right before the move:** the guard, tier 4 rules, that the file is the same and unchanged, and that nobody uses it. Not knowing counts as in use, so nothing moves on Linux.
- **The undo uses the guard for picks only for entries that say `picked:`.** The journal is a plain file. Someone who forges such an entry can at most put an item from the Trash into a free place among the user's ordinary files.
- **iCloud gets a warning, not a refusal.** With "Desktop & Documents Folders" on, a file that goes to the Trash also disappears from other devices. macOS does not document how to see that setting. Undust looks for the two entries in iCloud Drive's folder, which can be wrong.

**Duplicates**

- **Own code, not `czkawka_core` or `fclones`.** The scanner of P1-02 already lists the files and knows clones and hard links. The rest is small: same length, same first and last 16 KB, then the whole content. The only new dependency is BLAKE3 for that.
- **Files that share their storage are one copy.** Removing a clone or hard link gives back nothing. A set of only those is counted but not listed, and Undust never suggests removing one if the file it shares with stays.
- **"At least" for the space to gain.** It assumes that the copy with the most to gain stays, and follows the "too low rather than too high" rule of P1-02.
- **One copy always stays, and the engine sees to it.** Selecting every copy is refused as a whole. Before each move, a copy that was not selected has to be there, with the same size, times and inode as when its content was read. The change time counts too, which programs cannot set.
- **Nothing is selected at first.** "Keep the newest", "oldest" or "those in a folder" select the others, and the user sees the list before anything moves. Equal files are not always superfluous: a program or project may need its copy where it is, and the question says so.
- **Reading is not using.** macOS is told not to note the access, because it would spoil the list of unused files, and not to download what is only in iCloud. Those files are counted and left out.
- **Similar images are not in yet.** They need decoders for untrusted files. On a Mac, ImageIO and Vision can do that without a new dependency. `--similar-images` says so.

**Large & Old Files**

- **The latest sign of use counts, and Undust says what it is.** *Opened* comes from an attribute that macOS sets when the user opens a file, *read* from the access time, *added* and *changed* from the other two times. So a file looks used rather than unused in case of doubt. The attribute is not documented and was not checked on a real Mac yet.
- **A single file, never a package.** A large photo library or Logic project is not listed. Space Lens shows those.
- **At most 1,000 files in the app,** the largest first, with the number of all of them.

**Both**

- **One screen with two tabs,** with ⌘0, so the other shortcuts stay as they were.
- **`undust dupes` and `undust large` only look.** `--keep`, `--keep-in` or `--pick` select and show a preview. Only `--yes` moves, and it needs one of those.
- **Tier 3 in the journal,** because these are the user's own files. No rule of that tier is ever cleaned, and that did not change.
- **Not yet:** empty folders, types and sources of files, and grouping by download. The `node_modules` finder needs another way in, because this one takes no folders.
- **Only the content is compared,** not Finder tags, other attributes or old resource forks. The Trash keeps those of the file that goes.
- **Known gap:** a package that Undust does not know by its name and that has no `Contents/Info.plist` looks like a folder.

### App updates, browser extensions and privacy (P2-04)

**App updates**

- **Undust only tells.** It downloads and installs no app. The user gets the page of the app, its place in the App Store, or the `brew` command to paste. Undust does not run that command.
- **Going online is off by default, and never happens by itself.** In the app it needs a switch and then a click on Check Now. In a terminal it needs `--online` each time. Everything else in Undust stays offline.
- **Only [`network.rs`](../core/undust-core/src/network.rs) uses the network,** as only `disk.rs` changes the disk. `clippy.toml` bans the calls elsewhere. It can only read public `https` addresses, and checks each redirect too, because apps choose the addresses of their feeds. Feeds without encryption are reported and not read.
- **What others learn:** Apple gets the bundle ids of apps from the App Store. The developer of an app gets a request for its feed, as from the app itself. Homebrew gets a request for its whole list, about 2 MB, which Undust searches on the Mac, so Homebrew does not learn which apps there are. Every request says only "Undust", without a version.
- **Who is asked:** the App Store for apps with its receipt, Homebrew for apps that it installed, then the feed of the app (Sparkle), then Homebrew's list for the rest.
- **The same name is not enough.** Homebrew's list counts for an app that Homebrew did not install only if the list also mentions its bundle id.
- **Not offered:** test versions, and versions that need a newer macOS. An app that nobody could answer for is listed with the reason, never as up to date.
- **The answers are kept in `updates.json`** next to the journal, with the time. They are compared with the installed versions again each time. Links and commands in the file are checked when it is read.
- **New crates:** `ureq` with `rustls`, `roxmltree`, and `rusqlite` with SQLite included. All have permissive licences. The list of root certificates (`webpki-roots`) is under CDLA-Permissive-2.0. A release has to ship the notices (P1-15).

**Browser extensions**

- **One consent for all browser profiles,** separate from Full Disk Access. The Privacy screen asks for it and can take it back, and the security audit goes by the same answer. In a terminal it is `--read-profiles`, each time. Without it nothing in a profile is read, and the answer is "not checked".
- **They are on the Privacy screen,** because the main question is what they may do. With the consent they are also findings in the security audit.
- **Only the part about extensions is kept** from the settings of a profile. Error messages never quote a file.
- **Review only.** The path guard protects profiles, and it now also covers Vivaldi, Opera and the test versions of Edge. Only the browser can remove an extension cleanly, so Undust opens it.
- **"Review", never "warning".** Installed by a policy, added by another program, loaded from a folder, or changing the search engine: these need a look. Access to all pages is normal for an ad blocker and is only mentioned.
- **An extension loaded from a folder is not looked into,** because the folder can be anywhere, such as in the user's documents.
- **Known gaps:** Opera, Orion and browsers with profiles in custom places. Safari's list of what is on is undocumented. Firefox and Safari do not let other apps open their extensions page, and a browser built on Chromium may show an empty page instead.

**Privacy**

- **App permissions come from macOS's own database (`TCC.db`),** and need Full Disk Access. Undust copies the file into memory and opens the copy, because SQLite would lock the real one. Changes that macOS still has in a log next to it may be missing, and then the report says so.
- **Undust changes no permission.** `tccutil reset` is not used. Each permission has a button that opens its page in System Settings.
- **Traces are labelled "tidying, not protection".** They are tier 3 rules that no cleanup can take. The user names a single one, only by an id from Undust's own list, as with AI models. Then it goes through the path guard, the tier 4 rules, the in-use check, the Trash and the journal, and all of it is checked again right before the move.
- **Only the download history and shell histories can be moved.** The others are shown with how to remove them:
  - Thumbnails are in a folder that macOS manages and the path guard refuses. `qlmanage -r cache` empties it.
  - Browser history and cookies are in protected profiles. Their size is measured only while the browser is closed, and nothing in them is read.
- **A shell history stays while that shell runs,** because the shell would write it again. So `undust` cannot move the history of the shell it was started from, but the app can.
- **The number of past downloads is shown, never which.**
- **Known gaps:** histories in custom places (`HISTFILE`), old Wi-Fi networks, and permissions that a company sets by a profile.

### Scheduled checks, texts and accessibility (P2-05)

- **A scheduled check only looks.** PLAN.md lets users opt in to automatic cleaning of tier 1. That is not built. The part that runs has no cleaner, no Trash, no journal and no way to end a process, and a test reads its code for them. On top of that it runs inside of [`read_only`](../core/undust-core/src/read_only.rs): while it does, `disk.rs`, the Trash, `processes.rs`, `network.rs` and everything that starts a program refuse to work.
- **The app runs the schedule, not a launch agent.** A launch agent would start Undust after the user quit it, needs a signed app to register properly (P1-15), and is the kind of thing that Undust's own audit warns about. A timer in the app installs nothing. The price: Undust has to be open, but the icon in the menu bar is enough. The Schedule screen and `undust schedule show` say so.
- **What was missed is made up for once.** The app asks every 5 minutes, and after the Mac woke up, whether a run is due. However many were missed, that is one run, and then the usual rhythm goes on. A run is on record before it starts, so a crash does not repeat it.
- **10:00 is 10:00 on the clock.** A time that daylight saving skips comes an hour later, one that comes twice counts once, and the 31st is the last day of a shorter month. A new schedule starts with its next time and not with one that is over. This uses the `jiff` crate (MIT or Unlicense), because the standard library knows no time zones.
- **The settings are a file next to the journal,** `schedule.json`, and not in the app's preferences: the command line uses them too. What ran is in a second file. Both are replaced in one step, like `updates.json`.
- **The malware scan is off in a schedule until the user ticks it.** P2-03 says that starting the scan is the consent to read into programs and downloads. The tick is that consent.
- **Low disk space is watched between two runs as well,** because once a week is too late. Undust looks every 5 minutes, warns once, and again only after 10 % more than the limit was free. What macOS could make room for by itself counts as free here, unlike in the menu bar: it is no reason to worry anyone.
- **A notification only if there is something to say:** something that looks like malware, a full disk, critical memory pressure, or at least 500 MB to clean. One for each run, the most important first. "Nothing found" and items to review are only on the Schedule screen. A click opens the screen it is about.
- **macOS asks about notifications when the user turns a schedule on,** never before. If the schedule was turned on in the terminal, the app asks when its Schedule screen is opened.
- **Settings are a window of their own** (⌘,), as in other Mac apps, with a button in the sidebar. The sidebar lists only screens, as before.
- **`undust schedule run-now` changes nothing at all,** not even the date of the last run. People who want a schedule without the app can start it with `cron` or `launchd` themselves.
- **One String Catalog, with a check in CI.** [LOCALIZATION.md](LOCALIZATION.md) has the rules. The command line and the texts of the engine stay English.
- **What was checked for accessibility** is in [ACCESSIBILITY.md](ACCESSIBILITY.md), and what was not.
- **Known gaps:** no run while Undust is closed, no "open at login", no quiet hours, and a check takes the same threads as a scan the user started.

## Phase 3 decisions

### What exists (P3-01)

- **One scan, not two.** The probe that finds out what exists is the scan that `undust scan`, `undust clean`, `undust dev` and the app already share. A second one would sooner or later disagree with what a cleanup does.
- **Every beginning of a path is expanded once per scan** and kept for the other rules, and so is the listing of a folder. With hundreds of rules in the same few folders this matters more than threads. What is remembered ends with the scan: the check right before a cleanup looks again.
- **Small items are measured side by side, large ones one after the other with all threads.** An item is small if it has at most 64 folders. More threads for both at once would only wait for each other.
- **Whose data a hard link or clone is, is still decided in the order of the rules,** after measuring, so a report does not depend on which thread was faster.
- **"Last used" is the latest time a file was written or read.** Reading is not in the fingerprint that tells a cleanup whether an item changed. Folders do not count, because the scan itself reads them.
- **A scan now asks for open files as well,** once, for the state of each item. An item in use is never preselected. A scan cannot replace the check before a move, which stays as it was.
- **Unknown folders are text, not items.** They have no guarded path and are in no finding, so no cleanup can take one, not even with every tier selected. Undust says "Check first" and leaves it at that. The user can pick one in Space Lens in the app, which goes through the path guard, the tier 4 rules, the in-use check, the Trash and the journal, as before. The report says if even that would be refused. **The terminal has no way to pick a folder,** and the guard for picked files (`guard/picked.rs`) refuses everything in `~/Library` and everything hidden. That was not loosened.
- **They are only looked for in `undust scan` with all rules.** That reads much more of the disk than the rules need. `undust clean` cannot do anything with the result, and with only some rules, what the others know would look unknown.
- **What is known is left out of their size by device and inode,** so the spelling of a path does not matter. The other names of a hard-linked file are left out with it.
- **Owners come from names, as in macOS:** the bundle id of a folder in `~/Library`, what macOS notes in a container whose name is a UUID, and the `Info.plist` of installed apps. The same name alone is marked as such (`app_name`).
- **CI scans the runner's real home folder** and compares the report with the disk, with [`check-scan.py`](../scripts/check-scan.py). Two items, or one in ten, may be gone by then: a busy machine removes files all the time.
- **Known gaps:** folders outside of the places above, such as `~/Library/Developer`, are not looked at for unknown ones. Neither are single large files; `undust large` lists those outside of `~/Library`.

### Coverage map (P3-02)

- **[COVERAGE.md](COVERAGE.md) is the map and the to-do list.** It is a document for people, and `undust coverage` reads the same file, so there are not two versions of the truth.
- **The list of what Mole V1.42.0 cleans comes from its source,** with [`mole-targets.py`](../scripts/mole-targets.py). The script is pinned to one commit and to the checksum of each file, because later versions are under the GPL. It fails if a function of Mole deletes something that the script does not know.
- **Three states: mapped, partly, gap.** "Partly" keeps a rule that covers half of a target from looking finished. The note has to say what is missing.
- **Mapped is not cleaned.** A tier 4 rule that says why something stays covers it too.
- **The tests check what a machine can check:** that rules and commands exist, that every rule is in a row, and that tiers agree. Whether a rule really covers a target is for the review. That the first list is complete is checked by the script and not in CI, because it goes online.
- **Some gaps will stay.** Mole goes into browser profiles, Mail, Messages and `/private/var/db`, which the path guard refuses. It also repairs settings, which frees no space. Those rows say so instead of looking like work.

### Developer tool rules (P3-04)

- **The Trash is preferred to a command that deletes everything.** For bun, Corepack, mise and conda, Mole runs the tool's own command. It removes what a rule can move, and the Trash can be undone. Only two new commands are in `tool.rs`: `uv cache prune`, because only uv knows what is unused, and `go clean -modcache`, because its files are read-only and the Trash could not be emptied.
- **Versions of languages are tier 3 and only shown.** Which one is in use depends on files in projects. Undust names the command that removes one. That also keeps the active version without having to find it.
- **Old versions of Claude Code, Cursor Agent, Copilot and Toolbox IDEs are only shown.** Mole keeps the active one and the newest other one. A rule cannot say that. By age alone, Undust could take the only version somebody has.
- **DeviceSupport goes by age,** 90 days. This changes the Phase 0 decision to leave it out. The worst that can happen is that Xcode copies the symbols again from a device that is still there, and the Trash has them until then.
- **Maven's repository is tier 3.** What `mvn install` put there may be the only copy, and a rule cannot see the difference. Mole leaves the folder out by default.
- **AI agents: by kind, not by folder.** `~/.claude`, `~/.codex` and `~/.gemini` are never an item. Three tier 4 rules keep sign-ins, databases and plugins from every other rule and from Space Lens. The path guard was not changed. The price: uninstalling Claude or Cursor leaves the folder with these files, as with Docker's disk, and says so.
- **Claude Code's logs go by age,** 7 days, because its program is named after its version, so the list of running programs does not show it.
- **What belongs to root is only shown,** such as the simulator caches for all users. The scheduled check counts nothing that Undust only shows, so it does not promise that space. Simulator runtimes in use are mounted disks. They are listed without a size, and nothing in them is read.
- **Bazel's output and the Nix store are only shown,** with the command that cleans them.
- **Places outside of the home folder are tested in a fake one.** In a fixture, `system/` stands for the whole disk, so a test finds the same on every Mac. A test makes sure that none of these rules can clean.
- **Left as gaps on purpose** (closed later, see "The last gaps outside of the browsers"): three folders next to passwords, which the path guard refuses (`~/.kube`, `~/.aws`, `~/.config/gcloud`), `brew autoremove`, which uninstalls programs, and Homebrew's locks, which are empty and would be listed on every Mac for good.
- **Cursor's own window caches are not covered.** Mole does not have them either.

### Rules about the user and the system (P3-05)

- **What the path guard refuses stays refused, and gets a size.** Mole cleans in Messages, Mail's container, `/private/var/folders` and `/private/var/db`. `undust kept` shows how large these are, who has them open, and what the user can do in the app or in macOS. They are not rules, because a rule can only point to what the guard accepts. A test fails if the guard ever accepts one of them.
- **`undust kept` has no way to clean.** It has ordinary paths and never one that the guard has approved. It is a command of its own, so that everything `undust scan` lists has passed the guard. The places are in code and not in YAML, because the folder in `/private/var/folders` has a random name that a rule cannot know.
- **The Trash is tier 3.** Moving it to the Trash frees nothing, and emptying it is the user's decision. `undust scan` shows what is in it, because that is where cleaned space still is.
- **Backups of iPhones, recent items and caches about signing in are tier 3** and only shown. Mole cleans the last two.
- **What belongs to the system is only shown,** as in P3-04: old logs and crash reports, videos of the screen saver, macOS installers. Undust does not ask for a password, so these rules are `review_only`.
- **`/private/tmp` is tier 3,** although some of it belongs to the user. Databases and other servers keep sockets and locks there for months, and the check for open files does not see a socket. Mole deletes files there after a week.
- **Firmware for iPhones is tier 2, not 1.** Nothing needs it after the update, but another download is 5 to 10 GB, and Apple soon stops offering that version.
- **Caches of macOS services have no list of processes.** `helpd`, `geod` and others run all the time, so a list would mean "never". The check for open files decides instead, and it sees them, because they run as the user.
- **Rules for every app only where the name alone is proof.** That is the case for old files that are logs or crash dumps by their name, and for the caches that Chromium makes for the graphics chip (`GPUCache` and five more): nobody else uses these names, the content is always made again, and a running app has the files open. It is not the case for `Cache`, `Code Cache` and the `Caches` folders in containers, so those need a rule for each app.
- **Font caches are tier 3 and only shown.** Without them macOS may forget which fonts the user turned off, so there is one way to clear them, by name: `undust optimize --task fonts` (P3-07).
- **Left as gaps on purpose** (closed later, see "The last gaps outside of the browsers"): `.DS_Store` and `._` files, which hold settings of the user and take no space, and an empty container of CleanMyMac. The caches of apps without a rule count as partly covered, because `undust scan` lists the large ones.
- **Follow-ups for the engine:** "the app is gone" as a condition of a rule (for `/Library/PrivilegedHelperTools`), "all but the current version" (for macOS installers), and local snapshots, which need a new question in `tool.rs`.
- **Not measured on a real Mac by a person yet,** like all rules. CI scans the places on a runner, where many of them do not exist.

### Project build artifacts: `undust purge` (P3-06)

- **The list started as Mole's.** The names are those of Mole V1.42.0 (MIT, see [NOTICE](../NOTICE)). The checks are our own and stricter.
- **A name is not enough.** Every artifact except for the four caches of Python tools needs a file right next to it that says which tool made it, and so how to get it back. Names that people use too, such as `build`, are ordinary folders without one. `target` counts only next to `Cargo.toml`, `vendor` only next to `composer.json` and with Composer's `autoload.php` in it, `venv` only with a `pyvenv.cfg` in it. A `node_modules` without `package.json` is listed with that reason, and stays.
- **What git tracks stays, and so does what git cannot answer about.** Undust asks `git ls-files`, once for each project. Settings of a repository can make git start a program, so that is turned off, and git writes nothing. A folder that git neither tracks nor ignores may be new work: with a name such as `build` it stays, with one such as `node_modules` it can go. Mole does not look at git.
- **A git repository inside of an artifact keeps it,** because someone may be working on a dependency there. Swift's `.build` and `DerivedData` are the exception: Swift clones what a project depends on.
- **The age is that of the project, not only of the folder.** The latest change of any file in the project counts, artifacts included. So `node_modules` stays while the user works on the code next to it, even if it was installed long ago. `--older-than 0d` turns this off.
- **One program in a project keeps all of it.** That is the whole repository or monorepo, and any open file counts, not only a working folder. A terminal in the folder above all projects does not count. Like every cleanup, nothing moves on Linux, because Undust cannot see there what is in use.
- **Tier 2, and only the user starts it.** `undust purge` lists, `--pick` asks, and only `--yes` moves without a question. No other command and no schedule does this.
- **Only in folders for projects.** Added folders have to be in the home folder or on another disk. The home folder itself, `~/Library`, hidden folders and `~/Documents` are refused, by both path guards. In them, hidden folders, apps, `vendor` and Python environments with other names are not entered: the `node_modules` of an installed program looks like any other. `.claude` and `.worktrees` are entered, because agents keep work trees there.
- **A usual folder that is a link is not followed.** Undust says so, and `--root` adds the folder it leads to.
- **Added folders are in `purge.json`,** next to the journal and the schedule. Each of them is checked again every time. `--forget-root` removes one.
- **Other folders with projects are mentioned, not cleaned.** Mole adds what it finds in the home folder by itself.
- **`CACHEDIR.TAG` is for review only.** Mole removes every folder with that file. But people also use it to keep a folder out of their backups, so Undust shows such a folder as tier 3.
- **Known gaps:** Maven's and sbt's `target`, projects in `~/Documents` and `~/Desktop`, CMake builds in folders with other names, and environments that are not called `venv`. Git is not asked about repositories with a separate `--git-dir`, as some people use for their dotfiles.

### Installers and optimize: `undust installers`, `undust optimize` (P3-07)

**Installers**

- **"Installed" needs proof, because it makes tier 1.** An app in a zip or package counts by its bundle id, a package without apps by the receipt that macOS keeps, and each only with the same version or a newer one. If an older one is installed, the file may be an update that is not done yet, so it is tier 2. All parts of an installer have to be there.
- **A disk image has only its name.** Looking inside would mean opening it, and a list must not do that. So the name of an app is not enough: the file needs the mark of a download, and a version that is not newer than the app. Without a version in the name, the app has to have changed after the file came. The names of Apple's own apps do not count, because people use `Photos` for their things too.
- **An image that is not finished is tier 3.** What developers give out has a table of its blocks. An image without it can be written to, has a password or is damaged. People keep their own files in those, so Undust only shows it. This is stricter than "unknown is tier 2".
- **A zip with anything else in it is tier 2,** even if the app in it is installed.
- **Firmware is tier 2, unless this Mac runs exactly that version and build.** An older one may be there to go back. Undust cannot know what runs on a phone.
- **Archives are read by own code** ([`archive.rs`](../core/undust-core/src/installers/archive.rs)): only the table of contents and one small file, with limits, and never unpacked. The files come from the internet. The only crate for it is `flate2`, which was there already.
- **Open disk images come from `hdiutil info`.** This is the one program that the list starts. If it gives no clear answer, all disk images stay.
- **Single files go through the guard for picked files,** also in `~/Downloads`, where the general guard would let them go. A package that is a folder goes through the general one, so it stays in `~/Desktop` and `~/Documents`. Neither guard changed. What a guard refuses is tier 4, even if it is installed. That is all of Mail's downloads.
- **`--clean` asks, `--clean --yes` takes tier 1 only.** Tier 2 needs `--tier 2` or `--pick`.
- **One level of folders in `~/Downloads` and `~/Desktop`, as in Mole, none in `~/Documents`.** Hidden folders, apps, projects under git and links are not entered.
- **Known gaps:** the version of an app in a disk image without a version in its name, packages in a disk image or zip, `.pkg` files with optional parts that were not chosen, and installers in other places.

**Optimize**

- **Only commands that are part of macOS, for something that macOS makes again.** Of Mole's 22 tasks, six are left, and they make five of ours. The font caches are not from Mole's list. [OPTIMIZE.md](OPTIMIZE.md) says why the others are missing.
- **Undust uses `sudo` here, and nowhere else.** This changes "Undust never calls `sudo`" from P2-01 for these commands only. They are constants in `tool.rs` with whole paths and nothing to fill in. `sudo` asks in the terminal, and Undust never sees the password. So the app cannot use them; that needs the privileged helper.
- **Nothing runs by default, and each task asks.** `--yes` leaves out the questions, but never starts what has a price: the index of Spotlight takes hours, and with the font caches macOS forgets which fonts the user turned off. Those need `--task spotlight` and `--task fonts`.
- **Every command is in the journal before it starts,** with the events of owner commands. The format did not change.
- **Tests cannot start a command.** They use a runner that only takes notes. On other systems than macOS the real one has no commands at all.

### The whole Mac at a glance: `undust report` (P3-08)

- **It brings together what is there.** The rules, `undust purge`, `undust kept`, the uninstaller and the browser extensions do the looking, as before. The report adds what no rule can say, and ranks everything by tier. There is no second scanner.
- **It only looks, and that is enforced.** All of it runs inside of `only_ask` in [`read_only.rs`](../core/undust-core/src/read_only.rs): the Trash, `disk.rs`, `processes.rs` and `network.rs` refuse to work. Unlike in a scheduled check, other programs may be asked, but `tool.rs` starts only what it knows to be a question. What it does not know counts as a change.
- **The new questions are `tmutil listlocalsnapshots /`, `simctl list -j`, `simctl runtime list -j` and `launchctl print` with the number of the user.** `docker system df` is asked only if Docker's context is an engine on this Mac. `tmutil` and `launchctl` are taken from where macOS has them, whatever `$PATH` says.
- **Free space comes from the kernel and not from `df`.** It is the same number without another program.
- **No byte counts twice.** What a rule found is left out of everything that a section measures around it. If it is the other way round, the finding says of which other one it is a part, and is in no total. Docker's images are a part of Docker's disk.
- **Browser profiles need `--read-profiles`,** as everywhere. Then only sizes are taken, and the names of the hosts that store data. Hosts come from names of folders and from two kinds of small file, of which everything else is thrown away.
- **The small caches in a profile are "check first" and for review only.** On their own they would be tier 1. But the path guard refuses profiles, and that stays.
- **An update stays unless it is clear that it is installed by now.** An unknown version, an app that is not found and a program that uses the download are all reasons to keep it.
- **"Not loaded" is never called "not needed".** Startup items are tier 3, except for those whose program is gone.
- **Leftovers of apps that may be the only copy are tier 3.** Only caches and settings are tier 2. A command line tool with the same name, or something with that id that runs, makes it no leftover.
- **What other programs say when they fail is not repeated,** because it can contain anything. The report says that they did not answer.
- **`undust scan` stays as it is.** It is faster, starts nothing, and its items are what a cleanup takes.
- **Installers in the download folders are not in it.** `undust installers` lists those, because it has to look into each file.
- **Known gaps:** local storage in Chromium by website, Opera and other browsers with profiles in unusual places, updates of apps that bring an updater of their own, and the login items of System Settings, which are in `undust audit`.

### The last gaps outside of the browsers

- **"Left out" is a state of its own in [COVERAGE.md](COVERAGE.md).** A gap is work that is still to do. What somebody decided Undust must never do, and that nothing in Undust can even show, is `left out`, with the reason in the note and tier 4 or `-`. That is `.DS_Store` and `._` files, `brew autoremove`, and the repairs of Mole that change settings, cut connections or can freeze the Mac. `undust coverage` counts them in a column of their own, so 0 gaps does not hide them.
- **What the path guard refuses gets a size in `undust kept`, as in P3-05.** New there: the render files of Final Cut Pro and DaVinci Resolve in `~/Movies`, the caches next to the sign-ins of kubectl, AWS and Google Cloud, the live databases that Mole makes smaller (Mail's index, Messages, Safari's history, the notifications), and Time Machine backups that did not finish. Final Cut libraries are found in `~/Movies` and one folder below, not deeper.
- **The deny list grew by `Backups.backupdb`** at the top of every disk. Only `tmutil` may change a Time Machine backup.
- **`undust installers` looks into more places, and offers nothing new.** `~/Public` and `/Users/Shared` are tier 3, because others may need what is there. `~/Library/Downloads`, Telegram's folder in `~/Library/Application Support` and the Downloads folder of iCloud Drive are tier 4, because the guards refuse them.
- **Two more tasks in `undust optimize`:** `dock` restarts the Dock, and `memory` runs `sudo purge`, only if the user names it. Both are in `tool.rs` like the others, asked about, written to the journal and not undoable. This changes P3-07, which left them out because they repair nothing for long; they are harmless, and Mole has them.
- **`undust optimize` names settings files that cannot be read,** in `~/Library/Preferences` and the favourites and recent items of Finder. It never removes one. Mole does.
- **`undust report` looks at privileged helpers.** A helper that no installed app brings and no launch daemon starts is tier 2 and only shown, because only an administrator can remove it.
- **`brew autoremove` is left out.** It uninstalls programs, and even `--dry-run` downloads Homebrew's package index and writes its caches into the home folder, as CI showed. A read-only report must not do that.
- **Homebrew's locks are covered by `brew cleanup`,** which removes those that no `brew` holds. No rule lists them.
- **knowledgeC.db is kept by a tier 4 rule,** `macos.activity_database`, with its `-wal` and `-shm` files. Mole deletes the log of the live database.

### The gaps of the browsers

Built from `clean_browsers` and the functions for old versions in `user.sh` of [Mole V1.42.0](https://github.com/tw93/mole/tree/V1.42.0) (MIT, tw93, see [NOTICE](../NOTICE)).

- **Caches in a profile stay with `undust report`.** Mole deletes the code, graphics, shader, crash and extension download caches inside the profiles of Chrome, Arc, Brave and Vivaldi. The path guard refuses those profiles, and that stays: they sit next to passwords and cookies, and on macOS 27 most of them can only be read with Full Disk Access anyway. `undust report --read-profiles` measures them by profile as "check first", and the offline data of service workers by website as tier 3. What it was missing is added there: `GrShaderCache` and `GraphiteDawnCache` in each profile, `Crashpad/completed`, the caches next to Arc's `User Data`, and `cache2` in Firefox profiles. There is no second scanner.
- **The guard protects the profiles of more browsers:** Helium, Yandex Browser, QQ Browser, Dia, Comet, Orion and Zen. Mole cleans caches inside the first three; Undust shows them in `undust report`, as for Chrome. This makes the guard stricter, never weaker. Helium, Yandex Browser and QQ Browser are in the report's list of browsers, so their extensions, history and website data are measured by profile too.
- **What is in `~/Library/Caches` is tier 1:** a rule for each browser that keeps a folder there (Chromium, Dia, Helium, Yandex Browser, Opera, Vivaldi, Comet, Orion, Zen, QQ Browser), and Edge's and Arc's folders named after their bundle ids join `browser.edge.cache` and `browser.arc.cache`. Chromium and Yandex Browser take only `Cache` and `Code Cache` of each profile, like Chrome.
- **Old versions inside Chrome, Edge and Brave, and the versions of EdgeUpdater, are tier 2 and only shown.** Mole keeps the one that `Current` leads to, or the newest. A rule cannot say that yet, so all are listed and the explanation says which one is in use. They are under `system`, because `undust report` counts browser rules as caches of pages.
- **Downloads of GoogleUpdater are tier 2**, as the skill says for updates that were downloaded.
- **Known gaps:** the profiles of Opera, Dia, Comet, Orion and Zen are protected, but not yet measured by `undust report`, because their layout is not known well enough. The bundle ids and process names of Helium, Yandex Browser, QQ Browser, Comet and Zen are not checked on a Mac yet.

### The terminal screens: `undust` and `undust status` (P3-09)

- **ratatui with crossterm.** Both are MIT and need nothing from the system, and crossterm reads keys the same way in a local terminal and over SSH. ratatui is used without its default extras, so it brings a few dozen small crates, all MIT or Apache-2.0. Like the other crates, they need no entry in NOTICE.
- **A screen adds no cleaning.** The lists come from the same calls as the commands: `SmartScan::preview`, `Purger::find`, `InstallerFinder::find`, `Uninstaller::leftovers` and `optimize::plan`. A move goes through `SmartScan::clean`, `Purger::run`, `InstallerFinder::run`, `Uninstaller::plan` and `run`, and `optimize::run`, which check every item again. No path is new.
- **Tiers 3 and 4 can never be checked,** even if undust-core offered one by mistake: a row is checkable only if undust-core offers it and its tier is 1 or 2. What is handed over is taken from the checked rows again at that moment.
- **Only `y` on the review screen moves anything.** `Enter` on a list only shows what would go. A move cannot be left halfway; looking can, and its result is then dropped.
- **Tier 1 is checked for you, as in the app.** Purge and installers check only tier 1 too, so their tier 2 items wait for the user. Leftovers of an app are checked when the uninstaller says they are only this app's.
- **Commands of other tools never run from the menu.** `SmartScan::clean` forbids them. They stay in `undust clean --allow-commands`.
- **Optimize gets the plain terminal** while it runs, because `sudo` asks for a password there.
- **Only for a person:** the menu opens only if both input and output are a terminal and `TERM` is not `dumb`. Otherwise `undust` prints the help to stderr with exit code 2, as before. `NO_COLOR` keeps the terminal's colours; what is selected is then shown in reverse.
- **`undust status` is `undust stats` with the battery and the busiest processes.** The JSON has the fields of `stats --json` and two more. In a pipe it prints one look. The battery comes from IOKit's power sources on macOS and from `/sys/class/power_supply` on Linux, read-only.
- **Tests draw every screen into a buffer** and compare it with a file in `core/undust-cli/src/tui/snapshots`. CI runs `undust status --once --json` on the Mac.
- **Known gaps:** no mouse, no search in long lists, and Lens and Memory show the text of their commands instead of screens of their own.

### Terminal screens that are easy to read (P3-09, second part)

After the first run on a real Mac, the owner asked for `undust status` to look like `mo status`, and for less text.

- **`undust status` has cards, as in Mole V1.42.0** (`cmd/status/view.go`, MIT, see [NOTICE](../NOTICE)): CPU, Memory, Disk, Power, Processes and Network, in two columns when the terminal is at least 78 columns wide. Bars are 16 characters of `█` and `░`, so they read without colours too. CPU and network have sparklines of the last 60 seconds. It looks again every second. Only the layout was taken; the numbers come from `SystemSampler`, the memory sampler and the battery reader, as before.
- **Not taken from Mole:** the health score, temperatures, fans, the GPU and Bluetooth. They need private interfaces or other programs, and a score mixes things that have nothing to do with each other (PLAN.md: no health scores).
- **`undust status --once` prints the same cards as text.** `--json` is unchanged.
- **`undust scan` is short by default:** one line per tier with its size and how many items and rules, the five largest items of each, and nothing of 0 bytes. The table of rules with their largest items and all notes is `--all`, every item is `--items`. `--json` is unchanged. The notes about skipped places become one line that points to `undust doctor`.
- **In the menu, a rule folds its paths.** A tier shows its rules with their size and how many items they have; `→` or `Enter` shows the paths, and `Space` on a rule checks everything in it that can be checked. A rule of tier 3 or 4 still cannot be checked, and neither can a path that has to stay.
- **`undust` alone is the way in.** The menu shows the free space and whether Full Disk Access is on, and the installer names it first.

### Fixes from the first run on a real Mac (P3-11)

- **An item of which not one file could be read is no item.** It used to be listed as "≥ 0 bytes". Now the rule says *could not look here*, the place is in the unmeasured list with the reason, and nothing of it is in a total or can be selected. This holds for every rule. An item that was read in part stays, marked "≥", as before.
- **macOS 27 locks the data of a few apps that are not sandboxed.** `sandboxd` has a list of folders that only the app itself, or a program with Full Disk Access, may read: Discord, Chrome, Brave, Edge, Firefox, Ledger Live, Exodus and Wasabi Wallet. Root is refused too, and Apple can extend the list through XProtect. This was found by Wojciech Reguła and documented by mdm.tools. So Full Disk Access is the right advice, but "Data of sandboxed apps" was the wrong reason. `undust doctor` names them in a group of their own, and a scan groups what macOS refused there instead of listing every folder.
- **Those folders are tried, not skipped.** Older versions of macOS let everyone read them, and macOS answers with "operation not permitted" without asking the user. Places that macOS refused on that Mac in `/Library/Caches` and `~/Library`, and that belong to macOS itself, joined "Siri, Home and other macOS data".
- **`undust purge` looks into the folders it finds if none is known.** Before, it only named them. The list now looks into them and says so, `--pick` asks first, and `--yes` never cleans there: only in the usual folders and those the user added with `--root`. Nothing is remembered without `--root`. Found folders pass the same two path guards as added ones. This changes "Other folders with projects are mentioned, not cleaned" from P3-06.
- **A process that macOS does not let the user inspect no longer blocks every cleanup.** Undust only looks at the processes that run under the user's id. Some of them belong to macOS, which sandboxes them, and asking what they have open fails with "operation not permitted". Before, that made the whole answer unknown, so on a real Mac every item stayed. Now such a process is left out. What any other process has open still keeps an item, and any other error still makes the answer unknown. Moving a file that a sandboxed part of macOS has open to the Trash cannot break it: the file keeps working until it is closed, and `undust undo` puts it back.
- **`undust purge --root` in a list remembers nothing.** Only `--remember`, `--pick` and `--yes` save the folder. A list says when a folder was not remembered.
- **The age of a project shows first.** A project that was used in the last 7 days now says so, instead of the less useful "cannot tell whether the project is in use". The default of 7 days was applied before too; newer projects are listed and stay.
- **The preview of `undust clean` no longer asks to choose a tier** when a tier was chosen and everything in it stays. It points to the reasons instead.
- **No rule moved to tier 1 yet.** The run measured many rules on a real Mac, but nobody moved their items to the Trash and used the app again, which a `verified` block needs. The owner decides how to promote them.

### Containers without Full Disk Access

On the owner's Mac, without Full Disk Access, `~/Library/Containers/com.docker.docker/Data` (8 GB) could be read, but Undust skipped all of `~/Library/Containers`. Not every folder in there belongs to a sandboxed app: an app that is not sandboxed, such as Docker Desktop, can make one for itself. This changes two points of P1-05; its rule stays that Undust never touches a folder that could make macOS ask.

- **Without access, `~/Library/Containers` is checked one container at a time.** Undust lists the folder, which needs no permission and shows no prompt, and reads the extended attributes of each container, never what is inside.
- **A container that carries `com.apple.macl` is skipped.** macOS puts that mark on a folder to tie it to the code of an app: then only that app, or a program with Full Disk Access, may look inside, and trying is what makes macOS ask "would like to access data from other apps". So the mark is the sign of a possible prompt, and the folder is not opened, not even to see whether something exists in it.
- **The containers of Apple's own apps (`com.apple.*`) are always skipped,** with or without the mark. They hold Notes, Mail, Messages, Photos and the like, macOS protects them by its own rules, and a prompt there would point at personal data.
- **If the mark cannot be read, the container counts as marked** and is skipped. If `~/Library/Containers` cannot be listed, all of it is skipped, as before. Being unsure never opens a folder.
- **The rest is read like any other folder.** If macOS still refuses one, it shows as *could not look here* with "needs Full Disk Access", and nothing of it is in a total or can be selected (P3-11).
- **A skipped container is reported by itself,** not as all of `~/Library/Containers`. `~/Library/Group Containers` and `~/Library/Daemon Containers` stay skipped as a whole. The path guard, the deny list and the tiers do not change, and with Full Disk Access nothing changes at all.
- **CI cannot show a prompt** (P1-05: the runners read everything). Whether reading an unmarked container shows a prompt is checked on the owner's Mac.

### Shipping v0.1.0 (P3-10)

- **Homebrew through a tap of our own, [ShivankK26/homebrew-undust](https://github.com/ShivankK26/homebrew-undust).** The owner agreed on 2026-12-28. `brew install shivankk26/undust/undust` works without a separate `brew tap`, and nobody needs Rust.
- **`brew tap shivankk26/undust` and then `brew install undust` is the install path that users see** (owner, 2026-12-30). Undust is not in homebrew-core, so the plain name works only after the tap, which is needed once; `brew upgrade undust` then gets later versions. The one-line `brew install shivankk26/undust/undust` and `install.sh` stay as other ways. The README, the release notes, [RELEASING.md](RELEASING.md) and the tap's README say the same.
- **The formula installs the binary of the release, not a build from source.** It is the file that the release workflow tested and that `install.sh` installs, with the same SHA-256. A build from source would need Rust and about 10 minutes on every Mac, and could differ from what CI tested. Homebrew does not mark what a formula downloads as quarantined, so the unsigned binary starts. Third-party taps may ship universal binaries.
- **Homebrew reads `0.1.0` from the address of every tag.** So the formula has a `version` line only for a test build, where that reading is wrong. For a plain version, `brew audit --strict` would call the line redundant. `scripts/bump-formula.sh` writes it that way.
- **The tap is changed by hand,** with `scripts/bump-formula.sh` and the owner's own `gh` login. A workflow would need a token with access to another repository, which this project does not keep. See [RELEASING.md](RELEASING.md).
- **`undust update` goes online when the user runs it, and only then.** Running the command is the consent, as `--online` is for `undust updates`. It asks `api.github.com` for the list of releases, and then downloads the archive and its `.sha256` of one release from `github.com`, which sends it on to GitHub's file servers. Each request says only "Undust", without a version, so GitHub learns that some copy of Undust asked. There is no telemetry, and nothing runs by itself.
- **Test builds only with `--pre`.** Without it, only releases that are neither marked as a prerelease on GitHub nor called `-alpha`, `-beta` or `-rc`. Versions are compared like the tags of the release workflow: `0.1.0-alpha.5` < `0.1.0-rc.1` < `0.1.0`. An older version never replaces a newer one, and drafts and releases without both files are ignored.
- **A copy of Homebrew is Homebrew's.** If the real path of the running program is in `Cellar/undust/`, `undust update` says to run `brew upgrade undust` and changes nothing. A copy built with cargo has no release version and is not replaced either.
- **The download is checked before anything changes.** The SHA-256 of the archive has to be the one in the release's `.sha256`, and the archive has to hold an ordinary file called `undust` that is a Mach-O program. Links in the archive do not count.
- **The program is replaced in one rename.** The path guard has to admit the real path of the running program. The new copy is written next to it as `.undust-update-<pid>`, readable and runnable by everyone (755), without the quarantine mark of macOS, as `install.sh` does. It has to start and print `undust <version>` before it is renamed over the old one, which macOS allows for a program that runs. If anything fails, the copy is removed and the old program stays. `disk.rs` holds the writing and the rename, `tool.rs` the one start of the new copy, which counts as a change, and `network.rs` the requests, so the bans of `clippy.toml` still hold.
- **Known gaps:** no signature to check, because the project has no Apple Developer account (the SHA-256 comes from the same release as the archive, so it protects against a broken download, not against a hacked GitHub account). The new copy runs under the old one's folder permissions: in a folder that only an administrator may change, it says so and changes nothing.

### Keep the newest version

The browser rules of "The gaps of the browsers" could only show all versions, because a rule could not keep the one in use.

- **A target can say `keep_newest: true`** (with `search: glob` or `children`). Of what it finds in one folder, the newest version is never offered, and neither is one that a link in that folder leads to, such as `Versions/Current`. `keep_linked_from` names more links, such as `~/.local/bin/tool`. What stays is listed under "Found but not offered" with the reason, and counts as known, so the search for unknown large folders does not offer it either.
- **Versions are compared strictly.** A version is numbers with dots, compared as numbers (`1.10` is newer than `1.9`), maybe with a `v` in front and `-` and a pre-release after it, which comes before the same numbers without it, as in semver. What comes after `+` does not count. Versions that are equal all stay. `updates::version::compare`, which `undust report` uses for the versions of apps, is looser on purpose and is not used here.
- **If one name in a folder is no version, all of that folder stays.** Not knowing which is the newest never makes anything cleanable.
- **What is in use still stays as before:** a running process that the rule names, or an open file, keeps an item. The newest version is kept even if nothing runs.
- **Changed rules:** `browser.edge.updater_versions` moves old downloads to the Trash, still tier 2: they are only the updater's copies in the home folder. `browser.chrome.old_versions`, `browser.edge.old_versions` and `browser.brave.old_versions` keep the newest and the one `Current` leads to, and stay only shown: they are inside a signed app, and macOS guards changes inside apps. `jetbrains.toolbox_versions` keeps the newest of each channel and stays only shown, because Toolbox keeps its own list.
- **Not changed:** `claude_code.versions`, `copilot.versions` and `cursor_agent.versions` stay only shown in `undust scan`. `undust report` already keeps the one in use and the way back for them, and it needs every version from the scan for that. The versions of languages (`node.versions` and the like) stay tier 3: a project may need any of them. No tier changed.

### Polish before v0.1.0 (from the alpha.7 test on the owner's Mac)

- **One item, one tier.** `claude_code.versions`, `copilot.versions` and `cursor_agent.versions` now use `keep_newest`, with the links in `~/.local/bin` as `keep_linked_from`. `undust scan` shows only the older versions (tier 2, still only shown), and `undust report` lists what the scan keeps as tier 4 and the rest as tier 2. This replaces the "way back" of the report and the "Not changed" above: the scan and the report said different things about the same folder. No tier and no action changed.
- **A version says whose it is.** If one tool keeps versions in several folders, such as the Claude app and the command line, each line names the place: "Claude Code 2.1.0 (Claude app, claude-code-vm)". A kept version says why ("~/.local/bin/claude leads to this version" or "the newest version in its folder") and no longer claims to be "in use" while the IN USE column says no.
- **In use is said on the line itself.** The report marks a finding that a running program uses as IN USE with who uses it. The text report no longer repeats it in tier 4 as "… in use by …"; the JSON report keeps the `activity` findings with `part_of`. A line that another line counts says "Already counted in" with that line's title, never an id, and a tier's heading says how many such lines it leaves out.
- **Totals say what they hold.** The report's main finding splits what `undust clean` and what `undust purge` could clean, and a tier's heading names the build folders from `undust purge` and what is only to review. `undust scan` says that its tiers do not hold the build folders of projects.
- **"Handled by" only if the other rule looked.** An item that another rule covers is listed under "Found but not offered" only if that rule measured the place. If it could not look there, such as a folder that macOS locks, the line is left out instead of claiming that someone handles it.
- **The scan's footer says what `undust clean` selects:** tier 1 by itself, and what `undust clean --tier 2` would select. "See 'undust scan --items'" and the footer now name the same options.
- **`undust purge --yes` asks once more above 5 GB,** when both its input and its output are a terminal and no `--root` was given. Scripts, pipes and `--json` are never asked, so `--yes` stays scriptable; with `--root` the user has named the folders. No answer is a no.
- **Memory in `undust status`:** Used (apps, wired and compressed), Cached (files macOS gives up when something needs the memory) and Free, as Activity Monitor counts them, so they never add up to more than 100%.
- **`undust doctor` says which containers are skipped:** Apple's own and those marked for their app, with how many of `~/Library/Containers` that is. Only if the folder cannot be listed does it name all of it.
- **`undust report` shows how far it is** on stderr when stderr is a terminal, as `undust malware` does. Nothing is printed into a pipe or a file.

### `undust status` next to `mo status`

The owner compared `undust status` with `mo status` on his Mac and asked for the same detail, numbers that match macOS, and "GB only".

- **Units: GB everywhere, labelled.** Disk sizes are decimal, as Finder counts them (1 GB = 1000³ bytes): a 500 GB disk shows 494.4 GB, where `mo` shows 460.4 G in binary units. Memory is in GB as Activity Monitor and Apple count it (1 GB = 1024³ bytes), so that an 18 GB Mac shows 18.0 GB and not 19.3 GB. Rates are bytes, kB/s or MB/s. Memory of a single process stays in MB below 1 GB.
- **Memory leads with what is left.** "Avail 4.3 of 18.0 GB", with its own bar, is what programs can still get: everything but Activity Monitor's "Memory Used" (app, wired and compressed). macOS keeps files in memory and gives that up as soon as something needs it, so "Free" alone (often a few hundred MB) made a healthy Mac look out of memory. Used and Avail are rounded once, so they add up to the total on screen too. Then Used, Cached, Swap and the memory pressure. `available_bytes` is new in the JSON, with `used + available = total`.
- **A health score, documented in `status::health`.** It starts at 100 and loses up to 30 points for processor use above 50%, 20 or 40 for memory pressure (warning or critical), up to 10 for swap (all of them at a quarter of the memory), up to 20 as free disk space falls below 20%, and up to 10 for battery health below 80%. The header names what costs the most, such as "Superset high CPU", or "all good". It is a hint, not a measurement, and simpler than Mole V1.42.0's.
- **New numbers, all read-only and without other programs:** load averages (`getloadavg`), fast and efficient cores (`hw.perflevel0/1`), the model (the device tree's `product-name`, or `hw.model` on Intel), the file system (`statfs`), disk reads and writes per second (the `Statistics` of each `IOBlockStorageDriver`, which `iostat` adds up too), battery health (`NominalChargeCapacity`, else `AppleRawMaxCapacity`, `FullChargeCapacity`, or `MaxCapacity` in mAh on Intel, against `DesignCapacity`, rounded as System Settings does; each key at the top level of `AppleSmartBattery` or, from macOS 27, in its `BatteryData`; values of 100 or less are percentages and never taken for mAh; "Health unknown" when none can be read), cycle count (`AppleSmartBattery`) and the adapter's watts (`IOPSCopyExternalPowerAdapterDetails`). The battery's condition is System Settings' wording: "Normal" from 80%, "Service recommended" below.
- **Processes of the same name are one row** ("Safari ×2", their processor and memory added up), ranked #1 to #5. The JSON keeps each process. Memory is the footprint that Activity Monitor and `top` show as "Memory"/"MEM", not the resident size of `ps`, which leaves out compressed memory.
- **Bars round down,** so only 100% fills one, and the empty track shows. Sparklines stop at `▇`, so a line that stays high still reads as a line.
- **Network down and up were always measured apart** (the bytes in and out of each `en` and `pdp_ip` adapter). The equal "958 bytes/s" was a quiet moment. No address is shown.
- **CI compares every number with macOS's own tools** (`scripts/compare-status.py`): `hw.memsize`, `vm_stat`, `vm.swapusage` and `memory_pressure` for memory, `df` and `diskutil` for the disk, `hw.logicalcpu`, `vm.loadavg` and `top` for the processor and processes, `netstat -ib` for the network, `iostat` for disk I/O, and `pmset` and `ioreg` for the battery. It fails on what has to match (totals, used + available, cores, disk) and prints the rest side by side.

### Readable output for scan, clean, undo and purge (from the alpha.8 test on the owner's Mac)
- **GB only** in the human output of `scan`, `clean`, `undo` and `purge`: decimal like Finder, two decimals (`0.80 GB`), `< 0.01 GB` for crumbs. `--json` keeps bytes. Other commands keep `table::size` for now.
- **`undust scan`** leads with a summary block (disk free, tier 1, tier 2, tiers 3 and 4, unknown folders, each with a bar), then one section per tier with a coloured marker and one row per rule under a readable name ("T3 Code cache"), not per path. Paths only with `--items`. The footer is 3 lines.
- **Columns fit the window and never wrap**: `style::Table` cuts the one flexible column in the middle with "…". Width from `COLUMNS`, then the terminal, else 80. Colours only in a terminal, never with `NO_COLOR`, `TERM=dumb` or in a pipe.
- **`undust clean --rule`** says nothing about the rules that were not chosen; a plain `undust clean` sums them up in one line. Item ids, run ids and where things went in the Trash only with `--items` or `--json`; the result says `undust undo last`.
- Shared helpers live in `core/undust-cli/src/style.rs`; snapshots of the output at 80 and 120 columns in `core/undust-cli/src/snapshots/`.

## Pre-launch safety hardening

Other cleaners have deleted what users could not get back. The cases Undust checked itself against, and how each is covered, are in [SAFETY-CASES.md](SAFETY-CASES.md).

### Folders of AI agents: an allowlist in the path guard

- **Below the folders of AI agents, only named caches and logs may change.** `guard/agents.rs` lists the agents' folders (`~/.claude`, `~/.claude.json*`, `~/.agents`, `~/.codex`, `~/.cursor`, `~/.gemini`, `~/.copilot`, `~/.t3`, `~/conductor`, OpenCode's and the Claude app's) and, below them, the only paths that may move or be deleted: the cache, debug, log and telemetry folders that a rule of the catalog cleans. Memory, chats, sessions, projects, skills, plugins, settings, sign-ins and databases are not on the list, so nothing can take them, whatever a rule, an uninstall or a pick says. A folder named `memory`, `memories`, `projects`, `sessions`, `skills` or `plugins` is refused even inside an allowed cache.
- **An allowlist, not another deny list.** Rules already kept agent data out (tier 3 and 4 rules, `never_touch`), but a rule can be wrong, and a deny list misses the next folder an agent adds. A new cache of an agent has to be added to the allowlist together with its rule.
- **Agent folders inside projects** (`.claude`, `.agents`, `.codex`, `.cursor`, `.gemini`) never change either. Only what is inside one of their work trees may, so `undust purge` can still take the `node_modules` of a work tree, but never the work tree itself.
- **Shown, not changed.** The scan still shows tier 3 and 4 items in these folders with their size. The allowlist is checked for what moves: by the scan for `trash` and `native_command` rules, before every move (`mover.rs`, also for picked files) and for every folder an owner command works in (`command.rs`). The catalog check refuses a `trash` or `native_command` rule whose path is not on the list, so CI fails before such a rule ships.
- **Tests with realistic folders.** `tests/fixtures/agent_layouts.txt` describes made-up home folders of Claude Code, the Claude app, Codex, Cursor, Gemini CLI and Antigravity, GitHub Copilot CLI, OpenCode, T3 Code, Conductor, `~/.agents/skills` and agent folders in a project. `tests/agent_layouts.rs` scans it with every rule of the catalog, cleans everything any tier allows, and checks that every file marked as kept is unchanged and every cache marked as cleanable is gone.

### Work trees and project builds: only when all work is saved elsewhere

- **"Saved elsewhere" means what git says, asked right before the move:** no change that is not committed (`git status --porcelain=v2`, staged or not), no new file that git does not ignore, and the commit that is checked out is on a branch of another repository (`git for-each-ref --contains HEAD refs/remotes`). Ignored files do not count: they are what build folders and caches are made of. A commit only on a local branch counts as not saved, also with a detached HEAD, unless a fetched or pushed branch holds it.
- **`undust purge`** moves a build folder only if the repository of its project is saved elsewhere, as well as the checks it had (not tracked, not new work, not used lately, not in use). Otherwise it stays with the reason, such as "the project has work that is only on this Mac: it has changes that are not committed". For a project in a repository that holds more (a home folder in git), only the project's own folder is asked about. A project that is not in git at all is unchanged: there is nothing to ask, and its build folders are made again by the next build.
- **Any item that is a git repository** (it has a `.git` of its own) moves with `undust clean` only under the same condition, whatever the rule. An item in a folder named `worktrees` that is not a repository stays, because there nothing can be checked.
- **The work trees of Codex, Cursor and T3 Code are tier 2 now** (`agents.worktrees`, `t3code.worktrees`): one item per work tree, moved to the Trash only when git clears it. Before they were only shown, because nothing checked them. Conductor's workspaces stay tier 3: their `.context` notes are never in git. The work trees that Claude Code keeps inside a project are left to `undust purge`, which takes only build folders in them.
- **Without an answer, nothing moves.** If git is missing, fails or takes too long, the item stays with "cannot tell whether all work … is saved elsewhere".
- **Git runs as before:** with a fresh environment, `--no-optional-locks` so that it writes nothing, and `core.fsmonitor=false` so that a repository's settings start no program to find changes. Settings of a repository are never copied by a clone, so only filters the user set up (such as Git LFS) can run.
- **Cost:** a project with an untracked, unignored `node_modules` or uncommitted changes keeps its builds until that is sorted out. That is intended: it is the same question a person would ask before deleting anything in a project.

### Leftovers and orphans are only listed

- **Nothing is preselected any more,** not even exact matches of the app being uninstalled. `undust uninstall <app> --yes` moves the app and only the leftovers named with `--include`; `undust uninstall --orphans --yes` needs `--include` as before; the terminal menu shows every leftover unchecked. Every match is a conclusion that Undust drew from a name, and other uninstallers have deleted the wrong folder that way (Mole #993, Pearcleaner #616).
- **"Exact" still says something.** A leftover whose name is the app's bundle id and that no other app uses is marked `recommended` (in the JSON, and "Exact: recommended" in the preview), so picking it is easy. `Selection` has no "preselected" switch any more, so no caller can bring it back by accident. `--app-only` is now what always happens and is hidden. The unshipped app still ticks recommended leftovers in its own list (the FFI's `preselected` is `recommended`) and sends the ticked paths itself; whether it should is for when the app comes back.

### The last look before a move

- **`preflight.rs` runs right before every move** (cleanups, purge, uninstall, picked files), before the move is even announced in the journal, and for every folder an owner command works in. It only reads. An item stays, with the reason, if
  - it or anything in it belongs to another user (root included);
  - macOS marks it or anything in it as immutable, restricted (SIP), not to be unlinked, or a data vault;
  - it, or a folder in it, carries `com.apple.rootless` (System Integrity Protection) or `com.apple.macl` (macOS lets only certain apps change it);
  - it is the container of one of Apple's own programs (`~/Library/Containers/com.apple.*`, `~/Library/Group Containers/group.com.apple.*`). What is inside such a container may still go when a rule names it;
  - anything in it cannot be looked at. macOS answers a look into what it protects with "Operation not permitted".
- **Everything inside, not only the item.** A folder that moves but holds one thing that can never be deleted blocks emptying the Trash for good (Pearcleaner #616). Looking at every file again costs one more `lstat` per file, after the measurement has already read them all.
- The path guard already refused the system volume, the sealed system and the places of other users by path. This adds what only the disk can tell.

### Undust's own quarantine before the Trash

- **Everything Undust moves goes first to `~/Library/Application Support/Undust/Quarantine`** (`quarantine.rs`), in one rename like before, and not straight to the Trash of macOS. Undo depended on the Trash, and the Trash is emptied by the user, by Finder's "remove after 30 days" and by other cleaners (Mole's `mo clean` empties it by default). The quarantine is in the folder of the journal, which the path guard protects, so no rule, pick or uninstall can reach it, and no other cleaner knows it.
- **Policy, shown wherever something moves:** an item waits 7 days (`KEEP_DAYS`), then goes on to the Trash; while the quarantine holds more than 20 GB (`KEEP_BYTES`), the oldest go on earlier. This happens at the start of every cleanup and undo (after interrupted moves are settled), so there is no daemon. `undust quarantine` lists what waits and until when; `undust quarantine --release --yes` sends everything on now. Each hand-on is a `released` entry in the journal, and undo follows it into the Trash.
- **Nothing is ever deleted from the quarantine.** An item leaves it only to its old place (undo) or to the Trash, and only if it is still the same item (`ItemId`); an item that changed there stays. If Undust stops between a hand-on and its entry, the next cleanup finds the item in the Trash by its `ItemId` and writes the entry then.
- **Items on another disk go straight to the Trash**, because a rename cannot cross disks and copying would be a delete in disguise. The Trash of macOS has a folder on every disk.
- **The cost: space returns later.** Moved items still take space for 7 days plus however long the Trash is kept. That is the price of a real undo, and the CLI, the terminal menu and the JSON (`space_returns: when_trash_is_emptied`) still say the space comes only once the Trash is emptied; the preview and result add the 7 days and the way to skip them. A user who needs the space now runs `undust quarantine --release --yes` and empties the Trash.
- **Also a cost:** what Undust moved is not in Finder's Trash for the first 7 days, so "Put Back" in Finder does not see it; `undust undo` does. The unshipped app still opens `~/.Trash` from its buttons; when it comes back it needs a quarantine view. An older Undust reading a newer journal counts `released` lines as damaged and skips them, so it may report such an item as gone; nothing is lost.

### A kill switch for rules, without a network

- **On one Mac, at once:** `undust rules disable <id>` puts the rule on a list in Undust's own folder (`~/Library/Application Support/Undust/rules-off.txt`, one id per line; `guard/rules_off.rs`), and `undust rules enable <id>` takes it off. The path guard reads the list when it is made, at the start of every command, and asks it in the same three places as the agent allowlist: the scan withholds everything a turned-off rule finds ("the rule … is turned off on this Mac"), every move asks again, and so does every owner command. `undust rules list` shows which rules are off. If the list exists but cannot be read, no rule moves or runs anything until it can.
- **For everyone, with the next release:** a rule with `disabled: <why>` in the catalog acts as tier 3 at most: it still shows what it finds, but never moves or runs anything. The catalog check refuses an empty reason. A wrong rule is therefore stopped by a one-line change and a release, with a fixture in `tests/` that shows the wrong match, and fixed later.
- **Why not a list from a server:** Undust promises to use the network only when asked (`undust update`, `--online`), so it never fetches a list of rules to skip. Both switches work offline and leave a trace the user can read. The cost is that a wrong rule keeps running on Macs that neither update nor hear about the problem; the release notes and `undust update` are how they hear.

### Sweep is now Undust

- **Why:** several other Mac cleaners are already called Sweep. From 0.2.0 the command is `undust`, the crates are `undust-core`, `undust-cli` and `undust-ffi`, the release asset is `undust-macos-universal.tar.gz`, the tap is `shivankk26/undust` with `Formula/undust.rb`, and this repository is ShivankK26/undust (GitHub sends the old addresses on). Older entries in this file were written with the new name.
- **Undo survives the rename.** Undust's folder is `~/Library/Application Support/Undust`. On its first run, `undust` (or the app) renames Sweep's folder to it in one step, before any command reads the journal or the list of rules turned off. Nothing in it is copied or rewritten: the items in the quarantine keep their inode and creation time, and the journal keeps the paths Sweep wrote, which Undust reads as paths in the new folder (`renamed.rs`). If both folders exist, or the old one is a link, a file or someone else's, nothing moves and every command says so. The path guard protects both folders. See [UNDO-JOURNAL.md](UNDO-JOURNAL.md#sweep-is-now-undust).
- **Old names for one release:** `SWEEP_VERSION`, `SWEEP_INSTALL_DIR` and `SWEEP_DRY_RUN` of the installer and `SWEEP_BIN` / `--sweep-bin` of the benchmark still work, with a note, until 0.3.0. Variables only for tests and builds were renamed outright. The installer points out an old `sweep` it finds in the install folder, in `~/.local/bin` or in the `PATH`, and removes nothing: a stale `~/.local/bin/sweep` came before the Homebrew copy on the owner's Mac.
- **Homebrew:** the tap maps `sweep` to `undust` in `formula_renames.json`, as [Homebrew's guide to renames](https://docs.brew.sh/Rename-A-Formula) says, so `brew update && brew upgrade` moves old installs on. Since Homebrew 6 a tap outside Homebrew needs trust, and trust does not follow a rename; `brew install shivankk26/undust/undust` trusts only that formula, so it is the first install line ([Tap trust](https://docs.brew.sh/Tap-Trust)).
- **Not renamed yet:** the unshipped app in `app/` and its helper keep their names, bundle ids and texts (Sweep.app, `io.github.shivankk26.sweep`). Only what the engine changed went along: the Swift package of the engine is `UndustFFI`, and the app's tests use the new folder. The YARA rules of Undust begin with `undust_` now.
