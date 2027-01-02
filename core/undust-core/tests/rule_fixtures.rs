//! Runs every rule in `rules/catalog` against a fake home folder described by
//! the fixture of the same name in `rules/fixtures`.
#![allow(clippy::disallowed_methods)]

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use serde::Deserialize;
use undust_core::{
    Catalog, InUseProbe, PathGuard, ScanOptions, ScanReport, Tier,
    rule::{ActionType, Category, SizeMethod},
    scan,
    scan::WithheldReason,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    files: Vec<File>,
    expect: Expect,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    path: String,
    #[serde(default = "one_kilobyte")]
    size: usize,
    #[serde(default)]
    age_days: u64,
}

fn one_kilobyte() -> usize {
    1000
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expect {
    /// The tier Undust acts on, after unverified rules are lowered.
    tier: Tier,
    /// Exactly the items that must match. Everything else must not.
    items: BTreeSet<String>,
    /// Neighbours that the path guard itself has to refuse, whatever a rule says.
    #[serde(default)]
    denied: BTreeSet<String>,
    /// Versions that `keep_newest` keeps. Nothing else may be withheld.
    #[serde(default)]
    kept: BTreeSet<String>,
}

struct NothingRuns;

impl InUseProbe for NothingRuns {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(vec![])
    }
}

fn rules_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules")
}

/// In a fixture, this folder stands for the whole disk: `system/Library/x` is `/Library/x`.
const SYSTEM: &str = "system";

/// The rules, looking in [`SYSTEM`] of the fake home for what is outside of a home. So
/// a test finds only what its fixture made, also on a real Mac.
fn catalog() -> Catalog {
    let mut sources = Vec::new();
    for entry in fs::read_dir(rules_dir().join("catalog")).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        sources.push((name, text.replace("\"/", &format!("\"~/{SYSTEM}/"))));
    }
    Catalog::from_sources(sources.iter().map(|(name, text)| (name.as_str(), text.as_str())))
        .unwrap()
}

fn fixture(id: &str) -> Fixture {
    let path = rules_dir().join(format!("fixtures/{id}.yaml"));
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("rule '{id}' needs a fixture at {}: {e}", path.display()));
    serde_yaml_ng::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn build(home: &Path, fixture: &Fixture) {
    for file in &fixture.files {
        let path = home.join(&file.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![b'x'; file.size]).unwrap();
        let modified = SystemTime::now() - Duration::from_secs(file.age_days * 86_400);
        fs::File::options().write(true).open(&path).unwrap().set_modified(modified).unwrap();
    }
    // A folder is as old as the newest file in it.
    let mut folders: BTreeMap<&Path, u64> = BTreeMap::new();
    for file in &fixture.files {
        for folder in Path::new(&file.path).ancestors().skip(1) {
            let age = folders.entry(folder).or_insert(file.age_days);
            *age = file.age_days.min(*age);
        }
    }
    for (folder, age_days) in folders {
        let modified = SystemTime::now() - Duration::from_secs(age_days * 86_400);
        fs::File::open(home.join(folder)).unwrap().set_modified(modified).unwrap();
    }
}

/// Paths of all items, relative to home, with their tier.
fn items(report: &ScanReport) -> Vec<(String, Tier)> {
    let root = Path::new(&report.root);
    let relative = |p: &Path| p.strip_prefix(root).unwrap().to_str().unwrap().to_string();
    report
        .findings
        .iter()
        .flat_map(|f| f.items.iter().map(move |i| (relative(i.path.as_path()), f.tier)))
        .collect()
}

#[test]
fn every_rule_matches_exactly_what_its_fixture_expects() {
    let catalog = catalog();
    for rule in catalog.rules() {
        let fixture = fixture(&rule.id);
        let only_the_tool_knows = rule.size.method == SizeMethod::Command;
        assert_eq!(
            fixture.expect.items.is_empty(),
            only_the_tool_knows,
            "{}: does it expect items?",
            rule.id
        );
        assert!(
            fixture.files.iter().any(|f| !fixture
                .expect
                .items
                .iter()
                .any(|i| Path::new(&f.path).starts_with(i))),
            "{}: add at least one file that must not match",
            rule.id
        );
        let home = tempfile::tempdir().unwrap();
        build(home.path(), &fixture);

        let only = catalog.clone().filtered(|r| r.id == rule.id);
        let report = scan(&only, &ScanOptions::new(home.path()), &NothingRuns).unwrap();

        let found: BTreeSet<String> = items(&report).into_iter().map(|(path, _)| path).collect();
        assert_eq!(found, fixture.expect.items, "{}", rule.id);
        assert_eq!(rule.effective_tier(), fixture.expect.tier, "{}", rule.id);
        for finding in &report.findings {
            assert_eq!(finding.tier, fixture.expect.tier, "{}", rule.id);
            assert!(finding.allocated_bytes > 0, "{}", rule.id);
        }
        let kept: BTreeSet<String> = report
            .withheld
            .iter()
            .map(|w| {
                assert!(matches!(w.reason, WithheldReason::KeptVersion(_)), "{}: {w:?}", rule.id);
                let path = Path::new(&w.path).strip_prefix(&report.root).unwrap();
                path.display().to_string()
            })
            .collect();
        assert_eq!(kept, fixture.expect.kept, "{}", rule.id);
        if !only_the_tool_knows {
            assert_eq!(report.unmeasured, [], "{}", rule.id);
        }
    }
}

