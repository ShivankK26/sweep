# Open-source Mac cleaner & system utility: master plan

> Status: **draft v1.0, 2026-12-24.** Built from the `mac-cleanup.md` safety rules and all 8 research tracks. Star counts and licenses checked on GitHub on 2026-12-24.
> Companion file: [`RULES-CATALOG.md`](RULES-CATALOG.md) (cleanup targets, tiers, rule schema).

### What the market looks like right now (from research)
- **CleanMyMac 5.7** (MacPaw) is the feature benchmark: Smart Care, Cleanup incl. **AI Clutter** (Claude/Codex/Cursor caches, Ollama/LM Studio models), Moonlock malware engine, Space Lens, Cloud Cleanup, Gmail cleanup, Chrome tab care, on-device AI "what is this?" explanations, menu bar monitor, and a proprietary CLI (July 2026). Costs $40–72/yr or $120–196 one-time. **Gaps:** no undo or quarantine, no scheduled Smart Care, collects installed-app lists, "Mac health critical" nags, Macworld found Moonlock missing real adware.
- **Mole** (tw93/Mole, GPL-3.0, ~79k stars, ~120 contributors) is the open-source leader we'll be measured against. Free CLI, **paid GUI (~$19)**, dry run, whitelist, agent skill. It **deletes permanently by default** and its `slim` command rewrites app bundles. **A fully free, open-source GUI is our opening.**
- **Pearcleaner** is *source-available* (Apache-2.0 + Commons Clause), **not** truly open source, and **on hold since late 2025**. We can learn from it, not copy it.
- **MacUpdater shut down** (end of life Jan 1, 2026) and **AppCleaner is unmaintained** since 2023. Both are open gaps: updater + uninstaller.
- **New 2025–26 category:** cleaners aware of AI coding agents (Mint: Claude Code/Codex/Cursor worktrees, simulator copies, conversation images). Nobody owns it yet.
- Users hate subscriptions, scareware (MacKeeper's $2M settlement; FTC's $26M Restoro/Reimage case) and data-loss stories.

### The three apps you linked
| App | What it really is | License | Lesson for us |
|---|---|---|---|
| **Underhood** | Paid ($9.99→$19.99), closed-source **system monitor** (Activity Monitor replacement), not a cleaner. Brand new (v0.1–0.7) | Proprietary | Steal the *ideas*: per-app grouping of helper processes, 30-day history, dev-server/port panel, plain-language explanations, alert on memory growth |
| **PureMac** | Swift/SwiftUI cleaner, ~8.8k stars, very active, CLI + 15 languages | MIT, **but** its `Logic/Scanning/*` files look like an unattributed port of Pearcleaner (Commons Clause) | Reuse only clearly original parts (dev-tool cache table, orphan allow/block pattern) with notice. Learn from its bugs: default cleanup broke Cursor/Figma/Ableton (bundle thinning), damaged iCloud metadata, showed `/` as a target, permanent deletes, no undo, osascript for admin, FDA detection bugs |
| **rea.tools** | **Not a cleaner.** "Reverse Engineer Anything": MCP server + CLI that lets AI agents inspect binaries, Electron apps, APKs | MIT (REA-authored files only) | Optional: port its macOS `.pkg`/XAR and Mach-O parsers to show "what an installer will place / what an app contains", and Electron/Flutter detection. Not needed for the MVP |

> Working name: **"Undust"** (placeholder). Shortlist from research, no major Mac app found with these names (trademarks, domains and GitHub orgs **not yet checked**): **Pumice**, **Spruce**, **Burnish**, **Scour**, **Clearwing**, **Tidemark**, **Petal**, **Halcyon**.

---

## 1. Vision in one line

The most trustworthy Mac cleaner ever made: **free, open-source, no telemetry, no scareware**. Every byte it suggests removing comes with a reason, a safety tier and a rebuild cost.

