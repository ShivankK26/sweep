//! Moving the artifacts that the user chose to the Trash.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::{Artifact, PurgeReport, Purger, RULE_PREFIX, Stays, find::Checks, kinds::list};
use crate::{
    ScanError, Tier,
    clean::Watch,
    disk::ItemId,
    journal::{Journal, JournalError},
    measure::Meter,
    mover::{Done, Mover, Order, Stop},
    progress::Phase,
    undo,
};

/// Nothing was moved.
#[derive(Debug, thiserror::Error)]
pub enum PurgeError {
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
pub struct PurgeResult {
    /// For undoing everything in this result.
    pub run_id: String,
    pub moved: Vec<PurgedArtifact>,
    /// Comes back once the Trash is emptied, not now.
    pub moved_bytes: u64,
    /// Chosen, but it could not go after all.
    pub stayed: Vec<StayingArtifact>,
    /// Why Undust stopped before the end.
    pub stopped: Option<String>,
}

impl PurgeResult {
    /// Whether nothing went wrong. Being careful is not a failure.
    pub fn is_ok(&self) -> bool {
        self.stopped.is_none() && !self.stayed.iter().any(|s| matches!(s.why, Stays::Failed(_)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PurgedArtifact {
    /// For undoing only this.
    pub id: String,
    pub tier: Tier,
    pub original_path: String,
    pub trashed_path: String,
    pub reclaimable_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StayingArtifact {
    pub path: PathBuf,
    pub reclaimable_bytes: u64,
    #[serde(flatten)]
    pub why: Stays,
}

impl Purger<'_> {
    /// Moves these artifacts of a report to the Trash. Checks each of them again right
    /// before, and leaves it where it is if anything about it changed.
    ///
    /// Refuses all of them if one is not in the report, or has to stay. Finishes the records
    /// of an interrupted cleanup first.
    pub fn run(
        &self,
        report: &PurgeReport,
        picks: &[PathBuf],
        journal: &mut Journal,
        watch: &Watch,
    ) -> Result<PurgeResult, PurgeError> {
        let mut wanted: BTreeSet<&Path> = picks.iter().map(PathBuf::as_path).collect();
        if wanted.is_empty() {
            return Err(PurgeError::NothingSelected);
        }
        let chosen: Vec<&Artifact> =
            report.ready().filter(|artifact| wanted.remove(artifact.path())).collect();
        if let Some(path) = wanted.first() {
            return Err(PurgeError::NotListed(path.to_path_buf()));
        }

        let mut checks = Checks::new(self)?;
        undo::recover(self.trash, journal)?;
        let mut result = PurgeResult {
            run_id: journal.new_run(),
            moved: Vec::new(),
            moved_bytes: 0,
            stayed: Vec::new(),
            stopped: None,
        };
        watch.progress.begin(Phase::Moving, chosen.len());
        for artifact in chosen {
            if watch.cancel.is_cancelled() {
                result.stopped =
                    Some("you stopped it. What is already in the Trash can be undone".into());
                break;
            }
            watch.progress.next(artifact.path.display().to_string());
            let why = match self.check_again(&mut checks, artifact) {
                Ok(id) => match self.move_one(artifact, id, journal, &result.run_id) {
                    Ok(done) => {
                        watch.progress.add(artifact.reclaimable_bytes);
                        result.moved_bytes += artifact.reclaimable_bytes;
                        result.moved.push(PurgedArtifact {
                            id: done.id,
                            tier: artifact.tier,
                            original_path: done.original_path,
                            trashed_path: done.trashed_path,
                            reclaimable_bytes: artifact.reclaimable_bytes,
                        });
                        continue;
                    }
                    Err(Stop::Item(reason)) => reason.into(),
                    // Without a journal there is no undo, so nothing else may move.
                    Err(Stop::Everything(e)) => {
                        result.stopped = Some(format!(
                            "{e}. If a folder was being moved, the next cleanup or undo finds it \
                             again"
                        ));
                        break;
                    }
                },
                Err(why) => why,
            };
            result.stayed.push(StayingArtifact {
                path: artifact.path.clone(),
                reclaimable_bytes: artifact.reclaimable_bytes,
                why,
            });
        }
        Ok(result)
    }

    fn check_again(&self, checks: &mut Checks, artifact: &Artifact) -> Result<ItemId, Stays> {
        let Artifact { path, kind, project, .. } = artifact;
        // Taken before looking inside, so a swap during the look is noticed.
        let id = ItemId::at(path).map_err(|_| Stays::Changed)?;
        let siblings = path.parent().and_then(|folder| list(folder).ok()).ok_or(Stays::Changed)?;
        if !kind.is_marked(&siblings) || !kind.is_filled(path) {
            return Err(Stays::Changed);
        }
        let now = checks
            .measure(&mut Meter::new(self.walk.clone()), path, kind)
            .map_err(|_| Stays::Incomplete)?;
        if now.fingerprint != artifact.fingerprint {
            return Err(Stays::Changed);
        }
        checks.check(path, kind, project, &now)?;
        Ok(id)
    }

    fn move_one(
        &self,
        artifact: &Artifact,
        id: ItemId,
        journal: &mut Journal,
        run_id: &str,
    ) -> Result<Done, Stop> {
        let mut mover = Mover { guard: self.guard, trash: self.trash, journal, run_id };
        mover.run(&Order {
            path: &artifact.path,
            pick: None,
            id,
            allocated_bytes: artifact.allocated_bytes,
            rule_id: &format!("{RULE_PREFIX}{}", artifact.kind.name),
            tier: artifact.tier,
        })
    }
}
