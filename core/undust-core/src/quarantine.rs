//! Undust's own quarantine, so that undo survives an emptied Trash.
//!
//! Everything Undust cleans first goes to a folder that Undust owns, below its journal, where
//! the path guard keeps every rule away and where no other cleaner looks: other cleaners
//! empty the Trash of macOS (Mole's `mo clean` does by default), and so does the user. After
//! [`KEEP_DAYS`], or once the quarantine holds more than [`KEEP_BYTES`], the oldest items go
//! on to the Trash of macOS. Nothing is ever deleted here: an item leaves the quarantine only
//! to its old place (undo) or to the Trash, and from there only the user deletes it.
//!
//! An item on another disk than the home folder cannot get here in one move, so it goes
//! straight to the Trash, as before.

use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

use crate::{
    GuardedPath,
    disk::{self, ItemId},
    journal::{self, Event, History, Journal, JournalError},
    trash::Trash,
};

/// How long an item stays, in days.
pub const KEEP_DAYS: u64 = 7;
/// How much the quarantine keeps at most. Beyond that the oldest items go on early.
pub const KEEP_BYTES: u64 = 20_000_000_000;

/// Below the home folder, inside the folder of the journal.
pub(crate) const FOLDER: &str = "Library/Application Support/Undust/Quarantine";

/// A [`Trash`] that keeps items in Undust's own folder, and uses `trash` for what cannot go
/// there and for what leaves it.
pub struct Quarantine {
    folder: PathBuf,
    trash: Box<dyn Trash>,
}

impl Quarantine {
    /// `home` must be free of symbolic links, like [`crate::PathGuard::home`].
    pub fn new(home: &Path, trash: Box<dyn Trash>) -> Self {
        Self { folder: home.join(FOLDER), trash }
    }

    fn is_inside(&self, path: &Path) -> bool {
        path.parent() == Some(self.folder.as_path()) && path.file_name().is_some()
    }
}

impl Trash for Quarantine {
    fn folder(&self) -> PathBuf {
        self.folder.clone()
    }