**Goal:** a superset of CleanMyMac + DaisyDisk + AppCleaner/Pearcleaner + iStat Menus/Stats + KnockKnock + Underhood/PureMac, with one shared engine behind a native app, a CLI and a menu bar extra.

### Principles (non-negotiable)
1. **Safety beats size.** We never trade risk for a bigger "GB freed" number.
2. **Scan is read-only.** The scan never changes anything. Changes happen only after the user reviews and confirms.
3. **Reversible by default.** Items go to Trash or our own quarantine with undo. Permanent delete is a separate, explicit step.
4. **Explain everything.** Every item shows what it is, who owns it, its size, its tier and what happens if you remove it.
5. **Honest numbers.** We use allocated size and never double-count (APFS clones, hard links, sparse files, snapshots). We label estimates as estimates.
6. **No snake oil.** No "free up RAM", no fake speed boosts, no scary malware pop-ups.
7. **Private.** No telemetry and no account. Network use is opt-in only (update checks, rule updates).

---

## 2. Safety model (from `mac-cleanup.md`, becomes the engine's core contract)

| Tier | Name | Examples | Default UI behaviour |
|---|---|---|---|
| 1 | **Safest** | Verified rebuildable caches, inactive | Pre-selected, shows rebuild cost |
| 2 | **Check first** | Updater downloads, old runtimes, optional AI models, suspected app leftovers | Unselected; shows the required check |
| 3 | **Personal / offline data** | Website databases, browser profiles, simulator device data, archives, recordings | Review only, never bulk-selected |
| 4 | **Keep** | Live databases, credentials, system-managed files, unknown owner | Shown greyed out with the reason |

**Engine rules:**
- **In-use checks** before any action: running processes, open files, live SQLite WAL/SHM files, active updaters.
- **Leftover detection** needs more than "missing from /Applications": compare bundle IDs, Team IDs, apps in every location, Spotlight, CLI tools and running processes.
- **Unknown space is "unmeasured"**, never "empty". Permission errors are shown, not hidden.
- **"System Data"** is explained, not deleted. Snapshots are shown separately: Time Machine vs OS update.
- **Native tools first** for package managers and Docker (`brew cleanup`, `xcrun simctl delete unavailable`, `docker builder prune`). Always previewed and user-confirmed.
- **Cloud folders** (iCloud, Dropbox) warn that deleting there also deletes on other devices.

---

## 3. Feature map (the superset)

