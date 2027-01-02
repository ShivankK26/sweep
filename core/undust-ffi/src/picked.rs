//! The view of [`undust_core::picked`] for the screen with duplicates and large files.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use undust_core::{
    CancelToken, Catalog, InUseProbe, Journal, JournalError, PathGuard, Progress, ScanError,
    SystemProbe, WalkOptions, Watch,
    access::OffLimits,
    full_disk_access,
    picked::{
        CompareProgress, DuplicateOptions, DuplicateReport, FindError, FoundFile, Keep,
        LargeOptions, LargeReport, PickError, PickPlan, PickedTrash, Places, RunError, UsedBasis,
        find_duplicates, find_large,
    },
    system_trash,
};

use crate::smart_scan::{CleanupResult, StayedItem};

/// A longer list helps nobody. The largest come first.
const MOST_LARGE_FILES: usize = 1000;

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum PickedFilesError {
    #[error("the search was cancelled")]
    Cancelled,
    /// Another cleanup or undo runs right now. Trying again later helps.
    #[error("{0}")]
    Busy(String),
    /// Nothing was moved, because something in the request is not allowed.
    #[error("{0}")]
    Refused(String),
    /// A folder, the rules or the journal cannot be used.
    #[error("{0}")]
    Unavailable(String),
}

impl From<ScanError> for PickedFilesError {
    fn from(error: ScanError) -> Self {
        match error {
            ScanError::Cancelled => Self::Cancelled,
            _ => Self::Unavailable(error.to_string()),
        }
    }
}

impl From<FindError> for PickedFilesError {
    fn from(error: FindError) -> Self {
        match error {
            FindError::Scan(error) => error.into(),
            _ => Self::Unavailable(error.to_string()),
        }
    }
}

impl From<PickError> for PickedFilesError {
    fn from(error: PickError) -> Self {
        match error {
            PickError::Scan(error) => error.into(),
            _ => Self::Refused(error.to_string()),
        }
    }
}

impl From<JournalError> for PickedFilesError {
    fn from(error: JournalError) -> Self {
        match error {
            JournalError::Busy => Self::Busy(error.to_string()),
            _ => Self::Unavailable(error.to_string()),
        }
    }
}

impl From<RunError> for PickedFilesError {
    fn from(error: RunError) -> Self {
        match error {
            RunError::Scan(error) => error.into(),
            RunError::Journal(error) => error.into(),
        }
    }
}

/// A file of the user.
#[derive(Clone, Debug, uniffi::Record)]
pub struct UserFile {
    pub path: String,
    pub logical_bytes: u64,
    /// On the disk.
    pub allocated_bytes: u64,
    /// What comes back if only this file goes.
    pub reclaimable_bytes: u64,
    pub modified_unix_ms: Option<u64>,
    /// Why Undust does not move it. `None` if the user may pick it.
    pub kept_because: Option<String>,
}

impl From<&FoundFile> for UserFile {
    fn from(file: &FoundFile) -> Self {
        Self {
            path: file.path.display().to_string(),
            logical_bytes: file.logical_bytes,
            allocated_bytes: file.allocated_bytes,
            reclaimable_bytes: file.reclaimable_bytes,
            modified_unix_ms: file.modified_unix_ms,
            kept_because: file.kept_because.as_ref().map(ToString::to_string),
        }
    }
}

/// Files with the same content.
#[derive(Clone, Debug, uniffi::Record)]
pub struct DuplicateSet {
    /// Of the content.
    pub hash: String,
    /// Length of each file.
    pub logical_bytes: u64,
    /// What comes back at least if one copy stays.
    pub reclaimable_bytes: u64,
    pub files: Vec<DuplicateFile>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DuplicateFile {
    pub file: UserFile,
    /// Files of a set with the same number share their storage as clones or hard links.
    pub copy: u32,
}

/// Mirrors [`Keep`].
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum KeepRule {
    Newest,
    Oldest,
    /// Everything in this folder stays. Sets without a file in there are left alone.
    InFolder {
        path: String,
    },
}

/// Mirrors [`UsedBasis`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LastUseBasis {
    Opened,
    /// By any program, which can also be a backup.
    Read,
    Added,
    Changed,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct LargeUserFile {
    pub file: UserFile,
    /// The latest sign of use. Say what it is, see `basis`.
    pub last_used_unix_ms: Option<u64>,
    pub basis: LastUseBasis,
}

/// What a search did not look at. Show this.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SearchNotes {
    pub folders: Vec<String>,
    /// Folders of programs and apps, such as photo libraries.
    pub left_out: Vec<String>,
    /// Places that could not be read, and why.
    pub unreadable: Vec<StayedItem>,
    /// Files that are only in the cloud.
    pub cloud_only: u64,
    /// What goes to the Trash from these folders disappears from other devices too.
    pub synced_by_icloud: Vec<String>,
}

