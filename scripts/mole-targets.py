#!/usr/bin/env python3
"""Lists everything Mole V1.42.0 cleans, and compares it with docs/COVERAGE.md.

    scripts/mole-targets.py                    print the list, tab separated
    scripts/mole-targets.py --check            every target has a row, and no row is made up
    scripts/mole-targets.py --source DIR       use a copy of Mole in DIR, do not download

Mole is a shell script by tw93, https://github.com/tw93/mole. V1.42.0 is the last version we
may use: it is under the MIT licence, later ones are under the GPL. This script therefore
reads one fixed commit, and refuses a folder with other files.

Where the list comes from:

* `safe_clean <path>... <label>` and `clean_tool_cache <label> <path> <command>`, which are
  most of Mole. They are read from the source, with simple variables filled in.
* `COMPUTED` below, for what Mole works out while it runs, such as "all versions but the
  newest". Each entry names the function and a text that has to be in it.

If a function deletes files and neither of the two knows about it, the script fails. Commands
such as `tmutil delete` do not trigger that. Those were found by reading the source.

The columns are: section, target, "clean" or "report" (Mole only shows it), where it is in
Mole, and Mole's own label.
"""

import argparse
import hashlib
import re
import shlex
import sys
import urllib.request
from collections import namedtuple
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COVERAGE = ROOT / "docs/COVERAGE.md"

# The commit of the tag V1.42.0.
COMMIT = "467961aabe9282090491c53451dd3aa4e8b3cb72"
URL = f"https://raw.githubusercontent.com/tw93/mole/{COMMIT}/"

APPS, DEVELOPER, USER, SYSTEM = "App caches", "Developer", "User", "System"
BROWSERS, PURGE = "Browsers", "Purge"
INSTALLERS, OPTIMIZE = "Installers", "Optimize"
SECTIONS = [APPS, DEVELOPER, USER, SYSTEM, BROWSERS, PURGE, INSTALLERS, OPTIMIZE]

# File, the section of its targets, and the start of its SHA-256.
FILES = {
    "LICENSE": (None, "93956289a7755c76"),
    "lib/clean/app_caches.sh": (APPS, "6dbd889a10d26b93"),
    "lib/clean/dev.sh": (DEVELOPER, "7c061513bc18e55b"),
    "lib/clean/user.sh": (USER, "dfcba48095fc84e7"),
    "lib/clean/system.sh": (SYSTEM, "27ae861ea710399d"),
    "lib/clean/caches.sh": (DEVELOPER, "8219a7b121133499"),
    "lib/clean/brew.sh": (DEVELOPER, "ff53019414a27ebb"),
    "lib/clean/apps.sh": (USER, "8459f42ceb0261db"),
    "lib/clean/maven.sh": (DEVELOPER, "bdfde8d94d4b2258"),
    "lib/clean/project.sh": (PURGE, "1be0a668824ab6d8"),
    # Has the list that project.sh and bin/purge.sh use.
    "lib/clean/purge_shared.sh": (PURGE, "83b00e6237a85280"),
    "bin/purge.sh": (PURGE, "ada430bd3c7419db"),
    "bin/installer.sh": (INSTALLERS, "8d11c6b5fd7789dd"),
    "bin/optimize.sh": (OPTIMIZE, "2cfe65bceb6c210a"),
    "lib/optimize/tasks.sh": (OPTIMIZE, "ff622933bd52c946"),
    # Has the function that repairs settings for tasks.sh.
    "lib/optimize/maintenance.sh": (OPTIMIZE, "cceb676591c2e92f"),
}

# Functions whose targets belong to another section than the rest of their file.
SECTION_OF = {
    "clean_xcode_derived_data": DEVELOPER,
    "clean_xcode_tools": DEVELOPER,
    "clean_editor_obsolete_extensions": DEVELOPER,
    "clean_code_editors": DEVELOPER,
    "process_project_cache_matches": PURGE,
    "clean_browsers": BROWSERS,
    "clean_chrome_old_versions": BROWSERS,
    "clean_edge_old_versions": BROWSERS,
    "clean_edge_updater_old_versions": BROWSERS,
    "clean_brave_old_versions": BROWSERS,
    "clean_cloud_storage": APPS,
    "clean_office_applications": APPS,
    "clean_utm_caches": APPS,
    "clean_virtualization_tools": APPS,
    "clean_apple_silicon_caches": SYSTEM,
    "clean_orphaned_system_services": SYSTEM,
}

# Only do what they are told, or keep Mole's own notes.
HELPERS = {
    "clean_tool_cache", "clean_ds_store_tree", "clean_service_worker_cache", "scan_installed_apps",
    "clean_project_cache_target", "clean_python_bytecode_cache_group", "clean_versioned_agent_root",
    "clean_project_artifacts", "delete_selected_installers", "_repair_preference_plists_in_dir",
}

