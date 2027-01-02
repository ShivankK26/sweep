//! What the rules, `undust purge` and the search for unknown folders found, sorted into the
//! sections of the report.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use super::{Accuracy, Draft, Finding, Part, ReportError, Reporter, Section, Suggestion};
use crate::{
    InUse, Rule, ScanReport, Tier, UnmeasuredReason,
    purge::{Artifact, DEFAULT_MIN_AGE, Purger, Roots, Stays},
    report::ask::NoTrash,
    rule::{ActionType, Category},
    scan::{self, KnownBy},
    uninstall::{
        apps::{bundle_id, info, text},
        find_apps,
    },
};

/// Rules about developer tools that are neither a store nor about one of the tools below, by
/// id or by the part before the dot.
const BUILDS: &[&str] = &[
    "android_studio",
    "bazel.output",
    "ccache",
    "dart.analysis_cache",
    "gradle.daemon_logs",
    "gradle.temporary",
    "javascript",
    "jenkins",
    "jetbrains.caches",
    "python.tool_caches",
    "sccache",
    "typescript",
    "unity",
    "xcode",
    "zig",
];
const DOCKER: &[&str] = &["containers", "docker", "lima", "podman", "virtual_machines"];
const SIMULATORS: &[&str] = &["simulator", "xcode.test_devices", "xcode.unavailable_simulators"];
const AGENTS: &[&str] = &[
    "agents",
    "antigravity",
    "chrome_devtools_mcp",
    "claude_code",
    "claude_desktop",
    "codebuddy",
    "codex",
    "conductor",
    "copilot",
    "cursor_agent",
    "gemini",
    "lm_studio",
    "opencode",
    "pytorch.hub",
    "qoder",
    "t3code",
];
const MEDIA: &[&str] = &["cloud", "documents", "ios.device_backups", "spotify.offline_music"];
const UPDATERS: &[&str] = &[
    "ios.firmware",
    "macos.downloaded_updates",
    "macos.install_leftovers",
    "macos.installer_apps",
];

/// Where a rule belongs. Every rule belongs somewhere.
pub fn section_of(rule_id: &str, category: Category) -> Section {
    let tool = rule_id.split('.').next().unwrap_or_default();
    let is_in = |list: &[&str]| list.contains(&rule_id) || list.contains(&tool);
    // A simulator is not a build, although Xcode made it.
    if is_in(SIMULATORS) {
        Section::Simulators
    } else if is_in(AGENTS) || category == Category::AiModels {
        Section::Agents
    } else if is_in(DOCKER) {
        Section::Docker
    } else if is_in(BUILDS) {
        Section::Builds
    } else if is_in(MEDIA) {
        Section::Media
    } else if is_in(UPDATERS) {
        Section::Updaters
    } else {
        match category {
            Category::Browsers => Section::Browsers,
            Category::Developer => Section::Stores,
            Category::System | Category::AiModels => Section::Measure,
        }
    }
}

/// The first sentence, on one line.
pub fn one_line(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.split_once(". ") {
        Some((first, _)) => format!("{first}."),
        None => text,
    }
}

/// How to look at what a rule found, before anything is cleaned.
pub fn suggestion(rule: &Rule) -> Suggestion {
    let tier = rule.effective_tier();
    match rule.action.kind {
        _ if tier == Tier::Keep => Suggestion::Keep,
        ActionType::Trash | ActionType::NativeCommand if tier.is_actionable() => {
            Suggestion::Run(format!("undust clean --rule {}", rule.id))
        }
        _ => Suggestion::ReviewOnly,
    }
}

/// Everything that rules found, unless another section explains it better.
pub fn look(reporter: &Reporter, found: &ScanReport, draft: &mut Draft) {
    let findings = found.findings.iter().filter(|f| f.category != Category::Browsers);
    for finding in findings {
        if draft.replaced.contains(finding.rule_id.as_str()) {
            continue;
        }
        let Some(rule) = reporter.catalog.get(&finding.rule_id) else { continue };
        let items: Vec<&scan::Item> = finding.items.iter().collect();
        let mut new = of_items(rule, finding, &items);
        new.id = finding.rule_id.clone();
        new.title = title(finding, reporter.catalog);
        draft.findings.push(new);
    }
    for section in Section::ALL {
        let of_section = |rule_id: &str| {
            let rule = reporter.catalog.get(rule_id);
            rule.is_some_and(|rule| section_of(rule_id, rule.category) == section)
        };
        let gaps = found.unmeasured.iter().filter(|gap| of_section(&gap.rule_id));
        if gaps.clone().any(|gap| gap.reason == UnmeasuredReason::NeedsFullDiskAccess) {
            draft.partly(section, NEEDS_ACCESS);
        }
        for gap in gaps.filter(|gap| gap.reason == UnmeasuredReason::NeedsCommand) {
            // Then the section asked the tool itself.
            if !draft.replaced.contains(gap.rule_id.as_str()) {
                draft.partly(
                    section,
                    format!(
                        "Only its own tool knows how large this is: 'undust clean --rule {}'",
                        gap.rule_id
                    ),
                );
            }
        }
    }
}