| Module | What it does | Inspired by | Phase |
|---|---|---|---|
| **Smart Scan** | One-click overview across all modules, results as summary tiles with Review/Remove, ranked by tier. Schedulable (notifies, never auto-deletes unless the user opts in for tier 1) | CleanMyMac Smart Care | 1 |
| **Space Lens** | Sunburst hero view (rings sorted by size), treemap toggle (more honest for big files), sortable list, drag-to-collector, Quick Look, "reveal in Finder", APFS-aware size vs reclaimable, "System Data" + snapshot + purgeable breakdown, cloud drives | DaisyDisk, GrandPerspective, CleanMyMac | 1 |
| **"What is this?"** | Plain-language explanation for any file or folder: from the rule DB first, then optional **on-device** Apple Foundation Models on macOS 26+. Nothing leaves the Mac | CleanMyMac Smart Insights | 2 |
| **System Junk** | User/system caches, logs, broken prefs, QuickLook cache, old installers (.dmg/.pkg) | CleanMyMac, Mole | 1 |
| **Developer Cleanup** | Xcode DerivedData/Archives/DeviceSupport/simulators, Homebrew, npm/pnpm/yarn/bun, pip/uv/conda, cargo/rustup, Go, Gradle/Android, CocoaPods/SPM, Docker/OrbStack, JetBrains/VS Code/Cursor, `node_modules` finder | Mole, DevCleaner | 1 |
| **AI model stores** | Hugging Face, Ollama, LM Studio, Whisper, Draw Things: list models, last used, size | *new, nobody does this well* | 1 |
| **AI-agent junk** | Claude Code/Codex/Cursor/T3 worktrees, stale agent builds, simulator copies, transcripts vs credentials (kept separate) | Mint, *mostly new* | 1 |
| **Browser breakdown** | Per-profile, per-site, per-extension storage. Caches vs offline data vs personal data | `mac-cleanup.md` skill | 2 |
| **Uninstaller** | Full removal: app + leftovers + launch agents + helpers + receipts + login items + system extensions. Drag-and-drop. Orphan finder for already-deleted apps. **Watch mode:** catches an app dragged to Trash and offers its leftovers. App reset. Finder right-click "Uninstall" | AppCleaner SmartDelete, Pearcleaner Sentinel, Nektony | 1 |
| **Updater** | Finds updates via Sparkle feeds, Homebrew cask API and Mac App Store lookups. Fills the gap MacUpdater left | Latest, MacUpdater (dead) | 2 |
| **Large & Old files** | Filters by size, age, type and last-opened date; Downloads grouped by source (browser, Slack…) | CleanMyMac | 1 |
| **Cloud cleanup** | Finds large iCloud/Dropbox/Google Drive/OneDrive files and redundant local copies; offers "remove download" (evict) instead of delete | CleanMyMac Cloud Cleanup | 3 |
| **Duplicates & similar** | Exact duplicates (size, then partial hash, then full hash), similar photos (perceptual hash), APFS-clone aware | Gemini 2, czkawka | 2 |
| **Startup & Background items** | Every login item, launch agent/daemon, BTM entry, helper and system extension, with signer, Team ID, notarization and owning app. Orphans flagged. Disable = unload + quarantine, never delete. Annotated launchd plist viewer | Lingon, LaunchControl, KnockKnock | 2 |
| **Security audit** | KnockKnock's ~20 persistence categories (launch items, BTM, cron/periodic, auth plugins, DYLD inserts, shell rc files, extensions, kexts/sysexts, Quick Look/Spotlight plugins…). Adware/hijacker evidence: config profiles, managed browser prefs, proxy/DNS, `/etc/hosts`, extensions, native-messaging hosts. XProtect version + coverage. Optional YARA (core rules only). Optional VirusTotal **hash-only** lookups, off by default. Calm levels: info / unusual / known-bad. "Audit", never "antivirus" | KnockKnock, ACU notarization audit | 3 |
| **Privacy** | App permission review (camera, mic, screen, accessibility, input monitoring, FDA), revoke via `tccutil` or deep link. Download history (quarantine events DB), Quick Look thumbnail cache, old Wi-Fi networks, shell history. Browser cookies/history only when the browser is closed. Cosmetic items labelled "tidying", not "protection" | CleanMyMac, ACU | 2 |
| **Connections by app** | Read-only live view of which apps talk to the network (`nettop`/`lsof`). No firewall: LuLu already does that well | iStat, ACU | 3 |
| **Monitor (menu bar)** | CPU, GPU, memory pressure, disk, network, temps/fans, battery health/cycles, Bluetooth device batteries, SMART health. **Per-app totals** that fold helpers and spawned CLIs into the parent app. 30-day local history with spike inspection. Alert rules (low disk, sustained CPU, "memory grew 1 GB in an hour") | Stats, iStat Menus, Underhood | 2 |
| **Dev servers panel** | Local Node/Python/Go/Bun/Rust… servers grouped by project folder, ports, idle state, "stop idle" (with confirm) | Underhood | 2 |
| **Disk growth over time** | Snapshots of scan results so you can see *what grew* since last week | Mint, *mostly new* | 2 |
| **Maintenance** | Honest tasks only: reindex Spotlight, rebuild Launch Services, flush DNS, verify disk (read-only), thin local snapshots with consent | OnyX | 2 |
| **Mail & Messages attachments** | List large attachments, open in their apps, never break the Mail database | CleanMyMac | 3 |
| **Automation** | Schedules, rules ("empty Downloads installers older than 30 days"), low-disk triggers | Hazel-lite | 3 |
| **CLI (`undust`)** | Same engine: `undust scan`, `undust clean --tier 1 --dry-run`, `undust uninstall <app>`, JSON output | Mole | 1 |
| **Integrations** | Shortcuts/App Intents, Raycast extension, Homebrew cask | — | 3 |
| **History & Undo** | Log of every action, restore from quarantine, "space reclaimed over time", exportable cleanup receipt | *new*, CleanMyMac has no undo | 1 |
| **Ignore lists** | Per-module and global; protecting a folder also protects everything above it | CleanMyMac, Mole | 1 |

