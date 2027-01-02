//! One move to the Trash, the same for cleanups and uninstalls:
//!
//! 1. the move is announced in the journal,
//! 2. the path guard accepts the item again, and it is still the same one,
//! 3. after the move, what arrived in the Trash is that item. Otherwise it goes
//!    back.

use std::{
    io,
    path::{Path, PathBuf},
};

use crate::{
    PathGuard, SkipReason, Tier,
    disk::{self, ItemId},
    journal::{Event, Journal, JournalError},
    picked::Pick,
    preflight,
    trash::Trash,
};

/// Why nothing happened to an item, or that the journal failed and nothing may
/// go on.
pub(crate) enum Stop {
    Item(SkipReason),
    Everything(JournalError),
}

impl From<SkipReason> for Stop {
    fn from(reason: SkipReason) -> Self {
        Stop::Item(reason)
    }
}

impl From<JournalError> for Stop {
    fn from(error: JournalError) -> Self {
        Stop::Everything(error)
    }
}

pub(crate) struct Mover<'a> {
    pub guard: &'a PathGuard,
    pub trash: &'a dyn Trash,
    pub journal: &'a mut Journal,
    pub run_id: &'a str,
}

/// What to move, and what the journal says about it.
pub(crate) struct Order<'a> {
    pub path: &'a Path,
    /// The permission of the user, if they picked this one file. It replaces the general
    /// path guard with the one in `guard/picked.rs`. `None` for everything else.
    pub pick: Option<&'a Pick>,
    /// Taken before the caller's checks, so a swap during them is noticed.
    pub id: ItemId,
    pub allocated_bytes: u64,
    pub rule_id: &'a str,
    pub tier: Tier,
}

/// What the journal knows now.
pub(crate) struct Done {
    /// For undoing only this.
    pub id: String,
    pub original_path: String,
    pub trashed_path: String,
}

impl Mover<'_> {
    pub fn run(&mut self, order: &Order) -> Result<Done, Stop> {
        // Before anything is written: what may not move is not announced either.
        preflight::check(order.path, self.guard.home()).map_err(SkipReason::Protected)?;
        let original_path = order.path.display().to_string();
        let mut record = |event| self.journal.append(self.run_id, order.rule_id, order.tier, event);
        let intent_id = record(Event::TrashIntent {
            original_path: original_path.clone(),
            allocated_bytes: order.allocated_bytes,
            item: order.id,
        })?;
        match put(self.guard, self.trash, order) {
            Ok((trashed, item)) => {
                let trashed_path = trashed.display().to_string();
                let id = record(Event::Trashed {
                    intent_id,
                    original_path: original_path.clone(),
                    trashed_path: trashed_path.clone(),
                    allocated_bytes: order.allocated_bytes,
                    item,
                })?;
                Ok(Done { id, original_path, trashed_path })
            }
            Err(reason) => {
                // If the item is gone despite an error, the intent stays open and
                // recovery looks for it.
                if !reason.is_failure()
                    || ItemId::at(order.path).is_ok_and(|now| now.matches(&order.id))
                {
                    record(Event::TrashFailed { intent_id, error: reason.to_string() })?;
                }
                Err(reason.into())
            }
        }
    }
}

/// The move itself, between a last check and a check of the result. Returns what
/// is in the Trash now.
fn put(
    guard: &PathGuard,
    trash: &dyn Trash,
    order: &Order,
) -> Result<(PathBuf, ItemId), SkipReason> {
    let failed = |e: io::Error| SkipReason::Failed(e.to_string());
    let (path, id) = (order.path, &order.id);

    let guarded = match order.pick {
        None => guard.admit(path),
        Some(pick) => pick.admit(guard, path),
    };
    let guarded = guarded
        .and_then(|guarded| guard.check_agents(path).map(|()| guarded))
        .and_then(|guarded| guard.check_rule(order.rule_id).map(|()| guarded))
        .map_err(|why| SkipReason::Guard(why.to_string()))?;
    if !ItemId::at(path).is_ok_and(|now| now.matches(id)) {
        return Err(SkipReason::Changed);
    }
    let trashed = trash.put(&guarded).map_err(failed)?;
    match ItemId::at(&trashed) {
        Ok(arrived) if !arrived.matches(id) => {
            // Someone swapped the item in the last moment. This one was never
            // checked, so it goes back.
            if disk::move_back(&trashed, path).is_ok() {
                trash.forget(&trashed);
                Err(SkipReason::Changed)
            } else {
                // Then it has at least to be on record, so undo can do it.
                Ok((trashed, arrived))
            }
        }
        // macOS may forbid looking into the Trash; the move itself worked.
        _ => Ok((trashed, *id)),
    }
}
