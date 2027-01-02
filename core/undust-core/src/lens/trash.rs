//! Moving something from a [`SizeTree`] to the Trash.

use std::path::Path;

use rustix::fs::{Access, access};
use serde::Serialize;

use super::{
    Kept, LensError, RULE_ID,
    tree::{Bytes, Forgotten, NodeId, SizeTree},
};
use crate::{
    Catalog, GuardedPath, InUse, InUseProbe, PathGuard, ScanError, SkipReason, Tier,
    access::OffLimits,
    disk::ItemId,
    guard::path_key,
    in_use::Activity,
    journal::Journal,
    measure::{Measurement, Meter},
    mover::{Mover, Order, Stop},
    pattern::PathSet,
    scan::kept_places,
    trash::Trash,
    undo,
    walk::WalkOptions,
};

/// The user picks every item, but may be wrong about what it is for.
const TIER: Tier = Tier::CheckFirst;

/// What may never be moved, as things are now, even if the user picks it.
pub(crate) struct Limits<'a> {
    guard: &'a PathGuard,
    /// What tier 4 rules keep, and whose it is.
    kept: Vec<(Vec<String>, String)>,
}

impl<'a> Limits<'a> {
    pub fn new(
        guard: &'a PathGuard,
        catalog: &Catalog,
        off_limits: &OffLimits,
    ) -> Result<Self, ScanError> {
        let places = kept_places(catalog, guard, off_limits)?;
        // A place without a key has no text. The guard refuses it and all above it that
        // have a key are different places, so nothing gets lost here.
        let kept = places
            .into_iter()
            .filter_map(|(path, app)| Some((path_key(&path).ok()?, app)))
            .collect();
        Ok(Self { guard, kept })
    }

    /// Whether the user may pick this. Reads only.
    pub fn check(&self, path: &Path) -> Result<GuardedPath, Kept> {
        let guarded = self.guard.admit(path).map_err(|why| Kept::Guard(why.to_string()))?;
        self.check_rest(path, guarded)
    }

    /// The same for a single file in the screens for duplicates and large files, see
    /// `guard/picked.rs`.
    pub fn check_picked(&self, path: &Path) -> Result<GuardedPath, Kept> {
        let guarded = self.guard.for_picks().admit(path);
        self.check_rest(path, guarded.map_err(|why| Kept::Guard(why.to_string()))?)
    }

    fn check_rest(&self, path: &Path, guarded: GuardedPath) -> Result<GuardedPath, Kept> {
        let key = path_key(path).map_err(|why| Kept::Guard(why.to_string()))?;
        let kept =
            self.kept.iter().find(|(place, _)| place.starts_with(&key) || key.starts_with(place));
        if let Some((_, app)) = kept {
            return Err(Kept::Rule(app.clone()));
        }
        if is_in_trash(&key) {
            return Err(Kept::InTrash);
        }
        if needs_admin(path) { Err(Kept::NeedsAdmin) } else { Ok(guarded) }
    }
}

/// Whether a path (as [`path_key`]) is in the Trash of a user or a disk, on macOS or
/// Linux. Moving it there again would only confuse the undo.
fn is_in_trash(key: &[String]) -> bool {
    key.iter().any(|name| name == ".trash" || name == ".trashes")
        || key.windows(3).any(|names| names == [".local", "share", "trash"])
}

/// Whether moving this needs more rights than the user has. A folder that moves has
/// to be writable itself, because its entry for the parent folder changes.
pub(crate) fn needs_admin(path: &Path) -> bool {
    let writable = |path: &Path| access(path, Access::WRITE_OK).is_ok();
    let is_folder = path.symlink_metadata().is_ok_and(|meta| meta.is_dir());
    !path.parent().is_some_and(writable) || (is_folder && !writable(path))
}

pub struct LensTrash<'a> {
    /// Tier 4 rules protect places from the user's pick too.
    pub catalog: &'a Catalog,
    pub guard: &'a PathGuard,
    pub probe: &'a dyn InUseProbe,
    pub trash: &'a dyn Trash,
    /// How to measure an item again, and where not to look.
    pub walk: WalkOptions,
}