pub const NEEDS_ACCESS: &str = "Parts of it need Full Disk Access, see 'undust doctor'";

/// `npm.cache` and `npm.logs` both belong to npm, so the name of the app is not enough.
fn title(finding: &scan::Finding, catalog: &crate::Catalog) -> String {
    let same_app = catalog.rules().iter().filter(|rule| rule.app.name == finding.app).count();
    let what = finding.rule_id.split_once('.').map_or("", |(_, what)| what).replace('_', " ");
    if same_app > 1 || !finding.app.to_lowercase().contains(&what) {
        format!("{}: {what}", finding.app)
    } else {
        finding.app.clone()
    }
}

/// A finding about some of the items of a rule.
pub fn of_items(rule: &Rule, finding: &scan::Finding, items: &[&scan::Item]) -> Finding {
    let section = section_of(&rule.id, rule.category);
    // What stays gives nothing back.
    let bytes = |item: &scan::Item| item.shown_bytes(finding.tier);
    let complete = items.iter().all(|item| item.complete);
    let accuracy = match (complete, finding.upper_bound) {
        (true, false) => Accuracy::Exact,
        (true, true) => Accuracy::AtMost,
        (false, false) => Accuracy::AtLeast,
        (false, true) => Accuracy::About,
    };
    let mut owners = items.iter().map(|item| item.owner.as_ref()?.bundle_id.as_deref());
    let bundle_id = owners.next().flatten().filter(|id| owners.all(|other| other == Some(id)));
    let allocated: u64 = items.iter().map(|item| item.allocated_bytes).sum();
    let freed: u64 = items.iter().map(|item| bytes(item)).sum();
    let mut reason = one_line(&finding.explanation);
    // pnpm's store, for example: projects link to most of it.
    if finding.tier.is_actionable() && allocated.saturating_sub(freed) >= scan::SHARED_WORTH_A_WORD
    {
        reason += &format!(
            " On the disk it takes up {}, but hard links or clones elsewhere, such as in \
             projects, share the rest, which stays.",
            super::gigabytes(allocated)
        );
    }
    let mut new = Finding::new(section, rule.id.clone(), finding.app.clone(), finding.tier)
        .because(reason)
        .owned_by(Some(&finding.app), bundle_id)
        .at(items.iter().map(|item| item.path.as_path().into()).collect())
        .sized(Some(freed), accuracy);
    if items.len() > 1 {
        let part =
            |item: &&scan::Item| Part { name: item.path.to_string(), bytes: Some(bytes(item)) };
        new = new.with_parts(items.iter().map(part).collect());
    }
    new.declared_tier = finding.declared_tier;
    new.suggestion = suggestion(rule);
    let busy = items.iter().map(|item| &item.in_use).find(|state| !state.is_clear());
    new.in_use = match busy {
        Some(state) if finding.in_use.is_clear() => state.clone(),
        _ => finding.in_use.clone(),
    };
    new
}

/// Large folders that no rule knows.
pub fn unknown(found: &ScanReport, draft: &mut Draft) {
    let Some(unknown) = &found.unknown else { return };
    for folder in &unknown.folders {
        let path = PathBuf::from(&folder.path);
        // Another section may know it by now, such as the libraries in Media.
        if draft.ledger.owner(&path).is_some() {
            continue;
        }
        // What another section found in it, such as backups, is no mystery any more.
        let explained: u64 = draft
            .findings
            .iter()
            .filter(|f| f.part_of.is_none() && !f.paths.is_empty())
            .filter(|f| f.paths.iter().all(|inside| inside.starts_with(&path)))
            .filter_map(|f| f.bytes)
            .sum();
        let bytes = folder.allocated_bytes.saturating_sub(explained);
        if explained > 0 && bytes < unknown.min_bytes {
            continue;
        }
        let owner = folder.owner.as_ref();
        let name = owner.and_then(|owner| owner.name.as_deref().or(owner.bundle_id.as_deref()));
        let folder_name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let accuracy = if folder.complete { Accuracy::Exact } else { Accuracy::AtLeast };
        // So that its size is not mistaken for that of the whole folder.
        let without = if explained > 0 || folder.partly_known {
            " Its size is without what is listed elsewhere in this report."
        } else {
            ""
        };
        let mut finding = Finding::new(
            Section::Measure,
            format!("unknown:{}", shortened(&path, &found.root)),
            format!("Unknown folder {folder_name}"),
            folder.tier,
        )
        .because(match (name, owner.map(|owner| owner.known_by)) {
            (Some(name), Some(KnownBy::LaunchAgent)) => format!(
                "No rule knows this folder. The launch agent {name} seems to belong to it, and \
                 'undust audit' says whether that still starts anything.{without}"
            ),
            (Some(name), _) if name != folder_name => {
                format!("No rule knows this folder. It seems to belong to {name}.{without}")
            }
            _ => format!(
                "No rule knows this folder. Find out what it is before you do anything.{without}"
            ),
        })
        .owned_by(
            owner.and_then(|owner| owner.name.as_deref()),
            owner.and_then(|owner| owner.bundle_id.as_deref()),
        )
        .at(vec![path])
        .sized(Some(bytes), accuracy);
        finding.in_use = folder.in_use.clone();
        draft.findings.push(finding);
    }
}

