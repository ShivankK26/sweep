#![allow(clippy::disallowed_methods)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, SystemTime},
};

fn undust(args: &[&str], home: &Path) -> Output {
    // Fake tools come first, so no test talks to a real one.
    let path = std::env::join_paths([&home.join(".bin"), Path::new("/usr/bin"), Path::new("/bin")]);
    Command::new(env!("CARGO_BIN_EXE_undust"))
        .args(args)
        .env("HOME", home)
        .env("PATH", path.unwrap())
        .output()
        .unwrap()
}

/// Installs scripts for the tools that rules without a folder would ask, and a
/// `brew` that writes down the calls that delete.
fn add_tools(home: &Path) {
    let brew = r#"#!/bin/sh
case "$*" in
  --version) echo "Homebrew 7.0.22" ;;
  --cache) echo "$HOME/Library/Caches/Homebrew" ;;
  "cleanup --prune=all --dry-run") echo "Would remove: $HOME/Library/Caches/Homebrew/x (10KB)" ;;
  *) echo "$*" >> "$HOME/brew-ran"; rm "$HOME/Library/Caches/Homebrew/x" ;;
esac
"#;
    fs::create_dir_all(home.join(".bin")).unwrap();
    for (name, script) in
        [("brew", brew), ("docker", "#!/bin/sh\nexit 1\n"), ("xcrun", "#!/bin/sh\nexit 1\n")]
    {
        // Written by another program: a file this one had open for writing could
        // not be started while another test starts something.
        let written = Command::new("sh")
            .args(["-c", r#"printf %s "$1" > "$2" && chmod 755 "$2""#, "sh", script])
            .arg(home.join(".bin").join(name))
            .status();
        assert!(written.unwrap().success());
    }
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

fn fake_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    for file in [
        "Library/Developer/Xcode/DerivedData/App-1/x",
        "Library/Developer/Xcode/Archives/2026-01-01/App.xcarchive/x",
        "Library/Caches/Homebrew/x",
        "Library/Caches/ms-playwright/x",
    ] {
        let path = home.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0; 10_000]).unwrap();
    }
    add_tools(home.path());
    home
}

#[test]
fn scan_prints_a_tiered_table() {
    let home = fake_home();
    let out = undust(&["scan", "--items"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in [
        "Tier 1  Safest: nothing found",
        "Tier 2  Check first: ",
        "xcode.derived_data",
        "Trash (undoable)",
        "command (not undoable)",
        "Tier 3  Personal (review only): ",
        "App.xcarchive",
        "Tier 4  Keep: ",
        "only once you empty the Trash",
        "Nothing was changed.",
    ] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
}

/// A home with something in every category, and private files next to it.
fn home_with_every_category() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    for file in [
        "Library/Caches/Google/Chrome/Default/Cache/Cache_Data/f_1",
        "Library/Application Support/Google/Chrome/Default/Login Data",
        ".gradle/caches/modules-2/x",
        ".gradle/gradle.properties",
        ".ollama/models/blobs/sha256-1",
        ".ollama/id_ed25519",
        "Library/Caches/com.hnc.Discord/x",
    ] {
        let path = home.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1; 10_000]).unwrap();
    }
    add_tools(home.path());
    home
}

