//! The History & Undo screen's view of [`undust_core::history`] and
//! [`undust_core::undo()`].

use std::path::Path;

use undust_core::{
    Catalog, History, ItemStatus, Journal, JournalError, PathGuard, Session, UndoError,
    UndoOutcome, UndoTarget, free, lens, malware, picked, session, sessions, system_trash, undo,
    uninstall,
};

use crate::memory::FreeUpKind;

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum HistoryError {
    /// Another cleanup or undo runs right now. Trying again later helps.
    #[error("{0}")]
    Busy(String),
    #[error("{0}")]
    UnknownId(String),
    #[error("{0}")]
    AlreadyRestored(String),
    /// Owner commands and empty selections.
    #[error("{0}")]
    NotUndoable(String),
    /// The home folder or the journal cannot be used.
    #[error("{0}")]
    Unavailable(String),
}

impl From<JournalError> for HistoryError {
    fn from(error: JournalError) -> Self {
        let text = error.to_string();
        match error {
            JournalError::Busy => Self::Busy(text),
            _ => Self::Unavailable(text),
        }
    }
}

impl From<UndoError> for HistoryError {
    fn from(error: UndoError) -> Self {
        let text = error.to_string();
        match error {
            UndoError::Journal(error) => error.into(),
            UndoError::UnknownId(_) | UndoError::NotInSession { .. } => Self::UnknownId(text),
            UndoError::AlreadyUndone(_) => Self::AlreadyRestored(text),
            UndoError::NothingToUndo | UndoError::NotUndoable(_) => Self::NotUndoable(text),
        }
    }
}

/// Mirrors [`ItemStatus`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum HistoryItemStatus {
    InTrash,
    /// Cannot be put back as things are, see `detail`.
    Blocked,
    Restored,
    /// The Trash was emptied, or the item was moved out of it.
    Gone,
    /// See `detail`.
    Unknown,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct HistoryItem {
    pub id: String,
    pub app: String,
    pub original_path: String,
    pub allocated_bytes: u64,
    pub status: HistoryItemStatus,
    /// Why, for `Blocked` and `Unknown`.
    pub detail: Option<String>,
    /// Whether trying to put it back makes sense.
    pub restorable: bool,
}

/// An owner command that ran. It deleted immediately; nothing can undo it.
#[derive(Clone, Debug, uniffi::Record)]
pub struct HistoryCommand {
    pub id: String,
    pub app: String,
    pub command: String,
    /// `None` when unknown. Never show that as zero.
    pub freed_bytes: Option<u64>,
    /// Why it did not succeed.
    pub error: Option<String>,
}

/// A process that Free Up Memory asked to end. Nothing can undo that either, but
/// nothing was deleted.
#[derive(Clone, Debug, uniffi::Record)]
pub struct HistoryProcess {
    pub id: String,
    pub kind: FreeUpKind,
    pub name: String,
    /// What it used before. `None` when unknown.
    pub footprint_bytes: Option<u64>,
    /// Why it still runs, or could not be opened again.
    pub error: Option<String>,
}