CLEAN, REPORT = "clean", "report"
GPU = "/private/var/folders/*/*/C/*/"
SHARED_LISTS = "~/Library/Application Support/com.apple.sharedfilelist/"
RECENT = SHARED_LISTS + "com.apple.LSSharedFileList."
AGENTS = "~/.local/share/"
CLAUDE = "~/Library/Application Support/Claude/"
FCP = "~/Movies/**/*.fcpbundle/**/"
VERSIONS = ".app/Contents/Frameworks/*/Versions/*"
WORKERS = "/Service Worker/CacheStorage/*"
SUPPORT = "~/Library/Application Support/"
GROUPS = "~/Library/Group Containers/"

# (file, function, text that has to be in the function, kind, label, targets)
COMPUTED = [
    ("app_caches.sh", "clean_xcode_derived_data", "Xcode/DerivedData", CLEAN,
     "Xcode DerivedData", ["~/Library/Developer/Xcode/DerivedData/*"]),
    ("app_caches.sh", "clean_xcode_tools", "simctl delete unavailable", CLEAN,
     "Unavailable simulators", ["xcrun simctl delete unavailable"]),
    ("app_caches.sh", "clean_editor_obsolete_extensions", "/.obsolete", CLEAN,
     "Extensions the editor marked as obsolete",
     [f"~/{editor}/extensions/<named in .obsolete>"
      for editor in (".vscode", ".vscode-insiders", ".cursor")]),
    ("app_caches.sh", "clean_final_cut_pro_generated_caches", "Final Cut Pro generated cache", CLEAN,
     "Final Cut Pro generated media",
     [FCP + "Render Files/High Quality Media", FCP + "Transcoded Media/Proxy Media"]),
    ("app_caches.sh", "clean_neatdm_stale_segments", "seg.x0", CLEAN,
     "Neat Download Manager, parts of downloads that stopped 30 days ago",
     [SUPPORT + "com.NeatDownloadManager/<number>"]),

    ("dev.sh", "clean_dev_npm", "bun pm cache rm", CLEAN, "bun cache", ["bun pm cache rm"]),
    ("dev.sh", "clean_dev_npm", '"_cacache" "_npx" "_logs" "_prebuilds"', CLEAN, "npm leftovers",
     ["~/.npm/_cacache/*", "~/.npm/_npx/*", "~/.npm/_logs/*", "~/.npm/_prebuilds/*"]),
    ("dev.sh", "clean_conda_metadata_caches", '"$HOME/miniforge3/pkgs"', REPORT,
     "conda packages, if conda itself is missing",
     [f"~/{root}/pkgs" for root in (".conda", "anaconda3", "miniconda3", "miniforge3", "mambaforge")]),
    ("dev.sh", "clean_dev_go", "go env GOMODCACHE", CLEAN, "Go caches",
     ["go clean -cache", "go clean -modcache"]),
    ("dev.sh", "clean_dev_mise", "$mise_cache_path\"/*", CLEAN, "mise cache", ["~/Library/Caches/mise/*"]),
    ("dev.sh", "check_rust_toolchains", ".rustup/toolchains", REPORT, "Several Rust toolchains",
     ["~/.rustup/toolchains/*"]),
    ("dev.sh", "clean_dev_docker", "docker system prune --filter until=720h", REPORT,
     "Docker unused data", ["docker system prune --filter until=720h"]),
    ("dev.sh", "clean_dev_docker", "find_orbstack_data_dir", REPORT, "OrbStack data",
     [GROUPS + "*dev.orbstack/data"]),
    ("dev.sh", "check_android_ndk", "Library/Android/sdk/ndk", REPORT, "Several Android NDKs",
     ["~/Library/Android/sdk/ndk/*"]),
    ("dev.sh", "clean_xcode_documentation_cache", "DeveloperDocumentation.index", CLEAN,
     "Xcode documentation indexes but the newest",
     ["/Library/Developer/Xcode/DocumentationCache/DeveloperDocumentation*.index"]),
    ("dev.sh", "clean_xcode_xctest_devices", "Library/Developer/XCTestDevices", CLEAN,
     "Xcode test devices", ["~/Library/Developer/XCTestDevices"]),
    ("dev.sh", "clean_xcode_system_coresimulator_caches", "/Library/Developer/CoreSimulator/Caches",
     CLEAN, "Simulator caches of all users", ["/Library/Developer/CoreSimulator/Caches/*"]),
    ("dev.sh", "clean_dev_mobile", "clean_xcode_device_support", CLEAN,
     "Device support but the 2 newest versions",
     [f"~/Library/Developer/Xcode/{system} DeviceSupport/*" for system in ("iOS", "watchOS", "tvOS")]),
    ("dev.sh", "clean_xcode_device_support", "Symbols/System/Library/Caches", CLEAN,
     "Device support caches and logs",
     [f"~/Library/Developer/Xcode/{system} DeviceSupport/{rest}"
      for system in ("iOS", "watchOS", "tvOS")
      for rest in ("*/Symbols/System/Library/Caches/*", "*.log")]),
    ("dev.sh", "clean_dev_mobile", "Devices/$udid", CLEAN, "Unavailable simulators",
     ["xcrun simctl delete unavailable"]),
    ("dev.sh", "clean_xcode_simulator_runtime_volumes", "/Library/Developer/CoreSimulator/Cryptex",
     CLEAN, "Simulator runtimes that are not mounted",
     ["/Library/Developer/CoreSimulator/Volumes/*", "/Library/Developer/CoreSimulator/Cryptex/*"]),
    ("dev.sh", "clean_dev_jetbrains_toolbox", "JetBrains/Toolbox/apps", CLEAN,
     "IDE versions but the current and one before it",
     [SUPPORT + "JetBrains/Toolbox/apps/*/ch-*/<version>"]),
    ("dev.sh", "clean_dev_ai_agents", ".copilot/pkg/universal", CLEAN,
     "Agent versions but the current and one before it",
     [AGENTS + "claude/versions/<version>", AGENTS + "cursor-agent/versions/<version>",
      "~/.copilot/pkg/universal/<version>"]),
    ("dev.sh", "clean_claude_desktop_bundled_versions", "claude-code-vm", CLEAN,
     "Claude Code versions inside Claude Desktop but the current and one before it",
     [CLAUDE + "claude-code/<version>", CLAUDE + "claude-code-vm/<version>"]),
    ("dev.sh", "clean_codex_runtimes", ".cache/codex-runtimes", CLEAN,
     "Codex runtimes that are incomplete. Complete ones are only reported",
     ["~/.cache/codex-runtimes/*"]),
    ("dev.sh", "clean_codex_cli", "Codex CLI state", REPORT, "Codex sessions and settings",
     ["~/.codex"]),
    ("dev.sh", "clean_antigravity_caches", "Service Worker/CacheStorage", CLEAN,
     "Antigravity offline caches of websites",
     ["~/.gemini/antigravity-browser-profile/Default" + WORKERS]),
    ("dev.sh", "clean_chrome_devtools_mcp_caches", "Service Worker/CacheStorage", CLEAN,
     "Chrome DevTools MCP offline caches of websites",
     ["~/.cache/chrome-devtools-mcp/chrome-profile/Default" + WORKERS]),
    ("dev.sh", "clean_dev_agent_worktrees", ".claude/worktrees", REPORT,
     "Git worktrees of agents. Only if the user turns it on, those without unsaved work",
     ["<project>/.claude/worktrees/*"]),
    ("dev.sh", "clean_dev_misc", 'cursor-agent" "*.log"', CLEAN, "Cursor Agent logs after 7 days",
     [AGENTS + "cursor-agent/**/*.log"]),
    ("dev.sh", "clean_developer_tools", "var/homebrew/locks", CLEAN, "Homebrew lock files",
     ["/opt/homebrew/var/homebrew/locks/*", "/usr/local/var/homebrew/locks/*"]),

    ("caches.sh", "process_project_cache_matches", "$cache_dir/cache", CLEAN, "Next.js build cache",
     ["<project>/**/.next/cache/*"]),
    ("caches.sh", "process_project_cache_matches", "__pycache__", CLEAN, "Python bytecode",
     ["<project>/**/__pycache__"]),
    ("caches.sh", "process_project_cache_matches", ".dart_tool", CLEAN, "Flutter build cache",
     ["<project>/**/.dart_tool", "<project>/**/build"]),

    ("brew.sh", "clean_homebrew", "brew cleanup --prune=30", CLEAN, "Homebrew cleanup",
     ["brew cleanup --prune=30"]),
    ("brew.sh", "clean_homebrew", "brew autoremove", CLEAN, "Homebrew packages nothing needs",
     ["brew autoremove"]),

    ("user.sh", "clean_trash", "$HOME/.Trash", CLEAN, "Trash", ["~/.Trash/*"]),
    ("user.sh", "_clean_recent_items", "RecentHosts.sfl2", CLEAN, "Recent items list",
     [f"{RECENT}Recent{what}.{end}" for end in ("sfl2", "sfl")
      for what in ("Applications", "Documents", "Servers", "Hosts")]),
    ("user.sh", "_clean_incomplete_downloads", "*.crdownload", CLEAN, "Unfinished downloads",
     [f"~/Downloads/*.{end}" for end in ("download", "crdownload", "part")]),
    ("user.sh", "_clean_mail_downloads", "Library/Mail Downloads", CLEAN,
     "Opened attachments after 30 days",
     ["~/Library/Mail Downloads/*",
      "~/Library/Containers/com.apple.mail/Data/Library/Mail Downloads/*"]),
    ("user.sh", "_clean_darwin_user_runtime_dir", '-mtime +"$age_days"', CLEAN,
     "Temporary files and caches of the user after 7 days",
     ["$DARWIN_USER_TEMP_DIR/**", "$DARWIN_USER_CACHE_DIR/**"]),
    ("user.sh", "clean_finder_metadata", '"$HOME"', CLEAN, "Finder's view settings",
     ["~/**/.DS_Store"]),
    ("user.sh", "clean_support_app_data", "Application Support/CrashReporter", CLEAN,
     "Crash reporter files after 30 days", [SUPPORT + "CrashReporter/**"]),
    ("user.sh", "clean_support_app_data", "com.apple.idleassetsd", CLEAN,
     "Videos of the screen saver after 30 days", [SUPPORT + "com.apple.idleassetsd/**"]),
    ("user.sh", "clean_support_app_data", "com.apple.idleassetsd/Customer", CLEAN,
     "Videos of the screen saver after 30 days",
     ["/Library/Application Support/com.apple.idleassetsd/Customer/**"]),
    ("user.sh", "process_container_cache", "Data/Library/Caches", CLEAN, "Caches of sandboxed apps",
     ["~/Library/Containers/*/Data/Library/Caches/*"]),
    ("user.sh", "clean_group_container_caches", '"$container_dir/Library/tmp"', CLEAN,
     "Logs, caches and temporary files that apps share",
     [f"{GROUPS}*/{what}/*"
      for what in ("Logs", "Library/Logs", "tmp", "Library/tmp", "Caches", "Library/Caches")]),
    ("user.sh", "clean_external_volume_target", ".TemporaryItems", CLEAN,
     "One disk that the user names",
     [f"/Volumes/<disk>/{what}" for what in (".TemporaryItems", ".Trashes", "**/.DS_Store", "**/._*")]),
    ("user.sh", "clean_application_support_logs", '"$app_dir/Crashpad/completed"', CLEAN,
     "Caches of apps built on Chromium",
     [f"{SUPPORT}*/{what}/*"
      for what in ("Code Cache", "GPUCache", "DawnCache", "GrShaderCache", "GraphiteDawnCache",
                   "DawnGraphiteCache", "DawnWebGPUCache", "Crashpad/completed", "Cache",
                   "CachedData")]),
    ("user.sh", "clean_application_support_logs", "group.com.apple.contentdelivery", CLEAN,
     "Logs of Apple's upload tools",
     [f"{GROUPS}group.com.apple.contentdelivery/{what}/*" for what in ("Logs", "Library/Logs")]),
    ("user.sh", "clean_cached_device_firmware", "*.group.com.apple.configurator", CLEAN,
     "Downloaded firmware of iPhones and iPads",
     [f"~/Library/iTunes/{device} Software Updates/*.ipsw" for device in ("iPhone", "iPad", "iPod")]
     + [GROUPS + "*.group.com.apple.configurator/**/*.ipsw"]),
    ("user.sh", "check_ios_device_backups", "MobileSync/Backup", REPORT, "iPhone and iPad backups",
     [SUPPORT + "MobileSync/Backup"]),
    ("user.sh", "check_large_file_candidates", "$HOME/.lima", REPORT, "Large folders",
     ["~/Library/Mail", "~/Library/Updates", "~/Library/Developer/Xcode/Archives",
      "~/.lmstudio/models", "~/OrbStack", "~/.lima", "~/Library/pnpm/store"]),
    ("user.sh", "check_large_file_candidates", "docker system df", REPORT, "Docker storage",
     ["docker system df"]),

    ("user.sh", "clean_browsers", 'clean_service_worker_cache "Chrome"', CLEAN,
     "Offline caches of websites",
     [f"{SUPPORT}{profile}{WORKERS}"
      for profile in ("Google/Chrome/*", "Arc/*", "Arc/User Data/*", "BraveSoftware/Brave-Browser/*",
                      "Vivaldi/*")]),
    ("user.sh", "clean_chrome_old_versions", "Google Chrome.app", CLEAN, "Chrome versions but the current",
     ["/Applications/Google Chrome" + VERSIONS, "~/Applications/Google Chrome" + VERSIONS]),
    ("user.sh", "clean_edge_old_versions", "Microsoft Edge.app", CLEAN, "Edge versions but the current",
     ["/Applications/Microsoft Edge" + VERSIONS, "~/Applications/Microsoft Edge" + VERSIONS]),
    ("user.sh", "clean_brave_old_versions", "Brave Browser.app", CLEAN, "Brave versions but the current",
     ["/Applications/Brave Browser" + VERSIONS, "~/Applications/Brave Browser" + VERSIONS]),
    ("user.sh", "clean_edge_updater_old_versions", "EdgeUpdater/apps/msedge-stable", CLEAN,
     "Downloaded Edge versions but the newest",
     [SUPPORT + "Microsoft/EdgeUpdater/apps/msedge-stable/<version>"]),

    ("system.sh", "clean_deep_system", '-name "*.cache"', CLEAN,
     "Caches and temporary files of all users after 7 days",
     [f"/Library/Caches/**/*.{end}" for end in ("cache", "tmp", "log")]),
    ("system.sh", "clean_deep_system", '"/private/var/tmp"', CLEAN, "Temporary files after 7 days",
     ["/private/tmp/*", "/private/var/tmp/*"]),
    ("system.sh", "clean_deep_system", "/Library/Logs/DiagnosticReports", CLEAN,
     "Crash reports of all users after 7 days", ["/Library/Logs/DiagnosticReports/*"]),
    ("system.sh", "clean_deep_system", '"/private/var/log" "*.asl"', CLEAN, "System logs after 7 days",
     [f"/private/var/log/**/*.{end}" for end in ("log", "gz", "asl")]),
    ("system.sh", "clean_deep_system", "/Library/Logs/CreativeCloud", CLEAN, "Adobe logs after 7 days",
     ["/Library/Logs/Adobe/**", "/Library/Logs/CreativeCloud/**", "/Library/Logs/adobegc.log"]),
    ("system.sh", "clean_deep_system", "/Library/Updates", CLEAN, "Downloaded macOS updates",
     ["/Library/Updates/*"]),
    ("system.sh", "clean_deep_system", "/macOS Install Data", CLEAN,
     "Rest of a macOS upgrade after 14 days", ["/macOS Install Data"]),
    ("system.sh", "clean_deep_system", "Install\\ macOS*.app", CLEAN,
     "macOS installers after 14 days, unless they are for this version",
     ["/Applications/Install macOS*.app"]),
    ("system.sh", "clean_deep_system", "*.code_sign_clone", CLEAN, "Copies of browsers for signature checks",
     ["/private/var/folders/*/*/X/*.code_sign_clone"]),
    ("system.sh", "clean_deep_system", "com.apple.iconservices.store", CLEAN, "Icon cache of all users",
     ["/Library/Caches/com.apple.iconservices.store"]),
    ("system.sh", "clean_deep_system", '-name "com.apple.metalfe"', CLEAN,
     "Compiled graphics programs after 1 day",
     [GPU + name for name in ("com.apple.gpuarchiver", "com.apple.metal", "com.apple.metalfe")]),
    ("system.sh", "clean_deep_system", "/private/var/db/DiagnosticPipeline", CLEAN,
     "macOS diagnostics after 7 days",
     ["/private/var/db/diagnostics/**", "/private/var/db/DiagnosticPipeline/**"]),
    ("system.sh", "clean_deep_system", "/private/var/db/powerlog", CLEAN, "Power logs after 7 days",
     ["/private/var/db/powerlog/**"]),
    ("system.sh", "clean_deep_system", "MemoryLimitViolations", CLEAN,
     "Reports of programs that used too much memory after 30 days",
     ["/private/var/db/reportmemoryexception/MemoryLimitViolations/**"]),
    ("system.sh", "clean_time_machine_failed_backups", "tmutil delete", CLEAN,
     "Unfinished Time Machine backups after 48 hours",
     ["tmutil delete /Volumes/*/Backups.backupdb/**/*.inProgress"]),
    ("system.sh", "clean_local_snapshots", "tmutil listlocalsnapshots /", REPORT,
     "Local Time Machine snapshots", ["tmutil listlocalsnapshots /"]),

    ("apps.sh", "clean_orphaned_app_data", "*.savedState", CLEAN, "Files of apps that are gone",
     [f"~/Library/{folder}/{{com,org,net,io}}.* (app is gone)" for folder in ("Caches", "Logs")]
     + ["~/Library/Saved Application State/*.savedState (app is gone)"]),
    ("apps.sh", "clean_orphaned_app_data", "Orphaned Claude workspace VM", CLEAN,
     "Virtual machine of Claude Desktop, if the app is gone",
     [CLAUDE + "**/*.bundle (app is gone)"]),
    ("apps.sh", "clean_orphaned_system_services", "/Library/PrivilegedHelperTools", CLEAN,
     "Services of apps that are gone",
     [f"/Library/{folder} (app is gone)"
      for folder in ("LaunchDaemons/*.plist", "LaunchAgents/*.plist", "PrivilegedHelperTools/*")]),
    ("apps.sh", "clean_orphaned_container_stubs", "com.macpaw.CleanMyMac*", CLEAN,
     "Empty containers of CleanMyMac, if the app is gone",
     ["~/Library/Containers/*com.macpaw.CleanMyMac*"]),

    ("maintenance.sh", "fix_broken_preferences", "Library/Preferences", CLEAN,
     "Settings files that are damaged",
     ["~/Library/Preferences/*.plist (damaged)", "~/Library/Preferences/ByHost/**/*.plist (damaged)"]),
    ("tasks.sh", "flush_dns_cache", "killall -HUP mDNSResponder", CLEAN, "DNS cache",
     ["dscacheutil -flushcache", "killall -HUP mDNSResponder"]),
    ("tasks.sh", "opt_cache_refresh", "qlmanage -r cache", CLEAN, "Quick Look thumbnails",
     ["qlmanage -r cache"]),
    ("tasks.sh", "opt_cache_refresh", "com.apple.iconservices.store", CLEAN, "Previews and icons",
     ["~/Library/Caches/com.apple.QuickLook.thumbnailcache",
      "~/Library/Caches/com.apple.iconservices.store", "~/Library/Caches/com.apple.iconservices"]),
    ("tasks.sh", "opt_saved_state_cleanup", "*.savedState", CLEAN, "Open windows of apps after 30 days",
     ["~/Library/Saved Application State/**/*.savedState"]),
    ("tasks.sh", "opt_quarantine_cleanup", "DELETE FROM LSQuarantineEvent", CLEAN, "Download history",
     ["~/Library/Preferences/com.apple.LaunchServices.QuarantineEventsV2"]),
    ("tasks.sh", "opt_sqlite_vacuum", '"VACUUM;"', CLEAN, "Databases, made smaller with VACUUM",
     ["~/Library/Mail/V*/MailData/Envelope Index*", "~/Library/Messages/chat.db",
      "~/Library/Safari/History.db", "~/Library/Safari/TopSites.db"]),
    ("tasks.sh", "opt_launch_services_rebuild", "-domain system", CLEAN, "List of apps and file types",
     ["lsregister -gc", "lsregister -r -f -domain local -domain user -domain system"]),
    ("tasks.sh", "opt_memory_pressure_relief", "sudo purge", CLEAN, "Inactive memory", ["purge"]),
    ("tasks.sh", "opt_network_stack_optimize", "sudo arp -a -d", CLEAN, "Routes and neighbours",
     ["route -n flush", "arp -a -d"]),
    ("tasks.sh", "opt_disk_permissions_repair", "resetUserPermissions", CLEAN,
     "Permissions of the home folder", ["diskutil resetUserPermissions / <user>"]),
    ("tasks.sh", "opt_spotlight_index_optimize", "sudo mdutil -E /", CLEAN, "Spotlight index",
     ["mdutil -E /"]),
    ("tasks.sh", "opt_prune_spotlight_orphan_rules", "EnabledPreferenceRules", CLEAN,
     "Search settings of apps that are gone",
     ["defaults write com.apple.spotlight EnabledPreferenceRules"]),
    ("tasks.sh", "opt_dock_refresh", "killall Dock", CLEAN, "Dock", ["killall Dock"]),
    ("tasks.sh", "opt_prevent_network_dsstore", "DSDontWriteUSBStores", CLEAN,
     "A setting: no .DS_Store on network and USB disks",
     ["defaults write com.apple.desktopservices DSDontWrite{Network,USB}Stores"]),
    ("tasks.sh", "opt_launch_agents_cleanup", "Library/LaunchAgents", CLEAN,
     "Launch agents whose program is gone", ["~/Library/LaunchAgents/*.plist (program is gone)"]),
    ("tasks.sh", "opt_periodic_maintenance", "sudo periodic daily weekly monthly", CLEAN,
     "Maintenance scripts of older macOS versions", ["periodic daily weekly monthly"]),
    ("tasks.sh", "opt_shared_file_list_repair", '-name "*.sfl3"', CLEAN,
     "Lists of recent items that are damaged", [SHARED_LISTS + "**/*.{sfl2,sfl3} (damaged)"]),
    ("tasks.sh", "opt_notification_cleanup", "com.apple.notificationcenter/db2", CLEAN,
     "Notifications after 30 days, if the database is over 50 MB",
     ["$DARWIN_USER_DIR/com.apple.notificationcenter/db2/db"]),
    ("tasks.sh", "opt_disk_verify", "diskutil verifyVolume /", REPORT,
     "File system check. Only if the user turns it on", ["diskutil verifyVolume /"]),
    ("tasks.sh", "opt_coreduet_cleanup", "knowledgeC.db", CLEAN,
     "App usage history after 90 days, if the database is over 100 MB",
     [SUPPORT + "Knowledge/knowledgeC.db"]),
    ("tasks.sh", "opt_login_items_audit", "_login_items_snapshot", REPORT,
     "Login items whose app is gone", ["login items (app is gone)"]),
]

