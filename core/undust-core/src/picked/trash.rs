//! Moving picked files to the Trash.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::{
    DUPLICATES, DuplicateReport, LARGE_FILES, LargeReport,
    find::{FoundFile, is_same, is_same_but_renamed},
};
use crate::{
    Catalog, DenyReason, GuardedPath, InUse, InUseProbe, PathGuard, ScanError, SkipReason, Tier,
    clean::{Skipped, Watch},
    disk::ItemId,
    in_use::Activity,
    installers::Installer,
    journal::{Journal, JournalError},
    lens::trash::Limits,
    measure::reclaimable,
    mover::{Mover, Order, Stop},
    progress::Phase,
    trash::Trash,
    undo,
    walk::{Entry, FileId, WalkOptions, entry_at},
};

/// These are the user's own files.
const TIER: Tier = Tier::Personal;

/// Permission to move one file, because the user picked it from a list. Only
/// [`PickedTrash`] and [`crate::installers`] make one, and only for a file on that list. It
/// cannot be copied and is good for this path alone.
#[derive(Debug)]
pub(crate) struct Pick(PathBuf);

impl Pick {
    /// For one that is on the list of installers and that the user wants to go.
    pub fn installer(installer: &Installer) -> Self {
        Self(installer.path().into())
    }

    /// The check right before the move, in place of [`PathGuard::admit`].
    pub fn admit(&self, guard: &PathGuard, path: &Path) -> Result<GuardedPath, DenyReason> {
        if path.as_os_str() != self.0.as_os_str() {
            return Err(DenyReason::Protected("everything that you did not pick".into()));
        }
        guard.for_picks().admit(path)
    }
}

/// The request makes no sense, so none of it was carried out.
#[derive(Debug, thiserror::Error)]
pub enum PickError {
    #[error("nothing is selected")]
    NothingSelected,
    #[error("{} is not in the list", .0.display())]
    NotListed(PathBuf),
    #[error("one copy has to stay, but every copy of {} is selected", .0.display())]
    LastCopy(PathBuf),
    #[error(transparent)]
    Scan(#[from] ScanError),
}

pub struct PickedTrash<'a> {
    /// The whole one. Its tier 4 rules protect places from the user's pick too.
    pub catalog: &'a Catalog,
    pub guard: &'a PathGuard,
    pub probe: &'a dyn InUseProbe,
    pub trash: &'a dyn Trash,
    /// Only `off_limits` is used.
    pub walk: WalkOptions,
}

/// What would move, to show to the user. Only [`PickedTrash`] can make one, and
/// [`PickedTrash::run`] uses it up.
#[derive(Debug, Serialize)]
pub struct PickPlan {
    #[serde(skip)]
    rule_id: &'static str,
    /// Where the files would go. Files on another disk go to the Trash of that disk.
    pub trash_folder: PathBuf,
    /// What comes back once the Trash is emptied.
    pub reclaimable_bytes: u64,
    files: Vec<Planned>,
    /// Picked, but it cannot move right now.
    pub skipped: Vec<Skipped>,
    /// Copies that were not picked, for each group of duplicates.
    #[serde(skip)]
    staying: Vec<Vec<(PathBuf, Entry)>>,
}

#[derive(Debug, Serialize)]
pub struct Planned {
    path: PathBuf,
    pub allocated_bytes: u64,
    /// A copy that stays. `None` if this is not about duplicates.
    pub staying_copy: Option<PathBuf>,
    #[serde(skip)]
    pick: Pick,
    #[serde(skip)]
    entry: Entry,
    /// In `PickPlan::staying`.
    #[serde(skip)]
    group: Option<usize>,
}