impl From<&Places> for SearchNotes {
    fn from(places: &Places) -> Self {
        let texts =
            |paths: &[PathBuf]| paths.iter().map(|path| path.display().to_string()).collect();
        Self {
            folders: texts(&places.folders),
            left_out: texts(&places.left_out),
            unreadable: places
                .unmeasured
                .iter()
                .map(|gap| StayedItem {
                    path: gap.path.display().to_string(),
                    reason: gap.reason.label().into(),
                    failed: false,
                })
                .collect(),
            cloud_only: places.cloud_only,
            synced_by_icloud: texts(&places.synced_by_icloud),
        }
    }
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct SearchProgress {
    /// Files and folders seen so far.
    pub items: u64,
    /// Content compared so far, and how much there is. Both are 0 before that starts.
    pub compared_bytes: u64,
    pub total_bytes: u64,
}

type Probe = Arc<dyn InUseProbe + Send + Sync>;

/// What a list needs to act on what the user picks from it.
struct Context {
    guard: PathGuard,
    catalog: Catalog,
    probe: Probe,
    walk: WalkOptions,
}

impl Context {
    fn new(home: &Path, probe: Probe) -> Result<Self, PickedFilesError> {
        let unavailable = |error: String| PickedFilesError::Unavailable(error);
        let guard = crate::guard(home).map_err(|e| unavailable(e.to_string()))?;
        let catalog = Catalog::embedded().map_err(|e| unavailable(e.to_string()))?;
        let off_limits = OffLimits::new(full_disk_access(guard.home()), guard.home());
        let walk = WalkOptions { off_limits, ..Default::default() };
        Ok(Self { guard, catalog, probe, walk })
    }

    fn with_mover<T>(&self, work: impl FnOnce(&PickedTrash) -> T) -> T {
        let trash = system_trash(self.guard.home());
        work(&PickedTrash {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &*self.probe,
            trash: &*trash,
            walk: self.walk.clone(),
        })
    }
}

/// What to look for, in folders that the user chose. Read-only.
#[derive(Debug, uniffi::Object)]
pub struct FileSearch {
    home: PathBuf,
    folders: Vec<PathBuf>,
    min_bytes: u64,
    cancel: CancelToken,
    listed: Progress,
    compared: CompareProgress,
}

#[uniffi::export]
impl FileSearch {
    /// `home` is the user's home folder, for the path guard and the journal.
    #[uniffi::constructor]
    pub fn new(home: String, folders: Vec<String>, min_bytes: u64) -> Self {
        Self {
            home: home.into(),
            folders: folders.into_iter().map(PathBuf::from).collect(),
            min_bytes,
            cancel: CancelToken::default(),
            listed: Progress::default(),
            compared: CompareProgress::default(),
        }
    }

    /// Looks for files with the same content. Call `progress` and `cancel` from another
    /// thread meanwhile.
    pub fn duplicates(&self) -> Result<Arc<DuplicateList>, PickedFilesError> {
        self.duplicates_with(Arc::new(SystemProbe))
    }

    /// Lists the largest files, or the largest of those that were not used for so long.
    pub fn large_files(
        &self,
        unused_days: Option<u32>,
    ) -> Result<Arc<LargeFileList>, PickedFilesError> {
        self.large_with(Arc::new(SystemProbe), unused_days)
    }

    pub fn progress(&self) -> SearchProgress {
        let (compared_bytes, total_bytes) = self.compared.bytes();
        SearchProgress { items: self.listed.items(), compared_bytes, total_bytes }
    }

