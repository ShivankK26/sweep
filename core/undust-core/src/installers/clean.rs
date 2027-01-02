//! Moving the installers that the user chose to the Trash.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::{
    Installer, InstallerFinder, InstallerReport, RULE_ID, Stays,
    find::{Checks, measure},
};
use crate::{
    ScanError, Tier,
    clean::Watch,
    disk::ItemId,
    journal::{Journal, JournalError},
    measure::Meter,
    mover::{Done, Mover, Order, Stop},
    picked::Pick,
    progress::Phase,
    undo,
};

/// Nothing was moved.
#[derive(Debug, thiserror::Error)]
pub enum InstallerError {
    #[error("nothing is selected")]
    NothingSelected,
    /// The request makes no sense, so none of it was carried out.
    #[error("{} is not in the list of what can go", .0.display())]
    NotListed(PathBuf),
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error(transparent)]
    Journal(#[from] JournalError),
}

#[derive(Clone, Debug, Serialize)]
pub struct InstallerResult {
    /// For undoing everything in this result.
    pub run_id: String,
    pub moved: Vec<MovedInstaller>,
    /// Comes back once the Trash is emptied, not now.
    pub moved_bytes: u64,
    /// Chosen, but it could not go after all.
    pub stayed: Vec<StayingInstaller>,
    /// Why Undust stopped before the end.
    pub stopped: Option<String>,
}

impl InstallerResult {
    /// Whether nothing went wrong. Being careful is not a failure.
    pub fn is_ok(&self) -> bool {
        self.stopped.is_none() && !self.stayed.iter().any(|s| matches!(s.why, Stays::Failed(_)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MovedInstaller {
    /// For undoing only this.
    pub id: String,
    pub tier: Tier,
    pub original_path: String,
    pub trashed_path: String,
    pub reclaimable_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StayingInstaller {
    pub path: PathBuf,
    pub reclaimable_bytes: u64,
    #[serde(flatten)]
    pub why: Stays,
}

impl InstallerFinder<'_> {
    /// Moves these installers of a report to the Trash. Checks each of them again right
    /// before, and leaves it where it is if anything about it changed.
    ///
    /// Refuses all of them if one is not in the report, or has to stay. Finishes the records
    /// of an interrupted cleanup first.
    pub fn run(
        &self,
        report: &InstallerReport,
        picks: &[PathBuf],
        journal: &mut Journal,
        watch: &Watch,
    ) -> Result<InstallerResult, InstallerError> {
        let mut wanted: BTreeSet<&Path> = picks.iter().map(PathBuf::as_path).collect();
        if wanted.is_empty() {
            return Err(InstallerError::NothingSelected);
        }
        let chosen: Vec<&Installer> = report
            .ready()
            .filter(|installer| installer.tier.is_actionable())
            .filter(|installer| wanted.remove(installer.path()))
            .collect();
        if let Some(path) = wanted.first() {
            return Err(InstallerError::NotListed(path.to_path_buf()));
        }

        let mut checks = Checks::new(self)?;
        undo::recover(self.trash, journal)?;
        let mut result = InstallerResult {
            run_id: journal.new_run(),
            moved: Vec::new(),
            moved_bytes: 0,
            stayed: Vec::new(),
            stopped: None,
        };
        watch.progress.begin(Phase::Moving, chosen.len());
        for installer in chosen {
            if watch.cancel.is_cancelled() {
                result.stopped =
                    Some("you stopped it. What is already in the Trash can be undone".into());
                break;
            }
            watch.progress.next(installer.path.display().to_string());
            let moved = self
                .check_again(&mut checks, installer)
                .map_err(Moving::Stays)
                .and_then(|checked| self.move_one(installer, checked, journal, &result.run_id));
            let why = match moved {
                Ok(done) => {
                    watch.progress.add(installer.reclaimable_bytes);
                    result.moved_bytes += installer.reclaimable_bytes;
                    result.moved.push(MovedInstaller {
                        id: done.id,
                        tier: installer.tier,
                        original_path: done.original_path,
                        trashed_path: done.trashed_path,
                        reclaimable_bytes: installer.reclaimable_bytes,
                    });
                    continue;
                }
                Err(Moving::Stays(why)) => why,
                // Without a journal there is no undo, so nothing else may move.
                Err(Moving::NoJournal(e)) => {
                    result.stopped = Some(format!(
                        "{e}. If a file was being moved, the next cleanup or undo finds it again"
                    ));
                    break;
                }
            };
            result.stayed.push(StayingInstaller {
                path: installer.path.clone(),
                reclaimable_bytes: installer.reclaimable_bytes,
                why,
            });
        }
        Ok(result)
    }

    fn check_again(&self, checks: &mut Checks, installer: &Installer) -> Result<Checked, Stays> {
        let path = &installer.path;
        // Taken before looking inside, so a swap during the look is noticed.
        let id = ItemId::at(path).map_err(|_| Stays::Changed)?;
        let now =
            measure(&mut Meter::new(self.walk.clone()), path).map_err(|_| Stays::Incomplete)?;
        if now.fingerprint != installer.fingerprint {
            return Err(Stays::Changed);
        }
        let mounted = checks.mounted([installer.kind].into_iter());
        checks.check(path, installer.kind, &now, &mounted)?;
        Ok(Checked { id, is_folder: now.folders > 0 })
    }

    fn move_one(
        &self,
        installer: &Installer,
        checked: Checked,
        journal: &mut Journal,
        run_id: &str,
    ) -> Result<Done, Moving> {
        let pick = (!checked.is_folder).then(|| Pick::installer(installer));
        let mut mover = Mover { guard: self.guard, trash: self.trash, journal, run_id };
        let order = Order {
            path: &installer.path,
            pick: pick.as_ref(),
            id: checked.id,
            allocated_bytes: installer.allocated_bytes,
            rule_id: RULE_ID,
            tier: installer.tier,
        };
        mover.run(&order).map_err(|stop| match stop {
            Stop::Item(reason) => Moving::Stays(reason.into()),
            Stop::Everything(e) => Moving::NoJournal(e),
        })
    }
}

struct Checked {
    id: ItemId,
    is_folder: bool,
}

enum Moving {
    Stays(Stays),
    NoJournal(JournalError),
}