# Calls that delete.
DELETES = re.compile(
    r"(?<![\w-])(safe_clean|safe_remove|safe_sudo_remove|safe_find_delete|safe_sudo_find_delete|"
    r"clean_project_cache_target|clean_service_worker_cache|(?:command )?rm -rf)\s"
)
VARIABLE = re.compile(r"\$\{?(\w+)\}?")

Target = namedtuple("Target", "section path kind where label")


class Wrong(Exception):
    pass


def read_mole(source):
    """The files as {path: text}, from `source` or from GitHub."""
    texts = {}
    for path, (_, expected) in FILES.items():
        if source:
            data = (source / path).read_bytes()
        else:
            with urllib.request.urlopen(URL + path, timeout=30) as answer:
                data = answer.read()
        actual = hashlib.sha256(data).hexdigest()[: len(expected)]
        if actual != expected:
            raise Wrong(f"{path} is not the file of Mole V1.42.0 (SHA-256 {actual}…)")
        texts[path] = data.decode()
    return texts


def functions(text):
    """Every function as (name, line it starts on, [(line, code)])."""
    name, start, body = None, 0, []
    joined, joined_at = "", 0
    for number, line in enumerate(text.splitlines(), 1):
        if name is None:
            if opened := re.match(r"(\w+)\(\) \{$", line):
                name, start, body = opened[1], number, []
            continue
        if line == "}":
            yield name, start, body
            name = None
            continue
        if line.lstrip().startswith("#"):
            continue
        joined_at = joined_at or number
        joined += line.rstrip("\\") if line.endswith("\\") else line
        if not line.endswith("\\"):
            body.append((joined_at, joined))
            joined, joined_at = "", 0


