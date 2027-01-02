//! `undust installers` and `undust optimize` as a user runs them.
#![allow(clippy::disallowed_methods)]

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use serde_json::Value;

fn undust(home: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_undust"))
        .args(args)
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // It may end without reading anything.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

/// Prints what went wrong, unless it worked.
#[track_caller]
fn stdout(home: &Path, args: &[&str], input: &str) -> String {
    let out = undust(home, args, input);
    assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
    text(&out.stdout).into()
}

#[track_caller]
fn json(home: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&stdout(home, args, "")).unwrap()
}

fn write(home: &Path, file: &str, content: &[u8]) {
    let path = home.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, content).unwrap();
    // Before that, macOS does not know the size on the disk.
    fs::File::open(path).unwrap().sync_all().unwrap();
}

/// An old package is a folder, so it needs no archive.
fn fake_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let mut image = vec![7; 20_000];
    image.extend(b"koly");
    image.resize(20_512, 0);
    // The length of the table of its blocks, which only a finished image has.
    image[20_231] = 100;
    for file in ["Downloads/Unknown Tool.dmg", "Desktop/Other.dmg", "Documents/folder/Deep.dmg"] {
        write(home.path(), file, &image);
    }
    write(home.path(), "Documents/vault.dmg", &[7; 9000]);
    write(home.path(), "Downloads/Big.dmg.crdownload", &[7; 9000]);
    home
}

/// On other systems Undust cannot see what is in use, and moves nothing.
const CAN_MOVE: bool = cfg!(target_os = "macos");

#[test]
fn a_list_of_installers_changes_nothing() {
    let home = fake_home();
    let out = stdout(home.path(), &["installers"], "");
    for expected in [
        "Tier 2, Check first: 2 installers",
        "Tier 3, Personal (review only): 1 installer",
        "Tier 4, Keep: 1 installer",
        "Unknown Tool.dmg",
        "not known to be installed: no installed app has its name",
        "stays: the download is not complete",
        "stays: for review only",
    ] {
        assert!(out.contains(expected), "missing '{expected}' in:\n{out}");
    }
    assert!(!out.contains("Deep.dmg") && out.ends_with("Nothing was changed.\n"), "{out}");
    assert_eq!(out.contains("Could go now"), CAN_MOVE, "{out}");
    assert!(!home.path().join("Library").exists());
}

#[test]
fn the_json_of_installers_matches_the_snapshot() {
    let home = fake_home();
    let mut found = json(home.path(), &["installers", "--json"]);
    let real = home.path().canonicalize().unwrap();
    let installers = found["installers"].as_array_mut().unwrap();
    // By name: these have almost the same size.
    installers.sort_by_key(|installer| installer["path"].to_string());
    for installer in installers {
        for size in ["allocated_bytes", "reclaimable_bytes"] {
            assert!(installer[size].as_u64().unwrap() >= 9000, "{installer}");
            installer[size] = "SIZE".into();
        }
        assert!(installer["last_used_unix_ms"].is_u64());
        installer["last_used_unix_ms"] = "TIME".into();
        if installer["tier"] == 2 {
            let why = &installer["stays"];
            let is_right = if CAN_MOVE { why.is_null() } else { why["reason"] == "mount_unknown" };
            assert!(is_right, "{why}");
            installer["stays"] = "BY SYSTEM".into();
        }
    }
    for total in found["ready"].as_array_mut().unwrap() {
        total["reclaimable_bytes"] = "SIZE".into();
        if total["tier"] == 2 {
            assert_eq!(total["installers"], if CAN_MOVE { 2 } else { 0 });
            total["installers"] = "BY SYSTEM".into();
        }
    }
    let shown = serde_json::to_string_pretty(&found).unwrap() + "\n";
    let shown = shown.replace(real.to_str().unwrap(), "HOME");
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/installers.json");
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        fs::write(&file, &shown).unwrap();
    }
    assert_eq!(shown, fs::read_to_string(file).unwrap());
}

#[test]
fn installers_go_only_after_a_yes() {
    let home = fake_home();
    let there = |file: &str| home.path().join(file).exists();
    // Nothing is known to be installed.
    let out = stdout(home.path(), &["installers", "--clean", "--yes"], "");
    assert!(out.contains("Nothing can go right now."), "{out}");
    for input in ["", "\n", "all\n", "all\nno\n"] {
        let out = stdout(home.path(), &["installers", "--clean"], input);
        assert!(out.ends_with("Nothing was changed.\n"), "{input:?}: {out}");
    }
    assert!(there("Downloads/Unknown Tool.dmg") && there("Desktop/Other.dmg"));

    let vault = home.path().join("Documents/vault.dmg");
    let vault = vault.to_str().unwrap();
    for (args, error) in [
        (&["installers", "--yes"][..], "--clean"),
        (&["installers", "--clean", "--dry-run"], "cannot be used with"),
        (&["installers", "--clean", "--json"], "needs --yes"),
        (&["installers", "--clean", "--yes", "--tier", "3"], "never cleaned"),
        (&["installers", "--clean", "--yes", "--pick", vault], "for review only"),
        (&["installers", "--clean", "--yes", "--pick", "/etc/hosts"], "is not in the list"),
    ] {
        let out = undust(home.path(), args, "");
        assert!(!out.status.success(), "{args:?}");
        assert!(text(&out.stderr).contains(error), "{args:?}: {}", text(&out.stderr));
    }
    assert!(there("Documents/vault.dmg"));
}

