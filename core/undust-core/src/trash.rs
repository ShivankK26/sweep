//! Where cleaned items go. Nothing here deletes them.

use std::{
    io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    GuardedPath,
    disk::{self, ItemId},
    journal::{Journal, JournalError},
    quarantine::Quarantine,
};

/// A place that keeps items until the user empties it.
pub trait Trash {
    /// The folder items end up in, for previews.
    fn folder(&self) -> PathBuf;

    /// Moves an item here and returns its new path. Existing items are never
    /// replaced; the new one gets another name instead.
    fn put(&self, item: &GuardedPath) -> io::Result<PathBuf>;

    /// Whether [`Trash::put`] could have returned this path.
    fn holds(&self, path: &Path) -> bool;

    /// Looks for an item whose new path was lost in a crash.
    fn find(&self, id: &ItemId) -> io::Result<Option<PathBuf>> {
        for entry in std::fs::read_dir(self.folder())? {
            let path = entry?.path();
            if ItemId::at(&path).is_ok_and(|found| found.surely_matches(id)) {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    /// Called after an item was put back, to drop notes about it.
    fn forget(&self, _trashed: &Path) {}

    /// Called before every cleanup and undo, after interrupted moves are settled: a place
    /// that keeps items only for a while hands them on here, see [`Quarantine`].
    fn tidy(&self, _journal: &mut Journal) -> Result<(), JournalError> {
        Ok(())
    }
}

/// Where Undust moves things: its [`Quarantine`], which hands items on to the Trash of this
/// system, the real one on macOS and elsewhere a [`FolderTrash`] in `home`.
pub fn system_trash(home: &Path) -> Box<dyn Trash> {
    Box::new(Quarantine::new(home, platform_trash(home)))
}

/// Only the Trash of this system, without the quarantine.
pub fn platform_trash(home: &Path) -> Box<dyn Trash> {
    #[cfg(target_os = "macos")]
    return Box::new(macos::MacTrash::new(home));
    #[cfg(not(target_os = "macos"))]
    Box::new(FolderTrash::new(home))
}

/// A Trash in the layout of the freedesktop.org specification:
/// `~/.local/share/Trash/{files,info}`. Linux file managers can show and restore
/// it. `$XDG_DATA_HOME` is ignored so that everything stays below `home`.
#[derive(Clone, Debug)]
pub struct FolderTrash {
    root: PathBuf,
}

impl FolderTrash {
    /// `home` must be free of symbolic links, like [`crate::PathGuard::home`].
    pub fn new(home: &Path) -> Self {
        Self { root: home.join(".local/share/Trash") }
    }
}

impl Trash for FolderTrash {
    fn folder(&self) -> PathBuf {
        self.root.join("files")
    }

    fn put(&self, item: &GuardedPath) -> io::Result<PathBuf> {
        let path = item.as_path();
        let name = path.file_name().and_then(|n| n.to_str()).ok_or(io::ErrorKind::InvalidInput)?;
        let files = disk::open_real_dir(&self.folder(), true)?;
        let info = disk::open_real_dir(&self.root.join("info"), true)?;
        let note = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            percent_encode(path),
            utc_date_time(SystemTime::now())
        );
        // Leaves room for the number and ".trashinfo" within 255 bytes.
        let end = (0..=name.len().min(230)).rev().find(|&i| name.is_char_boundary(i));
        let base = &name[..end.unwrap_or(0)];
        for n in 1..=100_000 {
            let new_name = if n == 1 { base.to_string() } else { format!("{base}.{n}") };
            let note_name = format!("{new_name}.trashinfo");
            // The specification reserves a name by creating its note first.
            match disk::create_file(&info, &note_name, note.as_bytes()) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                other => other?,
            }
            match disk::move_into(path, &files, &new_name) {
                Ok(()) => return Ok(self.folder().join(new_name)),
                Err(e) => {
                    let _ = disk::remove_note(&info, &note_name);
                    if e.kind() != io::ErrorKind::AlreadyExists {
                        return Err(e);
                    }
                }
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    fn holds(&self, path: &Path) -> bool {
        path.parent() == Some(&self.folder()) && path.file_name().is_some()
    }

    fn forget(&self, trashed: &Path) {
        // A leftover note is harmless, so failing to remove it is fine.
        if let Some(name) = trashed.file_name().and_then(|n| n.to_str())
            && self.holds(trashed)
            && let Ok(info) = disk::open_real_dir(&self.root.join("info"), false)
        {
            let _ = disk::remove_note(info, &format!("{name}.trashinfo"));
        }
    }
}

fn percent_encode(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::new();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `YYYY-MM-DDThh:mm:ss` in UTC. The specification asks for local time, but only
/// file managers read this; Undust uses its journal.
pub(crate) fn utc_date_time(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (hours, minutes, seconds) = (secs / 3600 % 24, secs / 60 % 60, secs % 60);
    // Days to civil date, counting years from March so leap days come last.
    let days = secs / 86400 + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{seconds:02}")
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{fs, os::unix::fs::MetadataExt};

    use objc2_foundation::{NSFileManager, NSURL};

    use super::*;

    /// The user's real Trash. Foundation picks the folder: `~/.Trash`, or
    /// `/Volumes/<disk>/.Trashes/<uid>` for items on another disk.
    pub struct MacTrash {
        folder: PathBuf,
    }

    impl MacTrash {
        pub fn new(home: &Path) -> Self {
            Self { folder: home.join(".Trash") }
        }
    }

    impl Trash for MacTrash {
        fn folder(&self) -> PathBuf {
            self.folder.clone()
        }

        fn put(&self, item: &GuardedPath) -> io::Result<PathBuf> {
            crate::read_only::may_change()?;
            let path = item.as_path();
            let is_dir = fs::symlink_metadata(path)?.is_dir();
            let url =
                if is_dir { NSURL::from_directory_path(path) } else { NSURL::from_file_path(path) };
            let url = url.ok_or(io::ErrorKind::InvalidInput)?;
            let mut result = None;
            NSFileManager::defaultManager()
                .trashItemAtURL_resultingItemURL_error(&url, Some(&mut result))
                .map_err(|e| io::Error::other(e.localizedDescription().to_string()))?;
            let path = result
                .and_then(|url| url.to_file_path())
                .ok_or_else(|| io::Error::other("macOS did not say where the item went"))?;
            // Drops the slash at the end of a folder's URL.
            Ok(path.components().collect())
        }

        /// Any Trash folder that belongs to the user, because Foundation may use
        /// another one than `folder`.
        fn holds(&self, path: &Path) -> bool {
            let Some(parent) = path.parent() else { return false };
            let uid = rustix::process::geteuid().as_raw();
            let is_trash = parent.ends_with(".Trash")
                || parent.ends_with(Path::new(".Trashes").join(uid.to_string()));
            is_trash && fs::symlink_metadata(parent).is_ok_and(|m| m.is_dir() && m.uid() == uid)
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::{fs, time::Duration};

    use super::*;
    use crate::PathGuard;

    #[test]
    fn dates_are_correct() {
        for (secs, text) in [
            (0, "1970-01-01T00:00:00"),
            (951_782_399, "2000-02-28T23:59:59"),
            (951_782_400, "2000-02-29T00:00:00"),
            (1_798_761_599, "2026-12-31T23:59:59"),
            (4_107_542_400, "2100-03-01T00:00:00"),
        ] {
            assert_eq!(utc_date_time(UNIX_EPOCH + Duration::from_secs(secs)), text);
        }
    }

    #[test]
    fn a_folder_trash_keeps_items_with_the_same_name_apart() {
        let tmp = tempfile::tempdir().unwrap();
        let guard = PathGuard::for_home(tmp.path()).unwrap();
        let home = guard.home();
        let trash = FolderTrash::new(home);
        let long = "ü".repeat(127);
        for (dir, name) in [("a", "x y"), ("b", "x y"), ("a", &long), ("b", &long)] {
            fs::create_dir_all(home.join(dir)).unwrap();
            fs::write(home.join(dir).join(name), dir).unwrap();
            let trashed = trash.put(&guard.admit(&home.join(dir).join(name)).unwrap()).unwrap();
            assert!(trash.holds(&trashed) && !home.join(dir).join(name).exists());
            assert_eq!(fs::read_to_string(&trashed).unwrap(), dir);
        }
        let note = home.join(".local/share/Trash/info/x y.2.trashinfo");
        assert!(fs::read_to_string(&note).unwrap().contains("/b/x%20y\n"));
        trash.forget(&trash.folder().join("x y.2"));
        assert!(!note.exists());
    }

    #[test]
    fn a_linked_trash_folder_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let guard = PathGuard::for_home(tmp.path()).unwrap();
        let home = guard.home();
        fs::create_dir_all(home.join("elsewhere")).unwrap();
        fs::create_dir_all(home.join(".local/share")).unwrap();
        fs::write(home.join("item"), "x").unwrap();
        std::os::unix::fs::symlink(home.join("elsewhere"), home.join(".local/share/Trash"))
            .unwrap();
        assert!(FolderTrash::new(home).put(&guard.admit(&home.join("item")).unwrap()).is_err());
        assert!(home.join("item").exists());
        assert_eq!(fs::read_dir(home.join("elsewhere")).unwrap().count(), 0);
    }
}