def arguments(code):
    """The words of a call, up to the end of the command."""
    lexer = shlex.shlex(code, posix=True, punctuation_chars=";|&<>()")
    lexer.whitespace_split = True
    lexer.commenters = ""
    words = []
    for word in lexer:
        if word and set(word) <= set(";|&<>()"):
            break
        words.append(word)
    return words


def assigned(body):
    """Variables with one simple value, such as local dir="$HOME/x"."""
    values = {"HOME": "~"}
    for _, code in body:
        for name, value in re.findall(r'(?:^|\s)(\w+)="([^"]*)"', code):
            value = re.sub(r"\$\{\w+:-([^{}]*)\}", r"\1", value)
            value = fill(value, values)
            if value and value.startswith(("~", "/")):
                values.setdefault(name, value)
    return values


def fill(text, values):
    """`text` with the variables filled in, or None if one is not known."""
    text = re.sub(r"\$\{(\w+):-[^{}]*\}", r"$\1", text)
    for _ in range(5):
        names = VARIABLE.findall(text)
        if not names:
            break
        if any(name not in values for name in names):
            return None
        text = VARIABLE.sub(lambda match: values[match[1]], text)
    return None if "$" in text else text


def command_of(words):
    """The command without what Mole wraps around it, as a list of texts."""
    while words and (words[0] == "run_with_timeout" or VARIABLE.match(words[0])):
        words = words[1:]
    if words[:2] == ["bash", "-c"]:
        parts = re.split(r";|\|\|", re.sub(r"\S*>\s*\S+", "", words[2]))
        return [part.strip() for part in parts if part.strip() not in ("", "true")]
    return [" ".join(words)]