    fn put(&self, item: &GuardedPath) -> io::Result<PathBuf> {
        let path = item.as_path();
        let name = path.file_name().and_then(|n| n.to_str()).ok_or(io::ErrorKind::InvalidInput)?;
        let folder = disk::open_real_dir(&self.folder, true)?;
        let end = (0..=name.len().min(240)).rev().find(|&i| name.is_char_boundary(i));
        let base = &name[..end.unwrap_or(0)];
        for n in 1..=100_000 {
            let new_name = if n == 1 { base.to_string() } else { format!("{base}.{n}") };
            match disk::move_into(path, &folder, &new_name) {
                Ok(()) => return Ok(self.folder.join(new_name)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                // On another disk. The Trash of macOS has a folder on every disk.
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => return self.trash.put(item),
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    fn holds(&self, path: &Path) -> bool {
        self.is_inside(path) || self.trash.holds(path)
    }

    fn find(&self, id: &ItemId) -> io::Result<Option<PathBuf>> {
        let here = match std::fs::read_dir(&self.folder) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .find(|path| ItemId::at(path).is_ok_and(|found| found.surely_matches(id))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        match here {
            Some(path) => Ok(Some(path)),
            None => self.trash.find(id),
        }
    }

    fn forget(&self, trashed: &Path) {
        if !self.is_inside(trashed) {
            self.trash.forget(trashed);
        }
    }

    fn tidy(&self, journal: &mut Journal) -> Result<(), JournalError> {
        settle(self, journal)?;
        release(self, journal, SystemTime::now(), false).map(drop)
    }
}

/// An item that left the quarantine for the Trash just before Undust stopped has no
/// `released` entry yet. It is looked for in the Trash and then written down.
fn settle(quarantine: &Quarantine, journal: &mut Journal) -> Result<(), JournalError> {
    let mut found = Vec::new();
    for entry in journal.undoable() {
        let Event::Trashed { item, .. } = &entry.event else { continue };
        let Some(path) = journal.current_path(entry).map(Path::new) else { continue };
        let missing = ItemId::at(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
        if quarantine.is_inside(path)
            && missing
            && let Ok(Some(now)) = quarantine.trash.find(item)
        {
            found.push((entry.clone(), now.display().to_string()));
        }
    }
    for (entry, trashed_path) in found {
        let event = Event::Released { trashed_id: entry.id.clone(), trashed_path };
        journal.append(&entry.run_id, &entry.rule_id, entry.tier, event)?;
    }
    Ok(())
}

/// What is in the quarantine now, according to the journal.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub folder: String,
    pub items: Vec<Held>,
    pub total_bytes: u64,
    pub keep_days: u64,
    pub keep_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Held {
    /// The id of the move in the journal; `undust undo <id>` puts it back.
    pub id: String,
    pub run_id: String,
    pub rule_id: String,
    pub original_path: String,
    pub path: String,
    pub allocated_bytes: u64,
    pub moved_unix_ms: u64,
    /// When it goes on to the Trash at the latest.
    pub release_unix_ms: u64,
}

/// What [`release`] did.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Released {
    /// Ids of the moves, with where the items are now.
    pub moved: Vec<(String, String)>,
    pub moved_bytes: u64,
    /// Items that had to stay, with the reason.
    pub stayed: Vec<(String, String)>,
}

/// Reads only.
pub fn status(quarantine: &Quarantine, history: &History) -> Status {
    let mut items: Vec<Held> = Vec::new();
    for entry in history.undoable() {
        let Event::Trashed { original_path, allocated_bytes, item, .. } = &entry.event else {
            continue;
        };
        let Some(path) = history.current_path(entry) else { continue };
        let path = Path::new(path);
        if !quarantine.is_inside(path) || !ItemId::at(path).is_ok_and(|now| now.matches(item)) {
            continue;
        }
        items.push(Held {
            id: entry.id.clone(),
            run_id: entry.run_id.clone(),
            rule_id: entry.rule_id.clone(),
            original_path: original_path.clone(),
            path: path.display().to_string(),
            allocated_bytes: *allocated_bytes,
            moved_unix_ms: entry.at_unix_ms,
            release_unix_ms: entry.at_unix_ms + KEEP_DAYS * 86_400_000,
        });
    }
    items.sort_by_key(|held| held.moved_unix_ms);
    Status {
        folder: quarantine.folder.display().to_string(),
        total_bytes: items.iter().map(|held| held.allocated_bytes).sum(),
        items,
        keep_days: KEEP_DAYS,
        keep_bytes: KEEP_BYTES,
    }
}

/// Which items are due: older than [`KEEP_DAYS`], then the oldest until the rest fits into
/// [`KEEP_BYTES`]. Everything if `everything`.
pub fn due(status: &Status, now: SystemTime, everything: bool) -> Vec<&Held> {
    let now_ms = now.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_millis() as u64;
    let mut left = status.total_bytes;
    status
        .items
        .iter()
        .filter(|held| {
            let go = everything || held.release_unix_ms <= now_ms || left > KEEP_BYTES;
            if go {
                left = left.saturating_sub(held.allocated_bytes);
            }
            go
        })
        .collect()
}

/// Moves what is due on to the Trash and writes each move into the journal. An item that
/// changed since it came here stays, and so does one that cannot be moved.
pub fn release(
    quarantine: &Quarantine,
    journal: &mut Journal,
    now: SystemTime,
    everything: bool,
) -> Result<Released, JournalError> {
    let status = status(quarantine, journal);
    let due: Vec<Held> = due(&status, now, everything).into_iter().cloned().collect();
    let mut released = Released::default();
    for held in due {
        let Some(entry) = journal.entries().iter().find(|e| e.id == held.id).cloned() else {
            continue;
        };
        let Event::Trashed { item, .. } = &entry.event else { continue };
        let path = PathBuf::from(&held.path);
        let moved = match GuardedPath::in_quarantine(&path, &quarantine.folder) {
            Some(_) if !ItemId::at(&path).is_ok_and(|now| now.matches(item)) => {
                Err("it changed in the quarantine".to_string())
            }
            Some(guarded) => quarantine.trash.put(&guarded).map_err(|e| e.to_string()),
            None => Err("it is not in the quarantine".to_string()),
        };
        match moved {
            Ok(to) => {
                let trashed_path = to.display().to_string();
                let event = Event::Released { trashed_id: held.id.clone(), trashed_path };
                journal.append(&entry.run_id, &entry.rule_id, entry.tier, event)?;
                released.moved_bytes += held.allocated_bytes;
                released.moved.push((held.id, to.display().to_string()));
            }
            Err(why) => released.stayed.push((held.id, why)),
        }
    }
    Ok(released)
}

// The quarantine must stay inside the folder that the path guard protects.
const _: () = assert!(const_starts_with(FOLDER.as_bytes(), journal::FOLDER.as_bytes()));

const fn const_starts_with(text: &[u8], start: &[u8]) -> bool {
    if text.len() <= start.len() {
        return false;
    }
    let mut i = 0;
    while i < start.len() {
        if text[i] != start[i] {
            return false;
        }
        i += 1;
    }
    text[start.len()] == b'/'
}
