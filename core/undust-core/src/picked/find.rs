//! Lists the files in the folders that the user chose. Reads metadata only.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{
    DenyReason, PathGuard, ScanError, UnmeasuredReason,
    lens::{Kept, trash::Limits},
    measure::{is_sharing_unknown, reclaimable},
    pattern::PathSet,
    walk::{Entry, FileId, FolderId, Kind, PickFilter, Place, Sink, WalkOptions, entry_at, walk},
};

#[derive(Debug, thiserror::Error)]
pub enum FindError {
    #[error("no folder to look into")]
    NoFolder,
    #[error("cannot look into {}: {why}", folder.display())]
    Refused { folder: PathBuf, why: DenyReason },
    #[error(transparent)]
    Scan(#[from] ScanError),
}

/// A file in a list for the user.
#[derive(Clone, Debug, Serialize)]
pub struct FoundFile {
    pub path: PathBuf,
    /// Length, like Finder's "Size".
    pub logical_bytes: u64,
    /// Blocks in use, like `du`.
    pub allocated_bytes: u64,
    /// What comes back if only this file goes, once the Trash is emptied. Less than
    /// `allocated_bytes` if something else uses the same data.
    pub reclaimable_bytes: u64,
    pub modified_unix_ms: Option<u64>,
    /// Why Undust does not move it. `None` if the user may pick it.
    pub kept_because: Option<Kept>,
    #[serde(skip)]
    pub(super) entry: Entry,
}

impl FoundFile {
    pub(super) fn new(path: PathBuf, entry: Entry, limits: &Limits) -> Self {
        Self {
            logical_bytes: entry.logical,
            allocated_bytes: entry.allocated,
            reclaimable_bytes: reclaimable([&entry]),
            modified_unix_ms: unix_ms(entry.modified),
            kept_because: limits.check_picked(&path).err(),
            path,
            entry,
        }
    }
}

/// Milliseconds since 1970. `None` for times before.
pub(super) fn unix_ms((seconds, nanos): (i64, i64)) -> Option<u64> {
    let ms = seconds.checked_mul(1000)?.checked_add(nanos / 1_000_000)?;
    u64::try_from(ms).ok()
}

/// Whether two looks at a path saw the same file with the same content. The change time
/// cannot be set by programs, unlike the modification time.
pub(super) fn is_same(a: &Entry, b: &Entry) -> bool {
    a.changed == b.changed && is_same_but_renamed(a, b)
}

/// The same for a file whose link count or name may have changed. That sets the change
/// time too.
pub(super) fn is_same_but_renamed(a: &Entry, b: &Entry) -> bool {
    a.kind == Kind::File
        && b.kind == Kind::File
        && (a.id, a.logical, a.modified) == (b.id, b.logical, b.modified)
}

/// Where a finder looked, and what it could not see.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Places {
    pub folders: Vec<PathBuf>,
    pub min_bytes: u64,
    /// Files that are large enough.
    pub files_checked: u64,
    /// `false`: some files may share storage as APFS clones without Undust knowing.
    pub apfs_clones_detected: bool,
    /// Files that are only in the cloud. Reading them would download them.
    pub cloud_only: u64,
    /// Folders that belong to a program or an app, such as a photo library. Hidden
    /// folders are left out too and not listed.
    pub left_out: Vec<PathBuf>,
    /// What could not be read.
    pub unmeasured: Vec<Gap>,
    /// Folders that iCloud Drive probably keeps in sync. What goes to the Trash from
    /// there also disappears from the user's other devices.
    pub synced_by_icloud: Vec<PathBuf>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Gap {
    pub path: PathBuf,
    pub reason: UnmeasuredReason,
}

/// Lists all files of at least `min_bytes` (and never empty ones) in `folders`. A folder
/// that is in another one is looked at once.
pub(super) fn list_files(
    guard: &PathGuard,
    folders: &[PathBuf],
    min_bytes: u64,
    options: &WalkOptions,
) -> Result<(Places, Vec<(PathBuf, Entry)>), FindError> {
    let options = WalkOptions {
        cross_volumes: false,
        mounted_root: true,
        picks: Some(PickFilter { guard: guard.clone(), min_size: min_bytes.max(1) }),
        ..options.clone()
    };
    let folders = roots(guard, folders)?;
    let mut places = Places {
        min_bytes,
        apfs_clones_detected: cfg!(target_os = "macos"),
        synced_by_icloud: synced_by_icloud(guard.home(), &folders),
        ..Places::default()
    };
    let mut files = Vec::new();
    for folder in &folders {
        let sink: FileSink =
            walk(folder, &PathSet::default(), &options).map_err(ScanError::from)?;
        sink.finish(&mut places, &mut files);
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    places.files_checked = files.len() as u64;
    places.left_out.sort();
    places.unmeasured.sort_by(|a, b| a.path.cmp(&b.path));
    places.folders = folders;
    Ok((places, files))
}

/// The real paths of the folders, without those that are inside of another one. No file
/// may come up twice: it would look like a copy of itself.
fn roots(guard: &PathGuard, folders: &[PathBuf]) -> Result<Vec<PathBuf>, FindError> {
    let mut roots: Vec<(PathBuf, FileId)> = Vec::new();
    for folder in folders {
        let error = |source| ScanError::Root { root: folder.clone(), source };
        let real = fs::canonicalize(folder).map_err(error)?;
        let entry = entry_at(&real).map_err(error)?;
        if entry.kind != Kind::Folder {
            return Err(error(io::ErrorKind::NotADirectory.into()).into());
        }
        if let Err(why) = guard.for_picks().check_root(&real) {
            return Err(FindError::Refused { folder: folder.clone(), why });
        }
        roots.push((real, entry.id));
    }
    // By what they are, not by name: the same folder can be written in several ways.
    let mut kept: Vec<(PathBuf, FileId)> = Vec::new();
    for (path, id) in &roots {
        let above = path.ancestors().skip(1).filter_map(|p| entry_at(p).ok());
        let is_inside = above.into_iter().any(|a| roots.iter().any(|(_, root)| *root == a.id));
        if !is_inside && !kept.iter().any(|(_, other)| other == id) {
            kept.push((path.clone(), *id));
        }
    }
    if kept.is_empty() {
        return Err(FindError::NoFolder);
    }
    Ok(kept.into_iter().map(|(path, _)| path).collect())
}

/// If the user turned on "Desktop & Documents Folders", iCloud Drive has an entry for
/// each. Nothing documents that, so this is only good for a warning.
pub(crate) fn synced_by_icloud(home: &Path, folders: &[PathBuf]) -> Vec<PathBuf> {
    let drive = home.join("Library/Mobile Documents/com~apple~CloudDocs");
    ["Desktop", "Documents"]
        .into_iter()
        .filter(|name| drive.join(name).symlink_metadata().is_ok())
        .map(|name| home.join(name))
        .filter(|synced| folders.iter().any(|f| f.starts_with(synced) || synced.starts_with(f)))
        .collect()
}

/// Collects files with the folder they are in.
#[derive(Default)]
struct FileSink {
    folders: Vec<(FolderId, Option<FolderId>, OsString)>,
    files: Vec<(FolderId, Entry)>,
    left_out: Vec<PathBuf>,
    gaps: Vec<Gap>,
    cloud_only: u64,
    unknown_sharing: bool,
}

impl Sink for FileSink {
    fn add(&mut self, entry: &Entry, place: Place) {
        let (Kind::File, Some(folder)) = (entry.kind, place.folder) else { return };
        if entry.cloud_only {
            self.cloud_only += 1;
            return;
        }
        // The guard refuses names that are not text, and such a path cannot be shown.
        if entry.name.to_str().is_some() {
            self.unknown_sharing |= is_sharing_unknown(entry);
            self.files.push((folder, entry.clone()));
        }
    }

    fn enter(&mut self, id: FolderId, folder: &Entry, place: Place) {
        self.folders.push((id, place.folder, folder.name.clone()));
    }

    fn gap(&mut self, path: PathBuf, reason: UnmeasuredReason, _folder: Option<FolderId>) {
        self.gaps.push(Gap { path, reason });
    }

    fn left_out(&mut self, folder: PathBuf) {
        let name = folder.file_name().unwrap_or_default();
        if !name.to_string_lossy().starts_with('.') {
            self.left_out.push(folder);
        }
    }

    fn forbid(&mut self, _: PathBuf) {}

    fn merge(&mut self, other: Self) {
        self.folders.extend(other.folders);
        self.files.extend(other.files);
        self.left_out.extend(other.left_out);
        self.gaps.extend(other.gaps);
        self.cloud_only += other.cloud_only;
        self.unknown_sharing |= other.unknown_sharing;
    }
}

impl FileSink {
    fn finish(mut self, places: &mut Places, files: &mut Vec<(PathBuf, Entry)>) {
        places.left_out.append(&mut self.left_out);
        places.unmeasured.append(&mut self.gaps);
        places.cloud_only += self.cloud_only;
        places.apfs_clones_detected &= !self.unknown_sharing;
        // Every number is used, so this makes it the index.
        self.folders.sort_unstable_by_key(|(id, ..)| *id);
        // The files of a folder come together.
        let mut latest: Option<(FolderId, PathBuf)> = None;
        for (folder, mut entry) in std::mem::take(&mut self.files) {
            let path = match latest.take() {
                Some((id, path)) if id == folder => path,
                _ => self.path(folder),
            };
            let name = std::mem::take(&mut entry.name);
            files.push((path.join(name), entry));
            latest = Some((folder, path));
        }
    }

    fn path(&self, folder: FolderId) -> PathBuf {
        let mut names = Vec::new();
        let mut at = Some(folder);
        while let Some((_, parent, name)) = at.and_then(|id| self.folders.get(id as usize)) {
            names.push(name);
            at = *parent;
        }
        // The name of the root is its whole path.
        names.into_iter().rev().collect()
    }
}