### Anti-features (we will NOT build)
- **RAM "cleaner" / memory purge**: it just empties the file cache macOS refills. We show memory pressure instead.
- **"Speed up your Mac" / health scores**: the exact pattern behind the MacKeeper and Restoro cases.
- **Routine wiping of all caches, logs or Spotlight**: the system rebuilds them and the Mac gets slower meanwhile.
- **"Repair permissions" and legacy maintenance scripts**: obsolete since SIP.
- **TRIM toggle**: Apple SSDs already TRIM; forcing it on others is risky.
- **Stripping app localizations/architectures** (Mole `slim`, Pearcleaner): breaks code signatures. At most an expert-only, reversible option later.
- **Own antivirus engine or VPN**: XProtect covers the baseline; we audit instead.
- **Auto-quitting "idle" apps**: risks unsaved work.
- **Permanent delete by default** (Mole does this): we use Trash or quarantine + undo journal.
- **Fake malware alerts / fear marketing.**

---

## 4. Architecture

```mermaid
flowchart TD
    UI[SwiftUI app<br/>main window] --> FFI
    MB[Menu bar extra<br/>monitor + alerts] --> Mon[UndustMonitor<br/>Swift, public APIs first]
    FFI[UniFFI bindings] --> Core
    CLI[undust CLI<br/>single binary] --> Core
    RC[Raycast / Shortcuts / AI agents] --> CLI
    Core[undust-core Rust<br/>parallel scanner · sizer · rules engine · safety checks · undo journal]
    Core --> Rules[(Rules catalog<br/>YAML, versioned, signed)]
    UI -->|XPC, code-sign pinned both ways| Helper[Privileged helper Swift<br/>SMAppService daemon<br/>5 narrow jobs only]
    UI --> Native[Native tools<br/>brew · simctl · docker · tmutil · pkgutil]
```

