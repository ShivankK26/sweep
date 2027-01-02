//! Sweep was renamed Undust in 0.2.0. Its folder, with the undo journal and the quarantine
//! in it, moves once to Undust's, in one rename, so that `undust undo` still puts back what
//! Sweep moved. Nothing in it is copied, changed or removed: the items keep their inode and
//! creation time, which is how undo recognises them. The journal keeps the old paths, and
//! [`crate::History`] reads them as paths in the new folder, see [`in_new_folder`].
//!
//! The path guard protects both folders, see `guard.rs`.

use std::{
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use crate::{disk, journal};

/// Where Sweep kept its journal and quarantine, below the home folder.
pub const OLD_FOLDER: &str = "Library/Application Support/Sweep";

/// What [`move_old_folder`] found and did.
#[derive(Debug, PartialEq, Eq)]
pub enum Renamed {
    /// There is no folder of Sweep. The usual case.
    Nothing,
    /// Sweep's folder is Undust's now.
    Moved { from: PathBuf, to: PathBuf },
    /// Both folders exist, so neither was touched. What Sweep moved is still in `old`.
    BothExist { old: PathBuf, new: PathBuf },
    /// Sweep's folder is there but could not be moved. Nothing changed.
    NotMoved { old: PathBuf, why: String },
}

/// Moves Sweep's folder to Undust's, if there is one and Undust has none yet. `home` must be
/// free of symbolic links, like [`crate::PathGuard::home`]. Safe to call every time.
pub fn move_old_folder(home: &Path) -> Renamed {
    let old = home.join(OLD_FOLDER);
    let new = home.join(journal::FOLDER);
    let meta = match std::fs::symlink_metadata(&old) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Renamed::Nothing,
        Err(e) => return Renamed::NotMoved { old, why: e.to_string() },
    };
    if !meta.is_dir() {
        return Renamed::NotMoved { old, why: "it is not a folder".into() };
    }
    if meta.uid() != rustix::process::geteuid().as_raw() {
        return Renamed::NotMoved {
            old,
            why: "it belongs to another user. Run Undust as that user, without sudo".into(),
        };
    }
    match std::fs::symlink_metadata(&new) {
        Ok(_) => return Renamed::BothExist { old, new },
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Renamed::NotMoved { old, why: e.to_string() },
    }
    let names = (old.parent(), old.file_name(), new.parent(), new.file_name());
    let (Some(parent), Some(from), Some(same), Some(to)) = names else {
        return Renamed::NotMoved { old, why: "no folder name".into() };
    };
    debug_assert_eq!(parent, same);
    match disk::rename_own_folder(parent, from, to) {
        Ok(()) => Renamed::Moved { from: old, to: new },
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Renamed::BothExist { old, new },
        Err(e) => Renamed::NotMoved { old, why: e.to_string() },
    }
}

/// A path that Sweep wrote into the journal for its own folder, as a path in Undust's.
/// Everything else stays as it is.
pub(crate) fn in_new_folder(home: &Path, path: &str) -> Option<String> {
    let rest = Path::new(path).strip_prefix(home.join(OLD_FOLDER)).ok()?;
    if rest.as_os_str().is_empty() {
        return None;
    }
    Some(home.join(journal::FOLDER).join(rest).display().to_string())
}

// Both in the same folder, so that one rename moves everything.
const _: () = assert!(same_parent(OLD_FOLDER.as_bytes(), journal::FOLDER.as_bytes()));

const fn same_parent(a: &[u8], b: &[u8]) -> bool {
    const fn parent_len(path: &[u8]) -> usize {
        let mut i = path.len();
        while i > 0 {
            i -= 1;
            if path[i] == b'/' {
                return i;
            }
        }
        0
    }
    let len = parent_len(a);
    if len == 0 || len != parent_len(b) {
        return false;
    }
    let mut i = 0;
    while i < len {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_inside_the_old_folder_change() {
        let home = Path::new("/Users/alex");
        let new = |path: &str| in_new_folder(home, path);
        assert_eq!(
            new("/Users/alex/Library/Application Support/Sweep/Quarantine/a b").as_deref(),
            Some("/Users/alex/Library/Application Support/Undust/Quarantine/a b")
        );
        assert_eq!(new("/Users/alex/Library/Application Support/Sweep"), None);
        assert_eq!(new("/Users/alex/Library/Application Support/Sweep Example/x"), None);
        assert_eq!(new("/Users/alex/Library/Application Support/SweepX/Quarantine/a"), None);
        assert_eq!(new("/Users/alex/.Trash/a"), None);
        assert_eq!(new("/Users/bob/Library/Application Support/Sweep/Quarantine/a"), None);
    }
}
