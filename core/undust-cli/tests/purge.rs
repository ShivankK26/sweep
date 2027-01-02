//! `undust purge` as a user runs it.
#![allow(clippy::disallowed_methods)]

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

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
fn stdout(home: &Path, args: &[&str], input: &str) -> String {
    let out = undust(home, args, input);
    assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
    text(&out.stdout).into()
}

fn fake_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    for file in [
        "code/app/package.json",
        "code/app/node_modules/x",
        "code/app/dist/x",
        "code/photos/build/x",
        "clients/tool/Cargo.toml",
        "clients/tool/target/x",
        "Documents/x",
    ] {
        let path = home.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![1; 9000]).unwrap();
        // Before that, macOS does not know the size on the disk.
        fs::File::open(path).unwrap().sync_all().unwrap();
    }
    home
}

/// On other systems Undust cannot see what is in use, and moves nothing.
const CAN_MOVE: bool = cfg!(target_os = "macos");

#[test]
fn a_list_changes_nothing_and_says_what_it_did_not_look_into() {
    let home = fake_home();
    let out = stdout(home.path(), &["purge", "--older-than", "0d"], "");
    for expected in ["node_modules", "dist", "code/app", "seem to hold projects", "clients"] {
        assert!(out.contains(expected), "missing '{expected}' in:\n{out}");
    }
    assert!(out.ends_with("Nothing was changed.\n") && !out.contains("photos"), "{out}");
    assert!(!home.path().join("Library").exists());

    // Made just now, so too new, whether or not Undust can see what is in use.
    let out = stdout(home.path(), &["purge"], "");
    assert!(out.contains("used in the last 7 days"), "{out}");
}

/// Without a usual or added folder, the list looks into what it found, and only the user
/// can make Undust clean there.
#[test]
fn found_folders_are_looked_into_but_never_cleaned_without_a_choice() {
    let home = fake_home();
    fs::rename(home.path().join("code"), home.path().join("My Work")).unwrap();
    let there = || home.path().join("clients/tool/target").exists();

    let out = stdout(home.path(), &["purge", "--older-than", "0d"], "");
    for expected in ["so Undust looked in those that seem to hold them", "My Work", "target"] {
        assert!(out.contains(expected), "missing '{expected}' in:\n{out}");
    }
    assert!(out.ends_with("Nothing was changed.\n") && !out.contains("--yes."), "{out}");
    assert!(!home.path().join("Library").exists());

    let json: serde_json::Value =
        serde_json::from_str(&stdout(home.path(), &["purge", "--json", "--older-than", "0d"], ""))
            .unwrap();
    assert_eq!(json["detected_roots"].as_array().unwrap().len(), 2);
    assert_eq!(json["roots"]["used"].as_array().unwrap().len(), 2);

    let out = stdout(home.path(), &["purge", "--yes", "--older-than", "0d"], "");
    assert!(out.contains("--yes only cleans in folders that you added"), "{out}");
    assert!(out.ends_with("Nothing was changed.\n") && there(), "{out}");

    let out = stdout(home.path(), &["purge", "--pick", "--older-than", "0d"], "n\n");
    assert!(out.contains("Look into them this time?"), "{out}");
    assert!(out.ends_with("Nothing was changed.\n") && there(), "{out}");
    assert!(!home.path().join("Library").exists());
    if CAN_MOVE {
        let out = stdout(home.path(), &["purge", "--pick", "--older-than", "0d"], "y\nall\ny\n");
        assert!(out.contains("undust undo ") && !there(), "{out}");
    }
}