### Key decisions (recommended)
| Decision | Choice | Why |
|---|---|---|
| **UI** | Swift 6 + SwiftUI (AppKit where needed), **macOS 14+** | Native look, Liquid Glass on 26/27, big Mac contributor pool |
| **Engine** | **Rust core** (`undust-core`) exposed to Swift via UniFFI, also shipped as the `undust` CLI | Proven fast walkers in Rust (dua, pdu); one engine for app + CLI + AI agents; testable on Linux CI. *Swift-only is a fine fallback if you'd rather keep one language* |
| **Scanner** | Parallel `getattrlistbulk` walk (rayon), allocated size + `ATTR_CMNEXT_PRIVATESIZE` ("actually freed"), (dev, inode) dedupe, no symlink follow, no device crossing, firmlinks resolved once, loop guard for the macOS 15 repeat bug, incremental cache via FSEvents IDs | Correct APFS numbers; we show **size** and **reclaimable** separately |
| **Distribution** | Developer ID + Hardened Runtime + notarization, Homebrew cask, Sparkle 2. **Not** the Mac App Store | Sandbox can't clean or uninstall. Homebrew dropped non-notarized casks in Sep 2026, so notarization is mandatory. $99/yr Apple Developer account |
| **Root tasks** | `SMAppService` daemon, XPC with code-signing requirement pinned to our Team ID on both ends. Only: quarantine validated paths, `pkgutil --forget`, `launchctl bootout`, `tmutil thin`, `sfltool dumpbtm`. Paths re-checked in the helper (`openat`/`O_NOFOLLOW`) | Never "run this command". PureMac uses `osascript … with administrator privileges`; we won't |
| **Permissions** | Permission coordinator probes FDA (by trying to read TCC.db), App Management and helper status. **Per-folder "partial" mode is a normal state**, not an error (macOS 27.3 made FDA harder to grant). Never touch other apps' Containers/Group Containers before consent, so no prompt storms | Honest "unmeasured" reporting, matches the skill |
| **Rules** | Declarative YAML catalog (`rules/`), community PRs, CI fixture tests, shipped signed | The rule DB is the moat; contributors add apps without writing code |
| **Deletion** | Finder "delete" via Apple Events (keeps **Put Back**), fallback `trashItem`, plus our own JSON undo journal. Root items go to a quarantine folder with N-day retention. Hard deny list: SIP/restricted flags, `/System`, `/usr` (not `/usr/local`), `/Library/Apple`, `/var/db`, `/var/protected`, iCloud/File Provider roots, user documents | Reversible; avoids PureMac's iCloud-metadata and "/ as a target" bugs |
| **Monitoring** | Public APIs first (host_statistics64, IOKit, IOPowerSources); private SMC/HID/IOReport behind feature flags (macOS 27 broke some of them) | Stays working across OS updates |
| **License** | **Apache-2.0** app + **CC0/MIT** rules repo | Can vendor Stats, czkawka, dua, Sparkle, Mole ≤1.42 etc.; patent grant; rules become a shared standard. See §6 |
| **Telemetry** | None. Crash reports only if the user opts in and sends them manually | Trust |

### Rules
Full schema, ~45 target groups and 3 worked examples are in [`RULES-CATALOG.md`](RULES-CATALOG.md). Highlights:
- Each rule has `tier`, `targets`, **`never_touch`** (checked first), `in_use` (processes + lock files), `action` (`trash` / `native_command` with a matching `dry_run_command` / `review_only` / `open_ui`), `rebuild.cost` and `verified.measured_bytes`.
- **A rule can't ship as tier 1 without measured bytes and a CI fixture test.**
- Ideas borrowed from BleachBit (lock-file detection, variables), Mole ("must not touch" lists, one plan for dry run and real run), lemon-cleaner (shared filter table) and CleanMyMac's Safety Database (quit and relaunch apps around cleaning, per-macOS-version rules).

### Repo layout
```
undust/
├─ core/           Rust workspace: undust-core (scanner, sizer, rules, safety, journal) + undust CLI
├─ ffi/            UniFFI bindings → Swift package
├─ App/            SwiftUI app (main window, onboarding, permission coordinator)
├─ MenuBar/        menu bar extra (monitor, alerts)
├─ Helper/         privileged helper (SMAppService daemon, Swift)
├─ Packages/
│  ├─ UndustMonitor/  CPU/GPU/mem/sensors/battery/dev-servers
│  └─ UndustSecurity/ persistence audit, signatures, YARA-X
├─ rules/          YAML catalog + JSON schema + tests
├─ docs/           safety model, contributor guide
└─ .github/        CI: build, notarize, rule validation, release
```

### UX principles
1. **Native first.** Standard SwiftUI controls so Liquid Glass applies itself; glass only on key controls, never glass on glass.
2. **Find, then review, then act.** Scan results are tiles with a safety label (Safe / Check / Personal / Keep), then a review list, then a confirm sheet showing the undo plan.
3. **Calm, factual language.** No red alarms, no health scores, no threat counters mixing junk with malware.
4. **Permission onboarding that explains why.** Works in partial mode; clearly shows what's unmeasured.
5. **Dense where pros want it.** Precise graphs in the monitor (iStat users revolted when theirs were removed).
6. **Energy budget.** Sensor and Bluetooth polling adaptive and optional (Stats can use up to 50% of its energy on these).
7. **Keyboard-first.** Cmd-1…9 for modules, full search, everything reachable from the CLI too.

