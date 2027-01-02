//! Listing with `readdir` and one `stat` per file. Works everywhere.

use std::{
    ffi::OsStr,
    io,
    os::{
        fd::{AsFd, BorrowedFd},
        unix::ffi::OsStrExt,
    },
    path::Path,
};

use rustix::fs::{AtFlags, CWD, Dir, FileType, Stat, fstat, statat};

use super::{Entry, FileId, Kind, Listing, RepeatGuard};

pub fn list(dir: BorrowedFd<'_>) -> io::Result<Listing> {
    let mut listing = Listing::default();
    let mut repeats = RepeatGuard::default();
    for item in Dir::read_from(dir)? {
        // An incomplete list would look complete, so one error fails it all.
        let item = item?;
        let name = OsStr::from_bytes(item.file_name().to_bytes());
        if name == "." || name == ".." {
            continue;
        }
        repeats.check(name)?;
        match statat(dir, item.file_name(), AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => listing.entries.push(entry(dir, name, &stat)),
            // Removed by its owner while we were looking.
            Err(rustix::io::Errno::NOENT) => {}
            Err(e) => listing.failed.push((name.to_owned(), e.into())),
        }
    }
    Ok(listing)
}

/// What is at `path` itself. Its name is the whole path.
pub fn entry_at(path: &Path) -> io::Result<Entry> {
    let stat = statat(CWD, path, AtFlags::SYMLINK_NOFOLLOW)?;
    Ok(entry(CWD, path.as_os_str(), &stat))
}

/// An open file. Without its name, and without how it shares its data.
pub fn entry_of(file: impl AsFd) -> io::Result<Entry> {
    Ok(plain(OsStr::new(""), &fstat(file)?))
}

pub fn id_of(file: impl AsFd) -> io::Result<FileId> {
    Ok(id(&fstat(file)?))
}

// The types of these fields differ between systems.
#[allow(clippy::unnecessary_cast)]
fn id(stat: &Stat) -> FileId {
    (stat.st_dev as u64, stat.st_ino as u64)
}

#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
fn entry(dir: BorrowedFd<'_>, name: &OsStr, stat: &Stat) -> Entry {
    let entry = plain(name, stat);
    #[cfg(target_os = "macos")]
    let entry = Entry {
        cloud_only: super::bulk::is_cloud_only(stat.st_flags),
        sharing: (entry.kind == Kind::File && entry.allocated > 0)
            .then(|| super::bulk::sharing_at(dir, name))
            .flatten(),
        ..entry
    };
    entry
}

#[allow(clippy::unnecessary_cast)]
fn plain(name: &OsStr, stat: &Stat) -> Entry {
    let kind = match FileType::from_raw_mode(stat.st_mode as _) {
        FileType::RegularFile => Kind::File,
        FileType::Directory => Kind::Folder,
        _ => Kind::Other,
    };
    Entry {
        name: name.to_owned(),
        kind,
        id: id(stat),
        mode: stat.st_mode as u32 & 0o7777,
        links: stat.st_nlink as u64,
        logical: u64::try_from(stat.st_size).unwrap_or(0),
        allocated: u64::try_from(stat.st_blocks).unwrap_or(0) * 512,
        modified: (stat.st_mtime as i64, stat.st_mtime_nsec as i64),
        changed: (stat.st_ctime as i64, stat.st_ctime_nsec as i64),
        accessed: (kind == Kind::File).then_some((stat.st_atime as i64, stat.st_atime_nsec as i64)),
        cloud_only: false,
        // `stat` always shows what is on top.
        covered: false,
        sharing: None,
    }
}