impl Planned {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl PickPlan {
    pub fn files(&self) -> &[Planned] {
        &self.files
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PickReport {
    /// For undoing everything in this report.
    pub run_id: String,
    pub moved: Vec<PickedMove>,
    /// Comes back once the Trash is emptied, not now.
    pub moved_bytes: u64,
    /// Includes what the plan skipped already.
    pub skipped: Vec<Skipped>,
    /// Why Undust stopped before the end of the plan.
    pub stopped: Option<String>,
}

impl PickReport {
    /// Whether nothing went wrong. Being careful is not a failure.
    pub fn is_ok(&self) -> bool {
        self.stopped.is_none() && !self.skipped.iter().any(|s| s.reason.is_failure())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PickedMove {
    /// For undoing only this.
    pub id: String,
    pub original_path: String,
    pub trashed_path: String,
}

/// A file that the user picked, and the group of duplicates it is in.
struct Wanted<'a> {
    file: &'a FoundFile,
    group: Option<usize>,
}

/// Change times that Undust itself caused: moving one hard link touches the others.
#[derive(Default)]
struct Touched(HashMap<FileId, (i64, i64)>);

impl Touched {
    fn is_unchanged(&self, path: &Path, known: &Entry) -> bool {
        entry_at(path).is_ok_and(|now| {
            is_same(&now, known)
                || (is_same_but_renamed(&now, known) && self.0.get(&now.id) == Some(&now.changed))
        })
    }

    /// Call this right after a move of `moved`, which was unchanged right before.
    fn note(&mut self, moved: &Entry, others: impl Iterator<Item = PathBuf>) {
        for path in others {
            if let Ok(now) = entry_at(&path)
                && is_same_but_renamed(&now, moved)
            {
                self.0.insert(now.id, now.changed);
                return;
            }
        }
    }
}

impl PickedTrash<'_> {
    /// Checks the duplicates that the user picked. Changes nothing.
    ///
    /// Refuses all of them if one is not in the report, or if no copy would stay.
    pub fn plan_duplicates(
        &self,
        report: &DuplicateReport,
        paths: &[PathBuf],
    ) -> Result<PickPlan, PickError> {
        let mut paths = picked(paths)?;
        let mut wanted = Vec::new();
        let mut staying = Vec::new();
        for group in &report.groups {
            let (go, stay): (Vec<_>, Vec<_>) =
                group.files.iter().partition(|f| paths.remove(f.file.path.as_path()));
            let Some(first) = go.first() else { continue };
            if stay.is_empty() {
                return Err(PickError::LastCopy(first.file.path.clone()));
            }
            let group = Some(staying.len());
            wanted.extend(go.iter().map(|f| Wanted { file: &f.file, group }));
            staying
                .push(stay.iter().map(|f| (f.file.path.clone(), f.file.entry.clone())).collect());
        }
        self.plan(DUPLICATES, wanted, staying, &paths)
    }

    /// Checks the large files that the user picked. Changes nothing.
    ///
    /// Refuses all of them if one is not in the report.
    pub fn plan_large(
        &self,
        report: &LargeReport,
        paths: &[PathBuf],
    ) -> Result<PickPlan, PickError> {
        let mut paths = picked(paths)?;
        let wanted = report
            .files
            .iter()
            .filter(|f| paths.remove(f.file.path.as_path()))
            .map(|f| Wanted { file: &f.file, group: None })
            .collect();
        self.plan(LARGE_FILES, wanted, Vec::new(), &paths)
    }

    fn plan(
        &self,
        rule_id: &'static str,
        wanted: Vec<Wanted>,
        staying: Vec<Vec<(PathBuf, Entry)>>,
        unknown: &BTreeSet<&Path>,
    ) -> Result<PickPlan, PickError> {
        if let Some(path) = unknown.first() {
            return Err(PickError::NotListed(path.to_path_buf()));
        }
        let limits = Limits::new(self.guard, self.catalog, &self.walk.off_limits)?;
        let mut activity = Activity::new(self.probe);
        let touched = Touched::default();
        let mut plan = PickPlan {
            rule_id,
            trash_folder: self.trash.folder(),
            reclaimable_bytes: 0,
            files: Vec::new(),
            skipped: Vec::new(),
            staying,
        };
        for Wanted { file, group } in wanted {
            let copies = group.map(|group| plan.staying[group].as_slice());
            match check(&limits, &mut activity, &touched, &file.path, &file.entry, copies) {
                Ok(staying_copy) => plan.files.push(Planned {
                    path: file.path.clone(),
                    allocated_bytes: file.allocated_bytes,
                    staying_copy,
                    pick: Pick(file.path.clone()),
                    entry: file.entry.clone(),
                    group,
                }),
                Err(reason) => {
                    plan.skipped.push(skipped(rule_id, &file.path, &file.entry, reason));
                }
            }
        }
        plan.reclaimable_bytes = reclaimable(plan.files.iter().map(|planned| &planned.entry));
        Ok(plan)
    }

    /// Moves the files of the plan to the Trash. Checks each of them again right before,
    /// and leaves it where it is if anything about it changed.
    ///
    /// Finishes the records of an interrupted cleanup first.
    pub fn run(
        &self,
        plan: PickPlan,
        journal: &mut Journal,
        watch: &Watch,
    ) -> Result<PickReport, RunError> {
        let limits = Limits::new(self.guard, self.catalog, &self.walk.off_limits)?;
        undo::recover(self.trash, journal)?;
        let mut report = PickReport {
            run_id: journal.new_run(),
            moved: Vec::new(),
            moved_bytes: 0,
            skipped: plan.skipped,
            stopped: None,
        };
        let mut activity = Activity::new(self.probe);
        let mut touched = Touched::default();
        let mut moved: Vec<&Entry> = Vec::new();
        watch.progress.begin(Phase::Moving, plan.files.len());

        // Other names of a file, to know which change times are Undust's own doing.
        let mut names: BTreeMap<FileId, Vec<&Path>> = BTreeMap::new();
        let staying = plan.staying.iter().flatten().map(|(path, entry)| (path, entry));
        for (path, entry) in plan.files.iter().map(|p| (&p.path, &p.entry)).chain(staying) {
            if entry.links > 1 {
                names.entry(entry.id).or_default().push(path);
            }
        }

        for planned in &plan.files {
            if watch.cancel.is_cancelled() {
                report.stopped =
                    Some("you stopped it. What is already in the Trash can be undone".into());
                break;
            }
            let (path, entry) = (planned.path.as_path(), &planned.entry);
            watch.progress.next(path.display().to_string());
            let copies = planned.group.map(|group| plan.staying[group].as_slice());
            let mut go = || {
                // Taken before the checks, so a swap during them is noticed.
                let id = ItemId::at(path).map_err(|_| SkipReason::Changed)?;
                check(&limits, &mut activity, &touched, path, entry, copies)?;
                let mut mover = Mover {
                    guard: self.guard,
                    trash: self.trash,
                    journal: &mut *journal,
                    run_id: &report.run_id,
                };
                mover.run(&Order {
                    path,
                    pick: Some(&planned.pick),
                    id,
                    allocated_bytes: planned.allocated_bytes,
                    rule_id: plan.rule_id,
                    tier: TIER,
                })
            };
            match go() {
                Ok(done) => {
                    let others = names.get(&entry.id).into_iter().flatten();
                    touched.note(entry, others.map(|path| path.to_path_buf()));
                    moved.push(entry);
                    report.moved.push(PickedMove {
                        id: done.id,
                        original_path: done.original_path,
                        trashed_path: done.trashed_path,
                    });
                    watch.progress.add(reclaimable([entry]));
                }
                Err(Stop::Item(reason)) => {
                    report.skipped.push(skipped(plan.rule_id, path, entry, reason));
                }
                // Without a journal there is no undo, so nothing else may move.
                Err(Stop::Everything(e)) => {
                    report.stopped = Some(format!(
                        "{e}. If a file was being moved, the next cleanup or undo finds it again"
                    ));
                    break;
                }
            }
        }
        report.moved_bytes = reclaimable(moved);
        Ok(report)
    }
}

/// Nothing was moved.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error(transparent)]
    Journal(#[from] JournalError),
}

fn picked(paths: &[PathBuf]) -> Result<BTreeSet<&Path>, PickError> {
    if paths.is_empty() {
        return Err(PickError::NothingSelected);
    }
    Ok(paths.iter().map(PathBuf::as_path).collect())
}

/// Everything that has to be true before a picked file may move. `copies` are the
/// duplicates of it that stay. Returns one that is still there and still has the same
/// content.
fn check(
    limits: &Limits,
    activity: &mut Activity,
    touched: &Touched,
    path: &Path,
    entry: &Entry,
    copies: Option<&[(PathBuf, Entry)]>,
) -> Result<Option<PathBuf>, SkipReason> {
    limits.check_picked(path)?;
    if !touched.is_unchanged(path, entry) {
        return Err(SkipReason::Changed);
    }
    match activity.check_open(&[path]) {
        InUse::No | InUse::NotApplicable => {}
        InUse::Yes { evidence } => return Err(SkipReason::InUse(evidence)),
        InUse::Unknown { reason } => return Err(SkipReason::InUseUnknown(reason)),
    }
    // Last, because this is the one that must not be out of date.
    let Some(copies) = copies else { return Ok(None) };
    let stays = copies.iter().find(|(path, entry)| touched.is_unchanged(path, entry));
    stays.map(|(path, _)| Some(path.clone())).ok_or(SkipReason::LastCopy)
}

fn skipped(rule_id: &str, path: &Path, entry: &Entry, reason: SkipReason) -> Skipped {
    Skipped {
        rule_id: rule_id.into(),
        tier: TIER,
        path: Some(path.display().to_string()),
        reclaimable_bytes: Some(reclaimable([entry])),
        reason,
    }
}
