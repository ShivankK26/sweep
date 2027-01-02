//! Putting items back from the Trash, and tidying up after an interruption.

use std::{io, path::Path};

use serde::Serialize;

use crate::{
    PathGuard, Tier,
    disk::{self, ItemId},
    free::FreeKind,
    guard::path_key,
    journal::{Entry, Event, History, Journal, JournalError},
    picked,
    trash::Trash,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoTarget {
    /// The latest cleanup that still has something to put back.
    Last,
    /// A whole cleanup or a single item.
    Id(String),
    /// Only these items of one cleanup, or of the latest one if `session` is
    /// `None`. If any of them cannot be meant, nothing is put back.
    Items { session: Option<String>, ids: Vec<String> },
}

#[derive(Debug, thiserror::Error)]
pub enum UndoError {
    #[error(transparent)]
    Journal(#[from] JournalError),
    #[error("there is nothing to undo")]
    NothingToUndo,
    #[error("the journal has no entry '{0}'")]
    UnknownId(String),
    #[error("cleanup '{session}' has no item '{id}'")]
    NotInSession { session: String, id: String },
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
    /// Only in a preview: nothing speaks against putting it back.
    #[error("can be put back")]
    Ready,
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
    let entries: Vec<(Entry, String)> = select(journal, target)?
        .into_iter()
        .filter_map(|e| Some((e.clone(), journal.current_path(e)?.to_string())))
        .collect();
    let mut done = Vec::new();
    // Backwards, like every undo.
    for (entry, now) in entries.iter().rev() {
        let Some(undone) = attempt(entry, now, |original, trashed, item| {
            put_back(guard, trash, &entry.rule_id, original, trashed, item)
        }) else {
            continue;
        };
        if undone.outcome.is_back() {
            let event = Event::Restored { trashed_id: entry.id.clone() };
            journal.append(&entry.run_id, &entry.rule_id, entry.tier, event)?;
        }
        done.push(undone);
    }
    Ok(done)
}

/// What [`undo`] would do now, with [`UndoOutcome::Ready`] for what it would put
/// back. Reads only.
pub fn preview_undo(
    guard: &PathGuard,
    trash: &dyn Trash,
    history: &History,
    target: &UndoTarget,
) -> Result<Vec<Undone>, UndoError> {
    let history = settled(trash, history);
    let look = |entry: &Entry| {
        attempt(entry, history.current_path(entry)?, |original, trashed, item| {
            check(guard, trash, &entry.rule_id, original, trashed, item)
        })
    };
    Ok(select(&history, target)?.into_iter().rev().filter_map(look).collect())
}

/// `trashed_path` is where the item is now, see [`History::current_path`].
fn attempt(
    entry: &Entry,
    trashed_path: &str,
    act: impl FnOnce(&Path, &Path, &ItemId) -> UndoOutcome,
) -> Option<Undone> {
    let Event::Trashed { original_path, allocated_bytes, item, .. } = &entry.event else {
        return None;
    };
    Some(Undone {
        id: entry.id.clone(),
        original_path: original_path.clone(),
        trashed_path: trashed_path.to_string(),
        allocated_bytes: *allocated_bytes,
        outcome: act(Path::new(original_path), Path::new(trashed_path), item),
    })
}

fn select<'a>(history: &'a History, target: &UndoTarget) -> Result<Vec<&'a Entry>, UndoError> {
    let undoable = history.undoable();
    let last = || match undoable.last() {
        Some(entry) => Ok(entry.run_id.as_str()),
        None => Err(UndoError::NothingToUndo),
    };
    let (run, ids) = match target {
        UndoTarget::Last => return choose(history, &undoable, last()?, |e, id| e.run_id == id),
        UndoTarget::Id(id) => {
            return choose(history, &undoable, id, |e, id| e.run_id == id || is_item(e, id));
        }
        UndoTarget::Items { session: None, ids } => (last()?, ids),
        UndoTarget::Items { session: Some(run), ids } => (run.as_str(), ids),
    };
    if !history.entries().iter().any(|e| e.run_id == run) {
        return Err(UndoError::UnknownId(run.into()));
    }
    // No ids must never mean "all".
    if ids.is_empty() {
        return Err(UndoError::NothingToUndo);
    }
    for id in ids {
        choose(history, &undoable, id, |e, id| e.run_id == run && is_item(e, id)).map_err(|e| {
            match e {
                UndoError::UnknownId(id) => UndoError::NotInSession { session: run.into(), id },
                other => other,
            }
        })?;
    }
    let chosen = |e: &&Entry| e.run_id == run && ids.iter().any(|id| is_item(e, id));
    Ok(undoable.into_iter().filter(chosen).collect())
}

