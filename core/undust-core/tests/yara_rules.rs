//! Compiles `rules/yara` and runs every rule on the made-up samples in
//! `rules/yara/fixtures`. There is no real malware here, and there must never be.
#![allow(clippy::disallowed_methods)]

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use plist::{Dictionary, Value};
use serde::Deserialize;
use undust_core::{
    Catalog, FullDiskAccess, MalwareScanner, PathGuard, RuleSet,
    audit::{Signature, SignatureProbe, Trust},
    malware::{MalwarePlaces, Origin},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    #[serde(default)]
    hits: Vec<Sample>,
    /// Checked against every rule, not only this one.
    misses: Vec<Sample>,
}

/// Exactly one of the kinds is set.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    name: String,
    /// Arguments of a launch agent. Checked as XML and as a binary property list.
    launch: Option<Vec<String>>,
    #[serde(default = "example_label")]
    label: String,
    script: Option<String>,
    /// Becomes a file that starts like a program.
    mach_o: Option<String>,
    text: Option<String>,
    /// Joined to one text.
    parts: Option<Vec<String>>,
}

fn example_label() -> String {
    "com.example.agent".into()
}

impl Sample {
    fn files(&self) -> Vec<Vec<u8>> {
        if let Some(arguments) = &self.launch {
            let strings = arguments.iter().map(|a| Value::String(a.clone())).collect();
            let agent = Value::Dictionary(Dictionary::from_iter([
                ("Label", Value::String(self.label.clone())),
                ("ProgramArguments", Value::Array(strings)),
                ("RunAtLoad", Value::Boolean(true)),
            ]));
            let (mut xml, mut binary) = (Vec::new(), Vec::new());
            agent.to_writer_xml(&mut xml).unwrap();
            agent.to_writer_binary(&mut binary).unwrap();
            return vec![xml, binary];
        }
        if let Some(strings) = &self.mach_o {
            let mut program = vec![0xcf, 0xfa, 0xed, 0xfe];
            program.resize(4096, 0);
            program.extend(strings.replace('|', "\0").bytes());
            return vec![program];
        }
        let text = self.script.clone().or_else(|| self.text.clone());
        let text = text.or_else(|| self.parts.as_ref().map(|parts| parts.concat()));
        vec![text.unwrap_or_else(|| panic!("{} has no content", self.name)).into_bytes()]
    }
}

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules/yara")
}

fn fixtures() -> Vec<(String, Fixture)> {
    let mut all = Vec::new();
    for entry in fs::read_dir(folder().join("fixtures")).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        let fixture =
            serde_yaml_ng::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        all.push((path.file_stem().unwrap().to_str().unwrap().to_string(), fixture));
    }
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

struct Nobody;

impl SignatureProbe for Nobody {
    fn check(&self, _: &Path) -> Signature {
        Signature::new(Trust::Unknown)
    }
}

/// The names of the rules that match each file, in the same order.
fn matching(rules: &RuleSet, files: &[Vec<u8>]) -> Vec<BTreeSet<String>> {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let samples = tmp.path().join("samples");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&samples).unwrap();
    for (n, bytes) in files.iter().enumerate() {
        fs::write(samples.join(format!("{n:04}")), bytes).unwrap();
    }
    let guard = PathGuard::for_home(&home).unwrap();
    let places = MalwarePlaces::new(guard.home());
    let catalog = Catalog::embedded().unwrap();
    let mut scanner =
        MalwareScanner::new(&places, &guard, &catalog, &Nobody, FullDiskAccess::Unknown);
    // This test itself is a large program.
    scanner.limits.max_file_bytes = 1 << 30;
    let report = scanner.scan(rules, &[samples]).unwrap();
    assert_eq!(report.unread, []);
    assert_eq!(report.checked_files, files.len());
    let mut found = vec![BTreeSet::new(); files.len()];
    for finding in &report.findings {
        let n: usize = finding.path.file_name().unwrap().to_str().unwrap().parse().unwrap();
        found[n] = finding.hits.iter().map(|hit| hit.rule.name.clone()).collect();
    }
    found
}