#[test]
fn json_has_every_artifact_and_added_folders_are_remembered() {
    let home = fake_home();
    let clients = home.path().join("clients");
    let clients = clients.to_str().unwrap();
    let json = |args: &[&str]| -> serde_json::Value {
        serde_json::from_str(&stdout(home.path(), args, "")).unwrap()
    };
    // A list remembers nothing by itself.
    let out = stdout(home.path(), &["purge", "--root", clients], "");
    assert!(out.contains("Add --remember to look there every time."), "{out}");
    assert_eq!(json(&["purge", "--json"])["roots"]["used"].as_array().unwrap().len(), 1);

    let first = json(&["purge", "--json", "--root", clients, "--remember", "--older-than", "0d"]);
    assert_eq!(first["report_version"], 1);
    assert_eq!(first["min_age_days"], 0);
    let artifacts: Vec<_> = first["projects"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|project| project["artifacts"].as_array().unwrap())
        .collect();
    assert_eq!(artifacts.len(), 3);
    for artifact in &artifacts {
        assert_eq!(artifact["tier"], 2);
        assert!(artifact["reclaimable_bytes"].as_u64().unwrap() >= 9000);
        let why = &artifact["stays"];
        assert!(if CAN_MOVE { why.is_null() } else { why["reason"] == "in_use_unknown" }, "{why}");
    }
    assert_eq!(first["ready"]["artifacts"], if CAN_MOVE { 3 } else { 0 });

    let used = |report: &serde_json::Value| report["roots"]["used"].as_array().unwrap().len();
    assert_eq!((used(&first), used(&json(&["purge", "--json"]))), (2, 2));
    assert_eq!(used(&json(&["purge", "--json", "--forget-root", clients])), 1);

    for (args, error) in [
        (&["purge", "--forget-root", clients][..], "not one of the folders you added"),
        (&["purge", "--root", home.path().to_str().unwrap()], "cannot look into"),
        (&["purge", "--root", "/usr"], "cannot look into"),
        (&["purge", "--yes", "--pick"], "cannot be used with"),
        (&["purge", "--yes", "--older-than", "soon"], "invalid value"),
    ] {
        let out = undust(home.path(), args, "");
        assert!(!out.status.success() && text(&out.stderr).contains(error), "{args:?}");
    }
}

#[test]
fn picking_moves_only_what_was_chosen_and_confirmed() {
    let home = fake_home();
    let there = |path: &str| home.path().join(path).exists();
    let pick = ["purge", "--pick", "--older-than", "0d"];
    if !CAN_MOVE {
        let out = stdout(home.path(), &pick, "all\ny\n");
        assert!(out.contains("Nothing can go right now. Nothing was changed."), "{out}");
        assert!(there("code/app/dist") && there("code/app/node_modules"));
        return;
    }
    for input in ["", "\n", "all\n", "all\nn\n", "9\n", "9\n\n"] {
        let out = stdout(home.path(), &pick, input);
        assert!(out.ends_with("Nothing was changed.\n"), "{input:?}: {out}");
        assert!(there("code/app/dist") && there("code/app/node_modules"));
    }
    let list = stdout(home.path(), &pick, "");
    let line = list.lines().find(|line| line.contains(" dist ")).unwrap();
    let number = line.split_whitespace().next().unwrap();
    let out = stdout(home.path(), &pick, &format!("7\n{number}\ny\n"));
    assert!(out.contains("'7' is not in the list") && out.contains("undust undo "), "{out}");
    assert!(!there("code/app/dist") && there("code/app/node_modules"));
    stdout(home.path(), &["undo", "last"], "");
    assert!(there("code/app/dist"));
}

#[test]
fn yes_moves_what_can_go_and_undo_brings_it_back() {
    let home = fake_home();
    let there = |path: &str| home.path().join(path).exists();
    // Everything was made just now.
    let out = stdout(home.path(), &["purge", "--yes"], "");
    assert!(out.contains("Nothing can go right now."), "{out}");
    assert!(there("code/app/dist"));

    let args = ["purge", "--yes", "--json", "--older-than", "0d"];
    let result: serde_json::Value = serde_json::from_str(&stdout(home.path(), &args, "")).unwrap();
    assert_eq!(result["space_returns"], "when_trash_is_emptied");
    if CAN_MOVE {
        assert_eq!(result["moved"].as_array().unwrap().len(), 2, "{result}");
        assert!(!there("code/app/dist") && !there("code/app/node_modules"));
        stdout(home.path(), &["undo", "last"], "");
    }
    for path in ["code/app/dist/x", "code/app/node_modules/x", "code/photos/build/x"] {
        assert!(there(path), "{path}");
    }
}
