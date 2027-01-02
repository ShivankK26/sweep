//! The Smart Scan screen's view of [`undust_core::smart_scan`].
//!
//! [`SmartScan`] looks, [`SmartScanResults`] shows what it found, and
//! [`SmartCleanup`] moves what the user chose to the Trash. Owner commands are not
//! part of a cleanup. They run one by one, with [`crate::run_owner_command`].

use std::{path::PathBuf, sync::Arc};

use undust_core::{
    CancelToken, Catalog, CleanReport, Cleaner, InUseProbe, Journal, JournalError, PathGuard,
    ScanError, Selection, SmartScan as CoreScan, SmartScanError as CoreError, StepProgress,
    SystemProbe, Tier, Tools, Watch,
    clean::Skipped,
    progress::Phase,
    rule::ActionType,
    smart_scan::{CategoryGroup, Preview, PreviewItem, RuleGroup, TierGroup},
    system_trash,
};

use crate::{
    CleanupCategory, EngineError, OwnerCommand, SafetyTier, access::FullDiskAccess, describe,
    scan_options,
};

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum SmartScanError {
    #[error("the scan was cancelled")]
    Cancelled,
    /// Another cleanup or undo runs right now. Trying again later helps.
    #[error("{0}")]
    Busy(String),
    /// Nothing was moved, because something in the request makes no sense.
    #[error("{0}")]
    Refused(String),
    /// The home folder, the rules or the journal cannot be used.
    #[error("{0}")]
    Unavailable(String),
}

impl From<CoreError> for SmartScanError {
    fn from(error: CoreError) -> Self {
        let text = error.to_string();
        match error {
            CoreError::NothingSelected | CoreError::NotOffered(_) => Self::Refused(text),
            CoreError::Journal(JournalError::Busy) => Self::Busy(text),
            CoreError::Journal(_) => Self::Unavailable(text),
        }
    }
}

impl From<ScanError> for SmartScanError {
    fn from(error: ScanError) -> Self {
        match error {
            ScanError::Cancelled => Self::Cancelled,
            _ => Self::Unavailable(error.to_string()),
        }
    }
}

impl From<EngineError> for SmartScanError {
    fn from(error: EngineError) -> Self {
        Self::Unavailable(error.to_string())
    }
}

/// Mirrors [`Phase`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SmartScanPhase {
    Starting,
    Searching,
    Measuring,
    Moving,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SmartScanProgress {
    pub phase: SmartScanPhase,
    /// Of `total` steps in this phase.
    pub done: u64,
    pub total: u64,
    /// Found or moved so far.
    pub reclaimable_bytes: u64,
    /// An app while scanning, a path while moving.
    pub current: Option<String>,
}

