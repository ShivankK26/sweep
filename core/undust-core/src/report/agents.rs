//! Coding agents: which of their versions is in use, and the work trees they left in
//! projects.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{Accuracy, Draft, Finding, Reporter, Section, rules::shortened};
use crate::{
    ScanReport, Tier,
    measure::list,
    purge::Roots,
    scan::{Item, WithheldReason},
};

/// Rules whose newest version, and the one a link leads to, the scan keeps (`keep_newest`),
/// with those links.
const VERSIONS: &[(&str, &[&str])] = &[
    ("claude_code.versions", &[".local/bin/claude"]),
    ("copilot.versions", &[".local/bin/copilot"]),
    ("cursor_agent.versions", &[".local/bin/cursor-agent", ".local/bin/agent"]),
];

/// One line for each version, in the same tier as in `undust scan`: what the scan keeps is
/// tier 4, the older ones it shows are tier 2.
pub fn versions(reporter: &Reporter, found: &ScanReport, draft: &mut Draft) {
    let home = reporter.guard.home();
    let home_text = home.display().to_string();
    for (rule_id, links) in VERSIONS {
        let finding = found.findings.iter().find(|f| f.rule_id == *rule_id);
        let kept: Vec<PathBuf> = found
            .withheld
            .iter()
            .filter(|w| w.rule_id == *rule_id && matches!(w.reason, WithheldReason::KeptVersion(_)))
            .map(|w| PathBuf::from(&w.path))
            .collect();
        if finding.is_none() && kept.is_empty() {
            continue;
        }
        draft.replace_rule(rule_id);
        let app = finding
            .map(|f| f.app.clone())
            .or_else(|| reporter.catalog.get(rule_id).map(|rule| rule.app.name.clone()));
        let app = app.unwrap_or_default();
        let targets: Vec<(PathBuf, &str)> = links
            .iter()
            .filter_map(|link| Some((fs::canonicalize(home.join(link)).ok()?, *link)))
            .collect();
        let older: Vec<&Item> = finding.map(|f| f.items.iter().collect()).unwrap_or_default();
        let mut folders: Vec<PathBuf> = older
            .iter()
            .map(|item| item.path.as_path())
            .chain(kept.iter().map(PathBuf::as_path))
            .filter_map(|path| path.parent().map(Path::to_path_buf))
            .collect();
        folders.sort();
        folders.dedup();
        // The same version can be in several folders, such as those of the Claude app.
        let named = |path: &Path| {
            let version = path.file_name().unwrap_or_default().to_string_lossy();
            let (owner, place) = place(path, home);
            let title = if folders.len() > 1 {
                format!("{app} {version} ({place})")
            } else {
                format!("{app} {version}")
            };
            (title, owner)
        };
        for path in &kept {
            let (title, owner) = named(path);
            let linked = targets.iter().find(|(target, _)| target.starts_with(path));
            let reason = match linked {
                Some((_, link)) => format!("~/{link} leads to this version, so Undust keeps it."),
                None => "The newest version in its folder, so Undust keeps it.".into(),
            };
            let new = Finding::new(
                Section::Agents,
                format!("version:{}", shortened(path, &home_text)),
                title,
                Tier::Keep,
            )
            .because(reason)
            .owned_by(Some(owner.as_deref().unwrap_or(&app)), None);
            if let Some(new) = draft.ledger.fill(new, vec![path.clone()]) {
                draft.ledger.remember(path, &new.id);
                draft.findings.push(new);
            }
        }
        for item in older {
            let path = item.path.as_path();
            let (title, owner) = named(path);
            let mut new = Finding::new(
                Section::Agents,
                format!("version:{}", shortened(path, &home_text)),
                title,
                Tier::CheckFirst,
            )
            .because("An older version. The newest, and the one a link leads to, stay.")
            .owned_by(Some(owner.as_deref().unwrap_or(&app)), None)
            .at(vec![path.into()])
            .sized(
                Some(item.reclaimable_bytes),
                if item.complete { Accuracy::Exact } else { Accuracy::AtLeast },
            );
            new.in_use = draft.ledger.in_use(&new.paths);
            draft.ledger.remember(path, &new.id);
            draft.findings.push(new);
        }
    }
}

/// Who keeps a version there, and a short name of the place: an app keeps them in its
/// folder in `~/Library/Application Support`.
fn place(version: &Path, home: &Path) -> (Option<String>, String) {
    let folder = version.parent().unwrap_or(version);
    let support = home.join("Library/Application Support");
    if let Ok(inside) = folder.strip_prefix(&support) {
        let mut parts = inside.iter().map(|part| part.to_string_lossy().into_owned());
        if let Some(owner) = parts.next() {
            let rest: Vec<String> = parts.collect();
            let place = if rest.is_empty() {
                format!("{owner} app")
            } else {
                format!("{owner} app, {}", rest.join("/"))
            };
            return (Some(owner), place);
        }
    }
    (None, "command line".into())
}

/// Folders between a folder for projects and a project: `~/code/company/app`.
const PROJECT_DEPTH: usize = 2;

/// Claude Code puts work trees into the project itself.
pub fn worktrees(reporter: &Reporter, draft: &mut Draft) {
    let Ok(roots) = Roots::new(reporter.guard).resolve() else { return };
    let mut projects: Vec<(PathBuf, usize)> =
        roots.used.into_iter().map(|root| (root.path, 0)).collect();
    while let Some((folder, depth)) = projects.pop() {
        let trees = list(&folder.join(".claude/worktrees")).unwrap_or_default();
        for path in trees.into_iter().filter(|path| is_folder(path)) {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let project = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let home = reporter.guard.home().display().to_string();
            let finding = Finding::new(
                Section::Agents,
                format!("worktree:{}", shortened(&path, &home)),
                format!("Work tree \"{name}\" in {project}"),
                Tier::Personal,
            )
            .because(
                "An AI agent worked here. Changes in it that are not committed are nowhere else.",
            );
            if let Some(finding) = draft.ledger.fill(finding, vec![path]) {
                draft.findings.push(finding);
            }
        }
        if depth < PROJECT_DEPTH {
            let children = list(&folder).unwrap_or_default().into_iter().filter(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                !name.starts_with('.') && name != "node_modules" && is_folder(path)
            });
            projects.extend(children.map(|path| (path, depth + 1)));
        }
    }
}

fn is_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_dir())
}
