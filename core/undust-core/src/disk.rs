//! The only module that changes the disk, apart from the call that hands an item
//! to the macOS Trash (`trash.rs`). Keep it small: this is the code to audit.
//!
//! There is no way to delete user data here. Items are renamed, never copied and
//! removed, and a rename never replaces anything except for Undust's own notes and, in
//! `undust update`, Undust's own program.
//!
//! During a scheduled check everything here refuses, see `read_only.rs`.
#![allow(clippy::disallowed_methods)]

use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::fs::MetadataExt,
    },
    path::{Component, Path},
    time::SystemTime,
};

use rustix::fs::{AtFlags, CWD, FlockOperation, Mode, OFlags, RenameFlags};
use serde::{Deserialize, Serialize};

use crate::read_only::may_change;

const PRIVATE_FILE: Mode = Mode::RUSR.union(Mode::WUSR);

/// Recognises an item again after it moved. Survives renames and reboots, which
/// a path or a device number does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemId {
    pub inode: u64,
    /// `None` where the file system does not record it.
    pub created_unix_ms: Option<u64>,
}

impl ItemId {
    /// Identifies what is at `path` itself, without following a link.
    pub fn at(path: &Path) -> io::Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        let created =
            meta.created().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
        Ok(Self {
            inode: meta.ino(),
            created_unix_ms: created.and_then(|d| u64::try_from(d.as_millis()).ok()),
        })
    }

    /// Whether both can be the same item. Inode numbers may be used again, so
    /// the creation time has to agree when it is known.
    pub fn matches(&self, other: &Self) -> bool {
        self.inode == other.inode
            && match (self.created_unix_ms, other.created_unix_ms) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            }
    }

    /// Like [`ItemId::matches`], but never guesses. For searching a folder.
    pub fn surely_matches(&self, other: &Self) -> bool {
        self == other && self.created_unix_ms.is_some()
    }
}

/// Opens a folder one component at a time and refuses symbolic links anywhere in
/// the path. Work relative to the result cannot be redirected by swapping a
/// parent folder afterwards. `create` adds missing folders, readable only by the
/// user.
pub fn open_real_dir(path: &Path, create: bool) -> io::Result<OwnedFd> {
    // Folders such as /home may allow passing through but not listing.
    #[cfg(target_os = "linux")]
    const ACCESS: OFlags = OFlags::PATH;
    #[cfg(not(target_os = "linux"))]
    const ACCESS: OFlags = OFlags::RDONLY;
    let flags = ACCESS | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;

    if !path.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if create {
        may_change()?;
    }
    let mut dir = rustix::fs::open("/", flags, Mode::empty())?;
    for component in path.components() {
        let name = match component {
            Component::RootDir | Component::CurDir => continue,
            Component::Normal(name) => name,
            Component::ParentDir | Component::Prefix(_) => {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        };
        dir = match rustix::fs::openat(&dir, name, flags, Mode::empty()) {
            Err(rustix::io::Errno::NOENT) if create => {
                match rustix::fs::mkdirat(&dir, name, Mode::RWXU) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                    Err(e) => return Err(e.into()),
                }
                rustix::fs::openat(&dir, name, flags, Mode::empty())?
            }
            other => other?,
        };
    }
    Ok(dir)
}

/// Opens a folder so that its contents can be listed, for the scanner. Cannot
/// change anything: the access is read-only and nothing is created. Fails if
/// `path` itself is a symbolic link.
pub fn open_dir_to_read(path: &Path) -> io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(rustix::fs::open(path, flags, Mode::empty())?)
}

/// Opens a file to read its contents, for comparing files. Fails if `path` itself is a
/// symbolic link, and never waits, even if it is a pipe by now. Tries to leave no trace
/// in the time of last access; see also `picked/duplicates.rs`.
pub fn open_file_to_read(path: &Path) -> io::Result<File> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    // Only the owner of a file may ask for this.
    #[cfg(target_os = "linux")]
    if let Ok(file) = rustix::fs::open(path, flags | OFlags::NOATIME, Mode::empty()) {
        return Ok(File::from(file));
    }
    Ok(File::from(rustix::fs::open(path, flags, Mode::empty())?))
}