/// `~/…` instead of the whole path, so that an id does not depend on the user.
pub fn shortened(path: &Path, home: &str) -> String {
    match path.strip_prefix(home) {
        Ok(inside) => format!("~/{}", inside.display()),
        Err(_) => path.display().to_string(),
    }
}

/// What build tools left in the user's projects, by project.
pub fn projects(reporter: &Reporter, draft: &mut Draft) -> Result<(), ReportError> {
    let roots = match Roots::new(reporter.guard).resolve() {
        Ok(roots) => roots.used,
        Err(_) => {
            draft.partly(Section::Builds, "Undust could not read its list of project folders");
            return Ok(());
        }
    };
    let purger = Purger {
        catalog: reporter.catalog,
        guard: reporter.guard,
        probe: reporter.probe,
        trash: &NoTrash,
        tools: reporter.tools,
        walk: draft.ledger.walk().clone(),
    };
    let found = purger.find(&roots, DEFAULT_MIN_AGE, reporter.now)?;
    let home = reporter.guard.home().display().to_string();
    for project in &found.projects {
        let mut groups: BTreeMap<(bool, Tier), Vec<&Artifact>> = BTreeMap::new();
        for artifact in &project.artifacts {
            let tier = match &artifact.stays {
                // These are the user's work, or may be.
                Some(
                    Stays::GitTracks
                    | Stays::HasRepository(_)
                    | Stays::Protected(_)
                    | Stays::NoMarker(_)
                    | Stays::GitDoesNotIgnore,
                ) => Tier::Keep,
                _ => artifact.tier(),
            };
            groups.entry((artifact.stays.is_none(), tier)).or_default().push(artifact);
        }
        let name = project.path.file_name().unwrap_or_default().to_string_lossy();
        for ((is_ready, tier), artifacts) in groups {
            let id = format!(
                "project:{}{}",
                shortened(&project.path, &home),
                match (is_ready, tier) {
                    (true, _) => "",
                    (false, Tier::Keep) => ":keep",
                    (false, _) => ":stays",
                }
            );
            let mut finding =
                Finding::new(Section::Builds, id, format!("Build outputs of {name}"), tier)
                    .at(artifacts.iter().map(|artifact| artifact.path().into()).collect())
                    .sized(
                        Some(artifacts.iter().map(|artifact| artifact.reclaimable_bytes).sum()),
                        Accuracy::Exact,
                    )
                    .with_parts(
                        artifacts
                            .iter()
                            .map(|artifact| Part {
                                name: shortened(artifact.path(), &home),
                                bytes: Some(artifact.reclaimable_bytes),
                            })
                            .collect(),
                    );
            let why = artifacts.iter().find_map(|artifact| artifact.stays.as_ref());
            finding.in_use = match why {
                Some(Stays::InUse(evidence)) => InUse::Yes { evidence: evidence.clone() },
                Some(Stays::InUseUnknown(reason)) => InUse::Unknown { reason: reason.clone() },
                _ => draft.ledger.in_use(&finding.paths),
            };
            finding.reason = match why {
                None => "The next build or install makes these again.".into(),
                Some(why) => format!("It stays for now: {}.", stays(why)),
            };
            if is_ready {
                finding.suggestion = Suggestion::Run("undust purge".into());
            }
            for path in finding.paths.clone() {
                draft.ledger.remember(&path, &finding.id);
            }
            draft.findings.push(finding);
        }
    }
    let gaps = found.unmeasured.into_iter().map(|gap| (gap.path, gap.reason));
    draft.ledger.note_gaps(gaps);
    Ok(())
}