/// One checked move, to show to the user. Only [`LensTrash::plan`] can make one.
#[derive(Clone, Debug, Serialize)]
pub struct TrashPlan {
    #[serde(skip)]
    id: NodeId,
    path: GuardedPath,
    /// Where it would go.
    pub trash_folder: String,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    /// What comes back once the Trash is emptied.
    pub reclaimable_bytes: u64,
    pub files: u64,
    #[serde(skip)]
    fingerprint: u64,
}

impl TrashPlan {
    pub fn path(&self) -> &GuardedPath {
        &self.path
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Moved {
    /// For undoing this.
    pub run_id: String,
    pub original_path: String,
    pub trashed_path: String,
    /// Comes back once the Trash is emptied, not now.
    pub reclaimable_bytes: u64,
    /// For [`SizeTree::remember`], after an undo.
    #[serde(skip)]
    pub forgotten: Option<Forgotten>,
}

impl LensTrash<'_> {
    /// Checks and measures an item as it is now. Reads only.
    pub fn plan(&self, tree: &SizeTree, id: &NodeId) -> Result<TrashPlan, LensError> {
        if *id == NodeId::ROOT {
            return Err(Kept::Root.into());
        }
        let path = tree.path(id).ok_or(LensError::NoSuchItem)?;
        let guarded = self.check(&path)?;
        let now = self.measure(&path)?;
        self.check_idle(&path)?;
        Ok(TrashPlan {
            id: id.clone(),
            path: guarded,
            trash_folder: self.trash.folder().display().to_string(),
            logical_bytes: now.logical,
            allocated_bytes: now.allocated,
            reclaimable_bytes: now.reclaimable,
            files: now.files,
            fingerprint: now.fingerprint,
        })
    }

    /// Moves the item to the Trash and takes it out of the tree. Checks everything
    /// again first, and refuses if anything changed since the plan.
    ///
    /// Finishes the records of an interrupted cleanup first.
    pub fn run(
        &self,
        tree: &mut SizeTree,
        plan: &TrashPlan,
        journal: &mut Journal,
    ) -> Result<Moved, LensError> {
        let path = plan.path.as_path();
        // A plan of another tree must not change this one.
        if tree.path(&plan.id).as_deref() != Some(path) {
            return Err(LensError::NoSuchItem);
        }
        undo::recover(self.trash, journal)?;
        self.check(path)?;
        // Taken before looking inside, so a swap during the look is noticed.
        let id = ItemId::at(path).map_err(|_| SkipReason::Changed)?;
        if self.measure(path)?.fingerprint != plan.fingerprint {
            return Err(SkipReason::Changed.into());
        }
        self.check_idle(path)?;

        let run_id = journal.new_run();
        let mut mover = Mover { guard: self.guard, trash: self.trash, journal, run_id: &run_id };
        let order = Order {
            path,
            pick: None,
            id,
            allocated_bytes: plan.allocated_bytes,
            rule_id: RULE_ID,
            tier: TIER,
        };
        let done = mover.run(&order).map_err(|stop| match stop {
            Stop::Item(reason) => LensError::Skipped(reason),
            Stop::Everything(e) => LensError::Journal(e),
        })?;
        let bytes = Bytes { logical: plan.logical_bytes, allocated: plan.allocated_bytes };
        Ok(Moved {
            run_id,
            original_path: done.original_path,
            trashed_path: done.trashed_path,
            reclaimable_bytes: plan.reclaimable_bytes,
            forgotten: tree.forget(&plan.id, bytes),
        })
    }

    fn check(&self, path: &Path) -> Result<GuardedPath, LensError> {
        Ok(Limits::new(self.guard, self.catalog, &self.walk.off_limits)?.check(path)?)
    }

    fn measure(&self, path: &Path) -> Result<Measurement, LensError> {
        let now = Meter::new(self.walk.clone())
            .measure(path, &PathSet::default())
            .map_err(ScanError::from)?;
        if now.files + now.folders == 0 && now.gaps.is_empty() {
            Err(LensError::NoSuchItem)
        } else if now.gaps.is_empty() {
            Ok(now)
        } else {
            Err(Kept::Incomplete.into())
        }
    }

    fn check_idle(&self, path: &Path) -> Result<(), LensError> {
        match Activity::new(self.probe).check_open(&[path]) {
            InUse::No | InUse::NotApplicable => Ok(()),
            InUse::Yes { evidence } => Err(SkipReason::InUse(evidence).into()),
            InUse::Unknown { reason } => Err(SkipReason::InUseUnknown(reason).into()),
        }
    }
}
