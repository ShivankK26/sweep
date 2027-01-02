//! `undust report` in a fake home folder.
#![allow(clippy::disallowed_methods)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn undust(args: &[&str], home: &Path) -> Output {
    let path = std::env::join_paths([&home.join(".bin"), Path::new("/usr/bin"), Path::new("/bin")]);
    Command::new(env!("CARGO_BIN_EXE_undust"))
        .args(args)
        .env("HOME", home)
        .env("PATH", path.unwrap())
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn text(out: &Output) -> &str {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    std::str::from_utf8(&out.stdout).unwrap()
}

/// With a Docker that answers, and that would write down everything but questions.
fn fake_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    for (file, kilobytes) in [
        ("Library/Developer/Xcode/DerivedData/App-1/x", 3000),
        (".cargo/registry/cache/x", 2000),
        ("Library/Developer/Xcode/Archives/2026-01-01/App.xcarchive/x", 900),
        ("Library/Caches/ms-playwright/x", 800),
        ("Library/Application Support/Google/Chrome/Default/Preferences", 1),
        ("Library/Application Support/Google/Chrome/Default/History", 50),
    ] {
        let path = home.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![7; kilobytes * 1000]).unwrap();
    }
    let docker = r#"#!/bin/sh
case "$1 $2" in
  "context inspect") echo "unix:///var/run/docker.sock" ;;
  "system df")
    echo '{"Active":"1","Reclaimable":"1MB (50%)","Size":"2MB","TotalCount":"3","Type":"Local Volumes"}' ;;
  *) echo "$*" >> "$HOME/docker-ran" ;;
esac
"#;
    fs::create_dir_all(home.path().join(".bin")).unwrap();
    for (name, script) in [("docker", docker), ("xcrun", "#!/bin/sh\nexit 1\n")] {
        // Written by another program: a file this one had open for writing could
        // not be started while another test starts something.
        let written = Command::new("sh")
            .args(["-c", r#"printf %s "$1" > "$2" && chmod 755 "$2""#, "sh", script])
            .arg(home.path().join(".bin").join(name))
            .status();
        assert!(written.unwrap().success());
    }
    home
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        }
        found.push(path);
    }
    found.sort();
    found
}

#[test]
fn the_report_starts_with_the_main_finding_and_ends_with_nothing_changed() {
    let home = fake_home();
    let before = files(home.path());
    // On a Mac, larger things from outside of the home folder may be in between.
    let out = undust(&["report", "--all"], home.path());
    let report = text(&out);
    let mut from = 0;
    for expected in [
        "Free space:  ",
        "Main finding:  ",
        "Largest folders",
        "\"System Data\" is a label and no folder",
        "Tier 1  Safest: nothing found",
        "Tier 2  Check first: ",
        "Xcode: derived data ",
        "undust clean --rule xcode.derived_data",
        "Cargo (Rust): registry ",
        "Tier 3  Personal (review only): ",
        "~ 2.0 MB",
        "Tier 4  Keep: ",
        "Browsers (in part): Browser profiles were not looked at.",
    ] {
        let at = report[from..].find(expected);
        from += at.unwrap_or_else(|| panic!("missing '{expected}' in:\n{report}"));
    }
    assert!(report.ends_with("Nothing changed.\n"), "{report}");
    assert!(!report.contains('\x1b'));
    assert_eq!(files(home.path()), before);
}

#[test]
fn the_json_report_has_the_same_and_a_section_only_its_own() {
    let home = fake_home();
    let json = |args: &[&str]| -> serde_json::Value {
        serde_json::from_str(text(&undust(args, home.path()))).unwrap()
    };
    let ids = |report: &serde_json::Value| -> Vec<String> {
        let findings = report["findings"].as_array().unwrap();
        findings.iter().map(|f| f["id"].as_str().unwrap().into()).collect()
    };
    // Not all sections: on a Mac, measuring everything takes a while.
    let some = json(&["report", "--json", "--section", "stores", "--section", "builds"]);
    assert_eq!((&some["report_version"], &some["changed_anything"]), (&1.into(), &false.into()));
    let sections: Vec<_> =
        some["sections"].as_array().unwrap().iter().map(|section| &section["id"]).collect();
    assert_eq!(sections, ["stores", "builds"]);
    for id in ["cargo.registry", "xcode.derived_data", "xcode.archives"] {
        assert!(ids(&some).contains(&id.into()), "{id}");
    }

    let docker = json(&["report", "--json", "--section", "docker"]);
    assert_eq!(ids(&docker), ["docker:volumes"]);
    assert_eq!(docker["findings"][0]["bytes"], 2_000_000);
    assert_eq!(docker["sections"][0]["status"], "checked");
    assert!(docker["overview"].is_null());

    let browsers = json(&["report", "--json", "--section", "browsers", "--read-profiles"]);
    assert_eq!(ids(&browsers), ["browsers:com.google.Chrome:Default:history"]);
    assert!(!home.path().join("docker-ran").exists(), "nothing but questions");
}

#[test]
fn an_unknown_section_is_an_error() {
    let home = fake_home();
    let out = undust(&["report", "--section", "everything"], home.path());
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("measure, snapshots, browsers"));
}