/// Rules find their items in the right places only: the guard accepts all of them
/// and refuses the passwords, profiles and documents next to them.
#[test]
fn the_path_guard_accepts_every_item_and_refuses_its_neighbours() {
    for rule in catalog().rules() {
        let fixture = fixture(&rule.id);
        let home = tempfile::tempdir().unwrap();
        build(home.path(), &fixture);
        let guard = PathGuard::for_home(home.path()).unwrap();
        for item in &fixture.expect.items {
            assert!(guard.admit(&guard.home().join(item)).is_ok(), "{}: {item}", rule.id);
            if let Ok(outside) = Path::new(item).strip_prefix(SYSTEM) {
                let real = Path::new("/").join(outside);
                assert!(guard.check(&real).is_ok(), "{}: {}", rule.id, real.display());
            }
        }
        for denied in &fixture.expect.denied {
            let path = guard.home().join(denied);
            assert!(path.exists(), "{}: {denied} is not in the fixture", rule.id);
            assert!(guard.admit(&path).is_err(), "{}: {denied} must be denied", rule.id);
        }
    }
}

/// Models are large and slow or impossible to get back, so they are only shown.
#[test]
fn ai_models_are_for_review_only() {
    let catalog = catalog();
    let models: Vec<_> =
        catalog.rules().iter().filter(|r| r.category == Category::AiModels).collect();
    assert!(models.len() >= 3);
    for rule in models {
        assert_eq!(rule.tier, Tier::Personal, "{}", rule.id);
    }
}

#[test]
fn every_fixture_belongs_to_a_rule() {
    let catalog = catalog();
    for entry in fs::read_dir(rules_dir().join("fixtures")).unwrap() {
        let path = entry.unwrap().path();
        let id = path.file_stem().unwrap().to_str().unwrap();
        assert!(catalog.get(id).is_some(), "no rule for {}", path.display());
    }
}

/// All rules together on a home that contains every fixture.
#[test]
fn rules_never_offer_what_another_rule_protects() {
    let catalog = catalog();
    let home = tempfile::tempdir().unwrap();
    let mut keep = BTreeSet::new();
    let mut denied = BTreeSet::new();
    for rule in catalog.rules() {
        let fixture = fixture(&rule.id);
        build(home.path(), &fixture);
        denied.extend(fixture.expect.denied);
        if fixture.expect.tier == Tier::Keep {
            keep.extend(fixture.expect.items);
        }
    }
    let report = scan(&catalog, &ScanOptions::new(home.path()), &NothingRuns).unwrap();
    let items = items(&report);

    assert!(!keep.is_empty());
    for (i, (path, tier)) in items.iter().enumerate() {
        for (other, _) in &items[i + 1..] {
            let (a, b) = (Path::new(path), Path::new(other));
            assert!(!a.starts_with(b) && !b.starts_with(a), "{path} and {other} overlap");
        }
        for denied in &denied {
            assert!(!Path::new(denied).starts_with(path), "{path} contains {denied}");
        }
        if *tier != Tier::Keep {
            for kept in &keep {
                let (a, b) = (Path::new(path), Path::new(kept));
                assert!(!a.starts_with(b) && !b.starts_with(a), "{path} touches {kept}");
            }
        }
    }
    let kept: BTreeSet<String> =
        items.into_iter().filter(|(_, t)| *t == Tier::Keep).map(|(p, _)| p).collect();
    assert_eq!(kept, keep);
}

#[test]
fn the_embedded_catalog_is_the_one_in_the_repository() {
    let ids = |c: &Catalog| c.rules().iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&Catalog::embedded().unwrap()), ids(&catalog()));
    // `catalog` changes paths, so the files themselves have to be valid too.
    Catalog::from_dir(&rules_dir().join("catalog")).unwrap();
}

/// Undust never asks for a password, so it can only show what belongs to the system.
#[test]
fn rules_outside_of_the_home_folder_never_clean() {
    let embedded = Catalog::embedded().unwrap();
    let outside =
        embedded.rules().iter().filter(|r| r.targets.iter().any(|t| t.path.starts_with('/')));
    for rule in outside {
        let shown_only = rule.action.kind == ActionType::ReviewOnly || rule.action.requires_admin;
        assert!(shown_only, "{}", rule.id);
    }
}