/// Splits a path into its parent, opened with [`open_real_dir`], and its name.
fn open_parent(path: &Path) -> io::Result<(OwnedFd, &std::ffi::OsStr)> {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => Ok((open_real_dir(parent, false)?, name)),
        _ => Err(io::ErrorKind::InvalidInput.into()),
    }
}

/// Moves `path` into the folder `to` as `name`. Fails if the name is taken or
/// `to` is on another volume.
pub fn move_into(path: &Path, to: impl AsFd, name: &str) -> io::Result<()> {
    may_change()?;
    let (parent, old_name) = open_parent(path)?;
    Ok(rustix::fs::renameat_with(&parent, old_name, to, name, RenameFlags::NOREPLACE)?)
}

/// Moves `trashed` to `original`. Fails if something is there already.
pub fn move_back(trashed: &Path, original: &Path) -> io::Result<()> {
    may_change()?;
    let (parent, name) = open_parent(original)?;
    // The Trash itself is not opened: macOS may forbid listing it. What was
    // moved is compared with the journal instead.
    Ok(rustix::fs::renameat_with(CWD, trashed, &parent, name, RenameFlags::NOREPLACE)?)
}

/// Renames one of Undust's own folders inside `parent`, once, when Sweep became Undust (see
/// `renamed.rs`). Fails if `to` exists.
pub fn rename_own_folder(parent: &Path, from: &OsStr, to: &OsStr) -> io::Result<()> {
    may_change()?;
    let dir = open_real_dir(parent, false)?;
    Ok(rustix::fs::renameat_with(&dir, from, &dir, to, RenameFlags::NOREPLACE)?)
}

/// Creates a private file. Fails if it exists.
pub fn create_file(dir: impl AsFd, name: &str, contents: &[u8]) -> io::Result<()> {
    write_new(dir, name, contents).map(drop)
}

fn write_new(dir: impl AsFd, name: &str, contents: &[u8]) -> io::Result<File> {
    may_change()?;
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut file = File::from(rustix::fs::openat(dir, name, flags, PRIVATE_FILE)?);
    file.write_all(contents)?;
    Ok(file)
}

/// Removes one of Undust's own notes, made by [`create_file`].
pub fn remove_note(dir: impl AsFd, name: &str) -> io::Result<()> {
    may_change()?;
    Ok(rustix::fs::unlinkat(dir, name, AtFlags::empty())?)
}

/// Writes one of Undust's own notes, replacing the last one. Whoever reads it sees the old
/// or the new one, never a part. `dir` is Undust's own folder.
pub fn save_note(dir: &Path, name: &str, contents: &[u8]) -> io::Result<()> {
    let folder = open_real_dir(dir, true)?;
    let new = format!("{name}.new");
    // Left behind if Undust was interrupted here before.
    match rustix::fs::unlinkat(&folder, &*new, AtFlags::empty()) {
        Ok(()) | Err(rustix::io::Errno::NOENT) => {}
        Err(e) => return Err(e.into()),
    }
    // Or a power failure could leave an empty one in the place of the old.
    write_new(&folder, &new, contents)?.sync_all()?;
    Ok(rustix::fs::renameat(&folder, &*new, &folder, name)?)
}

/// A new copy of Undust's own program, next to the one that runs, for `undust update`. It is
/// removed again unless [`NewProgram::replace`] puts it in the place of the old one.
pub struct NewProgram {
    folder: OwnedFd,
    name: Option<String>,
}

