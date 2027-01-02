# Rules catalog: first draft (companion to PLAN.md)

> Research draft, 2026-12-24. Nothing here has been run on a Mac yet. Every rule must be verified (measured bytes, macOS version, app version) before it can ship as tier 1.
> T = tier: 1 safest · 2 check first · 3 personal/offline (review only) · 4 keep. `~` = home folder.

## Global rules
- **Measure allocated size** (`du -sk`-equivalent), never `ls` sizes.
- **Trash by default.** Owner commands (`brew`, `docker`, `simctl`…) show their dry run if they have one, and need confirmation.
- **`never_touch` and the protected list are checked before any match.**
- A folder a tool runs from is **not** a cache, even under `Caches/` (Playwright, Puppeteer, model stores). "Looks like a cache" is not evidence. (From Mole's rules.)
- Owner command runs only when the tool is detected.

## Lessons from existing rule formats
| Source | Take | Avoid |
|---|---|---|
| **BleachBit CleanerML** | Per-OS variables that expand (`$$profile$$` → Default + Profile *); running-app detection by process **or** lock file; search modes (file/glob/walk); regex include/exclude; warnings on options; typed owner actions (`sqlite.vacuum`) | Tiers are just "warning or not" |
| **Mole** | Every new target lists what it must **not** touch; dry-run and real run share one plan; Docker only on a local engine; simulators only when shut down; whitelist protects parents too | Rules live in shell code and prose, not data |
| **mac-cleanup-py** | `Path`/`Command` units with `.with_prompt()` / `.dry_run_only()`, existence guard | Wipes all of `~/Library/Caches/*`, iOS backups, Xcode Archives, `simctl erase all` |
| **Pearcleaner** (ideas only, Commons Clause) | Normalized matching on bundle ID, base bundle ID, name, Team ID, app groups; containers via `MCMMetadataIdentifier`; strict vs deep sensitivity; per-app include/exclude; orphan names ≥5 chars | Fuzzy matches must stay tier 2 + human review |
| **Tencent lemon-cleaner** | One shared filter table combined by ID; `recommend` flag; grouping by bundle ID | "Thins" language files, marked recommended |
| **CleanMyMac Safety Database** | Per-app, per-macOS-version rules; quits and relaunches Safari/Chrome/Electron/JetBrains around cleaning; updated from user reports | Closed, undocumented |

## Catalog

| Target | Path / how to measure | Safe action | T | Rebuild cost | In-use check |
|---|---|---|---|---|---|
| Per-app user caches | `~/Library/Caches/<bundle>` | Trash children of known-regenerable bundles only, never blanket `*` | 1 | Low | Process for that bundle ID |
| Excluded from Caches | `ms-playwright`, `com.apple.Safari.*`, `Metadata`, `com.apple.LaunchServices-*`, model stores | — | 4 | — | — |
| User logs / crash reports | `~/Library/Logs/*`, `~/Library/Logs/DiagnosticReports` | Trash files older than N days | 1 | None | — |
| System logs | `/Library/Logs/DiagnosticReports`, `/private/var/log/*.log` (admin) | Same | 2 | None | — |
| Unified log, `/private/var/folders`, `/System/Library/Caches` | `getconf DARWIN_USER_CACHE_DIR` | Keep, macOS manages them | 4 | — | — |
| Download history | `~/Library/Preferences/com.apple.LaunchServices.QuarantineEventsV2` | Review; the user can move it to the Trash by hand since P2-04 | 3 | Gone for good | Its `-journal` or `-wal` file |
| Shell history | `~/.zsh_history`, `~/.zsh_sessions`, the same for bash, `~/.local/share/fish/fish_history` | Same | 3 | Gone for good | The shell |
| QuickLook thumbnails | `$DARWIN_USER_CACHE_DIR/com.apple.QuickLook.thumbnailcache` | `qlmanage -r cache` by hand. Only shown, the path guard refuses the folder | 1 | Low | — |
| Font caches | ATS databases | `atsutil databases -removeUser` (a fix, not a space saver) | 2 | Reboot | — |
| Spotlight index | `/.Spotlight-V100` | Keep; `mdutil -E` only to repair | 4 | Hours | — |
| Trash | `~/.Trash`, `/Volumes/*/.Trashes/$UID` | Empty via Finder | 2 | Gone for good | — |
| Local TM snapshots | `tmutil listlocalsnapshots /` | `tmutil deletelocalsnapshots <date>` (confirm) | 2 | Loses restore points | `tmutil status` |
| Xcode DerivedData, module/Previews caches | `~/Library/Developer/Xcode/DerivedData`, `~/Library/Caches/com.apple.dt.Xcode`, `…/UserData/Previews`, `CoreSimulator/Caches` | Trash | 1 | Slower next build | `Xcode`, `xcodebuild`, `SWBBuildService` |
| iOS DeviceSupport | `~/Library/Developer/Xcode/iOS DeviceSupport/*` | Trash versions older than devices in use | 2 | Re-copied, GBs | Xcode |
| Unavailable simulators / old runtimes | `xcrun simctl list -j`, `simctl runtime list -j` | `simctl delete unavailable`; `runtime delete <id>` only if unbound | 2 | 5–8 GB re-download | Booted device |
| Simulator device data | `CoreSimulator/Devices/<UDID>` | Review only | 3 | Test data lost | `Booted` |
| Xcode Archives | `~/Library/Developer/Xcode/Archives` | Review (dSYMs for crash symbolication) | 3 | Irreplaceable | — |
| Homebrew | `brew --cache`, `brew cleanup -n` | `brew cleanup --prune=all` | 1 | Re-download | `brew` running |
| npm / pnpm / yarn / bun | `~/.npm/_cacache`, `pnpm store path`, `yarn cache dir`, `~/.bun/install/cache` | `npm cache clean --force`, `pnpm store prune`, `yarn cache clean`, `bun pm cache rm` | 1 | Re-download | node/pnpm |
| pip / uv / poetry / conda | `pip cache dir`, `uv cache dir`, `~/Library/Caches/pypoetry`, `conda info` | `pip cache purge`, `uv cache prune`, `poetry cache clear --all PyPI`, `conda clean --all` | 1 | Re-download | — |
| Toolchain versions (conda envs, pyenv/mise, rustup) | `rustup toolchain list`, `mise ls` | Owner tool uninstall | 2 | Reinstall | Used by a project? |
| cargo | `~/.cargo/registry/{cache,src}`, `~/.cargo/git` | Trash | 1 | Re-download | `cargo` |
| Go | `go env GOCACHE GOMODCACHE` | `go clean -cache` (T1), `go clean -modcache` (T2, read-only files) | 1/2 | Re-download | — |
| Gradle / Maven | `~/.gradle/caches`, `~/.gradle/wrapper/dists`, `~/.m2/repository` | `gradle --stop`, then Trash old versions | 2 | Slow, large | Gradle daemon |
| Android SDK / AVDs | `sdkmanager --list_installed`, `~/.android/avd` | `sdkmanager --uninstall`, `avdmanager delete avd` | 2/3 | Re-download / state lost | `qemu-system*` |
| CocoaPods / SPM / Carthage | `~/Library/Caches/{CocoaPods,org.swift.swiftpm,org.carthage.CarthageKit}` | `pod cache clean --all`; Trash others | 1 | Re-fetch | — |
| Docker / OrbStack / Colima / Podman | `docker system df -v` | `docker builder prune`, `docker image prune` (T2). **Never volumes by default. Never VM disk files** (T4). Logs and window cache of Docker Desktop: Trash (T1) | 1/2/4 | Rebuild images | Local engine; `docker ps` |
| JetBrains | `~/Library/Caches/JetBrains/<Product><ver>/{index,vcs-log}`, `~/Library/Logs/JetBrains`; settings and Local History of versions unused for 180 days | Trash indexes and logs; old versions review. Never `LocalHistory` or `caches` | 1/3 | Re-index | IDE processes |
| VS Code / Cursor caches | `…/{Code,Cursor}/{Cache,CachedData,CachedExtensionVSIXs,Code Cache,GPUCache,logs}` | Trash | 1 | Low | `Code Helper`, `Cursor` |
| VS Code workspaceStorage, extensions | same root | Keep / review | 3 | — | — |
| Browser caches | In `~/Library/Caches`: Chromium `Cache`, `Code Cache` per profile (Chrome, Chromium, Brave, Edge, Arc, Yandex); Firefox `cache2`, `startupCache`; the whole folder of Dia, Helium, Opera, Vivaldi, Comet, Orion, Zen, QQ Browser and Edge's and Arc's bundle id | Trash with browser closed | 1 | Low | Process, `SingletonLock` (Firefox leaves `.parentlock` behind) |
| Safari cache | `~/Library/Caches/com.apple.Safari` | Open Safari → Develop → Empty Caches | 3 | Low | `Safari` |
| Browser profile data | `History`, `Cookies`, `Login Data`, `IndexedDB`, `Local Storage` | Keep, blocked by the path guard since P1-04 | 4 | Irreplaceable | — |
| Electron chat apps (Slack, Discord, Teams, Zoom) | `{Cache,Code Cache,GPUCache,Service Worker/CacheStorage}` | Trash | 1 | Low | App process |
| Spotify | Streaming cache (T1); offline `PersistentCache` (T3) | Streaming cache only | 1/3 | — | `Spotify` |
| Hugging Face | `~/.cache/huggingface/hub`, `hf cache ls` | Review; single downloads to the Trash since P1-09, with shared files that nothing else links to | 3 | Large | Python using it |
| Ollama / LM Studio / Whisper / Draw Things | `ollama list`, `~/.lmstudio/models`, `~/.cache/whisper`, Draw Things container Models | Review; single models since P1-09: `ollama rm <m>`, LM Studio to the Trash. Fine-tuned models irreplaceable | 3 | GBs | `ollama serve`, LM Studio |
| AI agent clutter (Claude, Codex, Gemini, Cursor) | caches/logs vs transcripts vs credentials | Caches T1, transcripts T3, credentials T4 | 1/3/4 | — | Agent process |
| Adobe media cache | `~/Library/Application Support/Adobe/Common/Media Cache Files` | Trash, app closed | 1 | Re-conform | Adobe processes |
| Final Cut render/proxy | inside `*.fcpbundle` | Open FCP → "Delete Generated Library Files". Never touch bundle | 2 | Re-render | FCP |
| Logic / GarageBand libraries | `/Library/Application Support/{Logic,GarageBand}`, `/Library/Audio/Apple Loops` | App's Sound Library manager | 2 | Re-download | App |
| iOS backups | `~/Library/Application Support/MobileSync/Backup` | Review; manage in Finder | 3 | Irreplaceable | Finder sync |
| Mail Downloads | `~/Library/Containers/com.apple.mail/Data/Library/Mail Downloads` | Trash (copies of opened attachments) | 2 | None | Mail |
| Messages | `~/Library/Messages/{Attachments,chat.db}` | Attachments review (T3); `chat.db` keep (T4) | 3/4 | — | — |
| Photos derivatives | `*.photoslibrary/resources/derivatives` | Keep | 4 | — | — |
| Installers in Downloads | `~/Downloads/*.{dmg,pkg,xip,ipsw}` | Review → Trash | 2 | Re-download | Mounted? `hdiutil info` |
| App leftovers | Bundle ID / Team ID / app-group matching vs installed apps | Review, sorted by match strength | 2 | — | No installed owner |
| Language thinning | `*.app/Contents/Resources/*.lproj` | **Not offered** (breaks signatures, App Management blocks it, updates restore it) | 4 | — | — |

## Developer tools

Built in P3-04 from the places in `dev.sh` and `maven.sh` of [Mole V1.42.0](https://github.com/tw93/mole/tree/V1.42.0) (MIT, tw93, see [NOTICE](../NOTICE)). Which rule covers which of them is in [COVERAGE.md](COVERAGE.md#developer). Most tools have one rule per tier, because these are separate choices:

| What | T | Action | Examples |
|---|---|---|---|
| Stores and caches that fill again by themselves | 1 | Trash, or the tool's own command if it keeps what is in use | `bun.cache`, `uv.cache`, `xcode.cache` |
| Stores that projects or programs run from | 2 | The same | `nuget.packages`, `npm.npx`, `go.module_cache` |
| What can be downloaded again, but takes long or needs a certain version | 2 | Trash by age (`xcode.device_support`), or only shown | `android.sdk`, `simulator.runtimes` |
| Old versions of a program next to the one in use | 2 | `keep_newest` keeps the newest and the one a link leads to. Trash where only the program itself uses them, otherwise only shown | `browser.edge.updater_versions`, `jetbrains.toolbox_versions` |
| Versions of languages, and environments | 3 | Review only | `rustup.toolchains`, `node.versions`, `conda.environments` |
| What may be the only copy | 3 | Review only | `maven.repository`, `android.emulators`, `agents.worktrees` |

**AI agents** keep caches, chats and passwords in the same folder, so no rule takes a whole one:

| What | T | Rules |
|---|---|---|
| Logs and web caches | 1 | One for each agent, such as `claude_code.cache` and `codex.logs` |
| Chats, restore points, pasted images, work trees | 3 | One for each agent, such as `claude_code.chats`, and `agents.worktrees` |
| Sign-ins and settings | 4 | `agents.credentials` |
| Databases, with their `-wal` and `-shm` files | 4 | `agents.databases` |
| Plugins, skills, and copies of Node and Python they run | 4 | `agents.plugins` |

Traps next to caches. Each has a line in a fixture that must not match:

- `~/Library/Caches/deno/location_data` has the databases of Deno programs.
- `~/.cache/pre-commit/patch*` are changes that were not committed.
- `~/Library/Caches/pypoetry/virtualenvs` are the environments of projects.
- `~/Library/Caches/Google/AndroidStudio*/LocalHistory` is the history of the user's changes.
- `~/.ivy2/local` and `~/.m2/repository` have packages that the user published on this Mac.
- `~/Library/Caches/Coursier/{arc,jvm}` are installed programs.
- `~/.ccache/ccache.conf`, `~/.bundle/config`, `~/.expo/state.json`: settings and sign-ins.

## The user and the system

Built in P3-05 from the places in `user.sh` and `system.sh` of [Mole V1.42.0](https://github.com/tw93/mole/tree/V1.42.0) (MIT, tw93, see [NOTICE](../NOTICE)). [COVERAGE.md](COVERAGE.md#user) has every single one.

| What | T | Why not lower | Rules |
|---|---|---|---|
| Logs and crash reports of the user, 30 days old | 1 | | `user.old_logs`, `user.old_container_logs`, `user.crash_reports`, `web_apps.crash_dumps`, `transporter.logs` |
| Icons, thumbnails, compiled graphics programs | 1 | | `macos.icon_cache`, `quicklook.thumbnails`, `web_apps.gpu_caches` |
| Caches of macOS services, Siri, Maps, Photos | 2 | macOS uses them all the time, and some take long to build again | `macos.service_caches`, `siri.caches`, `apple_maps.cache`, `photos.analysis_cache`, `apple_intelligence.caches` and others |
| Unfinished downloads, copies of attachments, windows of apps, temporary items | 2 | In rare cases somebody still wants them | `downloads.unfinished`, `apple_mail.old_downloads`, `user.saved_app_state`, `user.temporary_items` |
| Firmware for iPhones, videos of the wallpaper | 2 | Another download is large | `ios.firmware`, `wallpaper.videos` |
| Logs, caches, videos and installers of the system | 2 | They need an administrator, so Undust only shows them | `system.*`, `adobe.system_logs`, `macos.installer_apps`, `macos.install_leftovers` |
| The Trash, backups of iPhones, recent items | 3 | Only the user can decide | `user.trash`, `ios.device_backups`, `privacy.recent_items` |
| Sign-in caches, `/private/tmp` | 3 | Nobody can tell what still needs them | `macos.account_caches`, `system.old_temp_files` |
| Font caches | 3 | macOS may forget which fonts were turned off | `macos.font_caches` |
| Downloaded updates | 4 | One may be waiting for a restart | `macos.downloaded_updates` |

Messages, Mail, and what macOS keeps in `/private/var` have no rules, because the path guard refuses them. `undust kept` shows their sizes.

Traps next to them. Each has a line in a fixture that must not match:

- `~/Library/Logs/**/*.sqlite`: some apps keep data next to their logs.
- `~/Library/Containers/*/Data/Documents/*.log` belongs to the user, whatever it is called.
- `~/Library/Application Support/com.apple.wallpaper/Store` has the user's choice of wallpaper.
- `/private/tmp/.s.PGSQL.5432.lock` is in use as long as the database runs.

## Rule schema (YAML)
```yaml
id: string                # dotted: xcode.derived_data
app: {name, bundle_ids: [], team_id?}
category: browsers|developer|ai_models|system
tier: 1|2|3|4             # 3-4 never auto-selected; 4 shown as protected
targets:
  - path: "~/Library/..."  # ~, $ENV, ${cmd:go env GOCACHE}
    search: children|glob|walk|file
    min_depth: int
    max_depth: int
    include: [regex]
    exclude: [regex|path]  # can reference shared filter table
    min_age_days: int
never_touch: [paths]      # checked first
size: {method: du_allocated|command, command?, parse?}
tool: {name, version_command, versions: ">=4, <8", locations: [], checks: []}  # native_command only
in_use: {processes: [], lock_files: [], command?: "..."}
action:
  type: trash|native_command|review_only|open_ui
  command?: [argv]          # only commands listed in core/undust-core/src/tool.rs
  dry_run_command?: [argv]
  dry_run_paths?: regex
  undoable: false           # native_command only
  requires_confirmation: bool
  requires_admin: bool
  quit_and_relaunch?: bool  # CleanMyMac-style, with consent
rebuild: {cost: none|low|medium|high|irreplaceable, notes}
explanation: string
warning?: string
references: [url]
verified: {macos: ">=14", app_version, measured_bytes, date}
disabled?: string  # why the rule is turned off in this release; it then only shows
```

### Example 1: Xcode DerivedData (tier 1)
```yaml
id: xcode.derived_data
app: {name: Xcode, bundle_ids: [com.apple.dt.Xcode]}
category: developer
tier: 1
targets: [{path: "~/Library/Developer/Xcode/DerivedData", search: children}]
never_touch: ["~/Library/Developer/Xcode/Archives"]
size: {method: du_allocated}
in_use: {processes: [Xcode, xcodebuild, SWBBuildService]}
action: {type: trash, requires_confirmation: false}
rebuild: {cost: low, notes: "Indexes and build products are rebuilt on the next build"}
explanation: "Intermediate build output and indexes. Safe to delete while Xcode is idle."
```

### Example 2: Unavailable simulators (tier 2, owner command)
```yaml
id: xcode.unavailable_simulators
app: {name: Simulator, bundle_ids: [com.apple.iphonesimulator]}
category: developer
tier: 2
size:
  method: command
  command: [xcrun, simctl, list, -j, devices]
  parse: simctl_unavailable
in_use: {processes: [Simulator, Xcode, xcodebuild]}
tool:
  name: xcrun
  version_command: [xcrun, --version]
  versions: ">=60"
  checks:
    - command: [xcrun, --find, simctl]
      pattern: '^/.+/simctl$'
      otherwise: "the selected developer tools do not include simulators"
action:
  type: native_command
  command: [xcrun, simctl, delete, unavailable]
  dry_run_command: [xcrun, simctl, list, devices, unavailable]
  undoable: false
rebuild: {cost: medium, notes: "Create the simulators again in Xcode. Apps and data in them are lost"}
explanation: "Simulators for iOS and other versions that are no longer installed. They cannot start."
warning: "They would work again, with their apps and data, if you installed that version again."
references:
  - https://developer.apple.com/documentation/xcode/downloading-and-installing-additional-xcode-components
```

### Example 3: Hugging Face cache (tier 3, review only)
```yaml
id: huggingface.hub
app: {name: Hugging Face}
category: ai_models
tier: 3
targets:
  - {path: "~/.cache/huggingface/hub/{models,datasets,spaces}--*", search: glob}
in_use: {processes: [Python, python, python3]}
action: {type: review_only}
rebuild: {cost: high, notes: "Downloaded again when a program needs them, often several GB each"}
explanation: "Models and datasets that Python tools such as Transformers have downloaded from Hugging Face. See them with 'hf cache ls' and remove one with 'hf cache rm <name>'."
warning: "Some models need an account or your consent, and authors can take them offline."
references:
  - https://huggingface.co/docs/huggingface_hub/guides/manage-cache
```

## How paths expand

Built in P3-01, in [`scan/expand.rs`](../core/undust-core/src/scan/expand.rs). `undust scan`, `undust clean` and `undust dev` use the same code. [`rules/README.md`](../rules/README.md) lists the fields of a rule.

| You write | It matches |
|---|---|
| `~/…` | The home folder of the user, or `--root`. Always literal, even if its name has wildcards. `$ENV`, `${cmd:…}` and `..` are refused |
| `*`, `?`, `[0-9]` | Within **one** folder name, hidden ones too, and ignoring case. A wildcard may be in any part of the path, and in several |
| `**` | Refused. Use `search: walk`, which finds files at any depth |
| `{a,b/c}` | One path for each. May contain `/` and wildcards, but no other braces |

| For | Write |
|---|---|
| Containers | `~/Library/Containers/com.example.app/Data/Library/Caches`. For every app: `~/Library/Containers/*/Data/Library/Caches` with `search: glob` and `include: ['^Caches$']` |
| Group containers | `~/Library/Group Containers/*.com.example.app/Library/Caches`. The part before the first dot is a Team ID or `group` |
| Folders with a version | `~/Library/Caches/JetBrains/*2024*`, or stricter: `*20[0-9][0-9].[0-9]` |
| Browser profiles | `…/{Default,Profile *,Guest Profile}/{Cache,Code Cache}` for Chromium, `…/Profiles/*/cache2` for Firefox |
| Everything directly in a folder | `search: children`, with `include` if other apps use the folder too |

A `*` alone right in a folder that many apps share, such as `~/Library/Containers/*`, is refused unless the target has an `include`, or the rule is of tier 4. That is on purpose: such a rule is about every app there is, so say what exactly it wants. For `glob` and `file`, `include` is about the name of the item, which is the last part of the path.

What you can rely on:

- **Only what exists is reported.** A path is followed one folder at a time, and the first missing part ends it. A rule for an app that is not installed costs one or two `lstat` calls, and nothing is listed or walked for it. So do not hold back with paths.
- **Rules share the work.** The beginning of a path is looked at once per scan, and a folder is listed once, however many rules name it. Rules are expanded and items measured on several threads.
- **Links are not followed.** A link in the middle of a path, or as the item itself, becomes "unmeasured: symbolic link". Only tier 4 rules keep a link itself. A folder on another disk, or one that is only in iCloud, is not entered either.
- **Without Full Disk Access** `~/Library/Containers`, `~/Library/Group Containers` and the other places in [`access.rs`](../core/undust-core/src/access.rs) are skipped as a whole, and the report says so.
- **The path guard comes after the expansion** and checks every single match. A wildcard that reaches a protected folder shows up under "Found but not offered".
- **Overlaps:** the higher tier wins. Between rules of the same tier the outer path wins, and then the first id.

Each item has: `path`, `owner` (app and bundle id), the three sizes, `files`, `changed_unix_ms`, `last_used_unix_ms`, `in_use` and `complete`. The tier is on the finding around it.

- **`owner.bundle_id`** is the id in the rule's `app.bundle_ids` that is in the path, or else the one that a container or cache folder is named after, or else the only one in the rule. A rule for several apps should list all their ids.
- **`last_used_unix_ms`** is the latest time a file in it was written *or read*. macOS does not note every read, and backups read too, so it is a hint. `min_age_days` goes by changes only.
- **`in_use`** is "yes" if a process or lock file of the rule says so, or if any program of the user has something in the item open. A cleanup asks again right before it moves anything.

### To find out why a rule matches nothing

```sh
undust scan --all                         # also lists rules that found nothing, with the reason and their paths
undust scan --rule <id> --all --json      # everything about one rule
undust scan --all --json | ../scripts/check-scan.py   # compares the report with the disk
```

The reason is *nothing there*, *too recent* (`min_age_days`), *found but not offered* (guard, `never_touch` or another rule), *could not look here* (access, link, or only the owner tool knows; also when not one file of an item could be read) or *tool not installed*.

### Folders that no rule knows

`undust scan` also measures every folder directly in `~/Library/{Caches,Application Support,Containers,Group Containers,Logs}`, `~/.cache` and `~/.local/share`, and the hidden folders in `~`. Those of 200 MB or more are listed as "Check first, unknown". `--unknown-min 50MB` changes the limit. **This is the list of rules to write next.**

- What a rule matches is not in the size, whatever its tier and also if it is too recent or withheld. So `~/.cargo` is listed only if something besides the registry is large. What the path guard protects, such as browser profiles, is left out too.
- To take a folder off the list without offering it, write a tier 3 or 4 rule that explains it.
- Nothing cleans these folders, with any option. They are in no total and in no preview.

## Open checks
- Confirm Cargo 1.88 automatic cache cleanup (not found in changelog).
- Rows not backed by a cited source rely on Apple/tool-owner docs; verify each before shipping.

## Sources
BleachBit cleaners + XSD (github.com/bleachbit/bleachbit) · Mole `.claude/rules/clean.md`, `clean-dev.md`, `slim.md` (github.com/tw93/Mole) · mac-cleanup-py `default_modules.py` · Pearcleaner `AppPathsFetch.swift`, `Conditions.swift`, `ReversePathsFetch.swift` · Tencent lemon-cleaner `garbage1_en.xml` · Hugging Face cache guide · MacPaw Safety Database KB.
