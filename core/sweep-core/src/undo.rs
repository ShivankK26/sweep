//! Putting items back from the Trash, and tidying up after an interruption.

use std::{io, path::Path};

use serde::Serialize;

use crate::{
    PathGuard, Tier,
    disk::{self, ItemId},
    guard::path_key,
    journal::{Entry, Event, History, Journal, JournalError},
    trash::Trash,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoTarget {
    /// The latest cleanup that still has something to put back.
    Last,
    /// A whole cleanup or a single item.
    Id(String),
}

#[derive(Debug, thiserror::Error)]
pub enum UndoError {
    #[error(transparent)]
    Journal(#[from] JournalError),
    #[error("there is nothing to undo")]
    NothingToUndo,
    #[error("the journal has no entry '{0}'")]
    UnknownId(String),
    #[error("'{0}' was undone already")]
    AlreadyUndone(String),
    #[error("'{0}' cannot be undone. Only moves to the Trash can")]
    NotUndoable(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Undone {
    pub id: String,
    pub original_path: String,
    pub trashed_path: String,
    pub allocated_bytes: u64,
    #[serde(flatten)]
    pub outcome: UndoOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "outcome", content = "detail", rename_all = "snake_case")]
pub enum UndoOutcome {
    #[error("put back")]
    Restored,
    #[error("it is back already")]
    WasBack,
    #[error("it is no longer in the Trash")]
    Gone,
    #[error("something else has its name in the Trash now")]
    Replaced,
    #[error("something else is in its old place")]
    PlaceTaken,
    #[error("its old folder no longer exists. Create it and try again")]
    FolderMissing,
    #[error("refused: {0}")]
    Refused(String),
    #[error("{0}")]
    Failed(String),
}

impl UndoOutcome {
    pub fn is_back(&self) -> bool {
        matches!(self, UndoOutcome::Restored | UndoOutcome::WasBack)
    }
}

/// Puts items back. Never replaces anything, and restores only what is provably
/// the item that was moved.
pub fn undo(
    guard: &PathGuard,
    trash: &dyn Trash,
    journal: &mut Journal,
    target: &UndoTarget,
) -> Result<Vec<Undone>, UndoError> {
    recover(trash, journal)?;
    let entries: Vec<Entry> = select(journal, target)?.into_iter().cloned().collect();
    let mut done = Vec::new();
    // Backwards, like every undo.
    for entry in entries.iter().rev() {
        let Event::Trashed { original_path, trashed_path, allocated_bytes, item, .. } =
            &entry.event
        else {
            continue;
        };
        let outcome = put_back(guard, trash, Path::new(original_path), trashed_path.as_ref(), item);
        if outcome.is_back() {
            let event = Event::Restored { trashed_id: entry.id.clone() };
            journal.append(&entry.run_id, &entry.rule_id, entry.tier, event)?;
        }
        done.push(Undone {
            id: entry.id.clone(),
            original_path: original_path.clone(),
            trashed_path: trashed_path.clone(),
            allocated_bytes: *allocated_bytes,
            outcome,
        });
    }
    Ok(done)
}

fn select<'a>(journal: &'a Journal, target: &UndoTarget) -> Result<Vec<&'a Entry>, UndoError> {
    let undoable = journal.undoable();
    let id = match target {
        UndoTarget::Last => &undoable.last().ok_or(UndoError::NothingToUndo)?.run_id,
        UndoTarget::Id(id) => id,
    };
    let known: Vec<&Entry> =
        journal.entries().iter().filter(|e| e.id == *id || e.run_id == *id).collect();
    let chosen: Vec<&Entry> =
        undoable.into_iter().filter(|e| e.id == *id || e.run_id == *id).collect();
    if !chosen.is_empty() {
        Ok(chosen)
    } else if known.is_empty() {
        Err(UndoError::UnknownId(id.clone()))
    } else if known.iter().any(|e| e.event.undoable()) {
        Err(UndoError::AlreadyUndone(id.clone()))
    } else {
        Err(UndoError::NotUndoable(id.clone()))
    }
}

/// The journal is a plain file, so its paths are not trusted: the destination
/// goes through the guard and the source must be in the Trash.
fn put_back(
    guard: &PathGuard,
    trash: &dyn Trash,
    original: &Path,
    trashed: &Path,
    item: &ItemId,
) -> UndoOutcome {
    if path_key(trashed).is_err() || !trash.holds(trashed) {
        return UndoOutcome::Refused(format!("{} is not in the Trash", trashed.display()));
    }
    if let Err(why) = guard.check(original) {
        return UndoOutcome::Refused(why.to_string());
    }
    match ItemId::at(trashed) {
        Ok(found) if !found.matches(item) => return UndoOutcome::Replaced,
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // Put back in Finder, or Sweep stopped before it could write it down.
            return if ItemId::at(original).is_ok_and(|found| found.matches(item)) {
                UndoOutcome::WasBack
            } else {
                UndoOutcome::Gone
            };
        }
        Err(e) => return UndoOutcome::Failed(e.to_string()),
    }
    if original.parent().is_some_and(|parent| !parent.exists()) {
        return UndoOutcome::FolderMissing;
    }
    if let Err(why) = guard.admit_destination(original) {
        return UndoOutcome::Refused(why.to_string());
    }
    match disk::move_back(trashed, original) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return UndoOutcome::PlaceTaken,
        Err(e) => return UndoOutcome::Failed(e.to_string()),
    }
    if ItemId::at(original).is_ok_and(|found| !found.matches(item)) {
        // Swapped between the check and the move.
        return match disk::move_back(original, trashed) {
            Ok(()) => UndoOutcome::Replaced,
            Err(e) => UndoOutcome::Failed(format!("it was replaced while moving: {e}")),
        };
    }
    trash.forget(trashed);
    UndoOutcome::Restored
}