/// Without what git or macOS said, which can contain anything.
fn stays(why: &Stays) -> String {
    match why {
        Stays::GitUnknown(_) => "git does not say whether it tracks it".into(),
        Stays::SavedUnknown(_) => "git does not say whether all work in it is saved".into(),
        Stays::Failed(_) => "it could not be checked".into(),
        why => why.to_string(),
    }
}

/// An installed app, as far as the report needs to know it.
#[derive(Clone, Debug)]
pub struct Installed {
    pub path: PathBuf,
    pub name: String,
    pub bundle_id: Option<String>,
    pub version: Option<String>,
    pub build: Option<String>,
}

/// The installed apps, from their `Info.plist`.
pub struct Programs(Vec<Installed>);

impl Programs {
    pub fn installed(folders: &[PathBuf]) -> Self {
        let (bundles, _) = find_apps(folders);
        Self(bundles.iter().filter_map(|bundle| Installed::read(bundle)).collect())
    }

    pub fn by_id(&self, id: &str) -> Option<&Installed> {
        self.0.iter().find(|app| {
            app.bundle_id.as_deref().is_some_and(|theirs| theirs.eq_ignore_ascii_case(id))
        })
    }

    pub fn by_name(&self, name: &str) -> Option<&Installed> {
        let plain = |text: &str| text.to_lowercase().replace([' ', '-', '_'], "");
        self.0.iter().find(|app| plain(&app.name) == plain(name))
    }

    /// The app that a program is part of.
    pub fn around(&self, program: &Path) -> Option<&Installed> {
        self.0.iter().find(|app| program.starts_with(&app.path))
    }

    /// The app that brings a helper with this name, which macOS copied to
    /// `/Library/PrivilegedHelperTools`. Apps keep the original in
    /// `Contents/Library/LaunchServices`, and name it after their own id.
    pub fn of_helper(&self, name: &str) -> Option<&Installed> {
        let ships = |app: &&Installed| {
            app.path.join("Contents/Library/LaunchServices").join(name).symlink_metadata().is_ok()
        };
        let is_named_after = |app: &&Installed| {
            app.bundle_id.as_deref().is_some_and(|id| {
                let (name, id) = (name.to_ascii_lowercase(), id.to_ascii_lowercase());
                name == id || name.strip_prefix(&id).is_some_and(|rest| rest.starts_with('.'))
            })
        };
        self.0.iter().find(ships).or_else(|| self.0.iter().find(is_named_after))
    }
}

impl Installed {
    pub fn read(bundle: &Path) -> Option<Self> {
        let info = info(bundle)?;
        Some(Self {
            path: bundle.into(),
            name: bundle.file_stem()?.to_str()?.into(),
            bundle_id: bundle_id(&info),
            version: text(&info, "CFBundleShortVersionString"),
            build: text(&info, "CFBundleVersion"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_in_the_section_that_people_expect() {
        let catalog = crate::Catalog::embedded().unwrap();
        for (rule, section) in [
            ("npm.cache", Section::Stores),
            ("rustup.toolchains", Section::Stores),
            ("xcode.derived_data", Section::Builds),
            ("xcode.archives", Section::Builds),
            ("xcode.unavailable_simulators", Section::Simulators),
            ("simulator.app_data", Section::Simulators),
            ("docker.vm_disk", Section::Docker),
            ("claude_code.chats", Section::Agents),
            ("t3code.worktrees", Section::Agents),
            ("conductor.workspaces", Section::Agents),
            ("gh.cache", Section::Stores),
            ("ollama.models", Section::Agents),
            ("browser.chrome.cache", Section::Browsers),
            ("cloud.synced_folders", Section::Media),
            ("ios.device_backups", Section::Media),
            ("macos.downloaded_updates", Section::Updaters),
            ("slack.cache", Section::Measure),
        ] {
            let category = catalog.get(rule).unwrap().category;
            assert_eq!(section_of(rule, category), section, "{rule}");
        }
        // A name that no rule has any more would hide a mistake.
        for name in [BUILDS, DOCKER, SIMULATORS, AGENTS, MEDIA, UPDATERS].concat() {
            let is_used = |rule: &Rule| rule.id == name || rule.id.split('.').next() == Some(name);
            assert!(catalog.rules().iter().any(is_used), "{name}");
        }
    }

    #[test]
    fn reasons_are_one_line() {
        assert_eq!(one_line("First one.\n  Second one."), "First one.");
        assert_eq!(one_line("Version 1.2 of\nit"), "Version 1.2 of it");
    }
}