def section_of(path, function, target):
    if target.startswith(("/Library/", "/private/")) and FILES[path][0] == USER:
        return SECTION_OF.get(function, SYSTEM)
    return SECTION_OF.get(function, FILES[path][0])


def extract(texts):
    """Every target, once per section, in the order of Mole's files."""
    if "MIT License" not in texts["LICENSE"]:
        raise Wrong("this version of Mole is not under the MIT licence")
    found, problems = [], []
    known = {}
    for file, function, evidence, kind, label, targets in COMPUTED:
        known.setdefault((file, function), []).append((evidence, kind, label, targets))

    for path, text in texts.items():
        if path.endswith("LICENSE"):
            continue
        file = Path(path).name
        everything = {name: body for name, _, body in functions(text)}
        for name, start, body in functions(text):
            values = assigned(body)
            computed = known.pop((file, name), [])
            code_of_function = "\n".join(code for _, code in body)
            unknown = []

            def add(target, kind, label, line, function=name):
                section = section_of(path, function, target)
                found.append(Target(section, target, kind, f"{path}:{line}", label))

            for line, code in body:
                # A function that is given a browser profile.
                if call := re.match(r"\s*clean_chromium_default_caches (.*)", code):
                    root, label = arguments(call[1])
                    given = {"profile_root": fill(root, values), "label": label}
                    for at, inner in everything["clean_chromium_default_caches"]:
                        if inside := re.search(r"safe_clean (.*)", inner):
                            target, text_of = arguments(inside[1])
                            add(fill(target, given), CLEAN, fill(text_of, given), at)
                    continue
                if call := re.search(r"(?<![\w-])clean_tool_cache (.*)", code):
                    label, _, *words = arguments(call[1])
                    for command in command_of(words):
                        if "$" not in command:
                            add(command, CLEAN, label, line)
                    continue
                for call in DELETES.finditer(code):
                    if call[1] != "safe_clean":
                        unknown.append(line)
                        continue
                    # Without a path it only asks whether the function exists.
                    *targets, label = arguments(code[call.end():]) or [""]
                    for target in targets:
                        filled = fill(target, values)
                        if filled and filled.startswith(("~", "/")):
                            add(filled, CLEAN, label, line)
                        else:
                            unknown.append(line)
            for evidence, kind, label, targets in computed:
                if evidence not in code_of_function:
                    problems.append(f"{path}: {name} has no {evidence!r} any more")
                for target in targets:
                    add(target, kind, label, start)
            is_covered = computed or name in HELPERS or name == "clean_chromium_default_caches"
            if unknown and not is_covered:
                lines = ", ".join(map(str, sorted(set(unknown))))
                problems.append(f"{path}: {name} deletes something unknown in line {lines}")
    problems.extend(f"{file} has no function {name}" for file, name in known)
    found.extend(purge_targets(texts["lib/clean/purge_shared.sh"]))
    found.extend(installer_targets(texts["bin/installer.sh"]))
    if problems:
        raise Wrong("\n".join(problems))
    return distinct(found)


