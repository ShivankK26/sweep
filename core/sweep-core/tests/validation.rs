//! What the rule validator accepts and refuses.

use sweep_core::{Catalog, Tier};

const GOOD: &str = r#"
id: test.rule
app: {name: Test}
tier: 1
targets: [{path: "~/Library/Caches/com.example", search: children}]
in_use: {processes: [Example]}
action: {type: trash}
rebuild: {cost: low}
explanation: A test rule.
"#;

fn load(yaml: &str) -> Result<Catalog, String> {
    Catalog::from_sources([("test.rule.yaml", yaml)]).map_err(|e| e.to_string())
}

/// `GOOD` with one line replaced must fail and mention `message`.
#[track_caller]
fn refuses(line: &str, replacement: &str, message: &str) {
    let start = format!("{line}:");
    assert!(GOOD.lines().any(|l| l.starts_with(&start)), "no line {line}");
    let yaml: String = GOOD
        .lines()
        .map(|l| if l.starts_with(&start) { replacement } else { l })
        .collect::<Vec<_>>()
        .join("\n");
    let error = load(&yaml).expect_err(replacement);
    assert!(error.contains(message), "{replacement}: expected '{message}' in: {error}");
}

#[test]
fn the_baseline_is_valid() {
    assert_eq!(load(GOOD).unwrap().rules().len(), 1);
}

