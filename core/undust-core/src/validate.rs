//! Checks a rule for mistakes that would make it unsafe or meaningless.
//!
//! Validation is the first line of defence and [`PathGuard`] the second: the
//! guard checks every matched path again at scan time.

use std::{fmt, path::Path, sync::LazyLock};

use regex::Regex;

use crate::{
    DenyReason, PathGuard, Tier,
    pattern::{self, PathSet},
    rule::{ActionType, RebuildCost, Rule, Search, SizeMethod, Target},
    tool::{self, VersionRange},
};

/// Folders shared by many apps. A rule has to say what it wants from them.
const SHARED_FOLDERS: &[&str] = &[
    "~",
    "~/.cache",
    "~/.config",
    "~/.local/share",
    "~/Downloads",
    "~/Library",
    "~/Library/Application Support",
    "~/Library/Caches",
    "~/Library/Containers",
    "~/Library/Group Containers",
    "~/Library/Logs",
    "~/Library/Preferences",
    "/Applications",
    "/Library",
    "/Library/Application Support",
    "/Library/Caches",
    "/Library/Logs",
];

static ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_]*(\.[a-z0-9_]+)+$").expect("valid regex"));
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])$").expect("valid regex")
});

/// Something wrong with a rule file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub file: String,
    pub message: String,
}

impl Problem {
    pub fn new(file: &str, message: impl Into<String>) -> Self {
        Self { file: file.into(), message: message.into() }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.message)
    }
}

/// Returns every problem found in `rule`, which was loaded from `file`.
pub fn rule(file: &str, rule: &Rule) -> Vec<Problem> {
    let mut messages = Vec::new();
    identity(file, rule, &mut messages);
    tier(rule, &mut messages);
    action(rule, &mut messages);
    tool(rule, &mut messages);
    size(rule, &mut messages);
    for target in &rule.targets {
        if let Err(message) = check_target(rule, target) {
            messages.push(format!("target '{}': {message}", target.path));
        }
    }
    for glob in rule.never_touch.iter().chain(&rule.in_use.lock_files) {
        if let Err(message) = check_protective_glob(glob) {
            messages.push(format!("'{glob}': {message}"));
        }
    }
    // Taken literally, so such a lock would never be found.
    if let Some(glob) = rule.in_use.lock_files.iter().find(|glob| glob.contains(['{', '}'])) {
        messages.push(format!("'{glob}': lock_files cannot use braces, list each file"));
    }
    messages.into_iter().map(|message| Problem::new(file, message)).collect()
}

fn identity(file: &str, rule: &Rule, out: &mut Vec<String>) {
    if !ID.is_match(&rule.id) {
        out.push(format!("id '{}' must look like 'app.what_it_is'", rule.id));
    }
    if file != format!("{}.yaml", rule.id) {
        out.push(format!("the file must be named '{}.yaml'", rule.id));
    }
    if rule.app.name.trim().is_empty() {
        out.push("app.name is empty".into());
    }
    if rule.explanation.trim().is_empty() {
        out.push("explanation is empty".into());
    }
    if rule.disabled.as_ref().is_some_and(|why| why.trim().is_empty()) {
        out.push("disabled must say why the rule is turned off".into());
    }
    for url in &rule.references {
        if !url.starts_with("https://") {
            out.push(format!("reference '{url}' must be an https:// link"));
        }
    }
    if let Some(verified) = &rule.verified {
        if verified.measured_bytes == 0 {
            out.push("verified.measured_bytes must be more than 0".into());
        }
        if !DATE.is_match(&verified.date) {
            out.push("verified.date must be YYYY-MM-DD".into());
        }
    }
}

fn tier(rule: &Rule, out: &mut Vec<String>) {
    let cost = rule.rebuild.cost;
    if rule.tier == Tier::Safest && cost > RebuildCost::Medium {
        out.push("tier 1 needs a rebuild cost of none, low or medium".into());
    }
    if rule.tier.is_actionable() && cost == RebuildCost::Irreplaceable {
        out.push("irreplaceable data must be tier 3 or 4".into());
    }
    let kind = rule.action.kind;
    if rule.tier == Tier::Keep && kind != ActionType::ReviewOnly {
        out.push("tier 4 must use action type review_only".into());
    }
    if rule.tier == Tier::Personal && !matches!(kind, ActionType::ReviewOnly | ActionType::OpenUi) {
        out.push("tier 3 must use action type review_only or open_ui".into());
    }
    if rule.tier == Tier::Safest && rule.action.requires_admin {
        out.push("a rule that needs admin rights cannot be tier 1".into());
    }
}

