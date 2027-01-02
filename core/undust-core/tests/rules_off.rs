//! The kill switch for rules: one turned off on this Mac, or disabled in a release, never
//! moves or runs anything.
#![allow(clippy::disallowed_methods)]

use std::{fs, io, path::PathBuf};

use undust_core::{
    Catalog, Cleaner, Commands, FolderTrash, InUseProbe, Journal, OpenPath, PathGuard, ScanOptions,
    Selection, Tier, Tools, rules_off, scan, scan::WithheldReason,
};

struct Idle;

impl InUseProbe for Idle {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        Ok(Vec::new())
    }
}

fn rule(extra: &str) -> String {
    format!(
        "id: test.cache\napp: {{name: Test}}\ncategory: system\ntier: 1\n\
         targets: [{{path: ~/cache, search: children}}]\naction: {{type: trash}}\n\
         rebuild: {{cost: low}}\nexplanation: Test\n\
         verified: {{macos: '15.2', measured_bytes: 1, date: '2026-12-24'}}\n{extra}"
    )
}

struct Home {
    tmp: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("home/cache")).unwrap();
        fs::write(tmp.path().join("home/cache/a"), "a").unwrap();
        Self { tmp }
    }

    fn home(&self) -> PathBuf {
        self.tmp.path().join("home").canonicalize().unwrap()
    }

    /// Scans and cleans with a fresh guard, which reads the list, like every command.
    /// Returns how many items moved and the reasons for what was withheld.
    fn clean(&self, yaml: &str) -> (usize, Vec<String>) {
        let guard = PathGuard::for_home(&self.home()).unwrap();
        let catalog = Catalog::from_sources([("test.cache.yaml", yaml)]).unwrap();
        let report = scan(&catalog, &ScanOptions::new(guard.home()), &Idle).unwrap();
        let withheld = report
            .withheld
            .iter()
            .map(|w| match &w.reason {
                WithheldReason::Guard(why) => why.clone(),
                other => format!("{other:?}"),
            })
            .collect();
        let tools = Tools::in_dirs(guard.home(), []);
        let trash = FolderTrash::new(guard.home());
        let cleaner = Cleaner {
            catalog: &catalog,
            guard: &guard,
            probe: &Idle,
            trash: &trash,
            tools: &tools,
        };
        let selection = Selection { tiers: Tier::ALL.to_vec(), rules: None };
        let plan = cleaner.plan(&report, &selection);
        let mut journal = Journal::open(guard.home()).unwrap();
        let report = cleaner.run(&plan, &mut journal, Commands::Forbidden).unwrap();
        (report.moved.len(), withheld)
    }
}

#[test]
fn a_rule_turned_off_on_this_mac_moves_nothing_until_it_is_on_again() {
    let home = Home::new();
    assert!(rules_off::set(&home.home(), "test.cache", true).unwrap());
    assert!(!rules_off::set(&home.home(), "test.cache", true).unwrap(), "already off");
    assert_eq!(
        rules_off::read(&home.home()).unwrap().into_iter().collect::<Vec<_>>(),
        ["test.cache"]
    );

    let (moved, withheld) = home.clean(&rule(""));
    assert_eq!(moved, 0);
    assert!(withheld.iter().any(|why| why.contains("test.cache is turned off")), "{withheld:?}");
    assert!(home.home().join("cache/a").exists());

    assert!(rules_off::set(&home.home(), "test.cache", false).unwrap());
    assert_eq!(home.clean(&rule("")).0, 1);
}

#[test]
fn a_list_that_cannot_be_read_stops_every_rule() {
    let home = Home::new();
    // A folder where the file should be cannot be read as text.
    fs::create_dir_all(home.home().join("Library/Application Support/Undust/rules-off.txt"))
        .unwrap();
    let (moved, withheld) = home.clean(&rule(""));
    assert_eq!(moved, 0);
    assert!(withheld.iter().any(|why| why.contains("cannot be read")), "{withheld:?}");
    assert!(home.home().join("cache/a").exists());
}

#[test]
fn a_rule_disabled_in_a_release_only_shows_what_it_finds() {
    let home = Home::new();
    let yaml = rule("disabled: 'It matched the wrong folder, see issue 123.'");
    let catalog = Catalog::from_sources([("test.cache.yaml", yaml.as_str())]).unwrap();
    assert_eq!(catalog.rules()[0].effective_tier(), Tier::Personal);
    assert_eq!(home.clean(&yaml).0, 0);
    assert!(home.home().join("cache/a").exists());

    let empty = rule("disabled: ' '");
    let problems = Catalog::from_sources([("test.cache.yaml", empty.as_str())]).unwrap_err();
    assert!(problems.to_string().contains("disabled must say why"), "{problems}");
}

#[test]
fn only_rule_ids_go_on_the_list() {
    let home = Home::new();
    for bad in ["", "two words", "a#b"] {
        assert!(rules_off::set(&home.home(), bad, true).is_err(), "{bad:?}");
    }
}