def array(text, name):
    """The entries of a shell array as (line, value, comment)."""
    lines = text.splitlines()
    first = next(i for i, line in enumerate(lines) if f"{name}=(" in line)
    for number, line in enumerate(lines[first + 1:], first + 2):
        if line.startswith(")"):
            return
        value, comment = re.match(r'\s*"([^"]+)"\s*(?:#\s*(.*))?', line).groups()
        yield number, value.replace("$HOME", "~"), comment or ""


def purge_targets(text):
    path = "lib/clean/purge_shared.sh"
    for line, name, comment in array(text, "MOLE_PURGE_TARGETS"):
        yield Target(PURGE, f"<project>/**/{name}", CLEAN, f"{path}:{line}", comment)
    line = next(n for n, l in enumerate(text.splitlines(), 1) if "MOLE_CACHEDIR_TAG_NAME=" in l)
    yield Target(PURGE, "<project>/**/<folder with CACHEDIR.TAG>", CLEAN, f"{path}:{line}",
                 "Any folder that a tool marked as a cache")


def installer_targets(text):
    if "*.dmg | *.pkg | *.mpkg | *.iso | *.xip)" not in text or "*.zip)" not in text:
        raise Wrong("bin/installer.sh looks for other files")
    for line, folder, _ in array(text, "INSTALLER_SCAN_PATHS"):
        yield Target(INSTALLERS, f"{folder}/**/*.{{dmg,pkg,mpkg,iso,xip,zip}}", CLEAN,
                     f"bin/installer.sh:{line}", "Two levels deep. A zip only with an installer in it")