---

## 5. Roadmap

```chart
type: gantt
title: Build phases (estimate, assuming steady part-time work with T3 agents)
task,start,end,group
Phase 0 Foundations,2027-01-04,2027-01-24,Core
Phase 1 MVP cleaner,2027-01-25,2027-03-21,Core
Phase 2 Power features,2027-03-22,2027-05-30,Features
Phase 3 Security & automation,2027-05-31,2027-07-25,Features
Public 1.0 launch,2027-07-26,2027-08-08,Launch
```

1. **Phase 0, Foundations (about 3 weeks)**
   Repo, license, CI with signing + notarization, `undust-core` Rust scanner with allocated/reclaimable sizes + UniFFI bridge, rule schema + validator + fixture tests, CLI skeleton (`undust scan --json --dry-run`), safety deny list + undo journal.
2. **Phase 1, MVP cleaner (about 8 weeks)**
   Smart Scan, Space Lens, System Junk, Developer Cleanup, AI model stores, Uninstaller + orphan finder, Large & Old files, Trash/quarantine + undo history, onboarding for permissions. First ~100 rules.
3. **Phase 2, Power features (about 10 weeks)**
   Browser breakdown, Duplicates & similar photos, Startup/Background items, Privacy, Updater, Monitor menu bar, Maintenance, privileged helper.
4. **Phase 3, Security & automation (about 8 weeks)**
   Security audit (persistence, signatures, YARA/XProtect), Mail/Messages attachments, scheduling and rules, Shortcuts + Raycast.
5. **Launch**
   Homebrew cask, website, Show HN / r/macapps, GitHub Sponsors, rule-contribution guide, localization.

### What makes it take off (lessons from Mole, Stats, Ice, Pearcleaner)
- **One free tool that replaces several paid ones**, with a dry run people can trust.
- **Rules as data files** so anyone can PR a new app with a test (how Mole reached ~120 contributors).
- **Accept contributions**: CONTRIBUTING, AGENTS.md, "good first issue" labels. Stats closes unsolicited PRs and it limits it.
- **Zero phoning home**, documented. Stats got backlash for undisclosed update/IP logging.
- **Minimal, audited helper.** Stats had a privilege escalation via an exposed XPC method.
- **One official download site** (scam mirrors exist for CleanMyMac and Pearcleaner) and a cheap CDN.
- **Bus factor > 1.** Pearcleaner stalled with a single maintainer.
- **Community translations** via String Catalogs (Stats has 37 languages).

### MVP definition of done
- Scans a typical 500 GB Mac in under 60 seconds with FDA (target; no public benchmark exists, so we measure our own baseline in Phase 0).
- Zero actions without review; every action undoable until Trash is emptied.
- Numbers match `du -k` allocated size within 2%.
- Rules have tests: fixture folders in CI prove the right files match and nothing in tier 4 is ever selected.

---

## 6. Reuse map

Key finding: almost every big cleaner rule set is GPL or source-available, but **monitoring, disk-walking, duplicates and updater pieces are MIT/BSD/Apache**, and **Mole's last MIT release (V1.42.0, 2026-06-08) can be vendored legally.**