    /// Makes the search fail soon with [`PickedFilesError::Cancelled`].
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl FileSearch {
    fn walk(&self, context: &Context) -> WalkOptions {
        WalkOptions {
            cancel: self.cancel.clone(),
            progress: self.listed.clone(),
            ..context.walk.clone()
        }
    }

    fn duplicates_with(&self, probe: Probe) -> Result<Arc<DuplicateList>, PickedFilesError> {
        let context = Context::new(&self.home, probe)?;
        let options = DuplicateOptions {
            folders: self.folders.clone(),
            min_bytes: self.min_bytes,
            walk: self.walk(&context),
            progress: self.compared.clone(),
        };
        let report = find_duplicates(&context.guard, &context.catalog, &options)?;
        Ok(Arc::new(DuplicateList { context: Arc::new(context), report }))
    }

    fn large_with(
        &self,
        probe: Probe,
        unused_days: Option<u32>,
    ) -> Result<Arc<LargeFileList>, PickedFilesError> {
        let context = Context::new(&self.home, probe)?;
        let options = LargeOptions {
            folders: self.folders.clone(),
            min_bytes: self.min_bytes,
            unused_for: unused_days.map(|days| Duration::from_secs(u64::from(days) * 86_400)),
            limit: MOST_LARGE_FILES,
            walk: self.walk(&context),
        };
        let report = find_large(&context.guard, &context.catalog, &options)?;
        Ok(Arc::new(LargeFileList { context: Arc::new(context), report }))
    }
}

/// Duplicates as they were during the search.
#[derive(uniffi::Object)]
pub struct DuplicateList {
    context: Arc<Context>,
    report: DuplicateReport,
}

#[uniffi::export]
impl DuplicateList {
    /// The most to gain first.
    pub fn sets(&self) -> Vec<DuplicateSet> {
        let sets = self.report.groups.iter().map(|group| DuplicateSet {
            hash: group.hash.clone(),
            logical_bytes: group.logical_bytes,
            reclaimable_bytes: group.reclaimable_bytes,
            files: group
                .files
                .iter()
                .map(|f| DuplicateFile { file: (&f.file).into(), copy: f.copy as u32 })
                .collect(),
        });
        sets.collect()
    }

    /// What comes back at least if one copy of each set stays.
    pub fn reclaimable_bytes(&self) -> u64 {
        self.report.reclaimable_bytes
    }

    /// Sets that share their storage already, so they are not listed.
    pub fn sharing_already(&self) -> u64 {
        self.report.sharing_already
    }

    pub fn notes(&self) -> SearchNotes {
        (&self.report.places).into()
    }

    /// The paths to select if the user wants to keep these. Changes nothing.
    pub fn suggest(&self, keep: KeepRule) -> Vec<String> {
        let keep = match keep {
            KeepRule::Newest => Keep::Newest,
            KeepRule::Oldest => Keep::Oldest,
            KeepRule::InFolder { path } => {
                // The list has real paths.
                let path = PathBuf::from(path);
                Keep::InFolder(path.canonicalize().unwrap_or(path))
            }
        };
        self.report.suggest(&keep).into_iter().map(|path| path.display().to_string()).collect()
    }

    /// Checks the files that the user picked. Changes nothing. Refuses paths that are not
    /// in the list, and to take every copy of something.
    pub fn plan(&self, paths: Vec<String>) -> Result<Arc<PickedFilesPlan>, PickedFilesError> {
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let plan = self.context.with_mover(|mover| mover.plan_duplicates(&self.report, &paths))?;
        Ok(Arc::new(PickedFilesPlan::new(&self.context, plan)))
    }
}

/// Large files as they were during the search.
#[derive(uniffi::Object)]
pub struct LargeFileList {
    context: Arc<Context>,
    report: LargeReport,
}

#[uniffi::export]
impl LargeFileList {
    /// The largest first, at most 1000.
    pub fn files(&self) -> Vec<LargeUserFile> {
        let files = self.report.files.iter().map(|large| LargeUserFile {
            file: (&large.file).into(),
            last_used_unix_ms: large.last_used_unix_ms,
            basis: match large.used_basis {
                UsedBasis::Opened => LastUseBasis::Opened,
                UsedBasis::Read => LastUseBasis::Read,
                UsedBasis::Added => LastUseBasis::Added,
                UsedBasis::Changed => LastUseBasis::Changed,
            },
        });
        files.collect()
    }