/// Finds out how interrupted moves ended and completes their records. Returns
/// how many could not be settled. How far an interrupted command came can no
/// longer be known, so that is what its record says.
pub fn recover(trash: &dyn Trash, journal: &mut Journal) -> Result<usize, JournalError> {
    let open: Vec<Entry> = journal.open_intents().into_iter().cloned().collect();
    let mut unsettled = 0;
    for entry in open {
        if let Event::CommandIntent { command, .. } = entry.event {
            let event = Event::CommandRan {
                intent_id: entry.id,
                command,
                exit_code: None,
                freed_bytes: None,
                error: Some("interrupted; it may have deleted some or all of it".into()),
            };
            journal.append(&entry.run_id, &entry.rule_id, entry.tier, event)?;
            continue;
        }
        let Event::TrashIntent { original_path, allocated_bytes, item } = entry.event else {
            continue;
        };
        let intent_id = entry.id;
        let failed = |error: &str| Event::TrashFailed {
            intent_id: intent_id.clone(),
            error: error.to_string(),
        };
        let event = if ItemId::at(Path::new(&original_path)).is_ok_and(|now| now.matches(&item)) {
            failed("interrupted before the move")
        } else {
            match trash.find(&item) {
                Ok(Some(path)) => Event::Trashed {
                    intent_id: intent_id.clone(),
                    original_path,
                    trashed_path: path.display().to_string(),
                    allocated_bytes,
                    item,
                },
                Ok(None) => failed("interrupted; the item is not in its place or in the Trash"),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    failed("interrupted; the item is gone and there is no Trash folder")
                }
                // The Trash cannot be read now. Perhaps next time.
                Err(_) => {
                    unsettled += 1;
                    continue;
                }
            }
        };
        journal.append(&entry.run_id, &entry.rule_id, entry.tier, event)?;
    }
    Ok(unsettled)
}

/// One line of `sweep undo --list`.
#[derive(Clone, Debug, Serialize)]
pub struct UndoableItem {
    pub id: String,
    pub run_id: String,
    pub at_unix_ms: u64,
    pub rule_id: String,
    pub tier: Tier,
    pub original_path: String,
    pub allocated_bytes: u64,
    /// `false` if the item is not where Sweep put it, e.g. because the Trash was
    /// emptied or it was put back in Finder.
    pub in_trash: bool,
}

/// An owner command that ran, for the history.
#[derive(Clone, Debug, Serialize)]
pub struct PastCommand {
    pub id: String,
    pub run_id: String,
    pub at_unix_ms: u64,
    pub rule_id: String,
    pub tier: Tier,
    pub command: Vec<String>,
    /// `None` if unknown.
    pub freed_bytes: Option<u64>,
    /// Why it did not succeed.
    pub error: Option<String>,
}

/// The owner commands that ran, oldest first. None of them can be undone.
pub fn past_commands(history: &History) -> Vec<PastCommand> {
    history
        .entries()
        .iter()
        .filter_map(|entry| {
            let Event::CommandRan { command, freed_bytes, error, .. } = &entry.event else {
                return None;
            };
            Some(PastCommand {
                id: entry.id.clone(),
                run_id: entry.run_id.clone(),
                at_unix_ms: entry.at_unix_ms,
                rule_id: entry.rule_id.clone(),
                tier: entry.tier,
                command: command.clone(),
                freed_bytes: *freed_bytes,
                error: error.clone(),
            })
        })
        .collect()
}

/// Everything Sweep moved and did not put back, oldest first. Reads only.
pub fn undoable_items(history: &History) -> Vec<UndoableItem> {
    history
        .undoable()
        .into_iter()
        .filter_map(|entry| {
            let Event::Trashed { original_path, trashed_path, allocated_bytes, item, .. } =
                &entry.event
            else {
                return None;
            };
            Some(UndoableItem {
                id: entry.id.clone(),
                run_id: entry.run_id.clone(),
                at_unix_ms: entry.at_unix_ms,
                rule_id: entry.rule_id.clone(),
                tier: entry.tier,
                original_path: original_path.clone(),
                allocated_bytes: *allocated_bytes,
                in_trash: match ItemId::at(Path::new(trashed_path)) {
                    Ok(now) => now.matches(item),
                    // macOS may forbid looking; only a clear answer counts.
                    Err(e) => e.kind() != io::ErrorKind::NotFound,
                },
            })
        })
        .collect()
}