/// The entries that match `id` and can be undone, or why there are none.
fn choose<'a>(
    history: &History,
    undoable: &[&'a Entry],
    id: &str,
    matches: impl Fn(&Entry, &str) -> bool,
) -> Result<Vec<&'a Entry>, UndoError> {
    let chosen: Vec<&Entry> = undoable.iter().copied().filter(|e| matches(e, id)).collect();
    let mut known = history.entries().iter().filter(|e| matches(e, id)).peekable();
    if !chosen.is_empty() {
        Ok(chosen)
    } else if known.peek().is_none() {
        Err(UndoError::UnknownId(id.into()))
    } else if known.any(|e| e.event.undoable()) {
        Err(UndoError::AlreadyUndone(id.into()))
    } else {
        Err(UndoError::NotUndoable(id.into()))
    }
}

/// An interrupted move is listed with the id of its intent, because its record
/// is only written by the next cleanup or undo. That id stays valid.
fn is_item(entry: &Entry, id: &str) -> bool {
    entry.id == id || matches!(&entry.event, Event::Trashed { intent_id, .. } if intent_id == id)
}

/// Whether an item can be put back now. Reads only.
///
/// The journal is a plain file, so its paths are not trusted: the destination
/// goes through the guard and the source must be in the Trash. For what the user picked
/// it is the guard for picks. Whoever claims that in the journal can at most make Undust
/// put an item from the Trash into a free place in the user's documents.
pub(crate) fn check(
    guard: &PathGuard,
    trash: &dyn Trash,
    rule_id: &str,
    original: &Path,
    trashed: &Path,
    item: &ItemId,
) -> UndoOutcome {
    if path_key(trashed).is_err() || !trash.holds(trashed) {
        return UndoOutcome::Refused(format!("{} is not in the Trash", trashed.display()));
    }
    let is_pick = picked::is_pick(rule_id);
    let place = if is_pick { guard.for_picks().check(original) } else { guard.check(original) };
    if let Err(why) = place {
        return UndoOutcome::Refused(why.to_string());
    }
    match ItemId::at(trashed) {
        Ok(found) if !found.matches(item) => return UndoOutcome::Replaced,
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // Put back in Finder, or Undust stopped before it could write it down.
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
    let place = if is_pick {
        guard.for_picks().admit_destination(original)
    } else {
        guard.admit_destination(original)
    };
    if let Err(why) = place {
        return UndoOutcome::Refused(why.to_string());
    }
    // For an early answer. The move itself also refuses to replace anything.
    if original.symlink_metadata().is_ok() {
        return UndoOutcome::PlaceTaken;
    }
    UndoOutcome::Ready
}

fn put_back(
    guard: &PathGuard,
    trash: &dyn Trash,
    rule_id: &str,
    original: &Path,
    trashed: &Path,
    item: &ItemId,
) -> UndoOutcome {
    match check(guard, trash, rule_id, original, trashed, item) {
        UndoOutcome::Ready => {}
        reason => return reason,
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
/// longer be known, so that is what its record says. The same goes for a process.
pub fn recover(trash: &dyn Trash, journal: &mut Journal) -> Result<usize, JournalError> {
    let open: Vec<Entry> = journal.open_intents().into_iter().cloned().collect();
    let mut unsettled = 0;
    for entry in open {
        let event = match &entry.event {
            Event::CommandIntent { command, .. } => Some(Event::CommandRan {
                intent_id: entry.id.clone(),
                command: command.clone(),
                exit_code: None,
                freed_bytes: None,
                error: Some("interrupted; it may have deleted some or all of it".into()),
            }),
            Event::ProcessIntent { kind, name, pid } => Some(Event::ProcessEnded {
                intent_id: entry.id.clone(),
                kind: *kind,
                name: name.clone(),
                pid: *pid,
                footprint_bytes: 0,
                error: Some("interrupted; it may have ended".into()),
            }),
            _ => settle_move(trash, &entry),
        };
        match event {
            Some(event) => {
                journal.append(&entry.run_id, &entry.rule_id, entry.tier, event)?;
            }
            None => unsettled += 1,
        }
    }
    trash.tidy(journal)?;
    Ok(unsettled)
}

/// The history as it will be once [`recover`] completed the records of
/// interrupted moves, but without writing them.
pub(crate) fn settled(trash: &dyn Trash, history: &History) -> History {
    let mut settled = history.clone();
    for entry in history.open_intents() {
        if let Some(event) = settle_move(trash, entry) {
            settled.assume(Entry { event, ..entry.clone() });
        }
    }
    settled
}

/// The missing record of an interrupted move. `None` if it cannot be known now,
/// or if `entry` is not about a move.
fn settle_move(trash: &dyn Trash, entry: &Entry) -> Option<Event> {
    let Event::TrashIntent { original_path, allocated_bytes, item } = &entry.event else {
        return None;
    };
    let failed = |error: &str| {
        Some(Event::TrashFailed { intent_id: entry.id.clone(), error: error.to_string() })
    };
    if ItemId::at(Path::new(original_path)).is_ok_and(|now| now.matches(item)) {
        return failed("interrupted before the move");
    }
    match trash.find(item) {
        Ok(Some(path)) => Some(Event::Trashed {
            intent_id: entry.id.clone(),
            original_path: original_path.clone(),
            trashed_path: path.display().to_string(),
            allocated_bytes: *allocated_bytes,
            item: *item,
        }),
        Ok(None) => failed("interrupted; the item is not in its place or in the Trash"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            failed("interrupted; the item is gone and there is no Trash folder")
        }
        // The Trash cannot be read now. Perhaps next time.
        Err(_) => None,
    }
}

/// One line of `undust undo --list`.
#[derive(Clone, Debug, Serialize)]
pub struct UndoableItem {
    pub id: String,
    pub run_id: String,
    pub at_unix_ms: u64,
    pub rule_id: String,
    pub tier: Tier,
    pub original_path: String,
    pub allocated_bytes: u64,
    /// `false` if the item is not where Undust put it, e.g. because the Trash was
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

impl PastCommand {
    pub(crate) fn new(entry: &Entry, command: &[String]) -> Self {
        Self {
            id: entry.id.clone(),
            run_id: entry.run_id.clone(),
            at_unix_ms: entry.at_unix_ms,
            rule_id: entry.rule_id.clone(),
            tier: entry.tier,
            command: command.to_vec(),
            freed_bytes: None,
            error: None,
        }
    }

    pub(crate) fn from_entry(entry: &Entry) -> Option<Self> {
        let Event::CommandRan { command, freed_bytes, error, .. } = &entry.event else {
            return None;
        };
        Some(Self { freed_bytes: *freed_bytes, error: error.clone(), ..Self::new(entry, command) })
    }
}

/// A process that Free Up Memory asked to end, for the history.
#[derive(Clone, Debug, Serialize)]
pub struct PastProcess {
    pub id: String,
    pub run_id: String,
    pub at_unix_ms: u64,
    pub kind: FreeKind,
    pub name: String,
    pub pid: i32,
    /// What it used before. `None` if that was not written down.
    pub footprint_bytes: Option<u64>,
    /// Why it still runs, or could not be opened again.
    pub error: Option<String>,
}

impl PastProcess {
    /// `None` if the entry is not about a process that was asked.
    pub(crate) fn from_entry(entry: &Entry, is_open: bool) -> Option<Self> {
        let (kind, name, pid, footprint_bytes, error) = match &entry.event {
            Event::ProcessEnded { kind, name, pid, footprint_bytes, error, .. } => {
                (kind, name, pid, Some(*footprint_bytes).filter(|&bytes| bytes > 0), error.clone())
            }
            Event::ProcessIntent { kind, name, pid } if is_open => {
                let why = "Undust is still waiting for it, or was interrupted";
                (kind, name, pid, None, Some(why.into()))
            }
            _ => return None,
        };
        Some(Self {
            id: entry.id.clone(),
            run_id: entry.run_id.clone(),
            at_unix_ms: entry.at_unix_ms,
            kind: *kind,
            name: name.clone(),
            pid: *pid,
            footprint_bytes,
            error,
        })
    }
}

/// The owner commands that ran, oldest first. None of them can be undone.
pub fn past_commands(history: &History) -> Vec<PastCommand> {
    history.entries().iter().filter_map(PastCommand::from_entry).collect()
}

/// Everything Undust moved and did not put back, oldest first. Reads only.
pub fn undoable_items(history: &History) -> Vec<UndoableItem> {
    history
        .undoable()
        .into_iter()
        .filter_map(|entry| {
            let Event::Trashed { original_path, allocated_bytes, item, .. } = &entry.event else {
                return None;
            };
            let trashed_path = history.current_path(entry)?;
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