impl NewProgram {
    /// Writes the copy as `dir/name`, which must not exist yet. `name` starts with
    /// [`crate::self_update::NEW_COPY_PREFIX`], so nothing else can be made this way. The
    /// mark of macOS for downloads is removed, as `scripts/install.sh` does.
    pub fn write(dir: &Path, name: &str, contents: &[u8]) -> io::Result<Self> {
        may_change()?;
        if !name.starts_with(crate::self_update::NEW_COPY_PREFIX) || name.contains('/') {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let folder = open_real_dir(dir, false)?;
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut file = File::from(rustix::fs::openat(&folder, name, flags, PRIVATE_FILE)?);
        let new = Self { folder, name: Some(name.into()) };
        file.write_all(contents)?;
        rustix::fs::fchmod(&file, Mode::from_raw_mode(0o755))?;
        #[cfg(target_os = "macos")]
        let _ = rustix::fs::fremovexattr(&file, "com.apple.quarantine");
        file.sync_all()?;
        Ok(new)
    }

    /// Puts the copy in the place of `program`, in the same folder, in one step. Only an
    /// ordinary file is replaced.
    pub fn replace(mut self, program: &str) -> io::Result<()> {
        may_change()?;
        let stat = rustix::fs::statat(&self.folder, program, AtFlags::SYMLINK_NOFOLLOW)?;
        if rustix::fs::FileType::from_raw_mode(stat.st_mode as _)
            != rustix::fs::FileType::RegularFile
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "it is not an ordinary file"));
        }
        let Some(name) = self.name.take() else { return Err(io::ErrorKind::NotFound.into()) };
        if let Err(e) = rustix::fs::renameat(&self.folder, &*name, &self.folder, program) {
            self.name = Some(name);
            return Err(e.into());
        }
        // Make the new name durable too.
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        if let Ok(dir) = rustix::fs::openat(&self.folder, ".", flags, Mode::empty()) {
            let _ = rustix::fs::fsync(dir);
        }
        Ok(())
    }
}

impl Drop for NewProgram {
    fn drop(&mut self) {
        if let Some(name) = self.name.take() {
            let _ = rustix::fs::unlinkat(&self.folder, &*name, AtFlags::empty());
        }
    }
}

/// Opens Undust's journal for adding lines, creating it if needed.
/// `WouldBlock` means another process holds it.
pub fn open_journal(dir: &Path, name: &str) -> io::Result<File> {
    let folder = open_real_dir(dir, true)?;
    let flags = OFlags::RDWR | OFlags::APPEND | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let file = File::from(rustix::fs::openat(&folder, name, flags, PRIVATE_FILE)?);
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "it is not a regular file"));
    }
    rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive)?;
    if meta.len() == 0 {
        // Make the new file's name durable too, not only its contents.
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        rustix::fs::fsync(rustix::fs::openat(&folder, ".", flags, Mode::empty())?)?;
    }
    Ok(file)
}