#[test]
fn the_rules_are_complete_and_the_embedded_ones_are_the_same() {
    let rules = RuleSet::load(Some(&folder()), &[]).unwrap();
    assert_eq!(rules.warnings(), [""; 0], "the compiler finds something odd");
    let embedded = RuleSet::load(None, &[]).unwrap();
    let names = |rules: &RuleSet| -> Vec<_> { rules.list().into_iter().map(|r| r.name).collect() };
    assert_eq!(names(&rules), names(&embedded));
    let source = &embedded.sources()[0];
    assert_eq!((source.origin, source.rules), (Origin::Undust, rules.list().len()));
    assert!(source.updated.is_some() && source.problem.is_none());

    for rule in embedded.list() {
        let name = &rule.name;
        assert!(name.starts_with("undust_"), "{name}");
        assert!(rule.date.is_some(), "{name} needs a date like 2026-12-26");
        let text = rule.description.unwrap_or_else(|| panic!("{name} needs a description"));
        assert!(text.ends_with('.') && text.starts_with(char::is_uppercase), "{name}: {text}");
        let link = rule.reference.unwrap_or_else(|| panic!("{name} needs a reference"));
        assert!(link.starts_with("https://"), "{name}: {link}");
        assert!((1..=100).contains(&rule.score), "{name}");
        assert!(
            rule.known_bad == (rule.score == 100),
            "{name}: only a rule for one certain thing has 100 points"
        );
    }
}

#[test]
fn every_rule_has_samples_that_match_and_others_that_do_not() {
    let rules = RuleSet::load(None, &[]).unwrap();
    let names: BTreeSet<_> = rules.list().into_iter().map(|rule| rule.name).collect();
    let fixtures = fixtures();
    let covered: BTreeSet<_> =
        fixtures.iter().filter(|(_, f)| !f.hits.is_empty()).map(|(name, _)| name.clone()).collect();
    assert_eq!(covered, names, "each rule needs a fixture with its name");

    let mut files = Vec::new();
    let mut expected = Vec::new();
    for (rule, fixture) in &fixtures {
        assert!(!fixture.misses.is_empty(), "{rule} needs a sample that must not match");
        for (sample, hit) in fixture
            .hits
            .iter()
            .map(|sample| (sample, true))
            .chain(fixture.misses.iter().map(|sample| (sample, false)))
        {
            for bytes in sample.files() {
                files.push(bytes);
                expected.push((rule, &sample.name, hit));
            }
        }
    }
    for (found, (rule, sample, hit)) in matching(&rules, &files).iter().zip(expected) {
        if hit {
            assert!(found.contains(rule), "{rule} misses '{sample}', found {found:?}");
        } else {
            assert!(found.is_empty(), "'{sample}' of {rule} is harmless, found {found:?}");
        }
    }
}

/// A scanner must not find itself, or another copy of Undust.
#[test]
fn a_program_with_the_embedded_rules_is_not_suspicious() {
    let rules = RuleSet::load(None, &[]).unwrap();
    let program = fs::read(std::env::current_exe().unwrap()).unwrap();
    assert!(matching(&rules, &[program])[0].is_empty());
}

#[test]
fn mistakes_in_rules_are_explained() {
    let tmp = tempfile::tempdir().unwrap();
    let load = |text: &str| {
        fs::write(tmp.path().join("a.yar"), text).unwrap();
        RuleSet::load(Some(tmp.path()), &[])
    };
    let error = |text: &str| match load(text) {
        Ok(_) => panic!("{text} was accepted"),
        Err(e) => e.to_string(),
    };
    assert!(error("rule a { condition: b }").contains("a.yar"));
    // A rule file cannot make Undust read other files.
    fs::write(tmp.path().join("other.txt"), "rule b { condition: true }").unwrap();
    assert!(error("include \"other.txt\"").contains("include"));

    // A rule that needs a part which Undust leaves out does not stop the others.
    let rules = load(
        "import \"pe\"\nrule a { condition: pe.is_pe }\n\
         rule b { meta: score = 900 known_bad = true date = \"soon\" condition: true }",
    )
    .unwrap();
    let list = rules.list();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].score, list[0].known_bad, &list[0].date), (100, true, &None));
    assert!(rules.sources()[0].problem.as_ref().unwrap().contains("1 of its rules"));

    fs::remove_file(tmp.path().join("a.yar")).unwrap();
    assert!(RuleSet::load(Some(tmp.path()), &[]).is_err(), "there are no rules left");
    assert!(RuleSet::load(Some(Path::new("/undust-nothing-here")), &[]).is_err());
}