### ✅ Can vendor into an Apache-2.0 app (keep notices)
| Project | License | What we take |
|---|---|---|
| **Mole ≤ V1.42.0** | MIT (snapshot) | `lib/clean/*.sh` path lists and checks, dry-run, whitelist, operations log. Respect its TRADEMARK.md (no "Mole" name) |
| **exelban/Stats** (44k★) | MIT | SMC sensors, fans, battery, GPU, network, Bluetooth readers |
| **macmon** | MIT | Apple Silicon power/temps via IOReport without sudo |
| **dua-cli / gdu / dust** | MIT / MIT / Apache-2 | Parallel directory walker design |
| **czkawka_core** + **fclones** | MIT | Duplicates, similar images/video, empty folders (size → partial hash → full hash) |
| **Radix / YMTreeMap / blitztree** | MIT | Native treemap/sunburst views, squarified layout |
| **mac-cleanup-py / mac-cleanup-sh / Clean-Me / kudu / purge-app / PureMac*** | Apache-2 / MIT | Seed rules and cache catalogs (*PureMac: original files only, not `Logic/Scanning/*`) |
| **fresher** | Apache-2 | Rust rule compiler with plain-English explanations + danger levels |
| **MacSai** | BSD-3 | Swift 6 cleaner with malware scanner: reference + parts |
| **Sparkle / mas / Applite** | MIT | Self-update, appcast parsing, App Store queries, Homebrew cask updates |
| **LaunchManager** | MIT | Base for the launchd editor |
| **Sloth** | BSD-3 | Open files / sockets viewer (in-use checks, connections view) |
| **Kondo / npkill** | MIT | Build-artifact (node_modules, target/) detection |
| **YARA / YARA-X** | BSD-3 | Optional security scan engine |
| **rea.tools** | MIT (REA files only) | `.pkg` XAR/cpio + Mach-O parsers (later) |

### 📖 Read only, rewrite cleanly (GPL / AGPL)
Current **Mole**, **Tencent Lemon** (use its per-app list as a checklist of apps to cover), **BleachBit** (copy the schema *idea*), **Objective-See** KnockKnock/BlockBlock/LuLu, **Latest** (updater UX), **Peel**, **GrandPerspective**, **MangoDisk**, **gargantua** (YAML safety rules + local MLX explanations + MCP server: good ideas), **Ice**, **ClamAV**, **YARA-Forge** (mixed per rule).

### ⛔ Avoid entirely
- **Pearcleaner** (Commons Clause), **Cork** (forbids use in competing products: don't even read it for implementation), **Elastic rules** (ELv2), **Apple XProtect rules** (read in place only), **Underhood** (proprietary).
- GitHub repos named "Sensei-Mac" and similar are **SEO spam / likely malware droppers**.

### License decision
**Apache-2.0 for the app** (recommended): absorbs all of the above, includes a patent grant (matters for a privileged tool), allows Homebrew/Setapp/forks. Protect the brand with a **trademark policy** (like Mole), not copyleft.
**Rules database in its own repo under CC0 or MIT**, so other cleaners can adopt it and send fixes back. That makes our rule DB the shared standard.

## 7. Open decisions for you

1. **Name**: pick from Pumice, Spruce, Burnish, Scour, Clearwing, Tidemark, Petal, Halcyon (or your own); then I check trademarks, domains and the GitHub org.
2. **License**: Apache-2.0 app + CC0 rules repo (recommended) vs GPL-3.0 (could reuse current Mole/Lemon code, but blocks App Store/Setapp and many contributors).
3. **Apple Developer account** ($99/yr) under your name or an org, needed for notarization.
4. **Where it's built**: a new T3 project + a dedicated OpenBot project agent for this repo (my recommendation), since all coding runs through T3.
5. **Minimum macOS**: 14 Sonoma (recommended) vs 15.

---

## 8. Research tracks

| # | Track | Status |
|---|---|---|
| 1 | CleanMyMac full feature inventory | ✅ merged |
| 2 | Underhood, PureMac, rea.tools (repo, license, reuse) | ✅ merged |
| 3 | Open-source Mac utilities landscape + licenses | ✅ merged |
| 4 | Paid competitors superset + snake-oil list | ✅ merged |
| 5 | macOS internals (sandbox, helper, scanning, APFS, TCC) | ✅ merged |
| 6 | Cleanup rules catalog + schema | ✅ merged (see RULES-CATALOG.md) |
| 7 | Security, privacy, startup items | ✅ merged |
| 8 | UX, monitoring, community wants, naming | ✅ merged (Reddit was blocked; quotes come from HN, READMEs and blogs) |