/// Lets others open the journal again.
pub fn unlock_journal(file: &File) {
    let _ = rustix::fs::flock(file, FlockOperation::Unlock);
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn temp() -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap();
        (tmp, path)
    }

    #[test]
    fn a_link_anywhere_in_the_path_is_refused() {
        let (_tmp, dir) = temp();
        fs::create_dir_all(dir.join("real/inner")).unwrap();
        symlink(dir.join("real"), dir.join("link")).unwrap();
        assert!(open_real_dir(&dir.join("real/inner"), false).is_ok());
        for path in ["link", "link/inner", "real/../real"] {
            assert!(open_real_dir(&dir.join(path), false).is_err(), "{path}");
        }
        assert!(open_real_dir(&dir.join("link/new"), true).is_err());
        assert!(!dir.join("real/new").exists(), "nothing is created behind a link");
        assert!(open_real_dir(Path::new("relative"), false).is_err());
    }

    #[test]
    fn a_move_never_replaces_anything() {
        let (_tmp, dir) = temp();
        for name in ["a", "b"] {
            fs::write(dir.join(name), name).unwrap();
        }
        let to = open_real_dir(&dir, false).unwrap();
        let error = move_into(&dir.join("a"), &to, "b").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        let error = move_back(&dir.join("a"), &dir.join("b")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(dir.join("b")).unwrap(), "b");
        assert!(create_file(&to, "b", b"x").is_err());
    }

    #[test]
    fn a_note_replaces_only_the_last_one_and_follows_no_link() {
        let (_tmp, dir) = temp();
        let folder = dir.join("own");
        save_note(&folder, "note", b"one").unwrap();
        fs::write(folder.join("note.new"), "interrupted").unwrap();
        save_note(&folder, "note", b"two").unwrap();
        assert_eq!(fs::read(folder.join("note")).unwrap(), b"two");
        assert!(!folder.join("note.new").exists());

        fs::write(dir.join("precious"), "x").unwrap();
        fs::remove_file(folder.join("note")).unwrap();
        symlink(dir.join("precious"), folder.join("note")).unwrap();
        save_note(&folder, "note", b"three").unwrap();
        assert_eq!(fs::read_to_string(dir.join("precious")).unwrap(), "x");
        symlink(&folder, dir.join("link")).unwrap();
        assert!(save_note(&dir.join("link"), "note", b"four").is_err());
    }

    #[test]
    fn nothing_changes_while_only_looking() {
        let (_tmp, dir) = temp();
        fs::write(dir.join("a"), "a").unwrap();
        fs::create_dir(dir.join("to")).unwrap();
        let to = open_real_dir(&dir.join("to"), false).unwrap();
        let refused = |result: io::Result<()>| {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        };
        crate::read_only::read_only(|| {
            refused(move_into(&dir.join("a"), &to, "a"));
            refused(move_back(&dir.join("a"), &dir.join("b")));
            refused(create_file(&to, "b", b""));
            refused(remove_note(&to, "b"));
            refused(save_note(&dir, "a.json", b""));
            refused(open_journal(&dir, "journal").map(drop));
            refused(open_real_dir(&dir.join("new"), true).map(drop));
            assert!(open_real_dir(&dir.join("to"), false).is_ok(), "looking is fine");
        });
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        move_into(&dir.join("a"), &to, "a").unwrap();
    }

    #[test]
    fn a_new_program_replaces_only_an_ordinary_file_and_is_gone_otherwise() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, dir) = temp();
        fs::write(dir.join("undust"), "old").unwrap();
        let name = ".undust-update-1";
        assert!(NewProgram::write(&dir, "undust", b"new").is_err(), "only its own name");
        assert!(NewProgram::write(&dir, ".undust-update-/x", b"new").is_err());

        drop(NewProgram::write(&dir, name, b"new").unwrap());
        assert!(!dir.join(name).exists(), "removed unless it replaced something");

        fs::create_dir(dir.join("folder")).unwrap();
        symlink(dir.join("undust"), dir.join("link")).unwrap();
        for target in ["folder", "link", "missing"] {
            assert!(NewProgram::write(&dir, name, b"new").unwrap().replace(target).is_err());
            assert!(!dir.join(name).exists());
        }
        assert_eq!(fs::read_to_string(dir.join("undust")).unwrap(), "old");

        NewProgram::write(&dir, name, b"new").unwrap().replace("undust").unwrap();
        assert_eq!(fs::read_to_string(dir.join("undust")).unwrap(), "new");
        let mode = fs::metadata(dir.join("undust")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        assert!(!dir.join(name).exists());

        symlink(&dir, dir.join("linked")).unwrap();
        assert!(NewProgram::write(&dir.join("linked"), name, b"new").is_err());
        crate::read_only::read_only(|| {
            let refused = NewProgram::write(&dir, name, b"new").map(drop).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        });
    }

    #[test]
    fn an_item_keeps_its_id_when_it_moves() {
        let (_tmp, dir) = temp();
        fs::write(dir.join("a"), "a").unwrap();
        let id = ItemId::at(&dir.join("a")).unwrap();
        move_into(&dir.join("a"), open_real_dir(&dir, false).unwrap(), "moved").unwrap();
        fs::write(dir.join("a"), "new").unwrap();
        assert!(id.matches(&ItemId::at(&dir.join("moved")).unwrap()));
        assert!(!id.matches(&ItemId::at(&dir.join("a")).unwrap()));

        let reused = ItemId { created_unix_ms: Some(1), ..id };
        let unknown = ItemId { created_unix_ms: None, ..id };
        assert!(id.created_unix_ms.is_none() || !reused.matches(&id));
        assert!(unknown.matches(&reused) && !unknown.surely_matches(&unknown));
    }
}
