//! Past cleanups and what can still be put back, read from the undo journal.
//!
//! Reads only. An item's status comes from the same checks that [`crate::undo()`]
//! makes right before it moves something, so the two cannot disagree.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    path::Path,
};

use serde::Serialize;

use crate::{
    PathGuard, Tier, Trash, UndoOutcome,
    journal::{Entry, Event, History},
    undo::{self, PastCommand, PastProcess},
};

/// Everything one cleanup did.
#[derive(Clone, Debug, Serialize)]
pub struct Session {
    /// The `run_id` in the journal.
    pub id: String,
    /// When the cleanup started.
    pub at_unix_ms: u64,
    pub rule_ids: Vec<String>,
    /// Of all items, wherever they are now.
    pub allocated_bytes: u64,
    /// Items that [`crate::undo()`] would try to put back.
    pub restorable_items: usize,
    pub restorable_bytes: u64,
    pub items: Vec<SessionItem>,
    /// Owner commands. They deleted immediately and can never be undone.
    pub commands: Vec<PastCommand>,
    /// Processes that Free Up Memory asked to end. Cannot be undone either, but nothing
    /// was deleted.
    pub processes: Vec<PastProcess>,
}

impl Session {
    /// What the known commands freed. `None` if none of them knows.
    pub fn freed_bytes(&self) -> Option<u64> {
        self.commands.iter().filter_map(|c| c.freed_bytes).reduce(u64::saturating_add)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SessionItem {
    /// For [`crate::UndoTarget`].
    pub id: String,
    pub rule_id: String,
    pub tier: Tier,
    pub original_path: String,
    pub allocated_bytes: u64,
    #[serde(flatten)]
    pub status: ItemStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "status", content = "detail", rename_all = "snake_case")]
pub enum ItemStatus {
    #[error("in the Trash")]
    InTrash,
    /// Undust will not put it back as things are, e.g. because something else is
    /// in its old place.
    #[error("cannot be put back: {0}")]
    Blocked(String),
    /// By Undust or by the user.
    #[error("put back")]
    Restored,
    /// The Trash was emptied, or the user moved the item somewhere else.
    #[error("no longer in the Trash")]
    Gone,
    /// macOS did not let Undust look, or Undust was interrupted.
    #[error("unknown: {0}")]
    Unknown(String),
}

impl ItemStatus {
    /// Whether trying to put it back makes sense.
    pub fn is_restorable(&self) -> bool {
        matches!(self, ItemStatus::InTrash | ItemStatus::Unknown(_))
    }
}

impl From<UndoOutcome> for ItemStatus {
    fn from(outcome: UndoOutcome) -> Self {
        match outcome {
            UndoOutcome::Ready => ItemStatus::InTrash,
            UndoOutcome::Restored | UndoOutcome::WasBack => ItemStatus::Restored,
            UndoOutcome::Gone | UndoOutcome::Replaced => ItemStatus::Gone,
            UndoOutcome::PlaceTaken | UndoOutcome::FolderMissing => {
                ItemStatus::Blocked(outcome.to_string())
            }
            UndoOutcome::Refused(why) => ItemStatus::Blocked(why),
            UndoOutcome::Failed(why) => ItemStatus::Unknown(why),
        }
    }
}

/// All cleanups that moved something, ran a command or ended a process, newest first.
pub fn sessions(guard: &PathGuard, trash: &dyn Trash, history: &History) -> Vec<Session> {
    let history = undo::settled(trash, history);
    let restored = history.restored();
    let open: HashSet<&str> = history.open_intents().iter().map(|e| e.id.as_str()).collect();
    let mut sessions: Vec<Session> = Vec::new();
    let mut index = HashMap::new();
    for entry in history.entries() {
        let at = *index.entry(entry.run_id.as_str()).or_insert_with(|| {
            sessions.push(Session {
                id: entry.run_id.clone(),
                at_unix_ms: entry.at_unix_ms,
                rule_ids: Vec::new(),
                allocated_bytes: 0,
                restorable_items: 0,
                restorable_bytes: 0,
                items: Vec::new(),
                commands: Vec::new(),
                processes: Vec::new(),
            });
            sessions.len() - 1
        });
        let session = &mut sessions[at];
        match &entry.event {
            Event::Trashed { original_path, allocated_bytes, item, .. } => {
                let status = if restored.contains(entry.id.as_str()) {
                    ItemStatus::Restored
                } else {
                    let trashed_path = history.current_path(entry).unwrap_or_default();
                    let (original, trashed) = (Path::new(original_path), Path::new(trashed_path));
                    undo::check(guard, trash, &entry.rule_id, original, trashed, item).into()
                };
                session.add(entry, original_path, *allocated_bytes, status);
            }
            Event::TrashIntent { original_path, allocated_bytes, .. }
                if open.contains(entry.id.as_str()) =>
            {
                let why = "Undust was interrupted while moving it".into();
                session.add(entry, original_path, *allocated_bytes, ItemStatus::Unknown(why));
            }
            Event::CommandIntent { command, .. } if open.contains(entry.id.as_str()) => {
                session.commands.push(PastCommand {
                    error: Some("it is still running, or Undust was interrupted".into()),
                    ..PastCommand::new(entry, command)
                });
            }
            _ => {
                let is_open = open.contains(entry.id.as_str());
                if let Some(command) = PastCommand::from_entry(entry) {
                    session.commands.push(command);
                } else if let Some(process) = PastProcess::from_entry(entry, is_open) {
                    session.processes.push(process);
                } else {
                    continue;
                }
            }
        }
        if !session.rule_ids.contains(&entry.rule_id) {
            session.rule_ids.push(entry.rule_id.clone());
        }
    }
    sessions.retain(|session| {
        !session.items.is_empty() || !session.commands.is_empty() || !session.processes.is_empty()
    });
    // Of two with the same time, the later one in the journal is newer.
    sessions.reverse();
    sessions.sort_by_key(|session| Reverse(session.at_unix_ms));
    sessions
}

/// One cleanup by its id. Looks only at the items of that one.
pub fn session(
    guard: &PathGuard,
    trash: &dyn Trash,
    history: &History,
    id: &str,
) -> Option<Session> {
    sessions(guard, trash, &history.of_run(id)).pop()
}

impl Session {
    fn add(
        &mut self,
        entry: &Entry,
        original_path: &str,
        allocated_bytes: u64,
        status: ItemStatus,
    ) {
        self.allocated_bytes = self.allocated_bytes.saturating_add(allocated_bytes);
        if status.is_restorable() {
            self.restorable_items += 1;
            self.restorable_bytes = self.restorable_bytes.saturating_add(allocated_bytes);
        }
        self.items.push(SessionItem {
            id: entry.id.clone(),
            rule_id: entry.rule_id.clone(),
            tier: entry.tier,
            original_path: original_path.into(),
            allocated_bytes,
            status,
        });
    }
}
