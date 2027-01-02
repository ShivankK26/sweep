//! What the rule validator accepts and refuses.

use undust_core::{Catalog, Tier};

const GOOD: &str = r#"
id: test.rule
app: {name: Test}
category: system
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
        "~/.ollama/id_ed25519",
        "~/Library/Application Support/Google/Chrome/*/GPUCache",
        "~/Library/Application Support/Firefox/Profiles/*/storage",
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

/// Only named caches and logs of AI agents may be cleaned; showing the rest is fine.
#[test]
fn agent_data_can_only_be_shown() {
    for path in [
        "~/.claude/projects",
        "~/.claude/projects/*/memory",
        "~/.claude/skills",
        "~/.agents/skills",
        "~/.codex/sessions",
        "~/.cursor/chats",
        "~/.codex/worktrees",
        "~/.claude",
    ] {
        let line = format!(r#"targets: [{{path: "{path}", search: children}}]"#);
        let error = load(&GOOD.replace(target_line(), &line)).expect_err(path);
        assert!(error.contains("AI agents"), "{path}: {error}");
        let shown = GOOD
            .replace(target_line(), &line)
            .replace("tier: 1", "tier: 3")
            .replace("{type: trash}", "{type: review_only}")
            .replace("{cost: low}", "{cost: irreplaceable}");
        assert!(load(&shown).is_ok(), "{path} may be shown");
    }
    let line = r#"targets: [{path: "~/.claude/debug", search: children}]"#;
    assert!(load(&GOOD.replace(target_line(), line)).is_ok());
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
    refuses("action", "action: {type: trash, command: [go, clean, -cache]}", "only native_command");
}

/// A valid rule with an owner command, like `rules/catalog/go.build_cache.yaml`.
const COMMAND: &str = r#"
id: test.rule
app: {name: Test}
category: system
tier: 1
targets: [{path: "~/Library/Caches/go-build"}]
size: {method: du_allocated}
tool: {name: go, version_command: [go, version], versions: ">=1.11, <2", locations: [{command: [go, env, GOCACHE]}]}
action: {type: native_command, command: [go, clean, -cache], dry_run_command: [go, clean, -n, -cache], undoable: false}
rebuild: {cost: low}
explanation: A test rule.
"#;

#[track_caller]
fn refuses_command(from: &str, to: &str, message: &str) {
    assert!(COMMAND.contains(from), "no '{from}'");
    let error = load(&COMMAND.replace(from, to)).expect_err(to);
    assert!(error.contains(message), "{to}: expected '{message}' in: {error}");
}

#[test]
fn owner_commands_must_be_labelled_and_complete() {
    assert_eq!(load(COMMAND).unwrap().rules().len(), 1);
    refuses_command(", undoable: false", "", "undoable: false");
    refuses_command("undoable: false", "undoable: true", "undoable: false");
    refuses_command(
        "undoable: false",
        "undoable: false, requires_confirmation: false",
        "confirmation",
    );
    refuses_command("command: [go, clean, -cache], ", "", "needs a command");
    refuses_command("tool: {", "#", "needs a tool");
    refuses_command("action: {type: native_command", "action: {type: trash", "only native_command");
    refuses_command(", locations: [{command: [go, env, GOCACHE]}]", "", "needs locations");
    refuses_command("GOCACHE]}", "GOCACHE], subfolder: ../..}", "name of one folder");
    refuses_command(">=1.11, <2", "any", "must look like");
    refuses_command("undoable: false", "undoable: false, dry_run_paths: '^rm'", "one group");
    refuses_command("undoable: false", "undoable: false, dry_run_paths: '('", "bad regex");
    refuses_command("{method: du_allocated}", "{method: command}", "needs size.command");
    refuses_command("{method: du_allocated}", "{parse: docker_build_cache}", "size.method");
    refuses_command("{method: du_allocated}", "{parse: guess}", "unknown variant");
}

#[test]
fn a_rule_cannot_bring_its_own_command() {
    for command in [
        "[go, clean, -testcache]",
        "[go, clean, -cache, ./...]",
        "[/usr/local/go/bin/go, clean, -cache]",
        "[go, clean, -n, -cache]",
        "[npm, cache, clean, --force]",
        "[sh, -c, 'go clean -cache']",
        "[sudo, go, clean, -cache]",
        "[rm, -rf, /]",
        "['']",
        "[]",
    ] {
        let to = format!("command: {command}, dry");
        refuses_command("command: [go, clean, -cache], dry", &to, "command");
    }
}

/// Everything but `action.command` runs for a preview, before the user agreed.
#[test]
fn a_cleanup_cannot_pose_as_a_question() {
    let known = "not in the list of known questions";
    let cleanup = "[go, clean, -cache]";
    refuses_command("[go, version]", cleanup, known);
    refuses_command("[go, env, GOCACHE]", cleanup, known);
    refuses_command("[go, clean, -n, -cache]", cleanup, known);
    let check =
        format!("versions: '>=1', checks: [{{command: {cleanup}, pattern: x, otherwise: y}}]");
    refuses_command("versions: \">=1.11, <2\"", &check, known);
    let size = format!("{{method: command, command: {cleanup}, parse: docker_build_cache}}");
    refuses_command("{method: du_allocated}", &size, known);
}

#[test]
fn typos_and_bad_metadata_are_refused() {
    let with = |extra: &str| load(&format!("{GOOD}{extra}\n")).unwrap_err();
    assert!(with("never_tuch: ['~/x']").contains("unknown field"));
    assert!(with("never_touch: [x]").contains("must start with"));
    refuses("in_use", r#"in_use: {lock_files: ["~/a-{b,c}"]}"#, "cannot use braces");
    assert!(with("references: ['http://example.com']").contains("https"));
    assert!(
        with("verified: {macos: '15', measured_bytes: 0, date: '2026-01-01'}")
            .contains("more than 0")
    );
    assert!(
        with("verified: {macos: '15', measured_bytes: 9, date: 'today'}").contains("YYYY-MM-DD")
    );
    refuses("category", "", "missing field `category`");
    refuses("category", "category: games", "unknown variant");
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

/// The three worked examples from docs/RULES-CATALOG.md load.
#[test]
fn the_documented_examples_are_valid() {
    let doc = include_str!("../../../docs/RULES-CATALOG.md");
    let examples: Vec<(String, String)> = doc
        .split("```yaml\n")
        .skip(2) // text before the first block, then the schema outline
        .map(|block| {
            let yaml = block.split("```").next().unwrap();
            let id = yaml.lines().next().unwrap().trim_start_matches("id: ");
            (format!("{id}.yaml"), yaml.to_string())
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
            ("huggingface.hub", Tier::Personal),
            ("xcode.derived_data", Tier::Safest),
            ("xcode.unavailable_simulators", Tier::CheckFirst),
        ]
    );
}