impl From<&StepProgress> for SmartScanProgress {
    fn from(progress: &StepProgress) -> Self {
        let step = progress.get();
        Self {
            phase: match step.phase {
                Phase::Starting => SmartScanPhase::Starting,
                Phase::Searching => SmartScanPhase::Searching,
                Phase::Measuring => SmartScanPhase::Measuring,
                Phase::Moving => SmartScanPhase::Moving,
            },
            done: step.done as u64,
            total: step.total as u64,
            reclaimable_bytes: step.reclaimable_bytes,
            current: step.current,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CleanupPreview {
    /// Always all four, in order.
    pub tiers: Vec<CleanupTier>,
    /// Whether the scan could look everywhere. It may have changed since.
    pub full_disk_access: FullDiskAccess,
    /// What the scan skipped because Full Disk Access is missing. Show this; never
    /// treat it as empty.
    pub skipped_areas: Vec<String>,
    /// Places Undust could not look into for other reasons. Show this too.
    pub unmeasured_places: u64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CleanupTier {
    pub tier: SafetyTier,
    /// Whether Undust cleans anything in this tier.
    pub actionable: bool,
    pub items: u64,
    pub reclaimable_bytes: u64,
    /// Without empty ones. The largest first.
    pub groups: Vec<CleanupGroup>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CleanupGroup {
    pub category: CleanupCategory,
    pub items: u64,
    pub reclaimable_bytes: u64,
    pub entries: Vec<CleanupEntry>,
}

/// Everything one rule found.
#[derive(Clone, Debug, uniffi::Record)]
pub struct CleanupEntry {
    pub rule_id: String,
    pub app: String,
    pub explanation: String,
    pub warning: Option<String>,
    pub rebuild_notes: String,
    /// Set if an owner tool does the cleaning. It deletes immediately and nothing
    /// can undo it. See [`SmartScanResults::check_command`].
    pub command: Option<String>,
    /// `None` when there is nothing to do except look.
    pub undoable: Option<bool>,
    /// `None` when only the owner tool knows. Never show that as zero.
    pub reclaimable_bytes: Option<u64>,
    /// The action may free less than `reclaimable_bytes`.
    pub upper_bound: bool,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// Why nothing in here can be cleaned.
    pub kept_because: Option<String>,
    pub items: Vec<CleanupItem>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CleanupItem {
    pub path: String,
    pub reclaimable_bytes: u64,
    /// When anything in it was last written to. `None` if unknown.
    pub changed_unix_ms: Option<u64>,
    pub complete: bool,
    /// Whether the user may choose it.
    pub selectable: bool,
    /// Whether to select it before the user does.
    pub preselected: bool,
    /// Why this item is not selectable.
    pub kept_because: Option<String>,
}

impl From<Preview> for CleanupPreview {
    fn from(preview: Preview) -> Self {
        Self {
            tiers: preview.tiers.into_iter().map(Into::into).collect(),
            full_disk_access: preview.full_disk_access.into(),
            skipped_areas: preview.skipped_areas.into_iter().map(|area| area.name).collect(),
            unmeasured_places: preview.unmeasured_places as u64,
        }
    }
}

impl From<TierGroup> for CleanupTier {
    fn from(group: TierGroup) -> Self {
        Self {
            tier: group.tier.into(),
            actionable: group.actionable,
            items: group.items as u64,
            reclaimable_bytes: group.reclaimable_bytes,
            groups: group.categories.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<CategoryGroup> for CleanupGroup {
    fn from(group: CategoryGroup) -> Self {
        Self {
            category: group.category.into(),
            items: group.items as u64,
            reclaimable_bytes: group.reclaimable_bytes,
            entries: group.rules.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<RuleGroup> for CleanupEntry {
    fn from(rule: RuleGroup) -> Self {
        Self {
            rule_id: rule.rule_id,
            app: rule.app,
            explanation: rule.explanation,
            warning: rule.warning,
            rebuild_notes: rule.rebuild_notes,
            command: rule
                .command
                .filter(|_| rule.action == ActionType::NativeCommand)
                .map(|command| command.join(" ")),
            undoable: rule.undoable,
            reclaimable_bytes: rule.reclaimable_bytes,
            upper_bound: rule.upper_bound,
            complete: rule.complete,
            kept_because: rule.kept_because.map(|reason| reason.to_string()),
            items: rule.items.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<PreviewItem> for CleanupItem {
    fn from(item: PreviewItem) -> Self {
        Self {
            path: item.path,
            reclaimable_bytes: item.reclaimable_bytes,
            changed_unix_ms: item.changed_unix_ms,
            complete: item.complete,
            selectable: item.selectable,
            preselected: item.selected,
            kept_because: item.kept_because.map(|reason| reason.to_string()),
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CleanupResult {
    /// For [`crate::history::restore_session`]. `None` if nothing was moved.
    pub session_id: Option<String>,
    pub moved_items: u64,
    /// Comes back once the Trash is emptied, not now.
    pub moved_bytes: u64,
    /// Chosen, but still in its place.
    pub stayed: Vec<StayedItem>,
    /// Why Undust stopped early.
    pub stopped: Option<String>,
    /// Chosen, but not looked at because Undust stopped early.
    pub not_reached: u64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct StayedItem {
    pub path: String,
    pub reason: String,
    /// Whether something went wrong, as opposed to Undust being careful.
    pub failed: bool,
}

impl From<&Skipped> for StayedItem {
    fn from(skipped: &Skipped) -> Self {
        Self {
            path: skipped.path.clone().unwrap_or_else(|| skipped.rule_id.clone()),
            reason: skipped.reason.to_string(),
            failed: skipped.reason.is_failure(),
        }
    }
}

type Probe = Arc<dyn InUseProbe + Send + Sync>;

/// A scan of the home folder with the built-in rules. Changes nothing and starts no
/// programs.
#[derive(Debug, uniffi::Object)]
pub struct SmartScan {
    home: PathBuf,
    cancel: CancelToken,
    progress: StepProgress,
}

#[uniffi::export]
impl SmartScan {
    #[uniffi::constructor]
    pub fn new(home: String) -> Self {
        Self {
            home: home.into(),
            cancel: CancelToken::default(),
            progress: StepProgress::default(),
        }
    }

    /// Does the scan. Call the other functions from another thread meanwhile.
    pub fn run(&self) -> Result<Arc<SmartScanResults>, SmartScanError> {
        self.run_with(Arc::new(SystemProbe), None)
    }

    pub fn progress(&self) -> SmartScanProgress {
        (&self.progress).into()
    }

    /// Makes [`run`](Self::run) fail soon with [`SmartScanError::Cancelled`].
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl SmartScan {
    /// Tests bring their own probe and tools.
    fn run_with(
        &self,
        probe: Probe,
        tools: Option<Tools>,
    ) -> Result<Arc<SmartScanResults>, SmartScanError> {
        let guard = crate::guard(&self.home)?;
        let catalog = Catalog::embedded().map_err(EngineError::from)?;
        let mut options = scan_options(guard.home());
        options.walk.cancel = self.cancel.clone();
        options.progress = self.progress.clone();
        if let Some(tools) = tools {
            options.tools = tools;
        }
        let scan = CoreScan::run(&catalog, &options, &*probe)?;
        Ok(Arc::new(SmartScanResults { scan, guard, catalog, probe, tools: options.tools }))
    }
}

/// What a [`SmartScan`] found.
#[derive(uniffi::Object)]
pub struct SmartScanResults {
    pub(crate) scan: CoreScan,
    guard: PathGuard,
    catalog: Catalog,
    probe: Probe,
    tools: Tools,
}

#[uniffi::export]
impl SmartScanResults {
    /// The findings, and what of them could be cleaned right now. Can be repeated,
    /// e.g. after the user quit an app. Reads only.
    pub fn preview(&self) -> CleanupPreview {
        self.with_cleaner(|cleaner| self.scan.preview(cleaner)).into()
    }

    /// Asks the owner tool of one entry what it would do. Starts the tool, but only
    /// to ask it questions. Show the answer before [`crate::run_owner_command`].
    pub fn check_command(&self, rule_id: String) -> Result<OwnerCommand, SmartScanError> {
        let refused = || SmartScanError::Refused(format!("{rule_id}: there is nothing to clean"));
        let rule = self.catalog.get(&rule_id).ok_or_else(refused)?;
        let selection = Selection {
            tiers: vec![Tier::Safest, Tier::CheckFirst],
            rules: Some(vec![rule_id.clone()]),
        };
        let plan = self.with_cleaner(|cleaner| cleaner.plan(self.scan.report(), &selection));
        describe(rule, &plan).ok_or_else(refused)
    }
}

impl SmartScanResults {
    pub(crate) fn with_cleaner<T>(&self, work: impl FnOnce(&Cleaner) -> T) -> T {
        work(&Cleaner {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &*self.probe,
            trash: &*system_trash(self.guard.home()),
            tools: &self.tools,
        })
    }
}

/// Moves items of a scan to the Trash. Does not run any command.
#[derive(uniffi::Object)]
pub struct SmartCleanup {
    results: Arc<SmartScanResults>,
    paths: Vec<String>,
    watch: Watch,
}

#[uniffi::export]
impl SmartCleanup {
    /// `paths` are those of selectable items. The engine refuses any other.
    #[uniffi::constructor]
    pub fn new(results: Arc<SmartScanResults>, mut paths: Vec<String>) -> Self {
        paths.sort();
        paths.dedup();
        Self { results, paths, watch: Watch::default() }
    }

    /// Checks every item again and moves it. Only call this after the user agreed.
    pub fn run(&self) -> Result<CleanupResult, SmartScanError> {
        let results = &self.results;
        let mut journal =
            Journal::open(results.guard.home()).map_err(undust_core::SmartScanError::from)?;
        let report = results.with_cleaner(|cleaner| {
            results.scan.clean(cleaner, &self.paths, &mut journal, &self.watch)
        })?;
        Ok(self.result(report))
    }

    pub fn progress(&self) -> SmartScanProgress {
        (&self.watch.progress).into()
    }

    /// Stops before the next item. What was moved stays in the Trash.
    pub fn cancel(&self) {
        self.watch.cancel.cancel();
    }
}

impl SmartCleanup {
    fn result(&self, report: CleanReport) -> CleanupResult {
        let reached = report.moved.len() + report.skipped.len();
        CleanupResult {
            moved_items: report.moved.len() as u64,
            moved_bytes: report.moved_bytes(),
            not_reached: self.paths.len().saturating_sub(reached) as u64,
            stayed: report.skipped.iter().map(StayedItem::from).collect(),
            stopped: report.stopped,
            session_id: (!report.moved.is_empty()).then_some(report.run_id),
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
pub(crate) mod tests {
    use std::{fs, path::Path};

    use super::*;
    use crate::{
        history::restore_session,
        tests::{Idle, home_with_go},
    };

    pub(crate) fn add(home: &Path, file: &str) -> String {
        let path = home.canonicalize().unwrap().join(file);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("x"), [1; 9000]).unwrap();
        path.to_str().unwrap().into()
    }

    pub(crate) fn scan(home: &Path) -> Arc<SmartScanResults> {
        let tools = Tools::in_dirs(home, [home.join("bin")]);
        let scan = SmartScan::new(home.display().to_string());
        let results = scan.run_with(Arc::new(Idle), Some(tools)).unwrap();
        assert_eq!(scan.progress().phase, SmartScanPhase::Measuring);
        assert!(scan.progress().reclaimable_bytes >= 9000);
        results
    }

    fn entries(preview: &CleanupPreview) -> Vec<&CleanupEntry> {
        preview.tiers.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries).collect()
    }

    #[test]
    fn a_scan_is_previewed_cleaned_and_restored() {
        let home = tempfile::tempdir().unwrap();
        let app = add(home.path(), "Library/Developer/Xcode/DerivedData/App");
        let other = add(home.path(), "Library/Developer/Xcode/DerivedData/Other");
        let archive = add(home.path(), "Library/Developer/Xcode/Archives/2026/App.xcarchive");
        let results = scan(home.path());

        let preview = results.preview();
        // On a Mac there are also things from outside of the home folder.
        let root = home.path().canonicalize().unwrap();
        let in_home = |t: &CleanupTier| {
            let items = t.groups.iter().flat_map(|g| &g.entries).flat_map(|entry| &entry.items);
            items.filter(|item| Path::new(&item.path).starts_with(&root)).count()
        };
        let tiers: Vec<_> =
            preview.tiers.iter().map(|t| (t.tier, t.actionable, in_home(t))).collect();
        let expected = [
            (SafetyTier::Safest, true, 0),
            (SafetyTier::CheckFirst, true, 2),
            (SafetyTier::Personal, false, 1),
            (SafetyTier::Keep, false, 0),
        ];
        assert_eq!(tiers, expected);
        let group = &preview.tiers[1].groups[0];
        assert_eq!(group.category, CleanupCategory::Developer);
        let entries = entries(&preview);
        let of = |rule: &str| *entries.iter().find(|entry| entry.rule_id == rule).unwrap();
        let entry = of("xcode.derived_data");
        assert_eq!((entry.items.len(), entry.undoable), (2, Some(true)));
        assert_eq!(entry.command, None);
        assert!(entry.items.iter().all(|item| item.selectable && !item.preselected));
        let archives = of("xcode.archives");
        assert!(archives.kept_because.is_some() && !archives.items[0].selectable);

        for wrong in [vec![], vec![archive.clone()], vec![app.clone(), "/etc/hosts".into()]] {
            let error = SmartCleanup::new(results.clone(), wrong).run().unwrap_err();
            assert!(matches!(error, SmartScanError::Refused(_)), "{error}");
        }
        assert!(Path::new(&app).exists());

        // The user added something to the second one in the meantime.
        fs::write(Path::new(&other).join("new"), "new").unwrap();
        let cleanup = SmartCleanup::new(results.clone(), vec![app.clone(), other.clone()]);
        let result = cleanup.run().unwrap();
        assert_eq!((result.moved_items, result.not_reached), (1, 0));
        assert!(result.moved_bytes >= 9000 && result.stopped.is_none());
        assert_eq!(cleanup.progress().reclaimable_bytes, result.moved_bytes);
        assert_eq!((result.stayed.len(), &result.stayed[0].path), (1, &other));
        assert!(!result.stayed[0].failed);
        assert!(!Path::new(&app).exists() && Path::new(&other).exists());

        let root = home.path().display().to_string();
        let restored = restore_session(root, result.session_id.unwrap()).unwrap();
        assert!(restored.iter().all(|item| item.is_back));
        assert!(Path::new(&app).join("x").exists());
    }

    #[test]
    fn commands_are_checked_one_by_one_and_never_part_of_a_cleanup() {
        let home = home_with_go();
        let cached = home.path().canonicalize().unwrap().join("Library/Caches/go-build");
        let results = scan(home.path());
        let preview = results.preview();
        let entries = entries(&preview);
        let go = entries.iter().find(|entry| entry.rule_id == "go.build_cache").unwrap();
        assert_eq!((go.command.as_deref(), go.undoable), (Some("go clean -cache"), Some(false)));
        assert!(!go.items[0].selectable);

        let checked = results.check_command("go.build_cache".into()).unwrap();
        assert_eq!((checked.blocked, checked.tool_version.as_deref()), (None, Some("1.27.5")));
        assert_eq!(checked.dry_run.unwrap().lines, ["rm -r 00"]);
        for rule in ["npm.cache", "xcode.derived_data", "nope"] {
            assert!(matches!(results.check_command(rule.into()), Err(SmartScanError::Refused(_))));
        }
        let paths = vec![cached.display().to_string()];
        assert!(matches!(SmartCleanup::new(results, paths).run(), Err(SmartScanError::Refused(_))));
        assert!(cached.join("00/a").exists());
    }

    #[test]
    fn a_scan_and_a_cleanup_can_be_stopped() {
        let home = tempfile::tempdir().unwrap();
        let app = add(home.path(), "Library/Developer/Xcode/DerivedData/App");
        let stopped = SmartScan::new(home.path().display().to_string());
        stopped.cancel();
        assert!(matches!(stopped.run(), Err(SmartScanError::Cancelled)));
        let nowhere = SmartScan::new("/nonexistent".into()).run();
        assert!(matches!(nowhere, Err(SmartScanError::Unavailable(_))));

        let cleanup = SmartCleanup::new(scan(home.path()), vec![app.clone()]);
        cleanup.cancel();
        let result = cleanup.run().unwrap();
        assert_eq!((result.moved_items, result.not_reached), (0, 1));
        assert_eq!((result.session_id, result.stopped.is_some()), (None, true));
        assert!(Path::new(&app).exists());
    }

    #[test]
    fn a_cleanup_waits_for_another_one() {
        let home = tempfile::tempdir().unwrap();
        let app = add(home.path(), "Library/Developer/Xcode/DerivedData/App");
        let results = scan(home.path());
        let _other = Journal::open(&home.path().canonicalize().unwrap()).unwrap();
        let error = SmartCleanup::new(results, vec![app]).run().unwrap_err();
        assert!(matches!(error, SmartScanError::Busy(_)), "{error}");
    }
}