#[test]
fn scan_groups_findings_by_category() {
    let home = home_with_every_category();
    let out = undust(&["scan", "--all"], home.path());
    let stdout = text(&out.stdout);
    let line = |start: &str| {
        let found = stdout.lines().position(|l| l.trim_start().starts_with(start));
        found.unwrap_or_else(|| panic!("no line '{start}' in:\n{stdout}"))
    };
    for (category, rule) in [
        ("Browsers", "browser.chrome.cache"),
        ("Developer", "gradle.caches"),
        ("AI Models", "ollama.models"),
        ("System", "user.app_caches"),
    ] {
        // On a Mac, larger things from outside of the home folder may be in between.
        assert!(line(category) < line(rule), "{stdout}");
    }
    assert!(line("ollama.models") > line("Tier 3"), "{stdout}");

    let out = undust(&["scan", "--json"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let categories: Vec<_> =
        report["categories"].as_array().unwrap().iter().map(|c| &c["category"]).collect();
    assert_eq!(categories, ["browsers", "developer", "ai_models", "system"]);
    let findings = report["findings"].as_array().unwrap();
    let ollama = findings.iter().find(|f| f["rule_id"] == "ollama.models").unwrap();
    assert_eq!((&ollama["category"], &ollama["tier"]), (&"ai_models".into(), &3.into()));
    assert_eq!(ollama["preselected"], false);
}

#[test]
fn a_dry_run_never_offers_models_or_private_files() {
    let home = home_with_every_category();
    let out = undust(&["clean", "--dry-run", "--tier", "1", "--tier", "2"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for private in ["Login Data", "Application Support/Google", "gradle.properties", "id_ed25519"] {
        assert!(!stdout.contains(private), "'{private}' in:\n{stdout}");
    }
    assert!(stdout.contains("ollama.models"), "{stdout}");
    assert!(stdout.contains("Undust never cleans this tier"), "{stdout}");
    assert!(!stdout.contains("/.ollama/models\n"), "{stdout}");

    // Elsewhere nothing would move, because nobody can tell what is in use.
    if cfg!(target_os = "macos") && !stdout.contains("is running") {
        for category in ["\nBrowsers\n", "\nDeveloper\n", "\nSystem\n"] {
            assert!(stdout.contains(category), "no '{category}' in:\n{stdout}");
        }
    }
    let refused = undust(&["clean", "--rule", "ollama.models"], home.path());
    assert!(text(&refused.stderr).contains("never cleaned"));
}

#[test]
fn scan_json_is_complete_and_honours_root_and_rule() {
    let home = fake_home();
    let root = home.path().to_str().unwrap();
    let args = ["scan", "--json", "--root", root, "--rule", "homebrew.cache"];
    let out = undust(&args, Path::new("/nonexistent"));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["report_version"], 1);
    assert_eq!(report["rules_checked"], 1);
    assert_eq!(report["tiers"].as_array().unwrap().len(), 4);
    let finding = &report["findings"][0];
    assert_eq!(finding["rule_id"], "homebrew.cache");
    assert_eq!(finding["undoable"], false);
    assert_eq!((&finding["tier"], &finding["declared_tier"]), (&2.into(), &1.into()));
    assert!(finding["items"][0]["reclaimable_bytes"].as_u64().unwrap() >= 10_000);
    assert_eq!(report["unmeasured"], serde_json::json!([]));
    assert_eq!(report["preview"], serde_json::Value::Null, "other rules may protect this");
}

#[test]
fn scan_shows_only_paths_that_exist_and_all_shows_the_rest() {
    let home = home_with_every_category();
    for i in 0..5 {
        let log = home.path().join(format!("Library/Developer/Xcode/DerivedData/App-{i}/x"));
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        fs::write(log, vec![1; 10_000]).unwrap();
    }
    // Without options: one line per tier and its largest items.
    let out = undust(&["scan"], home.path());
    let stdout = text(&out.stdout);
    for expected in [
        // On a Mac, larger things from outside of the home folder may come first.
        "Tier 1  Safest  nothing found",
        " items · ",
        "Ollama models",
        "Xcode derived data",
        "Every item and path: undust scan --items.",
    ] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
    for missing in
        ["npm.cache", "_cacache", "Rules that found nothing", "Firefox", "RULE", "0 bytes  ~", "~/"]
    {
        assert!(!stdout.contains(missing), "'{missing}' in:\n{stdout}");
    }

    let out = undust(&["scan", "--all"], home.path());
    let stdout = text(&out.stdout);
    for expected in [
        "Rules that found nothing",
        "npm.cache",
        "~/.npm/_cacache",
        "nothing there",
        "~/Library/Caches/com.hnc.Discord",
        "… and 2 more, see --items",
        "Unknown folders of 200.0 MB or more: none found",
    ] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }

    let json = |args: &[&str]| -> serde_json::Value {
        let out = undust(args, home.path());
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{}", text(&out.stderr)))
    };
    assert!(json(&["scan", "--json"]).get("unmatched").is_none());
    let report = json(&["scan", "--json", "--all"]);
    let findings = report["findings"].as_array().unwrap();
    let unmatched = report["unmatched"].as_array().unwrap();
    assert_eq!(
        findings.len() + unmatched.len(),
        report["rules_checked"].as_u64().unwrap() as usize
    );
    let root = home.path().canonicalize().unwrap();
    for item in findings.iter().flat_map(|finding| finding["items"].as_array().unwrap()) {
        let path = Path::new(item["path"].as_str().unwrap());
        assert!(path.symlink_metadata().is_ok(), "{item}");
        // What a Mac has outside of the home folder may be an empty folder.
        if path.starts_with(&root) {
            assert!(item["files"].as_u64().unwrap() > 0 && item["last_used_unix_ms"].is_u64());
        }
        assert!(item["in_use"]["status"].is_string() && item["owner"]["name"].is_string());
    }
}

#[test]
fn scan_lists_unknown_folders_from_the_given_size_on() {
    let home = fake_home();
    let folder = home.path().join("Library/Application Support/com.example.unknown");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("x"), vec![1; 300_000]).unwrap();
    let before = snapshot(home.path());

    let out = undust(&["scan", "--unknown-min", "200kB"], home.path());
    let stdout = text(&out.stdout);
    assert!(stdout.contains("1 folder no rule knows"), "{stdout}");
    let out = undust(&["scan", "--all", "--unknown-min", "200kB"], home.path());
    let stdout = text(&out.stdout);
    for expected in [
        "Tier 2  Check first, unknown: ",
        "Folders of 200.0 kB or more that no rule knows",
        "~/Library/Application Support/com.example.unknown",
        "com.example.unknown",
    ] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }

    let out = undust(&["scan", "--json", "--unknown-min", "200kB"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let unknown = report["unknown"]["folders"].as_array().unwrap();
    assert_eq!(unknown.len(), 1);
    assert_eq!((&unknown[0]["tier"], &unknown[0]["files"]), (&2.into(), &1.into()));
    assert_eq!(unknown[0]["owner"]["bundle_id"], "com.example.unknown");

    // A cleanup never mentions it, and nothing selects it.
    let out = undust(&["clean", "--json", "--tier", "1", "--tier", "2"], home.path());
    assert!(!text(&out.stdout).contains("com.example.unknown"));
    // Without all rules, what the others know would look unknown.
    let out = undust(&["scan", "--rule", "npm.cache", "--json"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(report["unknown"].is_null());
    assert!(
        !undust(&["scan", "--rule", "npm.cache", "--unknown-min", "1"], home.path())
            .status
            .success()
    );
    assert_eq!(snapshot(home.path()), before);
}

/// The same groups and the same default in `scan`, `clean` and the app.
#[test]
fn scan_and_clean_share_one_preview() {
    let home = home_with_every_category();
    let json = |args: &[&str]| -> serde_json::Value {
        let out = undust(args, home.path());
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{}", text(&out.stderr)))
    };
    let scan = json(&["scan", "--json"]);
    let default = json(&["clean", "--json"]);
    assert_eq!(scan["preview"], default["preview"]);
    assert_eq!(default["moves"], serde_json::json!([]));
    let preview = &scan["preview"];
    assert_eq!(preview["selected"], serde_json::json!({"items": 0, "reclaimable_bytes": 0}));
    assert_eq!(preview["space_returns"], "when_trash_is_emptied");
    for (preview, tier) in preview["tiers"].as_array().unwrap().iter().zip(1..) {
        let total = &scan["tiers"][tier - 1];
        assert_eq!(preview["tier"], tier);
        assert_eq!(preview["reclaimable_bytes"], total["reclaimable_bytes"]);
        assert_eq!(preview["items"], total["items"]);
    }

    let tier_2 = json(&["clean", "--json", "--tier", "2"]);
    let moves = tier_2["moves"].as_array().unwrap().len();
    assert_eq!(tier_2["preview"]["selected"]["items"], moves);
    if cfg!(target_os = "macos") {
        assert!(moves > 0, "{tier_2:#}");
    }

    let out = undust(&["clean", "--tier", "2"], home.path());
    let table = text(&out.stdout);
    for expected in ["Tier 2  Check first  ", "SELECTED", "gradle.caches"] {
        assert!(table.contains(expected), "missing '{expected}' in:\n{table}");
    }
    let out = undust(&["scan", "--all"], home.path());
    let table = text(&out.stdout);
    // What 'undust clean' would select by itself, and what '--tier 2' adds, as above.
    for expected in ["never\n", "'undust clean' selects tier 1 only: 0 items"] {
        assert!(table.contains(expected), "missing '{expected}' in:\n{table}");
    }
    let items = if moves == 1 { "1 item".to_string() } else { format!("{moves} items") };
    let tier_2_line = format!("'undust clean --tier 2' selects {items}");
    assert_eq!(table.contains(&tier_2_line), moves > 0, "{tier_2_line}:\n{table}");
}

#[test]
fn doctor_reports_full_disk_access_and_what_is_skipped() {
    let home = fake_home();
    let before = snapshot(home.path());
    let out = undust(&["doctor"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(stdout.starts_with("Full Disk Access: "), "{stdout}");

    let out = undust(&["doctor", "--json"], home.path());
    let checkup: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let access = checkup["full_disk_access"].as_str().unwrap();
    let expected: &[&str] =
        if cfg!(target_os = "macos") { &["granted", "not_granted"] } else { &["unknown"] };
    assert!(expected.contains(&access), "{access}");
    let skipped = checkup["skipped_areas"].as_array().unwrap();
    assert_eq!(checkup["partial_mode"], access == "not_granted");
    assert_eq!(skipped.is_empty(), access != "not_granted");
    assert_eq!(stdout.contains("partial mode"), access == "not_granted");

    // The scan works with the same answer.
    let out = undust(&["scan", "--json"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["full_disk_access"], access);
    assert_eq!(snapshot(home.path()), before);
}

#[test]
fn errors_go_to_stderr_with_a_failing_exit_code() {
    let home = fake_home();
    for (args, message) in [
        (&["scan", "--root", "/nonexistent"][..], "cannot scan"),
        (&["scan", "--root", "/"], "protected"),
        (&["scan", "--rule", "nope"], "no rule named 'nope'"),
        (&["rules", "validate", "/nonexistent"], "cannot read rules"),
        (&["clean", "--yes", "--dry-run"], "cannot be used with"),
        (&["clean", "--yes", "--tier", "3"], "never cleaned"),
        (&["clean", "--yes", "--tier", "4"], "never cleaned"),
        (&["clean", "--yes", "--rule", "xcode.archives"], "never cleaned"),
        (&["clean", "--yes", "--rule", "homebrew.cache"], "Add --allow-commands"),
        (&["clean", "--rule", "nope"], "no rule named 'nope'"),
        (&["mem", "--count", "2"], "--watch"),
        (&["mem", "--watch", "--interval", "0"], "not in 1..=60"),
        (&["stats", "--count", "2"], "--watch"),
        (&["undo"], "required"),
        (&["undo", "last"], "nothing to undo"),
        (&["undo", "nope"], "no entry 'nope'"),
        (&["undo", "nope", "a"], "no entry 'nope'"),
        (&["undo", "--dry-run", "last"], "nothing to undo"),
        (&["undo", "--dry-run", "--list"], "cannot be used with"),
        (&["history", "nope"], "no cleanup named 'nope'"),
    ] {
        let out = undust(args, home.path());
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(text(&out.stderr).contains(message), "{args:?}: {}", text(&out.stderr));
    }
}

#[test]
fn the_repository_rules_validate() {
    let rules = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules/catalog");
    let out = undust(&["rules", "validate", rules.to_str().unwrap()], Path::new("/"));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("rules are valid"));
}

/// Everything in a folder with its size and modification time.
fn snapshot(root: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(path) = stack.pop() {
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() {
            stack.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        }
        out.push((path, meta.len(), meta.modified().unwrap()));
    }
    out.sort();
    out
}

fn add_old_log(home: &Path) -> PathBuf {
    let log = home.join("Library/Logs/undust-test-old.log");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, "old").unwrap();
    let file = fs::File::options().write(true).open(&log).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(90 * 24 * 60 * 60)).unwrap();
    log
}

#[test]
fn clean_only_previews_unless_told_otherwise() {
    let home = fake_home();
    add_old_log(home.path());
    let before = snapshot(home.path());
    for args in [
        &["clean"][..],
        &["clean", "--dry-run", "--tier", "1", "--tier", "2"],
        &["clean", "--json", "--tier", "2"],
        &["undo", "--list"],
        &["history"],
        &["history", "--json"],
        &["lens"],
        &["lens", "--json", "--depth", "9"],
    ] {
        let out = undust(args, home.path());
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
        assert_eq!(snapshot(home.path()), before, "{args:?}");
    }

    let out = undust(&["clean", "--tier", "2"], home.path());
    let stdout = text(&out.stdout);
    for expected in
        ["nothing was changed", "homebrew.cache", "xcode.archives", "Undust never cleans this tier"]
    {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
}

/// A home where only an owner command has something to do.
fn home_with_brew() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let cached = home.path().join("Library/Caches/Homebrew/x");
    fs::create_dir_all(cached.parent().unwrap()).unwrap();
    fs::write(cached, vec![1; 10_000]).unwrap();
    add_tools(home.path());
    home
}

#[test]
fn commands_only_run_with_both_flags() {
    let home = home_with_brew();
    for args in [
        &["clean", "--tier", "2"][..],
        &["clean", "--rule", "homebrew.cache"],
        &["clean", "--allow-commands", "--rule", "homebrew.cache"],
        &["clean", "--dry-run", "--allow-commands", "--tier", "2"],
        &["clean", "--yes", "--rule", "homebrew.cache"],
        &["clean", "--yes", "--tier", "2"],
        // Tier 1 is the default, and no unverified rule is in it.
        &["clean", "--yes", "--allow-commands"],
    ] {
        let out = undust(args, home.path());
        assert!(!home.path().join("brew-ran").exists(), "{args:?}");
        assert!(home.path().join("Library/Caches/Homebrew/x").exists(), "{args:?}");
        assert!(!text(&out.stdout).contains("Ran "), "{args:?}: {}", text(&out.stdout));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn commands_are_previewed_run_and_remembered() {
    let home = home_with_brew();
    let out = undust(&["clean", "--rule", "homebrew.cache"], home.path());
    let preview = text(&out.stdout);
    for expected in [
        "Would run 1 command of other tools",
        "runs brew cleanup --prune=all, not undoable, deletes immediately",
        "version 7.0.22",
        "Would remove: ",
        "--yes --allow-commands",
    ] {
        assert!(preview.contains(expected), "missing '{expected}' in:\n{preview}");
    }

    let args = ["clean", "--yes", "--tier", "2"];
    let out = undust(&args, home.path());
    assert!(text(&out.stdout).contains("That was not allowed"), "{}", text(&out.stdout));

    let args = ["clean", "--yes", "--allow-commands", "--rule", "homebrew.cache"];
    let out = undust(&args, home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{stdout}{}", text(&out.stderr));
    assert!(stdout.contains("Ran 1 command (not undoable)"), "{stdout}");
    let ran = fs::read_to_string(home.path().join("brew-ran")).unwrap();
    assert_eq!(ran, "cleanup --prune=all\n");

    let out = undust(&["undo", "--list"], home.path());
    let list = text(&out.stdout);
    assert!(list.contains("nothing to undo") && list.contains("not undoable (1)"), "{list}");
    assert!(!undust(&["undo", "last"], home.path()).status.success());
    let out = undust(&["history"], home.path());
    let history = text(&out.stdout);
    assert!(history.contains("1 command") && history.contains("not undoable"), "{history}");

    // A command that fails makes Undust fail too. This one has nothing to remove.
    fs::write(home.path().join("Library/Caches/Homebrew/y"), "y").unwrap();
    let out = undust(&args, home.path());
    assert!(!out.status.success());
    assert!(text(&out.stdout).contains("FAILED"), "{}", text(&out.stdout));
}

/// Only macOS can tell whether something is in use, so nothing moves elsewhere.
#[cfg(not(target_os = "macos"))]
#[test]
fn clean_moves_nothing_when_it_cannot_check_for_use() {
    let home = fake_home();
    let log = add_old_log(home.path());
    let out = undust(&["clean", "--yes", "--rule", "user.old_logs"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(stdout.contains("Nothing was moved"), "{stdout}");
    assert!(log.exists());
}

/// Cleans the log with the engine and a made-up "nothing is in use".
#[cfg(not(target_os = "macos"))]
fn clean_old_log(home: &Path) -> String {
    use undust_core::{
        Catalog, Cleaner, Commands, InUseProbe, Journal, OpenPath, PathGuard, ScanOptions,
        Selection, Tier, scan, system_trash,
    };

    struct Idle;

    impl InUseProbe for Idle {
        fn running_processes(&self) -> std::io::Result<Vec<String>> {
            Ok(Vec::new())
        }

        fn open_paths(&self) -> std::io::Result<Vec<OpenPath>> {
            Ok(Vec::new())
        }
    }

    let catalog = Catalog::embedded().unwrap();
    let guard = PathGuard::for_home(home).unwrap();
    let trash = system_trash(guard.home());
    let options = ScanOptions::new(home);
    let cleaner = Cleaner {
        catalog: &catalog,
        guard: &guard,
        probe: &Idle,
        trash: &*trash,
        tools: &options.tools,
    };
    let report = scan(&catalog, &options, &Idle).unwrap();
    let rules = Some(vec!["user.old_logs".to_string()]);
    let plan = cleaner.plan(&report, &Selection { tiers: Tier::ALL.to_vec(), rules });
    let mut journal = Journal::open(guard.home()).unwrap();
    cleaner.run(&plan, &mut journal, Commands::Forbidden).unwrap().run_id
}

/// Uses the real Trash of this Mac. The undo below takes the log out again.
#[cfg(target_os = "macos")]
fn clean_old_log(home: &Path) -> String {
    let preview = undust(&["clean", "--rule", "user.old_logs"], home);
    let preview = text(&preview.stdout);
    assert!(preview.contains("Would move 1 item"), "{preview}");
    assert!(preview.contains("returns once you empty the Trash"), "{preview}");

    let out = undust(&["clean", "--yes", "--json", "--rule", "user.old_logs"], home);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["moved"].as_array().unwrap().len(), 1, "{report}");
    assert_eq!(report["moved_items"], 1);
    assert_eq!(report["moved_bytes"], report["moved"][0]["reclaimable_bytes"]);
    assert_eq!(report["space_returns"], "when_trash_is_emptied");
    let trashed = report["moved"][0]["trashed_path"].as_str().unwrap();
    assert!(trashed.contains("Application Support/Undust/Quarantine/"), "{trashed}");
    report["run_id"].as_str().unwrap().to_string()
}

#[test]
fn undo_lists_and_puts_back_what_was_cleaned() {
    let home = fake_home();
    let log = add_old_log(home.path());
    for by_id in [false, true] {
        let run = clean_old_log(home.path());
        assert!(!log.exists());

        let out = undust(&["undo", "--list"], home.path());
        let list = text(&out.stdout);
        assert!(list.contains(&run) && list.contains("undust-test-old.log"), "{list}");
        assert!(!list.contains("no longer in the Trash"), "{list}");

        let out = undust(&["undo", if by_id { &run } else { "last" }], home.path());
        assert!(out.status.success(), "{}{}", text(&out.stdout), text(&out.stderr));
        assert!(text(&out.stdout).contains("Put back 1 of 1 item"));
        assert_eq!(fs::read_to_string(&log).unwrap(), "old");
    }
}

#[test]
fn history_shows_a_cleanup_and_undo_takes_single_items() {
    let home = fake_home();
    let out = undust(&["history"], home.path());
    assert!(text(&out.stdout).contains("not cleaned anything yet"), "{}", text(&out.stdout));

    let log = add_old_log(home.path());
    let run = clean_old_log(home.path());
    let history = || -> serde_json::Value {
        let out = undust(&["history", "--json"], home.path());
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let report = history();
    assert_eq!((&report["report_version"], &report["damaged_lines"]), (&1.into(), &0.into()));
    let session = &report["sessions"][0];
    assert_eq!((&session["id"], &session["restorable_items"]), (&run.as_str().into(), &1.into()));
    let item = &session["items"][0];
    assert_eq!((&item["status"], &item["rule_id"]), (&"in_trash".into(), &"user.old_logs".into()));
    let id = item["id"].as_str().unwrap();

    let out = undust(&["history"], home.path());
    for expected in [&run, "1 item", "all", "user.old_logs", "once you empty the Trash"] {
        assert!(text(&out.stdout).contains(expected), "{expected}: {}", text(&out.stdout));
    }
    let out = undust(&["history", &run], home.path());
    for expected in [id, "undust-test-old.log", "in the Trash", "<item id>"] {
        assert!(text(&out.stdout).contains(expected), "{expected}: {}", text(&out.stdout));
    }

    let before = snapshot(home.path());
    for args in [
        &["undo", "--dry-run", "last"][..],
        &["undo", "--dry-run", &run],
        &["undo", "--dry-run", &run, id],
        &["undo", "--dry-run", "last", id],
    ] {
        let out = undust(args, home.path());
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
        assert!(text(&out.stdout).contains("Would put back 1 of 1 item"), "{args:?}");
        assert_eq!(snapshot(home.path()), before, "{args:?}");
    }
    let out = undust(&["undo", "--dry-run", "--json", &run], home.path());
    let preview: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(preview[0]["outcome"], "ready");
    let out = undust(&["undo", &run, id, "nope"], home.path());
    assert!(text(&out.stderr).contains("has no item 'nope'"), "{}", text(&out.stderr));
    assert!(!log.exists());

    // Never over a newer file.
    fs::write(&log, "newer").unwrap();
    for args in [&["undo", "--dry-run", &run, id][..], &["undo", &run, id]] {
        let out = undust(args, home.path());
        assert!(!out.status.success(), "{args:?}");
        assert!(text(&out.stdout).contains("something else is in its old place"), "{args:?}");
        assert_eq!(fs::read_to_string(&log).unwrap(), "newer");
    }
    assert_eq!(history()["sessions"][0]["items"][0]["status"], "blocked");
    fs::remove_file(&log).unwrap();

    let out = undust(&["undo", &run, id], home.path());
    assert!(out.status.success(), "{}{}", text(&out.stdout), text(&out.stderr));
    assert_eq!(fs::read_to_string(&log).unwrap(), "old");
    assert_eq!(history()["sessions"][0]["items"][0]["status"], "restored");
}

#[test]
fn audit_lists_launch_agents_on_a_mac_and_says_so_elsewhere() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("Library/LaunchAgents");
    fs::create_dir_all(&folder).unwrap();
    let agent = "<plist version=\"1.0\"><dict><key>Label</key><string>t.gone</string>\
         <key>Program</key><string>/undust-no-such-program</string></dict></plist>";
    fs::write(folder.join("t.gone.plist"), agent).unwrap();

    let out = undust(&["audit"], home.path());
    if !cfg!(target_os = "macos") {
        assert!(!out.status.success());
        assert!(text(&out.stderr).contains("needs a Mac"));
        return;
    }
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in
        ["t.gone", "launch agent", "is gone", "Browser extensions", "Nothing was changed"]
    {
        assert!(text(&out.stdout).contains(expected), "{}", text(&out.stdout));
    }

    let out = undust(&["audit", "--json"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let findings = report["findings"].as_array().unwrap();
    let gone = findings.iter().find(|f| f["name"] == "t.gone").unwrap();
    assert_eq!(gone["severity"], "review");
    assert_eq!(gone["reasons"][0]["code"], "program_missing");
    assert_eq!(gone["program"]["exists"], false);
}

#[test]
fn mem_prints_totals_apps_and_processes() {
    let out = undust(&["mem"], Path::new("/nonexistent"));
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in [
        "Memory pressure: ",
        "Swap used: ",
        "Wired",
        "APP",
        "PROCESS",
        "Worth a look",
        "Nothing was",
    ] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
    assert!(!stdout.contains("pressure: unknown"), "{stdout}");
}

#[test]
fn mem_json_can_be_watched_line_by_line() {
    let out = undust(&["mem", "--json"], Path::new("/nonexistent"));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["report_version"], 1);
    assert!(report["system"]["total_bytes"].as_u64().unwrap() > 0);
    assert!(report["processes"][0]["cpu_percent"].is_number(), "{}", report["processes"][0]);

    let args = ["mem", "--json", "--watch", "--interval", "1", "--count", "2"];
    let out = undust(&args, Path::new("/nonexistent"));
    let lines: Vec<serde_json::Value> =
        text(&out.stdout).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[1]["watched_secs"].as_u64() >= Some(1));
}

/// Nothing here can end a process of whoever runs the tests: Undust selects nothing that
/// it has not watched for 15 minutes.
#[test]
fn mem_free_only_previews_unless_told_otherwise() {
    let home = tempfile::tempdir().unwrap();
    add_tools(home.path());
    for args in [&["mem", "free"][..], &["mem", "free", "--dry-run"]] {
        let out = undust(args, home.path());
        let text = text(&out.stdout);
        assert!(out.status.success(), "{text}");
        for expected in [
            "Preview: nothing was changed.",
            "Memory pressure:",
            "Swap used:",
            "Not available yet: Emptying the file cache with 'purge'",
            "--watch 15",
        ] {
            assert!(text.contains(expected), "missing '{expected}' in:\n{text}");
        }
        assert!(!text.contains("[x]"), "{text}");
    }
    assert!(!home.path().join("Library/Application Support/Undust").exists());

    let out = undust(&["mem", "free", "--json"], home.path());
    let plan: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(plan["report_version"], 1);
    assert_eq!(plan["purge"]["available"], false);
    assert!(plan["system"]["total_bytes"].as_u64() > Some(0));
    assert!(plan["candidates"].is_array() && plan["left_alone"].is_array());
}

#[test]
fn mem_free_without_anything_idle_ends_nothing() {
    let home = tempfile::tempdir().unwrap();
    add_tools(home.path());
    for args in [&["mem", "free", "--quick"][..], &["mem", "free", "--yes"]] {
        let out = undust(args, home.path());
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(text(&out.stdout).starts_with("There was nothing to end."), "{args:?}");
    }
    let out = undust(&["mem", "free", "--quick", "--json"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["results"].as_array().map(Vec::len), Some(0));
    assert!(report["before"]["pressure"].is_string() && report["after"].is_object());
    assert!(text(&undust(&["history"], home.path()).stdout).contains("not cleaned anything"));
}

#[test]
fn mem_free_refuses_unclear_orders() {
    let home = tempfile::tempdir().unwrap();
    add_tools(home.path());
    for (args, message) in [
        (&["--only", "helper-1", "--yes"][..], "see 'undust mem free'"),
        (&["--only", "server-1"], "--watch"),
        (&["--dry-run", "--yes"], "cannot be used with"),
        (&["--dry-run", "--quick"], "cannot be used with"),
        (&["--quick", "--only", "server-1"], "cannot be used with"),
        // Quick never uses a command, so this would promise too much.
        (&["--quick", "--allow-commands"], "cannot be used with"),
        (&["--watch", "0"], "not in 1..=60"),
    ] {
        let out = undust(&[&["mem", "free"], args].concat(), home.path());
        assert!(!out.status.success(), "{args:?}");
        assert!(text(&out.stderr).contains(message), "{args:?}: {}", text(&out.stderr));
    }
    assert!(!undust(&["mem", "--watch", "free"], home.path()).status.success());
}

#[test]
fn stats_prints_every_part() {
    let out = undust(&["stats"], Path::new("/nonexistent"));
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in
        ["CPU", "cores: ", "Memory pressure", "Memory used", "Disk free", "Network in", "/s"]
    {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
    assert!(!stdout.contains("unknown"), "{stdout}");
}

/// If this changes on purpose, raise `report_version` if scripts have to change too.
#[test]
fn stats_json_has_a_stable_shape() {
    fn keys(value: &serde_json::Value) -> Vec<&str> {
        let mut keys: Vec<_> = value.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort();
        keys
    }
    let out = undust(&["stats", "--json"], Path::new("/nonexistent"));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        keys(&report),
        ["cpu", "disk", "disk_io", "interval_ms", "load", "memory", "network", "report_version"]
    );
    assert_eq!(keys(&report["load"]), ["fifteen", "five", "one"]);
    assert_eq!(keys(&report["disk_io"]), ["read_per_second", "written_per_second"]);
    assert_eq!(report["report_version"], 1);
    assert!(report["interval_ms"].as_u64() >= Some(500));
    assert_eq!(keys(&report["cpu"]), ["cores_percent", "percent"]);
    let percent = report["cpu"]["percent"].as_f64().unwrap();
    assert!((0.0..=100.0).contains(&percent));
    assert!(report["cpu"]["cores_percent"][0].is_number());
    assert_eq!(keys(&report["disk"]), ["free_bytes", "purgeable_bytes", "total_bytes"]);
    assert!(report["disk"]["free_bytes"].as_u64() <= report["disk"]["total_bytes"].as_u64());
    assert_eq!(keys(&report["network"]), ["received_per_second", "sent_per_second"]);
    assert!(report["network"]["received_per_second"].is_u64());
    // The same as in `undust mem`.
    assert!(report["memory"]["total_bytes"].as_u64() > Some(0));
    assert!(report["memory"]["pressure"].is_string());
    assert!(report["memory"]["swap"]["used_bytes"].is_u64());
    let memory = &report["memory"];
    assert_eq!(
        memory["used_bytes"].as_u64().unwrap() + memory["available_bytes"].as_u64().unwrap(),
        memory["total_bytes"].as_u64().unwrap()
    );

    let args = ["stats", "--json", "--watch", "--interval", "1", "--count", "2"];
    let out = undust(&args, Path::new("/nonexistent"));
    let lines: Vec<serde_json::Value> =
        text(&out.stdout).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[1]["interval_ms"].as_u64() >= Some(1000), "{}", lines[1]);
}

/// Not in a terminal, `undust` alone shows the help as before, so scripts see no change.
#[test]
fn undust_alone_is_the_help_for_scripts() {
    let out = undust(&[], Path::new("/nonexistent"));
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let help = text(&out.stderr);
    assert!(help.contains("Usage: undust [COMMAND]") && help.contains("status"), "{help}");
}

/// If this changes on purpose, raise `report_version` if scripts have to change too.
#[test]
fn status_once() {
    let out = undust(&["status", "--once", "--json"], Path::new("/nonexistent"));
    assert!(out.status.success(), "{}", text(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let mut keys: Vec<_> = report.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "battery",
            "cpu",
            "disk",
            "disk_io",
            "health",
            "interval_ms",
            "load",
            "machine",
            "memory",
            "network",
            "report_version",
            "top_processes"
        ]
    );
    assert!(report["health"]["score"].as_u64() <= Some(100), "{report}");
    assert!(report["health"]["reason"].is_string(), "{report}");
    assert!(report["machine"]["filesystem"].is_string(), "{report}");
    assert_eq!(report["report_version"], 1);
    assert!(report["cpu"]["percent"].is_number(), "{report}");
    assert!(report["battery"].is_null() || report["battery"]["percent"].as_u64() <= Some(100));
    let top = report["top_processes"].as_array().unwrap();
    assert!(!top.is_empty() && top.len() <= 8, "{report}");
    assert!(top[0]["pid"].is_i64() && top[0]["footprint_bytes"].is_u64());

    // Not in a terminal, the live screen is one look in words.
    let out = undust(&["status", "--top", "3"], Path::new("/nonexistent"));
    let stdout = text(&out.stdout);
    for expected in ["CPU", "Memory", "Disk", "Power", "Processes", "Network", "Total  "] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
    assert!(!stdout.contains('\x1b'), "{stdout}");
}

/// A home for `undust lens`. The sizes on the disk depend on the file system, the
/// others do not.
fn home_for_lens() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    for (file, size) in [
        ("code/app/target/debug", 700_000),
        ("code/app/main.rs", 100_000),
        ("code/notes", 50_000),
        ("Documents/taxes.pdf", 400_000),
        ("Library/Caches/com.example/x", 200_000),
        ("Library/Caches/ms-playwright/x", 90_000),
        ("a.zip", 40_000),
        ("b.zip", 20_000),
    ] {
        let path = home.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![1; size]).unwrap();
        // Before that, macOS does not know the size on the disk.
        fs::File::open(path).unwrap().sync_all().unwrap();
    }
    home
}

/// If this changes on purpose, copy the new text from the failure, and raise
/// `report_version` if scripts have to change too.
#[test]
fn lens_json_matches_the_snapshot() {
    let home = home_for_lens();
    let out = undust(&["lens", "--json", "--depth", "2", "--top", "3"], home.path());
    assert!(out.status.success(), "{}", text(&out.stderr));
    let mut report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["apfs_clones_detected"], cfg!(target_os = "macos"));

    /// Replaces what differs between machines, after checking it.
    fn normalise(node: &mut serde_json::Value, home: &str) {
        if let Some(path) = node["path"].as_str() {
            node["path"] = path.replacen(home, "~", 1).into();
        }
        let allocated = node["allocated_bytes"].as_u64().unwrap();
        assert!(allocated >= node["logical_bytes"].as_u64().unwrap(), "{node}");
        node["allocated_bytes"] = "checked".into();
        let mut inside = 0;
        for child in node["children"].as_array_mut().unwrap() {
            inside += child["allocated_bytes"].as_u64().unwrap();
            normalise(child, home);
        }
        assert!(inside <= allocated, "{node}");
    }
    let real = home.path().canonicalize().unwrap();
    report["tree"]["name"] = "home".into();
    normalise(&mut report["tree"], real.to_str().unwrap());
    for key in ["apfs_clones_detected", "full_disk_access"] {
        report[key] = "checked".into();
    }
    // As values, because the order of the keys means nothing.
    let before: serde_json::Value =
        serde_json::from_str(include_str!("snapshots/lens.json")).unwrap();
    assert_eq!(report, before, "{}", serde_json::to_string_pretty(&report).unwrap());
}

#[test]
fn lens_prints_a_tree() {
    let home = home_for_lens();
    let out = undust(&["lens"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in [
        "8 files in 9 folders",
        "%  code/\n",
        "%    app/\n",
        "Documents/  [stays: refused by the path guard: ~/Documents is protected]\n",
        "%    taxes.pdf\n",
        "Nothing was changed.",
    ] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
    assert!(!stdout.contains("main.rs"), "too deep:\n{stdout}");

    let folder = home.path().join("Library/Caches");
    let out = undust(&["lens", folder.to_str().unwrap(), "--top", "1"], home.path());
    let stdout = text(&out.stdout);
    assert!(stdout.contains("com.example/\n") && stdout.contains("(1 other)\n"), "{stdout}");
    let out = undust(&["lens", folder.to_str().unwrap()], home.path());
    assert!(text(&out.stdout).contains("ms-playwright/  [stays: "), "{}", text(&out.stdout));

    for args in [&["lens", "/nonexistent"][..], &["lens", "--top", "0"], &["lens", "--depth", "0"]]
    {
        assert!(!undust(args, home.path()).status.success(), "{args:?}");
    }
}

/// Example.app with something of every kind, and files of an app that is gone.
fn home_with_an_app() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let info = "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key>\
         <string>com.example.undust-test</string><key>CFBundleShortVersionString</key>\
         <string>1.2</string></dict></plist>";
    for (file, text) in [
        ("Applications/Undust Example.app/Contents/Info.plist", info),
        ("Library/Caches/com.example.undust-test/x", "x"),
        ("Library/Preferences/com.example.undust-test.plist", "x"),
        ("Library/Application Support/Undust Example/x", "x"),
        ("Library/Cookies/com.example.undust-test.binarycookies", "x"),
        ("Library/Caches/com.gone.undust-test/x", "x"),
    ] {
        let path = home.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    home
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() { out.extend(files(&path)) } else { out.push(path) }
    }
    out.sort();
    out
}

#[test]
fn uninstall_lists_and_previews_without_changing_anything() {
    let home = home_with_an_app();
    let before = files(home.path());

    let out = undust(&["uninstall", "--list"], home.path());
    assert!(out.status.success(), "{}", text(&out.stderr));
    let line = text(&out.stdout).lines().find(|line| line.contains("Undust Example")).unwrap();
    assert!(line.contains("com.example.undust-test") && line.contains("1.2"), "{line}");
    let out = undust(&["uninstall", "--list", "--json"], home.path());
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let apps = list.as_array().unwrap();
    assert!(apps.iter().any(|app| app["bundle_id"] == "com.example.undust-test"));

    // A dry run is also what happens without any flag.
    let flags =
        [vec!["uninstall", "undust example", "--dry-run"], vec!["uninstall", "Undust Example"]];
    for args in flags {
        let out = undust(&args, home.path());
        let stdout = text(&out.stdout);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let (moves, rest) = stdout.split_once("Stays, unless").unwrap();
        let (optional, never) = rest.split_once("Always stays").unwrap();
        for (part, expected) in [
            (moves, "Would uninstall Undust Example 1.2 (com.example.undust-test)"),
            // Only the app: leftovers move when they are named, exact matches too.
            (moves, "To the Trash: 1 item"),
            (moves, "Applications/Undust Example.app"),
            (optional, "Exact: recommended"),
            (optional, "Library/Caches/com.example.undust-test"),
            (optional, "Library/Preferences/com.example.undust-test.plist"),
            (optional, "Name only"),
            (optional, "Library/Application Support/Undust Example"),
            (never, "Library/Cookies/com.example.undust-test.binarycookies"),
            (never, "path guard"),
            (never, "Nothing was changed."),
        ] {
            assert!(part.contains(expected), "missing '{expected}' in:\n{stdout}");
        }
        assert!(!stdout.contains("com.gone"), "{stdout}");
        let last = if cfg!(target_os = "macos") {
            "Do it with: undust uninstall 'Undust Example' --yes"
        } else {
            "would refuse to uninstall Undust Example now: cannot tell whether it is running"
        };
        assert!(stdout.contains(last), "{stdout}");
    }

    let out = undust(&["uninstall", "--orphans"], home.path());
    let stdout = text(&out.stdout);
    assert!(stdout.contains("\ncom.gone.undust-test\n"), "{stdout}");
    assert!(!stdout.contains("com.example.undust-test"), "{stdout}");
    assert_eq!(files(home.path()), before);
}

#[test]
fn uninstall_refuses_what_it_should() {
    let home = home_with_an_app();
    let before = files(home.path());
    let include = |path: &str| home.path().join(path).display().to_string();
    let foreign = include("Library/Caches/com.gone.undust-test");
    let cookies = include("Library/Cookies/com.example.undust-test.binarycookies");
    for (args, why) in [
        (vec!["uninstall"], "required"),
        (vec!["uninstall", "No Such App"], "no installed app is called"),
        (vec!["uninstall", "Undust Example", "--yes", "--dry-run"], "cannot be used with"),
        (
            vec!["uninstall", "Undust Example", "--yes", "--include", &foreign],
            "not found as a leftover",
        ),
        (vec!["uninstall", "Undust Example", "--yes", "--include", &cookies], "has to stay"),
        (vec!["uninstall", "--orphans", "--yes"], "nothing is selected"),
    ] {
        let out = undust(&args, home.path());
        assert!(!out.status.success(), "{args:?}");
        assert!(text(&out.stderr).contains(why), "{args:?}: {}", text(&out.stderr));
    }
    // Undust only removes an app if it can tell that it does not run.
    #[cfg(not(target_os = "macos"))]
    {
        let out = undust(&["uninstall", "Undust Example", "--yes"], home.path());
        assert!(!out.status.success());
        assert!(text(&out.stderr).contains("cannot tell whether it is running"));
    }
    let left: Vec<_> =
        files(home.path()).into_iter().filter(|f| !f.ends_with("journal.jsonl")).collect();
    assert_eq!(left, before);
}

#[test]
fn dev_lists_caches_by_app_and_commands_without_starting_them() {
    let home = home_with_brew();
    for dir in ["Library/Developer/Xcode/DerivedData/App", ".gradle/caches", ".ollama/models"] {
        fs::create_dir_all(home.path().join(dir)).unwrap();
        fs::write(home.path().join(dir).join("x"), [1; 9000]).unwrap();
    }
    let out = undust(&["dev", "--items"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in [
        "Xcode ",
        "xcode.derived_data",
        "DerivedData/App",
        "gradle.caches",
        "just now",
        "brew cleanup --prune=all",
        "Not installed: ",
        "not undoable",
        "No tool was started.",
    ] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
    assert!(!stdout.contains("ollama"), "{stdout}");

    let out = undust(&["dev", "--json"], home.path());
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let brew = list["tools"].as_array().unwrap().iter().find(|t| t["tool"] == "brew").unwrap();
    assert_eq!((&brew["undoable"], &brew["worth_asking"]), (&false.into(), &true.into()));
}

#[test]
fn dev_cleans_only_developer_rules_and_only_when_told_to() {
    let home = home_with_brew();
    let app = home.path().join("Library/Developer/Xcode/DerivedData/App/x");
    fs::create_dir_all(app.parent().unwrap()).unwrap();
    fs::write(&app, [1; 9000]).unwrap();
    let log = add_old_log(home.path());

    let out = undust(&["dev", "--dry-run"], home.path());
    let stdout = text(&out.stdout);
    assert!(stdout.contains("Preview: nothing was changed."), "{stdout}");
    assert!(stdout.contains("xcode.derived_data") && !stdout.contains("user.old_logs"), "{stdout}");
    let out = undust(&["dev", "--rule", "user.old_logs", "--yes"], home.path());
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("not about developer tools"));
    let out = undust(&["dev", "--rule", "homebrew.cache", "--yes"], home.path());
    assert!(text(&out.stderr).contains("--allow-commands"));

    let mut out = undust(&["dev", "--tier", "2", "--yes"], home.path());
    // The real `xcrun` of another test starts it for a moment, and then Undust is right
    // to leave Xcode's files alone.
    for _ in 0..60 {
        if !text(&out.stdout).contains("xcodebuild is running") {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
        out = undust(&["dev", "--tier", "2", "--yes"], home.path());
    }
    assert!(!home.path().join("brew-ran").exists() && log.exists());
    // Without a list of open files, as on Linux, nothing may move.
    assert_eq!(app.exists(), !cfg!(target_os = "macos"), "{}", text(&out.stdout));
}

#[test]
fn models_are_listed_and_removed_one_by_one() {
    let home = tempfile::tempdir().unwrap();
    for model in ["org/Tiny", "org/Other"] {
        let dir = home.path().join(".lmstudio/models").join(model);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("x.gguf"), [1; 9000]).unwrap();
    }
    let before = snapshot(home.path());
    let out = undust(&["models"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in
        ["LM Studio: ", "lm-studio:org/Tiny", "undoable", "Not found on this Mac: Hugging Face"]
    {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
    let out = undust(&["models", "--json"], home.path());
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(list["stores"][1]["models"][0]["name"], "org/Other");

    let out = undust(&["models", "remove", "nope"], home.path());
    assert!(!out.status.success() && text(&out.stderr).contains("there is no model 'nope'"));
    let out = undust(&["models", "remove", "org/Tiny"], home.path());
    assert!(text(&out.stdout).starts_with("Preview: nothing was changed."));
    assert_eq!(snapshot(home.path()), before);

    let out = undust(&["models", "rm", "org/Tiny", "--yes"], home.path());
    let tiny = home.path().join(".lmstudio/models/org/Tiny");
    assert_eq!(tiny.exists(), !cfg!(target_os = "macos"), "{}", text(&out.stdout));
    assert!(home.path().join(".lmstudio/models/org/Other/x.gguf").exists());
}

/// The harmless EICAR file, put together here so that no scanner stumbles over this
/// one.
fn home_with_a_test_file() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().canonicalize().unwrap().join("Documents/samples/test.com");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let eicar = [r"X5O!P%@AP[4\PZX54(P^)7CC)7}$EICAR-", "STANDARD-ANTIVIRUS-", "TEST-FILE!$H+H*"];
    fs::write(&file, eicar.concat()).unwrap();
    fs::write(file.with_file_name("notes.txt"), "undust-example").unwrap();
    (home, file)
}

#[test]
fn malware_scan_explains_what_it_found_and_changes_nothing() {
    let (home, file) = home_with_a_test_file();
    let before = files(home.path());
    let folder = file.parent().unwrap().to_str().unwrap();
    let out = undust(&["malware", "scan", "--path", folder], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in [
        "Known threat (1)\n  test.com  (file, 100 points)",
        "EICAR test file. It is harmless",
        "Rules: ",
        // On a Mac, Apple's rules know the file too.
        "undust_eicar_test_file",
        // The user's documents are off limits, whatever a rule says.
        "Has to stay: ",
        "~/Documents is protected",
        "Checked 2 items with 2 files.",
        "Undust's rules: ",
        "last updated 20",
        "Nothing was changed.",
    ] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }

    let out = undust(&["malware", "scan", "--json", "--path", folder], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let finding = &report["findings"][0];
    assert_eq!((&finding["level"], &finding["score"]), (&"known_bad".into(), &100.into()));
    let hits = finding["hits"].as_array().unwrap();
    assert!(hits.iter().any(|hit| hit["rule"]["name"] == "undust_eicar_test_file"), "{hits:?}");
    assert!(finding["steps"][0]["blocked"].is_string());
    assert_eq!(report["rules"][0]["origin"], "undust");
    assert_eq!(files(home.path()), before);
}

#[test]
fn malware_scan_uses_the_rules_in_a_folder() {
    let (home, file) = home_with_a_test_file();
    let folder = file.parent().unwrap().to_str().unwrap();
    let rules = tempfile::tempdir().unwrap();
    let own = rules.path().to_str().unwrap();
    let rule = "rule mine { strings: $a = \"undust-example\" condition: $a }";
    fs::write(rules.path().join("a.yar"), rule).unwrap();
    let out = undust(&["malware", "scan", "--rules", own, "--path", folder], home.path());
    let stdout = text(&out.stdout);
    assert!(stdout.contains("notes.txt") && stdout.contains("Rules: mine"), "{stdout}");
    assert!(stdout.contains("Your rules: 1 rules"), "{stdout}");
    assert!(!stdout.contains("undust_eicar_test_file"), "Undust's rules are not used: {stdout}");

    let out = undust(&["malware", "rules", "--rules", own], home.path());
    assert!(text(&out.stdout).contains("mine"), "{}", text(&out.stdout));
    fs::write(rules.path().join("b.yar"), "rule broken {").unwrap();
    let out = undust(&["malware", "rules", "--rules", own], home.path());
    assert!(!out.status.success() && text(&out.stderr).contains("b.yar"), "{}", text(&out.stderr));

    let out = undust(&["malware", "rules", "--json"], home.path());
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(list["rules"].as_array().unwrap().len() > 10);
    assert_eq!(list["warnings"].as_array().unwrap().len(), 0, "{}", list["warnings"]);
}

#[test]
fn malware_remove_needs_consent_and_only_takes_what_the_scan_found() {
    let (home, protected) = home_with_a_test_file();
    let real = home.path().canonicalize().unwrap();
    let file = real.join("samples/test.com");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::copy(&protected, &file).unwrap();
    let notes = protected.with_file_name("notes.txt");
    let before = files(home.path());
    let remove = |item: &Path, more: &[&str]| {
        let look = ["--path", real.to_str().unwrap()];
        let args = [&["malware", "remove", item.to_str().unwrap()], &look[..], more].concat();
        undust(&args, home.path())
    };
    for more in [&[][..], &["--dry-run"]] {
        let out = remove(&file, more);
        let stdout = text(&out.stdout);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(stdout.contains("Would move to the Trash: 1 item"), "{stdout}");
        assert!(stdout.contains("Nothing was changed."), "{stdout}");
    }
    for (item, why) in [
        (protected.as_path(), "has to stay"),
        (&notes, "did not offer to remove"),
        (Path::new("/etc/hosts"), "did not offer to remove"),
        (&real, "did not offer to remove"),
    ] {
        let out = remove(item, &["--yes"]);
        assert!(!out.status.success(), "{item:?}");
        assert!(text(&out.stderr).contains(why), "{item:?}: {}", text(&out.stderr));
    }
    assert!(!remove(&file, &["--yes", "--dry-run"]).status.success());
    assert!(!undust(&["malware", "remove", "--yes"], home.path()).status.success());
    assert_eq!(files(home.path()), before);

    let out = remove(&file, &["--yes"]);
    if cfg!(target_os = "macos") {
        assert!(out.status.success(), "{}{}", text(&out.stdout), text(&out.stderr));
        assert!(!file.exists() && text(&out.stdout).contains("undust undo "));
        let out = undust(&["undo", "last"], home.path());
        assert!(out.status.success() && file.exists(), "{}", text(&out.stderr));
    } else {
        // Undust cannot tell whether anybody uses it.
        assert!(!out.status.success() && file.exists());
        assert!(text(&out.stdout).contains("cannot tell whether it is in use"));
    }
    assert!(protected.exists() && notes.exists());
}

/// Undust contains the texts that its rules look for, but not in plain form.
#[test]
fn malware_scan_does_not_suspect_undust() {
    let home = tempfile::tempdir().unwrap();
    let args = ["malware", "scan", "--path", env!("CARGO_BIN_EXE_undust")];
    let out = undust(&args, home.path());
    assert!(text(&out.stdout).contains("Nothing found."), "{}", text(&out.stdout));
}

/// Three copies of one file, two of another, and private ones that nobody asked for.
fn home_with_duplicates() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    for (file, byte, days) in [
        ("Documents/film.mov", 1, 30),
        ("Downloads/film (1).mov", 1, 20),
        ("Movies/film.mov", 1, 10),
        ("Documents/x.zip", 2, 5),
        ("Downloads/x.zip", 2, 6),
        ("Documents/other.zip", 3, 5),
        ("Library/Mail/film.mov", 1, 30),
        (".ssh/film.mov", 1, 30),
        ("Pictures/Photos.photoslibrary/film.mov", 1, 30),
    ] {
        let path = home.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![byte; 200_000]).unwrap();
        let changed = SystemTime::now() - Duration::from_secs(days * 86_400);
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_times(fs::FileTimes::new().set_accessed(changed).set_modified(changed)).unwrap();
        // Before that, macOS does not know the size on the disk.
        file.sync_all().unwrap();
    }
    home
}

#[test]
fn dupes_are_listed_and_previewed_without_changing_anything() {
    let home = home_with_duplicates();
    let folder = home.path().to_str().unwrap();
    let before = snapshot(home.path());
    let run = |args: &[&str]| {
        let out = undust(&[&["dupes", folder, "--min-size", "100kB"], args].concat(), home.path());
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
        text(&out.stdout).to_string()
    };

    let list = run(&[]);
    for expected in [
        "5 files in 2 group(s)",
        "3 × 200.0 kB",
        "Downloads/film (1).mov",
        "Not looked into, because programs or apps manage them (2):",
        "Photos.photoslibrary",
        "Nothing was changed.",
    ] {
        assert!(list.contains(expected), "missing '{expected}' in:\n{list}");
    }
    assert!(!list.contains("Mail") && !list.contains(".ssh") && !list.contains("other.zip"));

    let report: serde_json::Value = serde_json::from_str(&run(&["--json"])).unwrap();
    assert_eq!(report["report_version"], 1);
    let groups = report["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["files"].as_array().unwrap().len(), 3);
    assert_eq!(groups[0]["logical_bytes"], 200_000);
    let gain = groups[0]["reclaimable_bytes"].as_u64().unwrap();
    assert!((400_000..600_000).contains(&gain), "{gain}");
    assert_eq!(groups[0]["files"][0]["kept_because"], serde_json::Value::Null);

    let preview = run(&["--keep", "newest"]);
    assert!(preview.starts_with("Preview: nothing was changed."), "{preview}");
    let plan: serde_json::Value =
        serde_json::from_str(&run(&["--keep", "newest", "--json", "--dry-run"])).unwrap();
    // Without a list of open files, as on Linux, nothing may move.
    let key = if cfg!(target_os = "macos") { "files" } else { "skipped" };
    let mut names: Vec<_> = plan[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| Path::new(file["path"].as_str().unwrap()))
        .map(|path| path.strip_prefix(home.path().canonicalize().unwrap()).unwrap().to_owned())
        .collect();
    names.sort();
    let expected = ["Documents/film.mov", "Downloads/film (1).mov", "Downloads/x.zip"];
    assert_eq!(names, expected.map(PathBuf::from));

    let nothing = run(&["--keep-in", home.path().join("Pictures").to_str().unwrap(), "--yes"]);
    assert!(nothing.contains("no copies to select"), "{nothing}");
    assert_eq!(snapshot(home.path()), before);
}

#[test]
fn dupes_and_large_refuse_what_they_should() {
    let home = home_with_duplicates();
    let path = |relative: &str| home.path().join(relative).to_str().unwrap().to_string();
    let (documents, film, mail) =
        (path("Documents"), path("Documents/film.mov"), path("Library/Mail/film.mov"));
    let (movies, downloads) = (path("Movies/film.mov"), path("Downloads/film (1).mov"));
    let (all, ssh) = (path(""), path(".ssh"));
    let before = snapshot(home.path());
    let picks = |files: &[&String]| -> Vec<String> {
        files.iter().flat_map(|file| ["--pick".to_string(), file.to_string()]).collect()
    };
    let small = ["--min-size", "1kB", "--yes"].map(String::from).to_vec();
    let cases: Vec<(Vec<String>, &str)> = vec![
        (vec!["dupes".into(), all.clone(), "--yes".into()], "--keep"),
        (vec!["large".into(), all.clone(), "--yes".into()], "--pick"),
        (vec!["dupes".into(), "/etc".into()], "/etc is protected"),
        (vec!["dupes".into(), ssh], "protected"),
        (vec!["large".into(), path("Library")], "protected"),
        (vec!["dupes".into(), all.clone(), "--similar-images".into()], "cannot find similar"),
        (vec!["dupes".into()], "required"),
        (vec!["large".into(), documents, "--older-than".into(), "1h".into()], "days, weeks"),
        (
            [
                vec!["dupes".into(), all.clone()],
                small.clone(),
                picks(&[&film, &movies, &downloads]),
            ]
            .concat(),
            "one copy has to stay",
        ),
        ([vec!["dupes".into(), all.clone()], small.clone(), picks(&[&mail])].concat(), "not in"),
        ([vec!["large".into(), all], small, picks(&[&film, &mail])].concat(), "not in the list"),
    ];
    for (args, expected) in cases {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = undust(&args, home.path());
        let stderr = text(&out.stderr);
        assert!(!out.status.success(), "{args:?}");
        assert!(stderr.contains(expected), "{args:?}: missing '{expected}' in: {stderr}");
    }
    assert_eq!(snapshot(home.path()), before);
}

#[test]
fn dupes_and_large_move_only_what_was_selected() {
    let home = home_with_duplicates();
    let folder = home.path().to_str().unwrap();
    let exists = |file: &str| home.path().join(file).exists();
    let stays = !cfg!(target_os = "macos");

    let args = ["dupes", folder, "--min-size", "1kB", "--keep", "oldest", "--yes"];
    let out = undust(&args, home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for file in ["Documents/film.mov", "Downloads/x.zip", "Documents/other.zip"] {
        assert!(exists(file), "{file}");
    }
    for file in ["Movies/film.mov", "Downloads/film (1).mov", "Documents/x.zip"] {
        assert_eq!(exists(file), stays, "{file}: {stdout}");
    }
    if stays {
        assert!(stdout.contains("cannot tell whether it is in use"), "{stdout}");
    } else {
        assert!(stdout.contains("Moved 3 files") && stdout.contains("empty the Trash"), "{stdout}");
        let out = undust(&["undo", "last"], home.path());
        assert!(out.status.success(), "{}", text(&out.stdout));
        assert!(exists("Documents/x.zip") && exists("Movies/film.mov"));
    }

    let other = home.path().join("Documents/other.zip");
    let pick = ["large", folder, "--min-size", "1kB", "--pick", other.to_str().unwrap()];
    let out = undust(&[&pick[..], &["--yes", "--json"]].concat(), home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["space_returns"], "when_trash_is_emptied");
    assert_eq!(report["moved"].as_array().unwrap().len(), usize::from(!stays));
    assert_eq!(exists("Documents/other.zip"), stays);
    if !stays {
        assert!(undust(&["undo", "last"], home.path()).status.success());
        assert!(exists("Documents/other.zip"));
    }
}

#[test]
fn large_lists_by_size_and_says_how_it_knows_the_last_use() {
    let home = home_with_duplicates();
    fs::write(home.path().join("Movies/big.mov"), vec![4; 3_000_000]).unwrap();
    fs::File::open(home.path().join("Movies/big.mov")).unwrap().sync_all().unwrap();
    let folder = home.path().to_str().unwrap();
    let before = snapshot(home.path());
    let out = undust(&["large", folder, "--min-size", "0.1MB", "--top", "2"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in ["7 files of 100.0 kB or more", "big.mov", "5 files more", "changed just now"] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
    let out = undust(&["large", folder, "--json", "--older-than", "1y"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((&report["unused_for_days"], &report["matching_files"]), (&365.into(), &0.into()));
    assert_eq!(report["min_bytes"], 1_000_000);
    assert_eq!(snapshot(home.path()), before);
}

fn fake_app(home: &Path, name: &str, id: &str, more: &str) {
    let folder = home.join(format!("Applications/{name}.app/Contents"));
    fs::create_dir_all(&folder).unwrap();
    let info = format!(
        "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{id}</string>\
         <key>CFBundleShortVersionString</key><string>1.2</string>{more}</dict></plist>"
    );
    fs::write(folder.join("Info.plist"), info).unwrap();
}

/// The feed does not exist, so trying it would show up as a problem.
#[test]
fn updates_stays_offline_unless_asked() {
    let home = tempfile::tempdir().unwrap();
    let feed = "<key>SUFeedURL</key><string>https://undust-test.example/feed.xml</string>";
    fake_app(home.path(), "UndustPaint", "com.example.undust-paint", feed);
    let out = undust(&["updates"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in [
        "has not looked for new versions yet",
        "Not checked yet",
        "UndustPaint ",
        "undust updates --online",
        "downloads and installs no app",
    ] {
        assert!(stdout.contains(expected), "missing {expected:?} in:\n{stdout}");
    }
    assert!(!home.path().join("Library").exists(), "nothing is written");

    let out = undust(&["updates", "--json"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(report["checked_at_unix_ms"].is_null());
    let apps = report["apps"].as_array().unwrap();
    let app = apps.iter().find(|app| app["name"] == "UndustPaint").unwrap();
    assert_eq!((&app["status"], &app["channel"]), (&"not_checked".into(), &"sparkle".into()));
    assert_eq!(app["version"], "1.2");
}

#[test]
fn extensions_needs_the_consent_to_read_profiles() {
    let home = tempfile::tempdir().unwrap();
    let id = "a".repeat(32);
    let profile = home.path().join("Library/Application Support/Google/Chrome/Default");
    fs::create_dir_all(&profile).unwrap();
    fs::write(
        profile.join("Preferences"),
        format!(
            r#"{{"extensions": {{"settings": {{"{id}": {{"location": 7, "manifest":
               {{"name": "Shop Helper", "version": "4", "permissions": ["tabs", "<all_urls>"]}}}}}}}}}}"#
        ),
    )
    .unwrap();

    let out = undust(&["extensions"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(stdout.contains("not checked") && stdout.contains("--read-profiles"), "{stdout}");
    assert!(!stdout.contains("Shop Helper"));

    let out = undust(&["extensions", "--read-profiles"], home.path());
    let stdout = text(&out.stdout);
    for expected in [
        "Chrome, Default",
        "Shop Helper 4  on",
        "Installed by a policy",
        "- Read and change every page you open",
        "- See the addresses of your open tabs",
        "Only the browser can remove an extension",
    ] {
        assert!(stdout.contains(expected), "missing {expected:?} in:\n{stdout}");
    }
}

#[test]
fn privacy_lists_traces_and_takes_one_at_a_time() {
    let home = tempfile::tempdir().unwrap();
    for file in [".zsh_history", ".bash_history"] {
        fs::write(home.path().join(file), "ls\n").unwrap();
    }
    let id = "privacy.zsh_history:.zsh_history";
    let out = undust(&["privacy"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in [
        "What apps may do",
        "Input monitoring: See what you type in every app",
        "tidying, not protection",
        "Shell history (zsh)",
        &format!("undust privacy remove {id}"),
        "add --read-profiles",
        "Nothing was changed.",
    ] {
        assert!(stdout.contains(expected), "missing {expected:?} in:\n{stdout}");
    }

    let several = ["privacy", "remove", id, "privacy.bash_history:.bash_history"];
    assert!(!undust(&several, home.path()).status.success());
    let out = undust(&["privacy", "remove", ".zshrc", "--yes"], home.path());
    assert!(text(&out.stderr).contains("there is no '.zshrc' in the list"));
    // Linux cannot tell what is in use, so nothing moves there.
    if !cfg!(target_os = "macos") {
        let out = undust(&["privacy", "remove", id, "--yes"], home.path());
        assert!(!out.status.success());
        assert!(text(&out.stderr).contains("cannot tell whether it is in use"));
    }
    assert!(home.path().join(".zsh_history").exists());
}

#[test]
fn schedule_is_set_shown_and_turned_off() {
    let home = fake_home();
    let run = |args: &[&str]| {
        let out = undust(&[&["schedule"], args].concat(), home.path());
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
        text(&out.stdout).to_string()
    };
    let show = run(&["show"]);
    assert!(show.starts_with("Scheduled checks: off\n"), "{show}");
    assert!(show.contains("never cleans anything"), "{show}");
    assert!(!home.path().join("Library/Application Support/Undust").exists());

    let monthly = run(&["set", "monthly", "--on", "31", "--at", "9:05"]);
    for expected in [
        "every month on day 31 at 09:05, or the last day of a shorter month\nNext: 20",
        "Checks: Smart Scan summary, disk space below 20.0 GB\n",
    ] {
        assert!(monthly.contains(expected), "missing '{expected}' in:\n{monthly}");
    }
    let weekly = run(&[
        "set",
        "weekly",
        "--on",
        "Fri",
        "--check",
        "disk",
        "--check",
        "malware",
        "--low-disk",
        "50",
    ]);
    assert!(weekly.starts_with("Scheduled checks: every Friday at 09:05\n"), "{weekly}");
    assert!(weekly.contains("Checks: disk space below 50.0 GB, malware\n"), "{weekly}");

    let status: serde_json::Value = serde_json::from_str(&run(&["show", "--json"])).unwrap();
    assert_eq!(status["schedule"]["frequency"], "weekly");
    assert_eq!(status["schedule"]["time"], "09:05");
    assert_eq!(status["schedule"]["day_of_month"], 31, "remembered");
    assert_eq!(status["schedule"]["checks"]["smart_scan"], false);
    let next = Duration::from_millis(status["next_run_unix_ms"].as_u64().unwrap());
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap();
    assert!(next > now && next - now < Duration::from_secs(8 * 24 * 3600));

    let off: serde_json::Value = serde_json::from_str(&run(&["off", "--json"])).unwrap();
    assert_eq!(off["schedule"]["frequency"], "off");
    assert!(off["next_run_unix_ms"].is_null());
}

#[test]
fn schedule_refuses_what_makes_no_sense() {
    let home = fake_home();
    for (args, problem) in [
        (&["daily", "--on", "monday"][..], "'weekly' or 'monthly'"),
        (&["weekly", "--on", "5"], "not a day of the week"),
        (&["weekly", "--on", "t"], "not a day of the week"),
        (&["monthly", "--on", "32"], "not a day of the month"),
        (&["monthly", "--on", "monday"], "not a day of the month"),
        (&["daily", "--at", "25:00"], "not a time"),
        (&["daily", "--low-disk", "0"], "0"),
        (&["daily", "--check", "clean"], "clean"),
        (&["hourly"], "hourly"),
    ] {
        let out = undust(&[&["schedule", "set"], args].concat(), home.path());
        assert!(!out.status.success(), "{args:?}");
        assert!(text(&out.stderr).contains(problem), "{args:?}: {}", text(&out.stderr));
    }
    assert!(!home.path().join("Library/Application Support/Undust").exists());
}

#[test]
fn schedule_run_now_only_looks() {
    let home = home_with_every_category();
    add_tools(home.path());
    let every = ["--check", "scan", "--check", "disk", "--check", "memory", "--check", "malware"];
    let set = undust(&[&["schedule", "set", "daily"], &every[..]].concat(), home.path());
    assert!(set.status.success(), "{}", text(&set.stderr));

    let before = snapshot(home.path());
    let out = undust(&["schedule", "run-now"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{stdout}{}", text(&out.stderr));
    for expected in [
        "Smart Scan",
        "could be cleaned",
        "Disk space",
        "Memory pressure",
        "Malware",
        "Nothing was changed.",
    ] {
        assert!(stdout.contains(expected), "missing '{expected}' in:\n{stdout}");
    }
    let json = undust(&["schedule", "run-now", "--json"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert!(report["smart_scan"]["done"]["reclaimable_bytes"].as_u64().unwrap() > 0);
    assert!(report["disk_space"]["done"]["free_bytes"].as_u64().is_some());
    assert_eq!(report["malware"]["done"]["known_threats"], 0);
    assert_eq!(snapshot(home.path()), before, "nothing changed, not even the schedule");
    assert!(!home.path().join("brew-ran").exists());
}

#[test]
fn coverage_counts_what_is_mapped_and_lists_the_gaps() {
    let home = tempfile::tempdir().unwrap();
    let out = undust(&["coverage"], home.path());
    let stdout = text(&out.stdout);
    assert!(out.status.success(), "{}", text(&out.stderr));
    for expected in ["What Mole V1.42.0 cleans", "  Developer ", "  3. Browsers ", "  Total "] {
        assert!(stdout.contains(expected), "missing {expected:?} in:\n{stdout}");
    }
    assert!(!stdout.contains(": missing"), "{stdout}");
    assert!(
        text(&undust(&["coverage", "--gaps"], home.path()).stdout).contains("Optimize: missing")
    );

    let json = |args: &[&str]| -> serde_json::Value {
        serde_json::from_slice(&undust(args, home.path()).stdout).unwrap()
    };
    let all = json(&["coverage", "--gaps", "--json"]);
    for list in ["mole", "audit"] {
        let list = &all["lists"][list];
        let number = |of: &serde_json::Value, name: &str| of[name].as_u64().unwrap();
        assert_eq!(
            number(list, "total"),
            number(list, "mapped")
                + number(list, "partly")
                + number(list, "gap")
                + number(list, "left_out")
        );
        for section in list["sections"].as_array().unwrap() {
            let missing =
                number(section, "partly") + number(section, "gap") + number(section, "left_out");
            assert_eq!(section["gaps"].as_array().unwrap().len() as u64, missing);
        }
    }
    assert!(json(&["coverage", "--json"])["lists"]["mole"]["sections"][0].get("gaps").is_none());
}

#[test]
fn kept_shows_sizes_of_what_no_command_cleans() {
    let home = fake_home();
    let photo = home.path().join("Library/Messages/Attachments/0a/photo.heic");
    let trashed = home.path().join(".Trash/old.mov");
    for path in [&photo, &trashed] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1; 300_000]).unwrap();
    }
    let out = undust(&["kept"], home.path());
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert!(stdout.ends_with("Nothing was changed.\n"), "{stdout}");
    let line = stdout.lines().find(|line| line.starts_with("Attachments in Messages: ")).unwrap();
    assert!(line.contains("personal"), "{line}");
    assert!(stdout.contains("Library/Messages/Attachments\n"), "{stdout}");

    let out = undust(&["kept", "--json"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let places = report["places"].as_array().unwrap();
    let messages = places.iter().find(|p| p["name"] == "Attachments in Messages").unwrap();
    assert_eq!(
        (&messages["tier"], &messages["bundle_id"]),
        (&3.into(), &"com.apple.MobileSMS".into())
    );

    // The Trash and backups have rules, so that a scan shows them, but only for that.
    for rule in ["user.trash", "ios.device_backups", "privacy.recent_items"] {
        let out = undust(&["clean", "--yes", "--rule", rule], home.path());
        assert!(!out.status.success(), "{rule}");
        assert!(text(&out.stderr).contains("is tier 3"), "{}", text(&out.stderr));
    }
    let out = undust(&["scan", "--rule", "user.trash", "--items"], home.path());
    assert!(text(&out.stdout).contains(".Trash/old.mov"), "{}", text(&out.stdout));
    assert!(photo.exists() && trashed.exists());
}

#[test]
fn a_rule_turned_off_moves_nothing_until_it_is_turned_on() {
    let home = fake_home();
    let log = add_old_log(home.path());
    let out = undust(&["rules", "disable", "no.such_rule"], home.path());
    assert!(!out.status.success() && text(&out.stderr).contains("no rule named"));

    let out = undust(&["rules", "disable", "user.old_logs"], home.path());
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("undust rules enable user.old_logs"));
    let list = undust(&["rules", "list"], home.path());
    let line =
        text(&list.stdout).lines().find(|l| l.trim_start().starts_with("user.old_logs ")).unwrap();
    assert!(line.contains("turned off on this Mac"), "{line}");

    let out = undust(&["clean", "--yes", "--json", "--rule", "user.old_logs"], home.path());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["moved_items"], 0, "{report}");
    assert!(log.exists());
    let out = undust(&["scan", "--json", "--rule", "user.old_logs"], home.path());
    assert!(text(&out.stdout).contains("user.old_logs is turned off"), "{}", text(&out.stdout));

    let out = undust(&["rules", "enable", "user.old_logs"], home.path());
    assert!(text(&out.stdout).contains("Turned user.old_logs on again"));
    let list = undust(&["rules", "list"], home.path());
    assert!(!text(&list.stdout).contains("turned off on this Mac"));
    let out = undust(&["scan", "--json", "--rule", "user.old_logs"], home.path());
    assert!(!text(&out.stdout).contains("turned off"), "{}", text(&out.stdout));
}

#[test]
fn the_folder_of_sweep_moves_before_any_command_reads_it() {
    let home = fake_home();
    let log = add_old_log(home.path());
    let out = undust(&["rules", "disable", "user.old_logs"], home.path());
    assert!(out.status.success(), "{}", text(&out.stderr));
    // As Sweep 0.1.x left it.
    let support = home.path().join("Library/Application Support");
    fs::rename(support.join("Undust"), support.join("Sweep")).unwrap();

    let out = undust(&["clean", "--yes", "--json", "--rule", "user.old_logs"], home.path());
    assert!(text(&out.stderr).contains("Sweep is now Undust"), "{}", text(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["moved_items"], 0, "still turned off: {report}");
    assert!(log.exists());
    assert!(!support.join("Sweep").exists());
    assert!(support.join("Undust/rules-off.txt").exists());

    let out = undust(&["rules", "list"], home.path());
    assert!(text(&out.stderr).is_empty(), "only once: {}", text(&out.stderr));

    fs::create_dir(support.join("Sweep")).unwrap();
    let out = undust(&["rules", "list"], home.path());
    assert!(text(&out.stderr).contains("left alone"), "{}", text(&out.stderr));
    assert!(support.join("Sweep").exists() && support.join("Undust/rules-off.txt").exists());
}