#[cfg(target_os = "macos")]
#[test]
fn chosen_installers_move_and_come_back() {
    let home = fake_home();
    let there = |file: &str| home.path().join(file).exists();
    let out = stdout(home.path(), &["installers", "--clean", "--tier", "2"], "1\ny\n");
    assert!(out.contains("Moved 1 installer") && out.contains("Put everything back"), "{out}");
    assert!(there("Downloads/Unknown Tool.dmg") != there("Desktop/Other.dmg"));
    stdout(home.path(), &["undo", "last"], "");

    let done = json(home.path(), &["installers", "--clean", "--yes", "--tier", "2", "--json"]);
    assert_eq!(done["moved"].as_array().unwrap().len(), 2);
    assert_eq!(done["space_returns"], "when_trash_is_emptied");
    assert!(!there("Downloads/Unknown Tool.dmg") && !there("Desktop/Other.dmg"));
    assert!(there("Documents/vault.dmg") && there("Downloads/Big.dmg.crdownload"));
    stdout(home.path(), &["undo", "last"], "");
    assert!(there("Downloads/Unknown Tool.dmg") && there("Desktop/Other.dmg"));
}

/// Only plans, on every system. No test runs a task for real.
#[test]
fn optimize_shows_a_plan_and_runs_nothing() {
    let home = tempfile::tempdir().unwrap();
    for args in [&["optimize"][..], &["optimize", "--dry-run", "--left-out"]] {
        let out = stdout(home.path(), args, "");
        for expected in [
            "dns  Flush the DNS cache",
            "Runs: /usr/bin/sudo /usr/bin/dscacheutil -flushcache",
            "Needs an administrator: yes",
            "Needs an administrator: no",
            "cannot be undone",
        ] {
            assert!(out.contains(expected), "missing '{expected}' in:\n{out}");
        }
        assert!(out.ends_with("Nothing was changed.\n"), "{out}");
        assert_eq!(out.contains("sqlite_vacuum"), args.contains(&"--left-out"));
        assert_eq!(out.contains("Runs only with --task spotlight"), CAN_MOVE, "{out}");
    }
    let plan = json(home.path(), &["optimize", "--json"]);
    let tasks = plan["tasks"].as_array().unwrap();
    let ids: Vec<_> = tasks.iter().map(|task| task["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "dns",
            "launch-services",
            "quick-look",
            "fonts",
            "periodic",
            "spotlight",
            "dock",
            "memory"
        ]
    );
    for task in tasks {
        assert_eq!(task["undoable"], false);
        // macOS 26 has no `periodic`, and other systems have none of them.
        assert!(CAN_MOVE || !task["unavailable"].is_null(), "{task}");
        assert!(task["unavailable"].is_null() || task["selected"] == false, "{task}");
    }
    // They have a price, so somebody has to name them.
    for (task, id) in [(&tasks[3], "fonts"), (&tasks[5], "spotlight"), (&tasks[7], "memory")] {
        assert_eq!((&task["id"], &task["selected"]), (&id.into(), &false.into()));
    }
    assert_eq!(plan["left_out"].as_array().unwrap().len(), 14);
    assert!(plan["damaged_settings"].as_array().unwrap().is_empty());

    for (args, error) in [
        (&["optimize", "--yes"][..], "--run"),
        (&["optimize", "--run", "--dry-run"], "cannot be used with"),
        (&["optimize", "--run", "--json"], "needs --yes"),
        (&["optimize", "--task", "everything"], "no task is called"),
    ] {
        let out = undust(home.path(), args, "");
        assert!(!out.status.success() && text(&out.stderr).contains(error), "{args:?}");
    }
    assert!(!home.path().join("Library").exists());
}

#[test]
fn optimize_runs_nothing_without_an_answer() {
    let home = tempfile::tempdir().unwrap();
    let out = stdout(home.path(), &["optimize", "--run"], "");
    assert!(out.ends_with("Nothing was changed.\n"), "{out}");
    assert_eq!(out.contains("Skipped."), CAN_MOVE, "{out}");
    let history = stdout(home.path(), &["history"], "");
    assert!(!history.contains("optimize"), "{history}");
}