    /// How many there are, also those that are not listed.
    pub fn matching_files(&self) -> u64 {
        self.report.matching_files
    }

    /// Their size on the disk.
    pub fn matching_bytes(&self) -> u64 {
        self.report.matching_bytes
    }

    pub fn notes(&self) -> SearchNotes {
        (&self.report.places).into()
    }

    /// Checks the files that the user picked. Changes nothing. Refuses paths that are not
    /// in the list.
    pub fn plan(&self, paths: Vec<String>) -> Result<Arc<PickedFilesPlan>, PickedFilesError> {
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let plan = self.context.with_mover(|mover| mover.plan_large(&self.report, &paths))?;
        Ok(Arc::new(PickedFilesPlan::new(&self.context, plan)))
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct PlannedUserFile {
    pub path: String,
    pub allocated_bytes: u64,
    /// A copy that stays. `None` for large files.
    pub staying_copy: Option<String>,
}

/// Checked files. Show them to the user, then call
/// [`move_to_trash`](Self::move_to_trash). That works once.
#[derive(uniffi::Object)]
pub struct PickedFilesPlan {
    context: Arc<Context>,
    files: Vec<PlannedUserFile>,
    staying: Vec<StayedItem>,
    reclaimable_bytes: u64,
    /// The user's permission. Gone once it was used.
    plan: Mutex<Option<PickPlan>>,
}

impl PickedFilesPlan {
    fn new(context: &Arc<Context>, plan: PickPlan) -> Self {
        let files = plan.files().iter().map(|planned| PlannedUserFile {
            path: planned.path().display().to_string(),
            allocated_bytes: planned.allocated_bytes,
            staying_copy: planned.staying_copy.as_ref().map(|path| path.display().to_string()),
        });
        Self {
            context: context.clone(),
            files: files.collect(),
            staying: plan.skipped.iter().map(StayedItem::from).collect(),
            reclaimable_bytes: plan.reclaimable_bytes,
            plan: Mutex::new(Some(plan)),
        }
    }
}

#[uniffi::export]
impl PickedFilesPlan {
    /// What would move.
    pub fn files(&self) -> Vec<PlannedUserFile> {
        self.files.clone()
    }

    /// Picked, but cannot move right now.
    pub fn staying(&self) -> Vec<StayedItem> {
        self.staying.clone()
    }

    /// What comes back once the Trash is emptied.
    pub fn reclaimable_bytes(&self) -> u64 {
        self.reclaimable_bytes
    }

    /// Checks everything again and moves the files to the Trash. History & Undo can put
    /// them back.
    pub fn move_to_trash(&self) -> Result<CleanupResult, PickedFilesError> {
        // Before the plan is used up, so that trying again later works.
        let mut journal = Journal::open(self.context.guard.home())?;
        let plan = self.plan.lock().unwrap_or_else(PoisonError::into_inner).take();
        let plan = plan.ok_or_else(|| PickedFilesError::Refused("this was done already".into()))?;
        let planned = self.files.len() + self.staying.len();
        let report =
            self.context.with_mover(|mover| mover.run(plan, &mut journal, &Watch::default()))?;
        Ok(CleanupResult {
            moved_items: report.moved.len() as u64,
            moved_bytes: report.moved_bytes,
            not_reached: planned.saturating_sub(report.moved.len() + report.skipped.len()) as u64,
            stayed: report.skipped.iter().map(StayedItem::from).collect(),
            stopped: report.stopped,
            session_id: (!report.moved.is_empty()).then_some(report.run_id),
        })
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::{fs, io};

    use undust_core::OpenPath;

    use super::*;

    struct Idle;

    impl InUseProbe for Idle {
        fn running_processes(&self) -> io::Result<Vec<String>> {
            Ok(Vec::new())
        }

        fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
            Ok(Vec::new())
        }
    }

    fn home() -> (tempfile::TempDir, String) {
        let tmp = tempfile::tempdir().unwrap();
        for (file, content) in
            [("Documents/a", 1), ("Downloads/a", 1), ("Desktop/b", 2), ("Library/Mail/a", 1)]
        {
            let path = tmp.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, vec![content; 50_000]).unwrap();
            // Before that, macOS does not know the size on the disk.
            fs::File::open(path).unwrap().sync_all().unwrap();
        }
        let home = tmp.path().canonicalize().unwrap().display().to_string();
        (tmp, home)
    }

    fn search(home: &str) -> FileSearch {
        FileSearch::new(home.into(), vec![home.into()], 1000)
    }

    #[test]
    fn duplicates_are_listed_suggested_and_checked() {
        let (_tmp, home) = home();
        let search = search(&home);
        let list = search.duplicates_with(Arc::new(Idle)).unwrap();
        let progress = search.progress();
        assert!(progress.items >= 6);
        assert_eq!((progress.compared_bytes, progress.total_bytes), (100_000, 100_000));
        let sets = list.sets();
        assert_eq!((sets.len(), sets[0].files.len(), sets[0].logical_bytes), (1, 2, 50_000));
        assert!(list.reclaimable_bytes() >= 50_000);
        assert_eq!(list.notes().left_out, [format!("{home}/Library")]);

        let (documents, downloads) = (format!("{home}/Documents/a"), format!("{home}/Downloads/a"));
        let keep = KeepRule::InFolder { path: format!("{home}/Downloads") };
        assert_eq!(list.suggest(keep), std::slice::from_ref(&documents));
        assert_eq!(list.suggest(KeepRule::Newest).len(), 1);

        for (paths, expected) in [
            (vec![], "nothing is selected"),
            (vec![documents.clone(), downloads.clone()], "one copy has to stay"),
            (vec![format!("{home}/Library/Mail/a")], "not in the list"),
            (vec![format!("{home}/Desktop/b")], "not in the list"),
        ] {
            match list.plan(paths).map(|_| ()) {
                Err(PickedFilesError::Refused(why)) => assert!(why.contains(expected), "{why}"),
                other => panic!("{other:?}"),
            }
        }
        let plan = list.plan(vec![documents.clone()]).unwrap();
        assert_eq!(plan.files()[0].staying_copy, Some(downloads));
        assert!(plan.staying().is_empty() && plan.reclaimable_bytes() >= 50_000);
        assert!(Path::new(&documents).exists());
    }

    /// Not on macOS, where this would fill the Trash of the person who runs the test.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_plan_works_once_and_can_be_undone() {
        use crate::history::{history_session, restore_session};
        let (_tmp, home) = home();
        let file = format!("{home}/Desktop/b");
        let list = search(&home).large_with(Arc::new(Idle), None).unwrap();
        assert_eq!((list.matching_files(), list.files().len()), (3, 3));
        assert!(list.matching_bytes() >= 150_000);
        let plan = list.plan(vec![file.clone()]).unwrap();

        let other = Journal::open(home.as_ref()).unwrap();
        assert!(matches!(plan.move_to_trash(), Err(PickedFilesError::Busy(_))));
        drop(other);
        let result = plan.move_to_trash().unwrap();
        assert_eq!((result.moved_items, result.not_reached), (1, 0));
        assert!(!Path::new(&file).exists());
        assert!(matches!(plan.move_to_trash(), Err(PickedFilesError::Refused(_))));

        let id = result.session_id.unwrap();
        let session = history_session(home.clone(), id.clone()).unwrap();
        assert_eq!(session.session.apps, ["Large & Old Files"]);
        assert!(restore_session(home, id).unwrap()[0].is_back);
        assert!(Path::new(&file).exists());
    }

    #[test]
    fn errors_are_told_apart() {
        let (_tmp, home) = home();
        let stopped = search(&home);
        stopped.cancel();
        assert!(matches!(stopped.duplicates(), Err(PickedFilesError::Cancelled)));
        assert!(matches!(stopped.large_files(Some(30)), Err(PickedFilesError::Cancelled)));
        for folders in [vec![], vec!["/etc".into()], vec![format!("{home}/Library")]] {
            let search = FileSearch::new(home.clone(), folders, 0);
            assert!(matches!(search.duplicates(), Err(PickedFilesError::Unavailable(_))));
        }
    }
}