#[test]
fn targets_the_guard_would_refuse_are_refused_up_front() {
    for path in [
        "/System/Library/Caches",
        "/usr/lib/x",
        "/private/var/db/x",
        "/Library/Apple/x",
        "~/Library/Mobile Documents/x",
        "~/Library/CloudStorage",
        "~/.ssh",
        "~/Documents/*/build",
        "/Users/alex/Library/Caches/x",
        "~/{Library/Caches/ok,Documents}",
    ] {
        for search in ["children", "walk"] {
            let line = format!(r#"targets: [{{path: "{path}", search: {search}}}]"#);
            assert!(load(&GOOD.replace(target_line(), &line)).is_err(), "{path} ({search})");
        }
    }
    refuses("targets", r#"targets: [{path: "~/Library/Caches"}]"#, "path guard");
}

fn target_line() -> &'static str {
    GOOD.lines().find(|l| l.starts_with("targets")).unwrap()
}

#[test]
fn blanket_matches_are_refused() {
    let shared = "many apps share this folder";
    refuses("targets", r#"targets: [{path: "~/Library/Caches", search: children}]"#, shared);
    refuses("targets", r#"targets: [{path: "~/Library/Logs/", search: walk}]"#, shared);
    let every = "matches every app";
    refuses("targets", r#"targets: [{path: "~/Library/Caches/*", search: glob}]"#, every);
    refuses("targets", r#"targets: [{path: "~/Library/Containers/*/Data", search: glob}]"#, every);
}

#[test]
fn malformed_targets_are_refused() {
    refuses("targets", "targets: []", "at least one target");
    refuses("targets", "targets: [{path: Library/x}]", "must start with");
    refuses("targets", r#"targets: [{path: "~/a/../b"}]"#, "'..'");
    refuses("targets", r#"targets: [{path: "~/a/**/b", search: glob}]"#, "too broad");
    refuses("targets", r#"targets: [{path: "$HOME/a"}]"#, "not supported");
    refuses("targets", r#"targets: [{path: "${cmd:go env GOCACHE}"}]"#, "not supported");
    refuses("targets", r#"targets: [{path: "~/{a,b"}]"#, "braces");
    refuses("targets", r#"targets: [{path: "~/a*"}]"#, "wildcards");
    refuses("targets", r#"targets: [{path: "~/a", search: glob}]"#, "needs a wildcard");
    refuses("targets", r#"targets: [{path: "~/a", include: ["("]}]"#, "bad regex");
    refuses("targets", r#"targets: [{path: "~/a", max_depth: 2}]"#, "only apply");
    refuses(
        "targets",
        r#"targets: [{path: "~/a", search: walk, min_depth: 3, max_depth: 2}]"#,
        "larger",
    );
}

#[test]
fn tiers_and_actions_must_fit() {
    refuses("tier", "tier: 5", "tier must be");
    refuses("tier", "tier: 3", "tier 3 must use");
    refuses("tier", "tier: 4", "tier 4 must use");
    refuses("rebuild", "rebuild: {cost: high}", "tier 1 needs");
    refuses("rebuild", "rebuild: {cost: irreplaceable}", "irreplaceable");
    refuses("action", "action: {type: trash, requires_admin: true}", "admin");
    refuses("action", "action: {type: trash, command: [brew, x]}", "only native_command");
}

#[test]
fn owner_commands_need_a_preview_and_confirmation() {
    let native = |rest: &str| format!("action: {{type: native_command, {rest}}}");
    refuses("action", &native("command: [brew, cleanup]"), "dry_run_command");
    refuses("action", &native("command: [brew, x], dry_run_command: [brew, x]"), "must differ");
    refuses(
        "action",
        &native("command: [brew, x], dry_run_command: [brew, y], requires_confirmation: false"),
        "confirmation",
    );
    for program in ["sh", "sudo", "rm", "/bin/ls", "osascript", ""] {
        let action = native(&format!("command: ['{program}', x], dry_run_command: [brew, y]"));
        refuses("action", &action, "command [");
    }
}

#[test]
fn typos_and_bad_metadata_are_refused() {
    let with = |extra: &str| load(&format!("{GOOD}{extra}\n")).unwrap_err();
    assert!(with("never_tuch: ['~/x']").contains("unknown field"));
    assert!(with("never_touch: [x]").contains("must start with"));
    assert!(with("references: ['http://example.com']").contains("https"));
    assert!(
        with("verified: {macos: '15', measured_bytes: 0, date: '2026-01-01'}")
            .contains("more than 0")
    );
    assert!(
        with("verified: {macos: '15', measured_bytes: 9, date: 'today'}").contains("YYYY-MM-DD")
    );
    refuses("id", "id: Test Rule", "must look like");
    refuses("id", "id: other.rule", "must be named");
    refuses("explanation", "explanation: ' '", "explanation is empty");
}

#[test]
fn every_problem_is_reported_and_duplicates_are_caught() {
    let bad =
        GOOD.replace("explanation: A test rule.", "explanation: ''").replace("tier: 1", "tier: 4");
    let error = load(&bad).unwrap_err();
    assert!(error.contains("explanation is empty") && error.contains("tier 4 must use"), "{error}");

    let twice = [("test.rule.yaml", GOOD), ("test.rule.yaml", GOOD)];
    assert!(Catalog::from_sources(twice).unwrap_err().to_string().contains("duplicate id"));
}

/// The three worked examples from docs/RULES-CATALOG.md load. The third one there
/// lacks the required `explanation`, so the test adds it.
#[test]
fn the_documented_examples_are_valid() {
    let doc = include_str!("../../../docs/RULES-CATALOG.md");
    let examples: Vec<(String, String)> = doc
        .split("```yaml\n")
        .skip(2) // text before the first block, then the schema outline
        .map(|block| {
            let yaml = block.split("```").next().unwrap();
            let id = yaml.lines().next().unwrap().trim_start_matches("id: ");
            let missing = if yaml.contains("explanation:") { "" } else { "explanation: Site data" };
            (format!("{id}.yaml"), format!("{yaml}{missing}\n"))
        })
        .collect();
    assert_eq!(examples.len(), 3);
    let catalog =
        Catalog::from_sources(examples.iter().map(|(name, yaml)| (name.as_str(), yaml.as_str())))
            .unwrap();
    let tiers: Vec<_> = catalog.rules().iter().map(|r| (r.id.as_str(), r.tier)).collect();
    assert_eq!(
        tiers,
        [
            ("browser.chrome.site_data", Tier::Personal),
            ("xcode.derived_data", Tier::Safest),
            ("xcode.simctl_unavailable", Tier::CheckFirst),
        ]
    );
}