/// One cleanup.
#[derive(Clone, Debug, uniffi::Record)]
pub struct HistorySession {
    pub id: String,
    pub at_unix_ms: u64,
    /// What was cleaned, e.g. "Xcode". The id of a rule that no longer exists.
    pub apps: Vec<String>,
    pub items: u64,
    /// Of all items, wherever they are now.
    pub allocated_bytes: u64,
    pub restorable_items: u64,
    pub restorable_bytes: u64,
    pub restored_items: u64,
    pub commands: u64,
    /// That Free Up Memory asked to end.
    pub processes: u64,
    /// By commands, right away. `None` when unknown or without commands.
    pub freed_bytes: Option<u64>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct HistoryOverview {
    /// Newest first.
    pub sessions: Vec<HistorySession>,
    /// Lines of the journal that could not be read. Show this if it is not zero.
    pub damaged_lines: u64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct HistoryDetail {
    pub session: HistorySession,
    pub items: Vec<HistoryItem>,
    pub commands: Vec<HistoryCommand>,
    pub processes: Vec<HistoryProcess>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct RestoredItem {
    pub id: String,
    pub original_path: String,
    pub allocated_bytes: u64,
    /// Whether it is in its old place now.
    pub is_back: bool,
    /// What happened, e.g. "something else is in its old place".
    pub message: String,
}

/// Lists all cleanups. Reads only.
#[uniffi::export]
pub fn history_sessions(home: String) -> Result<HistoryOverview, HistoryError> {
    let guard = guard(&home)?;
    let history = History::read(guard.home())?;
    let sessions = sessions(&guard, &*system_trash(guard.home()), &history);
    let apps = Apps::load();
    Ok(HistoryOverview {
        sessions: sessions.iter().map(|session| apps.summary(session)).collect(),
        damaged_lines: history.damaged_lines() as u64,
    })
}

/// Everything one cleanup did, and what can still be put back. Reads only.
#[uniffi::export]
pub fn history_session(home: String, id: String) -> Result<HistoryDetail, HistoryError> {
    let session = read_session(&home, &id)?;
    let apps = Apps::load();
    Ok(HistoryDetail {
        session: apps.summary(&session),
        items: session
            .items
            .iter()
            .map(|item| {
                let (status, detail) = match &item.status {
                    ItemStatus::InTrash => (HistoryItemStatus::InTrash, None),
                    ItemStatus::Blocked(why) => (HistoryItemStatus::Blocked, Some(why.clone())),
                    ItemStatus::Restored => (HistoryItemStatus::Restored, None),
                    ItemStatus::Gone => (HistoryItemStatus::Gone, None),
                    ItemStatus::Unknown(why) => (HistoryItemStatus::Unknown, Some(why.clone())),
                };
                HistoryItem {
                    id: item.id.clone(),
                    app: apps.name(&item.rule_id),
                    original_path: item.original_path.clone(),
                    allocated_bytes: item.allocated_bytes,
                    status,
                    detail,
                    restorable: item.status.is_restorable(),
                }
            })
            .collect(),
        commands: session
            .commands
            .iter()
            .map(|command| HistoryCommand {
                id: command.id.clone(),
                app: apps.name(&command.rule_id),
                command: command.command.join(" "),
                freed_bytes: command.freed_bytes,
                error: command.error.clone(),
            })
            .collect(),
        processes: session
            .processes
            .iter()
            .map(|process| HistoryProcess {
                id: process.id.clone(),
                kind: process.kind.into(),
                name: process.name.clone(),
                footprint_bytes: process.footprint_bytes,
                error: process.error.clone(),
            })
            .collect(),
    })
}

/// Puts back everything of one cleanup that is still in the Trash. Never
/// replaces anything; the result says what stayed in the Trash and why.
#[uniffi::export]
pub fn restore_session(home: String, id: String) -> Result<Vec<RestoredItem>, HistoryError> {
    // The id of a single item would work as well, but is not what was asked for.
    read_session(&home, &id)?;
    restore(&home, &UndoTarget::Id(id))
}

/// Like [`restore_session`], but only these items. If one of them does not belong
/// to the cleanup or was put back already, nothing is moved.
#[uniffi::export]
pub fn restore_items(
    home: String,
    session_id: String,
    item_ids: Vec<String>,
) -> Result<Vec<RestoredItem>, HistoryError> {
    restore(&home, &UndoTarget::Items { session: Some(session_id), ids: item_ids })
}

fn restore(home: &str, target: &UndoTarget) -> Result<Vec<RestoredItem>, HistoryError> {
    let guard = guard(home)?;
    let mut journal = Journal::open(guard.home())?;
    let done = undo(&guard, &*system_trash(guard.home()), &mut journal, target)?;
    Ok(done
        .into_iter()
        .map(|item| RestoredItem {
            id: item.id,
            original_path: item.original_path,
            allocated_bytes: item.allocated_bytes,
            is_back: item.outcome.is_back(),
            message: match item.outcome {
                UndoOutcome::Failed(why) => format!("it could not be moved: {why}"),
                outcome => outcome.to_string(),
            },
        })
        .collect())
}

fn guard(home: &str) -> Result<PathGuard, HistoryError> {
    crate::guard(Path::new(home)).map_err(|e| HistoryError::Unavailable(e.to_string()))
}

fn read_session(home: &str, id: &str) -> Result<Session, HistoryError> {
    let guard = guard(home)?;
    let history = History::read(guard.home())?;
    session(&guard, &*system_trash(guard.home()), &history, id)
        .ok_or_else(|| UndoError::UnknownId(id.into()).into())
}

/// The names of the apps that rules clean.
struct Apps(Option<Catalog>);

impl Apps {
    /// Without the catalog, the history shows the ids of the rules.
    fn load() -> Self {
        Self(Catalog::embedded().ok())
    }

    fn name(&self, rule_id: &str) -> String {
        if rule_id == lens::RULE_ID {
            return "Space Lens".into();
        }
        if rule_id == free::RULE_ID {
            return "Free Up Memory".into();
        }
        if rule_id == malware::RULE_ID {
            return "Malware scan".into();
        }
        if rule_id == picked::DUPLICATES {
            return "Duplicates".into();
        }
        if rule_id == picked::LARGE_FILES {
            return "Large & Old Files".into();
        }
        if let Some(id) = rule_id.strip_prefix(uninstall::RULE_PREFIX) {
            return format!("Uninstall of {id}");
        }
        let rule = self.0.as_ref().and_then(|catalog| catalog.get(rule_id));
        rule.map_or_else(|| rule_id.into(), |rule| rule.app.name.clone())
    }

    fn summary(&self, session: &Session) -> HistorySession {
        let mut apps: Vec<String> = Vec::new();
        for name in session.rule_ids.iter().map(|id| self.name(id)) {
            if !apps.contains(&name) {
                apps.push(name);
            }
        }
        let restored = session.items.iter().filter(|item| item.status == ItemStatus::Restored);
        HistorySession {
            id: session.id.clone(),
            at_unix_ms: session.at_unix_ms,
            apps,
            items: session.items.len() as u64,
            allocated_bytes: session.allocated_bytes,
            restorable_items: session.restorable_items as u64,
            restorable_bytes: session.restorable_bytes,
            restored_items: restored.count() as u64,
            commands: session.commands.len() as u64,
            processes: session.processes.len() as u64,
            freed_bytes: session.freed_bytes(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::fs;

    use undust_core::{ItemId, Tier, journal::Event};

    use super::*;

    struct Home {
        tmp: tempfile::TempDir,
        guard: PathGuard,
    }

    impl Home {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let guard = PathGuard::for_home(tmp.path()).unwrap();
            fs::create_dir_all(system_trash(guard.home()).folder()).unwrap();
            fs::create_dir(guard.home().join("cache")).unwrap();
            Self { tmp, guard }
        }

        fn path(&self) -> String {
            self.tmp.path().display().to_string()
        }

        /// Puts a file into the Trash and records it. Returns the item's id.
        fn trash(&self, run: &str, name: &str) -> String {
            let trashed = system_trash(self.guard.home()).folder().join(name);
            fs::write(&trashed, name).unwrap();
            let event = Event::Trashed {
                intent_id: format!("intent-{name}"),
                original_path: self.original(name).display().to_string(),
                trashed_path: trashed.display().to_string(),
                allocated_bytes: 4096,
                item: ItemId::at(&trashed).unwrap(),
            };
            self.record(run, "xcode.derived_data", event)
        }

        fn original(&self, name: &str) -> std::path::PathBuf {
            self.guard.home().join("cache").join(name)
        }

        fn record(&self, run: &str, rule: &str, event: Event) -> String {
            let mut journal = Journal::open(self.guard.home()).unwrap();
            journal.append(run, rule, Tier::CheckFirst, event).unwrap()
        }
    }

    #[test]
    fn a_session_is_listed_and_put_back() {
        let home = Home::new();
        assert!(history_sessions(home.path()).unwrap().sessions.is_empty());
        let ids = ["a", "b", "c"].map(|name| home.trash("r1", name));
        fs::write(home.original("c"), "newer").unwrap();

        let overview = history_sessions(home.path()).unwrap();
        assert_eq!((overview.sessions.len(), overview.damaged_lines), (1, 0));
        let session = &overview.sessions[0];
        assert_eq!((session.apps.as_slice(), session.items), (&["Xcode".to_string()][..], 3));
        assert_eq!((session.allocated_bytes, session.restorable_bytes), (12_288, 8192));

        let back = restore_items(home.path(), "r1".into(), vec![ids[0].clone()]).unwrap();
        assert_eq!((back.len(), back[0].is_back), (1, true));
        assert_eq!(fs::read_to_string(home.original("a")).unwrap(), "a");
        let items = history_session(home.path(), "r1".into()).unwrap().items;
        let statuses: Vec<_> = items.iter().map(|item| item.status).collect();
        use HistoryItemStatus::*;
        assert_eq!(statuses, [Restored, InTrash, Blocked]);
        assert!(items[2].detail.as_ref().unwrap().contains("old place") && !items[2].restorable);

        let back = restore_session(home.path(), "r1".into()).unwrap();
        assert_eq!(back.len(), 2);
        assert!(!back[0].is_back && back[0].message.contains("old place"), "{back:?}");
        assert!(back[1].is_back);
        assert_eq!(fs::read_to_string(home.original("c")).unwrap(), "newer");
    }

    #[test]
    fn errors_say_what_is_wrong() {
        let home = Home::new();
        let id = home.trash("r1", "a");
        let ran = Event::CommandRan {
            intent_id: "i".into(),
            command: vec!["go".into(), "clean".into()],
            exit_code: Some(0),
            freed_bytes: Some(5),
            error: None,
        };
        let command = home.record("r2", "no.such_rule", ran);
        let detail = history_session(home.path(), "r2".into()).unwrap();
        assert_eq!((detail.commands[0].command.as_str(), detail.items.len()), ("go clean", 0));
        assert_eq!(detail.session.freed_bytes, Some(5));
        assert_eq!(detail.session.apps, ["no.such_rule"]);

        let ended = Event::ProcessEnded {
            intent_id: "i".into(),
            kind: free::FreeKind::QuitHelper,
            name: "Chat Helper (Chat)".into(),
            pid: 7,
            footprint_bytes: 5,
            error: None,
        };
        let process = home.record("r3", free::RULE_ID, ended);
        let detail = history_session(home.path(), "r3".into()).unwrap();
        assert_eq!(detail.session.apps, ["Free Up Memory"]);
        assert_eq!((detail.session.processes, detail.session.items), (1, 0));
        assert_eq!(detail.processes[0].kind, FreeUpKind::QuitHelper);
        assert_eq!(detail.processes[0].footprint_bytes, Some(5));

        let items = |session: &str, ids: &[&String]| {
            let ids = ids.iter().map(|id| id.to_string()).collect();
            restore_items(home.path(), session.into(), ids).unwrap_err()
        };
        assert!(matches!(items("r1", &[]), HistoryError::NotUndoable(_)));
        assert!(matches!(items("r1", &[&id, &command]), HistoryError::UnknownId(_)));
        assert!(matches!(items("r2", &[&command]), HistoryError::NotUndoable(_)));
        let session = |id: &str| restore_session(home.path(), id.into()).unwrap_err();
        assert!(matches!(session("r2"), HistoryError::NotUndoable(_)));
        assert!(matches!(session("r3"), HistoryError::NotUndoable(_)));
        assert!(matches!(items("r3", &[&process]), HistoryError::NotUndoable(_)));
        assert!(matches!(session("nope"), HistoryError::UnknownId(_)));
        assert!(matches!(session(&id), HistoryError::UnknownId(_)));
        assert!(!home.original("a").exists());

        let other = Journal::open(home.guard.home()).unwrap();
        assert!(matches!(session("r1"), HistoryError::Busy(_)));
        drop(other);
        restore_session(home.path(), "r1".into()).unwrap();
        assert!(matches!(session("r1"), HistoryError::AlreadyRestored(_)));
        assert!(matches!(
            history_sessions("/nonexistent".into()).unwrap_err(),
            HistoryError::Unavailable(_)
        ));
    }
}
