//! The undo journal, documented in `docs/UNDO-JOURNAL.md`.
//!
//! An append-only file of JSON lines. Every change is announced in it before it
//! happens, and each line is on the disk before Undust goes on.

use std::{
    collections::HashSet,
    fs::File,
    io::{self, Read, Write},
    ops::Deref,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    Tier,
    disk::{self, ItemId},
    free::FreeKind,
    renamed,
};

pub const JOURNAL_VERSION: u32 = 1;

/// Below the home folder. The path guard protects it.
pub(crate) const FOLDER: &str = "Library/Application Support/Undust";
const FILE: &str = "journal.jsonl";

/// One line of the journal (JSON Lines).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawEntry", into = "RawEntry")]
pub struct Entry {
    /// Unique per entry; undo entries refer to it.
    pub id: String,
    /// Shared by everything that belongs to one cleanup, including later undos.
    pub run_id: String,
    pub at_unix_ms: u64,
    pub rule_id: String,
    pub tier: Tier,
    pub event: Event,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    /// Written *before* the move, so a crash never leaves an unrecorded change.
    TrashIntent {
        original_path: String,
        allocated_bytes: u64,
        item: ItemId,
    },
    /// The move succeeded. `trashed_path` is where the Trash put the item.
    Trashed {
        intent_id: String,
        original_path: String,
        trashed_path: String,
        allocated_bytes: u64,
        item: ItemId,
    },
    TrashFailed {
        intent_id: String,
        error: String,
    },
    /// Written *before* an owner command starts.
    CommandIntent {
        command: Vec<String>,
        program: String,
        version: String,
    },
    /// An owner command ended, or could not be started. Never undoable.
    CommandRan {
        intent_id: String,
        command: Vec<String>,
        /// `None` if it did not end by itself.
        exit_code: Option<i32>,
        /// `None` if unknown.
        freed_bytes: Option<u64>,
        /// Why it did not succeed.
        error: Option<String>,
    },
    /// Written *before* Free Up Memory asks a process to end.
    ProcessIntent {
        kind: FreeKind,
        name: String,
        pid: i32,
    },
    /// Whether the process ended. Never undoable, but nothing was deleted.
    ProcessEnded {
        intent_id: String,
        kind: FreeKind,
        name: String,
        pid: i32,
        /// What it used before.
        footprint_bytes: u64,
        /// Why it still runs, or could not be opened again.
        error: Option<String>,
    },
    /// A `trashed` entry was put back.
    Restored {
        trashed_id: String,
    },
    /// An item that a `trashed` entry moved to Undust's quarantine went on to the Trash of
    /// macOS, after its days there or because the user asked. Written after the move.
    Released {
        trashed_id: String,
        trashed_path: String,
    },
}

impl Event {
    pub fn undoable(&self) -> bool {
        matches!(self, Event::Trashed { .. })
    }
}

/// What is on disk: `Entry` plus the two fields derived from it. Reading checks
/// them, so an edited or newer journal is refused instead of misread.
#[derive(Serialize, Deserialize)]
struct RawEntry {
    v: u32,
    id: String,
    run_id: String,
    at_unix_ms: u64,
    rule_id: String,
    tier: Tier,
    undoable: bool,
    event: Event,
}

impl From<Entry> for RawEntry {
    fn from(entry: Entry) -> Self {
        Self {
            v: JOURNAL_VERSION,
            undoable: entry.event.undoable(),
            id: entry.id,
            run_id: entry.run_id,
            at_unix_ms: entry.at_unix_ms,
            rule_id: entry.rule_id,
            tier: entry.tier,
            event: entry.event,
        }
    }
}

impl TryFrom<RawEntry> for Entry {
    type Error = String;

