//! The part of `sweep-core` the Swift app can call.
//!
//! Kept small on purpose: it converts engine results into plain records and
//! adds no logic. Calls block, so the app must not make them on the main thread.

mod access;
mod audit;
mod history;
mod lens;
mod memory;
mod uninstall;

use std::path::{Path, PathBuf};

use sweep_core::{
    Catalog, CleanReport, Cleaner, Commands, History, InUse, InUseProbe, Journal, PathGuard, Plan,
    ScanOptions, Selection, SystemProbe, Tier, Tools, UnmeasuredReason,
    rule::{ActionType, Category},
    scan,
    scan::TierTotal,
    system_trash,
    undo::past_commands,
};

use self::access::FullDiskAccess;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum EngineError {
    #[error(transparent)]
    Catalog(#[from] sweep_core::CatalogError),
    #[error(transparent)]
    Scan(#[from] sweep_core::ScanError),
    #[error(transparent)]
    Journal(#[from] sweep_core::JournalError),
    #[error("{0}")]
    Command(String),
    #[error(transparent)]
    Audit(#[from] sweep_core::AuditError),
    #[error("cannot read the memory use: {0}")]
    Memory(#[from] std::io::Error),
}

/// Mirrors [`sweep_core::Tier`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SafetyTier {
    Safest,
    CheckFirst,
    Personal,
    Keep,
}

impl From<Tier> for SafetyTier {
    fn from(tier: Tier) -> Self {
        match tier {
            Tier::Safest => Self::Safest,
            Tier::CheckFirst => Self::CheckFirst,
            Tier::Personal => Self::Personal,
            Tier::Keep => Self::Keep,
        }
    }
}

/// Mirrors [`sweep_core::rule::Category`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CleanupCategory {
    Browsers,
    Developer,
    AiModels,
    System,
}

impl From<Category> for CleanupCategory {
    fn from(category: Category) -> Self {
        match category {
            Category::Browsers => Self::Browsers,
            Category::Developer => Self::Developer,
            Category::AiModels => Self::AiModels,
            Category::System => Self::System,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct TierSummary {
    pub tier: SafetyTier,
    pub items: u64,
    pub reclaimable_bytes: u64,
}

impl From<&TierTotal> for TierSummary {
    fn from(total: &TierTotal) -> Self {
        Self {
            tier: total.tier.into(),
            items: total.items as u64,
            reclaimable_bytes: total.reclaimable_bytes,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CategorySummary {
    pub category: CleanupCategory,
    /// Always all four tiers, in order.
    pub tiers: Vec<TierSummary>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct FindingSummary {
    pub rule_id: String,
    pub app: String,
    pub category: CleanupCategory,
    pub tier: SafetyTier,
    pub explanation: String,
    pub warning: Option<String>,
    pub items: u64,
    pub reclaimable_bytes: u64,
    /// The action may free less than `reclaimable_bytes`.
    pub upper_bound: bool,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// `None` when there is nothing to do except look.
    pub undoable: Option<bool>,
    /// `None` when Sweep cannot tell.
    pub in_use: Option<bool>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ScanSummary {
    pub root: String,
    /// Always all four tiers, in order.
    pub tiers: Vec<TierSummary>,
    /// Always all categories, in order.
    pub categories: Vec<CategorySummary>,
    pub findings: Vec<FindingSummary>,
    /// Whether the scan could look everywhere. It may have changed since.
    pub full_disk_access: FullDiskAccess,
    /// What the scan skipped because Full Disk Access is missing. Show this; never
    /// treat it as empty.
    pub skipped_areas: Vec<String>,
    /// Places Sweep could not look into for other reasons. Show this too.
    pub unmeasured_places: u64,
}

#[uniffi::export]
pub fn engine_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Runs a read-only scan of a home folder with the built-in rules.
#[uniffi::export]
pub fn scan_summary(home: String) -> Result<ScanSummary, EngineError> {
    let report = scan(&Catalog::embedded()?, &scan_options(Path::new(&home)), &SystemProbe)?;
    let other_gaps =
        report.unmeasured.iter().filter(|u| u.reason != UnmeasuredReason::NeedsFullDiskAccess);
    Ok(ScanSummary {
        tiers: report.tiers.iter().map(TierSummary::from).collect(),
        categories: report
            .categories
            .iter()
            .map(|c| CategorySummary {
                category: c.category.into(),
                tiers: c.tiers.iter().map(TierSummary::from).collect(),
            })
            .collect(),
        findings: report
            .findings
            .iter()
            .map(|f| FindingSummary {
                rule_id: f.rule_id.clone(),
                app: f.app.clone(),
                category: f.category.into(),
                tier: f.tier.into(),
                explanation: f.explanation.clone(),
                warning: f.warning.clone(),
                items: f.items.len() as u64,
                reclaimable_bytes: f.reclaimable_bytes,
                upper_bound: f.upper_bound,
                complete: f.items.iter().all(|item| item.complete),
                undoable: f.undoable,
                in_use: match f.in_use {
                    InUse::NotApplicable | InUse::No => Some(false),
                    InUse::Yes { .. } => Some(true),
                    InUse::Unknown { .. } => None,
                },
            })
            .collect(),
        unmeasured_places: other_gaps.count() as u64,
        full_disk_access: report.full_disk_access.into(),
        skipped_areas: report.skipped_areas.into_iter().map(|area| area.name).collect(),
        root: report.root,
    })
}

/// Skips what macOS would not let this app read.
fn scan_options(home: &Path) -> ScanOptions {
    let mut options = ScanOptions::new(home);
    options.full_disk_access = sweep_core::full_disk_access(home);
    options
}

/// A cleanup that an owner tool such as Homebrew does. Always deletes
/// immediately and can never be undone; the app has to say so.
#[derive(Clone, Debug, uniffi::Record)]
pub struct OwnerCommand {
    pub rule_id: String,
    pub app: String,
    pub tier: SafetyTier,
    pub explanation: String,
    pub warning: Option<String>,
    pub rebuild_notes: String,
    /// What would run, e.g. `brew cleanup --prune=all`.
    pub command: String,
    /// `None` when unknown. Never show that as zero.
    pub reclaimable_bytes: Option<u64>,
    /// The command may free less than `reclaimable_bytes`.
    pub upper_bound: bool,
    /// Always `false`.
    pub undoable: bool,
    /// The version of the tool. `None` when `blocked` is set.
    pub tool_version: Option<String>,
    /// What the tool says it would do. `None` if it has no dry run.
    pub dry_run: Option<DryRunOutput>,
    /// Why it cannot run now, e.g. because the tool is not installed.
    pub blocked: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DryRunOutput {
    /// The first lines.
    pub lines: Vec<String>,
    pub more_lines: u64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OwnerCommandResult {
    pub command: String,
    /// Already free, unlike space from items in the Trash. `None` when unknown.
    pub freed_bytes: Option<u64>,
    /// Why it failed. It may still have deleted something.
    pub error: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct PastOwnerCommand {
    pub rule_id: String,
    pub command: String,
    pub at_unix_ms: u64,
    pub freed_bytes: Option<u64>,
    pub error: Option<String>,
}

/// Lists the owner commands that found something to clean, or say why they
/// cannot run. Starts the tools, but only to ask them questions.
#[uniffi::export]
pub fn owner_commands(home: String) -> Result<Vec<OwnerCommand>, EngineError> {
    let home = PathBuf::from(home);
    Engine::new(&home, Tools::system, &SystemProbe)?.list()
}

/// Runs one owner command after checking everything again. Refuses unless the
/// user agreed to exactly this: it deletes immediately and cannot be undone.
#[uniffi::export]
pub fn run_owner_command(
    home: String,
    rule_id: String,
    user_agreed_to_permanent_deletion: bool,
) -> Result<OwnerCommandResult, EngineError> {
    let agreed =
        if user_agreed_to_permanent_deletion { Commands::Allowed } else { Commands::Forbidden };
    let home = PathBuf::from(home);
    Engine::new(&home, Tools::system, &SystemProbe)?.run(&rule_id, agreed)
}

/// The owner commands that ran, oldest first.
#[uniffi::export]
pub fn owner_command_history(home: String) -> Result<Vec<PastOwnerCommand>, EngineError> {
    let guard = guard(Path::new(&home))?;
    let past = past_commands(&History::read(guard.home())?);
    Ok(past
        .into_iter()
        .map(|past| PastOwnerCommand {
            rule_id: past.rule_id,
            command: past.command.join(" "),
            at_unix_ms: past.at_unix_ms,
            freed_bytes: past.freed_bytes,
            error: past.error,
        })
        .collect())
}

fn guard(home: &Path) -> Result<PathGuard, EngineError> {
    PathGuard::for_home(home)
        .map_err(|e| EngineError::Command(format!("cannot use {}: {e}", home.display())))
}

/// What the functions above need. Tests bring their own tools and probe.
struct Engine<'a> {
    catalog: Catalog,
    guard: PathGuard,
    tools: Tools,
    probe: &'a dyn InUseProbe,
}

impl<'a> Engine<'a> {
    fn new(
        home: &Path,
        tools: impl FnOnce(&Path) -> Tools,
        probe: &'a dyn InUseProbe,
    ) -> Result<Self, EngineError> {
        let guard = guard(home)?;
        Ok(Self { catalog: Catalog::embedded()?, tools: tools(guard.home()), guard, probe })
    }

    /// Plans these command rules, or all of them, and passes the plan on.
    fn plan<T>(
        &self,
        only: Option<&str>,
        then: impl FnOnce(&Cleaner, Plan) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        let mut options = scan_options(self.guard.home());
        options.tools = self.tools.clone();
        // With every rule, because the protective ones limit the others.
        let report = scan(&self.catalog, &options, self.probe)?;
        let rules = self.catalog.rules().iter();
        let selection = Selection {
            tiers: vec![Tier::Safest, Tier::CheckFirst],
            rules: Some(
                rules
                    .filter(|rule| rule.action.kind == ActionType::NativeCommand)
                    .filter(|rule| only.is_none_or(|only| rule.id == only))
                    .map(|rule| rule.id.clone())
                    .collect(),
            ),
        };
        let cleaner = Cleaner {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: self.probe,
            trash: &*system_trash(self.guard.home()),
            tools: &self.tools,
        };
        let plan = cleaner.plan(&report, &selection);
        then(&cleaner, plan)
    }

    fn list(&self) -> Result<Vec<OwnerCommand>, EngineError> {
        let plan = self.plan(None, |_, plan| Ok(plan))?;
        let rules = self.catalog.rules().iter();
        Ok(rules
            .filter_map(|rule| {
                let command = rule.action.command.as_ref()?.join(" ");
                let ready = plan.commands().iter().find(|c| c.rule_id == rule.id);
                let skipped = plan.skipped.iter().find(|s| s.rule_id == rule.id);
                let size = match (ready, skipped) {
                    (Some(ready), _) => ready.reclaimable_bytes,
                    (None, skipped) => skipped?.reclaimable_bytes,
                };
                Some(OwnerCommand {
                    rule_id: rule.id.clone(),
                    app: rule.app.name.clone(),
                    tier: rule.effective_tier().into(),
                    explanation: rule.explanation.clone(),
                    warning: rule.warning.clone(),
                    rebuild_notes: rule.rebuild.notes.clone(),
                    command,
                    reclaimable_bytes: size,
                    upper_bound: rule.size.upper_bound,
                    undoable: false,
                    tool_version: ready.map(|ready| ready.version.clone()),
                    dry_run: ready.and_then(|ready| ready.dry_run.as_ref()).map(|dry_run| {
                        DryRunOutput {
                            lines: dry_run.lines.clone(),
                            more_lines: dry_run.more_lines as u64,
                        }
                    }),
                    blocked: match ready {
                        Some(_) => None,
                        None => skipped.map(|skipped| skipped.reason.to_string()),
                    },
                })
            })
            .collect())
    }

    fn run(&self, rule_id: &str, agreed: Commands) -> Result<OwnerCommandResult, EngineError> {
        let refused = |why: String| Err(EngineError::Command(format!("{rule_id}: {why}")));
        let rule = self.catalog.get(rule_id);
        if rule.is_none_or(|rule| rule.action.kind != ActionType::NativeCommand) {
            return refused("this rule has no command".into());
        }
        if agreed == Commands::Forbidden {
            return refused("the user has to agree to a permanent deletion first".into());
        }
        let report: CleanReport = self.plan(Some(rule_id), |cleaner, plan| {
            Ok(cleaner.run(&plan, &mut Journal::open(self.guard.home())?, agreed)?)
        })?;
        if let Some(ran) = report.ran.first() {
            return Ok(OwnerCommandResult {
                command: ran.command.join(" "),
                freed_bytes: ran.freed_bytes,
                error: ran.error.clone(),
            });
        }
        let skipped = report.skipped.iter().find(|skipped| skipped.rule_id == rule_id);
        refused(match (report.stopped, skipped) {
            (Some(why), _) => why,
            (None, Some(skipped)) => skipped.reason.to_string(),
            (None, None) => "there is nothing to clean".into(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    #[test]
    fn summarises_a_scan() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().join("Library/Developer/Xcode/DerivedData/App");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("x"), [0; 5000]).unwrap();

        let summary = scan_summary(home.path().display().to_string()).unwrap();
        assert_eq!(summary.tiers.len(), 4);
        assert_eq!(summary.findings.len(), 1);
        assert_eq!(summary.findings[0].undoable, Some(true));
        assert_eq!(summary.findings[0].category, CleanupCategory::Developer);
        let bytes: Vec<_> =
            summary.categories.iter().map(|c| (c.category, c.tiers[1].reclaimable_bytes)).collect();
        assert_eq!(
            bytes,
            [
                (CleanupCategory::Browsers, 0),
                (CleanupCategory::Developer, summary.findings[0].reclaimable_bytes),
                (CleanupCategory::AiModels, 0),
                (CleanupCategory::System, 0),
            ]
        );
        assert_eq!(summary.tiers[1].reclaimable_bytes, summary.findings[0].reclaimable_bytes);
        assert_eq!(summary.full_disk_access, access::full_disk_access("/nonexistent".into()));
        assert_eq!(summary.skipped_areas, [""; 0], "nothing that needs it was there");
        assert!(scan_summary("/nonexistent".into()).is_err());
    }

    struct Idle;

    impl InUseProbe for Idle {
        fn running_processes(&self) -> std::io::Result<Vec<String>> {
            Ok(Vec::new())
        }

        fn open_paths(&self) -> std::io::Result<Vec<sweep_core::OpenPath>> {
            Ok(Vec::new())
        }
    }

    /// Puts a `go` in place that keeps its cache where the real one does.
    fn home_with_go() -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        for dir in ["bin", "Library/Caches/go-build/00"] {
            std::fs::create_dir_all(home.path().join(dir)).unwrap();
        }
        std::fs::write(home.path().join("Library/Caches/go-build/00/a"), [1; 9000]).unwrap();
        let script = r#"#!/bin/sh
case "$*" in
  version) echo go version go1.27.5 darwin/arm64 ;;
  "env GOCACHE") echo "$HOME/Library/Caches/go-build" ;;
  "clean -n -cache") echo rm -r 00 ;;
  "clean -cache") rm -r "$HOME/Library/Caches/go-build/00" ;;
  *) exit 2 ;;
esac
"#;
        // Written by another program: a file this one had open for writing
        // could not be started while another test starts something.
        let written = std::process::Command::new("sh")
            .args(["-c", r#"printf %s "$1" > "$2" && chmod 755 "$2""#, "sh", script])
            .arg(home.path().join("bin/go"))
            .status();
        assert!(written.unwrap().success());
        home
    }

    #[test]
    fn owner_commands_are_listed_run_and_remembered() {
        let home = home_with_go();
        let tools = |home: &Path| Tools::in_dirs(home, [home.join("bin")]);
        let engine = Engine::new(home.path(), tools, &Idle).unwrap();
        let cached = home.path().join("Library/Caches/go-build/00/a");

        let list = engine.list().unwrap();
        let go = list.iter().find(|c| c.rule_id == "go.build_cache").unwrap();
        assert_eq!((go.command.as_str(), go.undoable), ("go clean -cache", false));
        assert_eq!((go.tool_version.as_deref(), go.blocked.as_deref()), (Some("1.27.5"), None));
        assert!(go.reclaimable_bytes.unwrap() >= 9000);
        assert_eq!(go.dry_run.as_ref().unwrap().lines, ["rm -r 00"]);
        let docker = list.iter().find(|c| c.rule_id == "docker.build_cache").unwrap();
        assert_eq!(docker.reclaimable_bytes, None);
        assert_eq!(docker.blocked.as_deref(), Some("docker is not installed"));

        for (rule, agreed, why) in [
            ("go.build_cache", Commands::Forbidden, "agree"),
            ("docker.build_cache", Commands::Allowed, "not installed"),
            ("npm.cache", Commands::Allowed, "nothing to clean"),
            ("xcode.derived_data", Commands::Allowed, "no command"),
            ("nope", Commands::Allowed, "no command"),
        ] {
            let error = engine.run(rule, agreed).unwrap_err().to_string();
            assert!(error.contains(why), "{rule}: {error}");
        }
        assert!(cached.exists());

        let result = engine.run("go.build_cache", Commands::Allowed).unwrap();
        assert_eq!(result.error, None);
        assert!(result.freed_bytes.unwrap() >= 9000);
        assert!(!cached.exists());
        let past = owner_command_history(home.path().display().to_string()).unwrap();
        assert_eq!(past.len(), 1);
        assert_eq!((&past[0].command, past[0].freed_bytes), (&result.command, result.freed_bytes));
    }

    #[test]
    fn nothing_runs_without_the_users_agreement() {
        let home = home_with_go();
        let path = home.path().display().to_string();
        let error = run_owner_command(path, "go.build_cache".into(), false).unwrap_err();
        assert!(error.to_string().contains("agree"), "{error}");
        assert!(home.path().join("Library/Caches/go-build/00/a").exists());
    }
}