def distinct(found):
    """One entry per section and target. The first one names the place."""
    merged = {}
    for target in found:
        merged.setdefault((target.section, target.path), target)
    # In several sections? Then only the first of them, so that nothing counts twice.
    first = {}
    for target in sorted(merged.values(), key=lambda t: SECTIONS.index(t.section)):
        first.setdefault(target.path, target)
    return list(first.values())


def rows(text):
    """The first cell of every row of Mole's sections in COVERAGE.md, as (section, target)."""
    section = None
    for line in text.splitlines():
        if line.startswith("## "):
            section = line[3:].strip()
        elif section in SECTIONS and (row := re.match(r"\| `([^`]+)` \|", line)):
            yield section, row[1]


def check(targets):
    wanted = {(t.section, t.path): t for t in targets}
    written = list(rows(COVERAGE.read_text()))
    problems = [f"{wanted[key].where}: no row for {key[1]} in '{key[0]}'"
                for key in wanted if key not in set(written)]
    problems += [f"docs/COVERAGE.md: '{key[1]}' in '{key[0]}' is not in Mole"
                 for key in written if key not in wanted]
    problems += [f"docs/COVERAGE.md: '{key[1]}' is there twice"
                 for key in sorted({key for key in written if written.count(key) > 1})]
    if problems:
        raise Wrong("\n".join(problems))
    print(f"docs/COVERAGE.md has a row for each of the {len(wanted)} targets of Mole V1.42.0")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--source", type=Path, metavar="DIR", help="a copy of Mole V1.42.0")
    parser.add_argument("--check", action="store_true", help="compare with docs/COVERAGE.md")
    options = parser.parse_args()
    try:
        targets = extract(read_mole(options.source))
        if options.check:
            check(targets)
        else:
            for target in targets:
                print(*target, sep="\t")
    except (Wrong, OSError) as error:
        sys.exit(f"mole-targets: {error}")


if __name__ == "__main__":
    main()
