//! Coding agents: which of their versions is in use, and the work trees they left in
//! projects.

use std::{
    cmp::Ordering,
    fs,
    path::{Path, PathBuf},
};

use super::{Accuracy, Draft, Finding, Reporter, Section, rules::shortened};
use crate::{
    ScanReport, Tier,
    measure::list,
    purge::Roots,
    scan::Item,
    updates::version::{compare, is_version},
};

/// Rules that find every installed version, and links that lead to the one in use.
const VERSIONS: &[(&str, &[&str])] = &[
    ("claude_code.versions", &[".local/bin/claude"]),
    ("copilot.versions", &[".local/bin/copilot"]),
    ("cursor_agent.versions", &[".local/bin/cursor-agent", ".local/bin/agent"]),
];

/// The version in use stays, and so does the newest of the others, which is the way back.
pub fn versions(reporter: &Reporter, found: &ScanReport, draft: &mut Draft) {
    let home = reporter.guard.home();
    for (rule_id, links) in VERSIONS {
        let Some(finding) = found.findings.iter().find(|f| f.rule_id == *rule_id) else { continue };
        draft.replace_rule(rule_id);
        let targets: Vec<PathBuf> =
            links.iter().filter_map(|link| fs::canonicalize(home.join(link)).ok()).collect();
        // One tool can keep its versions in two places, such as the Claude app.
        let mut folders: Vec<&Path> =
            finding.items.iter().filter_map(|item| item.path.as_path().parent()).collect();
        folders.sort();
        folders.dedup();
        for folder in folders {
            let items = finding.items.iter();
            let mut items: Vec<&Item> =
                items.filter(|item| item.path.as_path().parent() == Some(folder)).collect();
            items.sort_by(|a, b| order(b.path.as_path(), a.path.as_path()));
            // Without a link, the newest one.
            let active = items
                .iter()
                .position(|item| targets.iter().any(|t| t.starts_with(item.path.as_path())))
                .unwrap_or(0);
            let way_back = (0..items.len()).find(|index| *index != active);
            for (index, item) in items.iter().enumerate() {
                let path = item.path.as_path();
                let version = path.file_name().unwrap_or_default().to_string_lossy();
                let (tier, reason) = if index == active {
                    (Tier::Keep, "This version is in use.")
                } else if Some(index) == way_back {
                    (Tier::Keep, "The way back if there is a problem with the one in use.")
                } else {
                    (
                        Tier::CheckFirst,
                        "An older version. The one in use and the way back are there too.",
                    )
                };
                let mut new = Finding::new(
                    Section::Agents,
                    format!("version:{}", shortened(path, &home.display().to_string())),
                    format!("{} {version}", finding.app),
                    tier,
                )
                .because(reason)
                .owned_by(Some(&finding.app), None)
                .at(vec![path.into()])
                .sized(
                    Some(if tier == Tier::Keep {
                        item.allocated_bytes
                    } else {
                        item.reclaimable_bytes
                    }),
                    if item.complete { Accuracy::Exact } else { Accuracy::AtLeast },
                );
                // That another version runs says nothing about this one.
                new.in_use = draft.ledger.in_use(&new.paths);
                draft.ledger.remember(path, &new.id);
                draft.findings.push(new);
            }
        }
    }
}

/// By version, if both have one.
fn order(a: &Path, b: &Path) -> Ordering {
    let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (a, b) = (name(a), name(b));
    if is_version(&a) && is_version(&b) { compare(&a, &b).then(a.cmp(&b)) } else { a.cmp(&b) }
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
