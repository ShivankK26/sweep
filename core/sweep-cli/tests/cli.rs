#![allow(clippy::disallowed_methods)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn sweep(args: &[&str], home: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sweep")).args(args).env("HOME", home).output().unwrap()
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
    home
}

#[test]
fn scan_prints_a_tiered_table() {
    let home = fake_home();
    let out = sweep(&["scan", "--items"], home.path());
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

#[test]
fn scan_json_is_complete_and_honours_root_and_rule() {
    let home = fake_home();
    let root = home.path().to_str().unwrap();
    let args = ["scan", "--json", "--root", root, "--rule", "homebrew.cache"];
    let out = sweep(&args, Path::new("/nonexistent"));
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
}

#[test]
fn errors_go_to_stderr_with_a_failing_exit_code() {
    let home = fake_home();
    for (args, message) in [
        (&["scan", "--root", "/nonexistent"][..], "cannot scan"),
        (&["scan", "--root", "/"], "protected"),
        (&["scan", "--rule", "nope"], "no rule named 'nope'"),
        (&["rules", "validate", "/nonexistent"], "cannot read rules"),
    ] {
        let out = sweep(args, home.path());
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(text(&out.stderr).contains(message), "{args:?}: {}", text(&out.stderr));
    }
}

#[test]
fn the_repository_rules_validate() {
    let rules = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules/catalog");
    let out = sweep(&["rules", "validate", rules.to_str().unwrap()], Path::new("/"));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("rules are valid"));
}