    fn try_from(raw: RawEntry) -> Result<Self, String> {
        if raw.v != JOURNAL_VERSION {
            return Err(format!("unsupported journal version {}", raw.v));
        }
        if raw.undoable != raw.event.undoable() {
            return Err(format!("entry {} has the wrong 'undoable' value", raw.id));
        }
        Ok(Self {
            id: raw.id,
            run_id: raw.run_id,
            at_unix_ms: raw.at_unix_ms,
            rule_id: raw.rule_id,
            tier: raw.tier,
            event: raw.event,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum JournalError {
    #[error("the undo journal {} cannot be used: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("the undo journal was written by a newer version of Undust (format {0})")]
    NewerVersion(u64),
    #[error("another Undust is cleaning or undoing right now")]
    Busy,
    #[error("{} belongs to another user. Run Undust as that user, without sudo", .0.display())]
    OtherUser(PathBuf),
}

/// What the journal says happened.
#[derive(Clone, Debug, Default)]
pub struct History {
    entries: Vec<Entry>,
    damaged: usize,
}

impl History {
    /// Reads the journal of a home folder. No journal means no history.
    pub fn read(home: &Path) -> Result<Self, JournalError> {
        let path = home.join(FOLDER).join(FILE);
        match std::fs::read(&path) {
            Ok(bytes) => Self::parse(&bytes, home),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(JournalError::Io { path, source }),
        }
    }

    /// Skips and counts damaged lines: one bad line must not take away the undo
    /// of everything else. A newer format is refused as a whole, because
    /// guessing at it could undo the wrong thing. Paths in the folder of Sweep, as Undust
    /// was called before 0.2.0, are read as paths in Undust's, see `renamed.rs`.
    fn parse(bytes: &[u8], home: &Path) -> Result<Self, JournalError> {
        #[derive(Deserialize)]
        struct Version {
            v: u64,
        }
        let mut history = Self::default();
        for line in bytes.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
            if let Ok(mut entry) = serde_json::from_slice::<Entry>(line) {
                if let Event::Trashed { trashed_path, .. } | Event::Released { trashed_path, .. } =
                    &mut entry.event
                    && let Some(moved) = renamed::in_new_folder(home, trashed_path)
                {
                    *trashed_path = moved;
                }
                history.entries.push(entry);
                continue;
            }
            match serde_json::from_slice::<Version>(line) {
                Ok(Version { v }) if v > JOURNAL_VERSION.into() => {
                    return Err(JournalError::NewerVersion(v));
                }
                _ => history.damaged += 1,
            }
        }
        Ok(history)
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Lines that could not be read, e.g. cut off by a power failure.
    pub fn damaged_lines(&self) -> usize {
        self.damaged
    }

    /// Moves, commands and processes without a recorded result: Undust was interrupted.
    pub fn open_intents(&self) -> Vec<&Entry> {
        let closed: HashSet<&str> = self
            .entries
            .iter()
            .filter_map(|e| match &e.event {
                Event::Trashed { intent_id, .. }
                | Event::TrashFailed { intent_id, .. }
                | Event::CommandRan { intent_id, .. }
                | Event::ProcessEnded { intent_id, .. } => Some(intent_id.as_str()),
                _ => None,
            })
            .collect();
        self.entries
            .iter()
            .filter(|e| {
                matches!(
                    e.event,
                    Event::TrashIntent { .. }
                        | Event::CommandIntent { .. }
                        | Event::ProcessIntent { .. }
                ) && !closed.contains(e.id.as_str())
            })
            .collect()
    }

    /// The ids of the `trashed` entries that Undust put back.
    pub(crate) fn restored(&self) -> HashSet<&str> {
        self.entries
            .iter()
            .filter_map(|e| match &e.event {
                Event::Restored { trashed_id } => Some(trashed_id.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Only what belongs to one cleanup.
    pub(crate) fn of_run(&self, run_id: &str) -> History {
        let entries = self.entries.iter().filter(|e| e.run_id == run_id).cloned().collect();
        History { entries, damaged: self.damaged }
    }

    /// Adds an entry in memory only, for looking ahead. Nothing is written.
    pub(crate) fn assume(&mut self, entry: Entry) {
        self.entries.push(entry);
    }

    /// Where the item of a `trashed` entry is now: where the last `released` entry put it,
    /// or else where the move put it. `None` for other entries.
    pub fn current_path<'a>(&'a self, entry: &'a Entry) -> Option<&'a str> {
        let Event::Trashed { trashed_path, .. } = &entry.event else { return None };
        let released = self.entries.iter().rev().find_map(|e| match &e.event {
            Event::Released { trashed_id, trashed_path } if *trashed_id == entry.id => {
                Some(trashed_path.as_str())
            }
            _ => None,
        });
        Some(released.unwrap_or(trashed_path))
    }

    /// Items that were moved to the Trash and not put back by Undust, oldest first.
    pub fn undoable(&self) -> Vec<&Entry> {
        let restored = self.restored();
        self.entries
            .iter()
            .filter(|e| e.event.undoable() && !restored.contains(e.id.as_str()))
            .collect()
    }
}

/// The journal opened for writing. Only one process can hold it at a time.
#[derive(Debug)]
pub struct Journal {
    history: History,
    file: File,
    path: PathBuf,
    /// Whether the file ends with a complete line.
    ends_clean: bool,
}

impl Deref for Journal {
    type Target = History;

    fn deref(&self) -> &History {
        &self.history
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        // Closing the file is not enough: a program started at this moment by
        // another thread may hold a copy of it for an instant.
        disk::unlock_journal(&self.file);
    }
}

impl Journal {
    /// Opens the journal of a home folder, creating it if needed. `home` must be
    /// free of symbolic links, like [`crate::PathGuard::home`].
    pub fn open(home: &Path) -> Result<Self, JournalError> {
        let folder = home.join(FOLDER);
        let path = folder.join(FILE);
        // With sudo, items would land in root's Trash and the journal would
        // belong to root, so the user could neither undo nor clean again.
        match std::fs::metadata(home) {
            Ok(meta) if meta.uid() == rustix::process::geteuid().as_raw() => {}
            Ok(_) => return Err(JournalError::OtherUser(home.into())),
            Err(source) => return Err(JournalError::Io { path: home.into(), source }),
        }
        let read = || -> io::Result<(File, Vec<u8>)> {
            let mut file = disk::open_journal(&folder, FILE)?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            Ok((file, bytes))
        };
        let (file, bytes) = match read() {
            Ok(opened) => opened,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Err(JournalError::Busy),
            Err(source) => return Err(JournalError::Io { path, source }),
        };
        let ends_clean = bytes.last().is_none_or(|&last| last == b'\n');
        Ok(Self { history: History::parse(&bytes, home)?, file, path, ends_clean })
    }

    /// Makes the id for a new cleanup.
    pub fn new_run(&self) -> String {
        self.unused_id("r")
    }

    /// Based on the time, so ids lost in damaged lines are not used again either.
    fn unused_id(&self, prefix: &str) -> String {
        let mut n = now_unix_ms();
        loop {
            let id = format!("{prefix}{}", base36(n));
            if !self.entries.iter().any(|e| e.id == id || e.run_id == id) {
                return id;
            }
            n += 1;
        }
    }

    /// Adds a line and waits until it is on the disk. Returns the entry's id.
    pub fn append(
        &mut self,
        run_id: &str,
        rule_id: &str,
        tier: Tier,
        event: Event,
    ) -> Result<String, JournalError> {
        let id = self.unused_id("");
        let entry = Entry {
            id: id.clone(),
            run_id: run_id.into(),
            at_unix_ms: now_unix_ms(),
            rule_id: rule_id.into(),
            tier,
            event,
        };
        self.write(&entry)
            .map_err(|source| JournalError::Io { path: self.path.clone(), source })?;
        self.history.entries.push(entry);
        Ok(id)
    }

    fn write(&mut self, entry: &Entry) -> io::Result<()> {
        // After a line that was cut off, start a new one. Nothing is ever
        // removed from the file, not even damaged lines.
        let mut line = if self.ends_clean { Vec::new() } else { vec![b'\n'] };
        serde_json::to_writer(&mut line, entry)?;
        line.push(b'\n');
        self.ends_clean = false;
        self.file.write_all(&line)?;
        self.file.sync_all()?;
        self.ends_clean = true;
        Ok(())
    }
}

pub(crate) fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX / 2))
}

/// Short enough to type: today's ids have 8 characters.
fn base36(mut n: u64) -> String {
    let mut digits = Vec::new();
    loop {
        digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            digits.reverse();
            return digits.into_iter().map(char::from).collect();
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    fn entry(event: Event) -> Entry {
        Entry {
            id: "e2".into(),
            run_id: "r1".into(),
            at_unix_ms: 1_800_000_000_000,
            rule_id: "xcode.derived_data".into(),
            tier: Tier::Safest,
            event,
        }
    }

    #[test]
    fn a_trash_move_round_trips_in_the_documented_format() {
        let entry = entry(Event::Trashed {
            intent_id: "e1".into(),
            original_path: "/Users/alex/a".into(),
            trashed_path: "/Users/alex/.Trash/a".into(),
            allocated_bytes: 4096,
            item: ItemId { inode: 4711, created_unix_ms: Some(1_700_000_000_000) },
        });
        let line = serde_json::to_string(&entry).unwrap();
        // The same line is the example in docs/UNDO-JOURNAL.md.
        assert_eq!(
            line,
            r#"{"v":1,"id":"e2","run_id":"r1","at_unix_ms":1800000000000,"rule_id":"xcode.derived_data","tier":1,"undoable":true,"event":{"type":"trashed","intent_id":"e1","original_path":"/Users/alex/a","trashed_path":"/Users/alex/.Trash/a","allocated_bytes":4096,"item":{"inode":4711,"created_unix_ms":1700000000000}}}"#
        );
        assert!(include_str!("../../../docs/UNDO-JOURNAL.md").contains(&line));
        assert_eq!(serde_json::from_str::<Entry>(&line).unwrap(), entry);
    }

    #[test]
    fn a_command_is_never_undoable() {
        let command = entry(Event::CommandRan {
            intent_id: "e1".into(),
            command: vec!["go".into(), "clean".into(), "-cache".into()],
            exit_code: Some(0),
            freed_bytes: Some(4096),
            error: None,
        });
        let line = serde_json::to_string(&command).unwrap();
        assert!(line.contains(r#""undoable":false"#));
        assert!(include_str!("../../../docs/UNDO-JOURNAL.md").contains(&line), "{line}");
        let forged = line.replace(r#""undoable":false"#, r#""undoable":true"#);
        assert!(serde_json::from_str::<Entry>(&forged).is_err());
    }

    #[test]
    fn an_ended_process_is_never_undoable() {
        let ended = Entry {
            rule_id: crate::free::RULE_ID.into(),
            tier: Tier::CheckFirst,
            ..entry(Event::ProcessEnded {
                intent_id: "e1".into(),
                kind: FreeKind::StopServer,
                name: "vite (node)".into(),
                pid: 5531,
                footprint_bytes: 157_286_400,
                error: None,
            })
        };
        let line = serde_json::to_string(&ended).unwrap();
        assert!(line.contains(r#""undoable":false"#));
        assert!(include_str!("../../../docs/UNDO-JOURNAL.md").contains(&line), "{line}");
        assert_eq!(serde_json::from_str::<Entry>(&line).unwrap(), ended);
    }

    #[test]
    fn other_versions_are_refused() {
        let line = serde_json::to_string(&entry(Event::Restored { trashed_id: "e1".into() }));
        assert!(
            serde_json::from_str::<Entry>(&line.unwrap().replace("\"v\":1", "\"v\":2")).is_err()
        );
    }
    fn failed(n: &str) -> Event {
        Event::TrashFailed { intent_id: n.into(), error: String::new() }
    }

    fn append(journal: &mut Journal, event: Event) -> String {
        journal.append("run", "t.a", Tier::Safest, event).unwrap()
    }

    #[test]
    fn entries_survive_reopening_and_ids_are_unique() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        assert!(History::read(&home).unwrap().entries().is_empty());

        let mut journal = Journal::open(&home).unwrap();
        let run = journal.new_run();
        let mut ids: HashSet<String> = HashSet::from([run.clone()]);
        for n in 0..20 {
            let id = journal.append(&run, "t.a", Tier::Safest, failed(&n.to_string())).unwrap();
            assert!(ids.insert(id));
        }
        assert!(matches!(Journal::open(&home), Err(JournalError::Busy)));
        let written = journal.entries().to_vec();
        drop(journal);
        assert_eq!(Journal::open(&home).unwrap().entries(), written);
        assert_eq!(History::read(&home).unwrap().entries(), written);
    }

    #[test]
    fn damage_costs_only_the_damaged_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let path = home.join(FOLDER).join(FILE);
        let mut journal = Journal::open(&home).unwrap();
        append(&mut journal, failed("first"));
        append(&mut journal, failed("second"));
        drop(journal);

        // Garbage in the middle, and a last line cut off by a power failure.
        let good = std::fs::read_to_string(&path).unwrap();
        let (first, second) = good.split_once('\n').unwrap();
        let mut bytes = format!("{first}\n{{\"v\":1,\"id\n").into_bytes();
        bytes.extend([0, 0xff, b'\n']);
        bytes.extend(format!("{second}{}", &first[..40]).bytes());
        std::fs::write(&path, &bytes).unwrap();

        let mut journal = Journal::open(&home).unwrap();
        assert_eq!((journal.entries().len(), journal.damaged_lines()), (2, 3));
        append(&mut journal, failed("third"));
        drop(journal);
        let history = History::read(&home).unwrap();
        assert_eq!((history.entries().len(), history.damaged_lines()), (3, 3));
        let now = std::fs::read(&path).unwrap();
        assert!(now.starts_with(&bytes), "existing bytes are never changed");
    }

    #[test]
    fn a_newer_journal_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        drop(Journal::open(&home).unwrap());
        std::fs::write(home.join(FOLDER).join(FILE), "{\"v\":2,\"new\":true}\n").unwrap();
        assert!(matches!(Journal::open(&home), Err(JournalError::NewerVersion(2))));
        assert!(matches!(History::read(&home), Err(JournalError::NewerVersion(2))));
    }

    #[test]
    fn another_users_home_is_refused() {
        if !rustix::process::geteuid().is_root() {
            let error = Journal::open(Path::new("/usr")).unwrap_err();
            assert!(matches!(error, JournalError::OtherUser(_)), "{error}");
        }
    }

    #[test]
    fn a_linked_journal_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join(FOLDER)).unwrap();
        std::fs::write(home.join("victim"), "keep").unwrap();
        std::os::unix::fs::symlink(home.join("victim"), home.join(FOLDER).join(FILE)).unwrap();
        assert!(matches!(Journal::open(&home), Err(JournalError::Io { .. })));
        assert_eq!(std::fs::read_to_string(home.join("victim")).unwrap(), "keep");
    }
}