fn action(rule: &Rule, out: &mut Vec<String>) {
    let action = &rule.action;
    if action.kind == ActionType::NativeCommand {
        if action.undoable != Some(false) {
            out.push("native_command deletes immediately, so it must say undoable: false".into());
        }
        if !action.requires_confirmation {
            out.push("native_command cannot be undone, so it must require confirmation".into());
        }
        match &action.command {
            Some(argv) if tool::is_cleanup(argv) => {}
            Some(argv) => out.push(format!("command {argv:?}: not in the list of known cleanups")),
            None => out.push("native_command needs a command".into()),
        }
        if rule.tool.is_none() {
            out.push("native_command needs a tool".into());
        }
    } else {
        if action.command.is_some() || action.dry_run_command.is_some() || rule.tool.is_some() {
            out.push("only native_command may have a command or a tool".into());
        }
        if action.kind == ActionType::Trash && action.undoable == Some(false) {
            out.push("trash is undoable".into());
        }
    }
    match (&action.dry_run_paths, &action.dry_run_command) {
        (Some(_), None) => out.push("dry_run_paths needs dry_run_command".into()),
        (Some(regex), Some(_)) => match Regex::new(regex) {
            Ok(regex) if regex.captures_len() == 2 => {}
            Ok(_) => out.push("dry_run_paths needs exactly one group".into()),
            Err(e) => out.push(format!("bad regex '{regex}': {e}")),
        },
        (None, _) => {}
    }
    if action.quit_and_relaunch && rule.in_use.processes.is_empty() {
        out.push("quit_and_relaunch needs in_use.processes".into());
    }
}

/// Everything that runs before the user agreed must only ask questions.
fn tool(rule: &Rule, out: &mut Vec<String>) {
    let mut questions: Vec<&Vec<String>> = Vec::new();
    questions.extend(&rule.action.dry_run_command);
    questions.extend(&rule.size.command);
    if let Some(tool) = &rule.tool {
        questions.push(&tool.version_command);
        questions.extend(tool.locations.iter().map(|location| &location.command));
        questions.extend(tool.checks.iter().map(|check| &check.command));

        if VersionRange::parse(&tool.versions).is_none() {
            out.push(format!("tool.versions '{}' must look like '>=4, <8'", tool.versions));
        }
        // Without this, nothing ties what the tool deletes to what was checked.
        if rule.targets.is_empty() != tool.locations.is_empty() {
            let one = "a tool needs locations if the rule has targets, and only then";
            out.push(one.into());
        }
        for location in &tool.locations {
            let plain =
                |name: &String| !matches!(name.as_str(), "" | "." | "..") && !name.contains('/');
            if !location.subfolder.as_ref().is_none_or(plain) {
                out.push("tool.locations: subfolder must be the name of one folder".into());
            }
        }
        for check in &tool.checks {
            if let Err(e) = Regex::new(&check.pattern) {
                out.push(format!("bad regex '{}': {e}", check.pattern));
            }
        }
        let others = questions.iter().copied().chain(&rule.action.command);
        if others.into_iter().any(|argv| argv.first() != Some(&tool.name)) {
            out.push(format!("every command must run the tool '{}'", tool.name));
        }
    }
    for argv in questions {
        if !tool::is_question(argv) {
            out.push(format!("command {argv:?}: not in the list of known questions"));
        }
    }
}

fn size(rule: &Rule, out: &mut Vec<String>) {
    match rule.size.method {
        SizeMethod::Command if rule.size.command.is_none() => {
            out.push("size.method 'command' needs size.command".into());
        }
        SizeMethod::Command if rule.size.parse.is_none() => {
            out.push("size.command needs size.parse".into());
        }
        SizeMethod::Command
            if rule.action.kind != ActionType::NativeCommand || !rule.targets.is_empty() =>
        {
            out.push("size.method 'command' is for native_command without targets".into());
        }
        SizeMethod::DuAllocated if rule.size.command.is_some() || rule.size.parse.is_some() => {
            out.push("size.command and size.parse need size.method 'command'".into());
        }
        SizeMethod::DuAllocated if rule.targets.is_empty() => {
            out.push("at least one target is needed".into());
        }
        _ => {}
    }
}

fn check_path_syntax(path: &str) -> Result<(), String> {
    if path.contains('$') {
        return Err("variables and commands are not supported yet".into());
    }
    if path.split('/').any(|part| part == "..") {
        return Err("'..' is not allowed".into());
    }
    Ok(())
}

fn check_target(rule: &Rule, target: &Target) -> Result<(), String> {
    check_path_syntax(&target.path)?;
    if !target.path.starts_with("~/") && !target.path.starts_with('/') {
        return Err("must start with '~/' or '/'".into());
    }
    if target.path.contains("**") {
        return Err("'**' is too broad, use search: walk".into());
    }
    for regex in target.include.iter().chain(&target.exclude) {
        Regex::new(regex).map_err(|e| format!("bad regex '{regex}': {e}"))?;
    }
    if target.search != Search::Walk && (target.min_depth.is_some() || target.max_depth.is_some()) {
        return Err("min_depth and max_depth only apply to search: walk".into());
    }
    if let (Some(min), Some(max)) = (target.min_depth, target.max_depth)
        && min > max
    {
        return Err("min_depth is larger than max_depth".into());
    }
    if target.keep_newest && !matches!(target.search, Search::Glob | Search::Children) {
        return Err("keep_newest only applies to search: glob and children".into());
    }
    if !target.keep_linked_from.is_empty() && !target.keep_newest {
        return Err("keep_linked_from needs keep_newest".into());
    }
    for link in &target.keep_linked_from {
        check_path_syntax(link)?;
        let plain = !pattern::is_glob(link) && !link.contains('{');
        if !(link.starts_with("~/") || link.starts_with('/')) || !plain {
            return Err(format!("keep_linked_from '{link}' must be one path from '~/' or '/'"));
        }
    }

    let paths = pattern::expand_braces(&target.path).ok_or("unbalanced or nested braces")?;
    for path in &paths {
        check_expanded(rule, target, path)?;
    }
    Ok(())
}

/// Checks one path after brace expansion.
fn check_expanded(rule: &Rule, target: &Target, path: &str) -> Result<(), String> {
    let parts: Vec<&str> = path.split('/').collect();
    for part in &parts {
        pattern::component_glob(part).map_err(|e| e.to_string())?;
    }
    let has_glob = parts.iter().any(|part| pattern::is_glob(part));
    match target.search {
        Search::Glob if !has_glob && paths_are_single(target) => {
            return Err("search: glob needs a wildcard".into());
        }
        Search::File if has_glob => return Err("search: file cannot have wildcards".into()),
        _ => {}
    }

    // Tier 4 rules only protect, so they may point anywhere.
    if rule.tier == Tier::Keep {
        return Ok(());
    }

    // Wiping "everything" in a shared folder is never a rule.
    let filtered = !target.include.is_empty();
    let shared = |folder: &str| {
        let folder = folder.trim_end_matches('/');
        SHARED_FOLDERS.iter().any(|s| s.eq_ignore_ascii_case(folder))
    };
    if matches!(target.search, Search::Children | Search::Walk) && !filtered && shared(path) {
        return Err("many apps share this folder, so list what to include".into());
    }
    let mut parent = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            if part.trim_matches('*').is_empty() && !part.is_empty() && !filtered && shared(&parent)
            {
                return Err(format!("'{parent}/{part}' matches every app"));
            }
            parent.push('/');
        }
        parent.push_str(part);
    }

    // The fixed part of the path must not be off limits.
    let home = Path::new("/Users/example");
    let guard = PathGuard::lexical(home).expect("a normal home folder");
    let fixed = parts.iter().take_while(|part| !pattern::is_glob(part)).copied();
    let fixed = pattern::expand_home(&fixed.collect::<Vec<_>>().join("/"), home);
    let is_item = target.search == Search::File || (target.search == Search::Glob && !has_glob);
    // A probe child tells "protected folder whose contents may go" apart from
    // "protected tree".
    let probe = if is_item { fixed } else { fixed.join("undust-probe") };
    // The allowlist for agents names whole paths, so each wildcard stands for a name there.
    let changes = matches!(rule.action.kind, ActionType::Trash | ActionType::NativeCommand);
    if changes {
        let named: Vec<&str> = parts
            .iter()
            .map(|part| if pattern::is_glob(part) { "undust-probe" } else { part })
            .collect();
        let mut item = pattern::expand_home(&named.join("/"), home);
        if matches!(target.search, Search::Children | Search::Walk) {
            item.push("undust-probe");
        }
        if let Err(why @ DenyReason::AgentData(_)) = guard.check_change(&item) {
            return Err(format!("the path guard refuses it: {why}"));
        }
    }
    match guard.check(&probe) {
        Ok(()) => Ok(()),
        Err(why @ (DenyReason::Protected(_) | DenyReason::ContainsProtected(_))) => {
            Err(format!("the path guard refuses it: {why}"))
        }
        Err(why) => Err(why.to_string()),
    }
}

/// `glob` with `{a,b}` but no `*` is fine; a plain path should use `file`.
fn paths_are_single(target: &Target) -> bool {
    !target.path.contains('{')
}

/// Checks a `never_touch` or lock-file glob. These only make a rule more
/// careful, so any place is fine as long as the glob can match something.
fn check_protective_glob(glob: &str) -> Result<(), String> {
    check_path_syntax(glob)?;
    if !["~/", "/", "**/"].iter().any(|start| glob.starts_with(start)) {
        return Err("must start with '~/', '/' or '**/'".into());
    }
    PathSet::new(&[glob.to_string()], Path::new("/Users/example")).map_err(|e| e.to_string())?;
    Ok(())
}
