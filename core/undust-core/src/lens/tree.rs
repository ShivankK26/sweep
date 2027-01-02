//! The folders of a disk with their sizes, built from one walk.
//!
//! Only folders are kept in memory. The files of a folder are listed again when
//! somebody looks at it, by the same code that measured them, so a disk with
//! millions of files needs little memory and only what is shown costs time.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    fs, io,
    path::{Component, Path, PathBuf},
};

use super::LensError;
use crate::{
    access::{OffLimits, ProtectedArea, skipped_areas},
    measure::{SharedFile, is_sharing_unknown, private},
    pattern::PathSet,
    scan::{ScanError, Unmeasured, UnmeasuredReason},
    walk::{self, Entry, FileId, FolderId, Kind, Lister, Place, Sink, WalkOptions, Walker, walk},
};

const ROOT: FolderId = 0;

/// Something in a [`SizeTree`]: a folder, or a file in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeId {
    pub folder: u32,
    pub file: Option<OsString>,
}

impl NodeId {
    pub const ROOT: Self = Self::folder(ROOT);

    pub const fn folder(folder: u32) -> Self {
        Self { folder, file: None }
    }
}

/// How large something is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Bytes {
    pub logical: u64,
    pub allocated: u64,
}

impl Bytes {
    pub fn add(&mut self, other: Bytes) {
        self.logical += other.logical;
        self.allocated += other.allocated;
    }

    /// The disk may have changed since the scan, so this must not fail.
    fn remove(&mut self, other: Bytes) {
        self.logical = self.logical.saturating_sub(other.logical);
        self.allocated = self.allocated.saturating_sub(other.allocated);
    }

    fn of(file: SharedFile) -> Self {
        Self { logical: file.logical, allocated: file.allocated }
    }
}

/// A place that could not be measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub path: PathBuf,
    pub reason: UnmeasuredReason,
    folder: FolderId,
}

pub(super) struct Folder {
    name: OsString,
    parent: FolderId,
    id: FileId,
    /// In `SizeTree::children`.
    subfolders: (u32, u32),
    /// Direct contents that are not folders.
    pub own_files: u64,
    own_bytes: Bytes,
    /// With everything inside.
    pub bytes: Bytes,
    pub files: u64,
    /// Without itself.
    pub folders: u64,
    /// Places inside that could not be measured.
    pub gaps: u64,
    /// Why the contents of the folder itself are unknown.
    pub unreadable: Option<UnmeasuredReason>,
    /// Undust moved it to the Trash.
    gone: bool,
}

/// A file as the tree counts it.
pub(super) struct File {
    pub name: OsString,
    pub kind: Kind,
    pub bytes: Bytes,
}

/// What is directly in a folder, the largest first.
pub(super) struct Contents {
    pub folders: Vec<FolderId>,
    pub files: Vec<File>,
    /// Files that can no longer be listed: how many, and how large they were.
    pub unlisted: (u64, Bytes),
}

/// What takes up space in a folder.
///
/// Every byte counts for one place only, so the parts of a folder add up to the
/// folder. A file with several hard links, or data that APFS clones share, counts
/// where it comes first by path. So removing something can give back less than its
/// size here; [`super::LensTrash::plan`] knows how much.
pub struct SizeTree {
    root: PathBuf,
    folders: Vec<Folder>,
    children: Vec<FolderId>,
    /// What files with links or clones count for, by folder and name.
    shared: HashMap<FolderId, HashMap<OsString, Bytes>>,
    gaps: Vec<Gap>,
    walker: Walker,
    off_limits: OffLimits,
    clones_detected: bool,
}

/// What [`SizeTree::forget`] took out.
#[derive(Clone, Debug)]
pub struct Forgotten {
    id: NodeId,
    bytes: Bytes,
}

impl SizeTree {
    /// Measures everything in `root`, which can be any folder. Reads only. Set
    /// `off_limits` in the options to what Undust may not look into.
    pub fn scan(root: &Path, options: &WalkOptions) -> Result<Self, LensError> {
        let error = |source| ScanError::Root { root: root.to_path_buf(), source };
        // The path guard wants the real path.
        let real = fs::canonicalize(root).map_err(error)?;
        let options = WalkOptions { mounted_root: true, ..options.clone() };
        let found: Found = walk(&real, &PathSet::default(), &options).map_err(ScanError::from)?;
        Ok(found.into_tree(real, &options).map_err(error)?)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether APFS clones could be told apart from other files.
    pub fn clones_detected(&self) -> bool {
        self.clones_detected
    }

    /// What is missing from the sizes, by path.
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    /// What is missing only because Full Disk Access is, by whose data it is.
    pub fn skipped_areas(&self, home: &Path) -> Vec<ProtectedArea> {
        let unmeasured: Vec<_> = self
            .gaps
            .iter()
            .map(|gap| Unmeasured {
                rule_id: super::RULE_ID.into(),
                path: Some(gap.path.display().to_string()),
                reason: gap.reason,
            })
            .collect();
        skipped_areas(home, &unmeasured)
    }

    pub(super) fn off_limits(&self) -> &OffLimits {
        &self.off_limits
    }

    /// `None` if there is no such folder, or no longer.
    pub(super) fn get(&self, id: FolderId) -> Option<&Folder> {
        let mut at = id;
        loop {
            let folder = self.folders.get(at as usize).filter(|folder| !folder.gone)?;
            if at == ROOT {
                return self.folders.get(id as usize);
            }
            at = folder.parent;
        }
    }

    pub(super) fn name(&self, id: FolderId) -> &OsStr {
        if id == ROOT {
            self.root.file_name().unwrap_or(self.root.as_os_str())
        } else {
            &self.folders[id as usize].name
        }
    }

    /// The folders from the root to `id`, with their names.
    pub fn trail(&self, id: u32) -> Vec<(u32, String)> {
        let mut trail = Vec::new();
        let mut at = id;
        while let Some(folder) = self.get(at) {
            trail.push((at, self.name(at).to_string_lossy().into_owned()));
            if at == ROOT {
                break;
            }
            at = folder.parent;
        }
        trail.reverse();
        trail
    }

    /// Where something is. `None` if it is not, or not any more, in the tree.
    pub fn path(&self, id: &NodeId) -> Option<PathBuf> {
        self.get(id.folder)?;
        let mut names = Vec::new();
        let mut at = id.folder;
        while at != ROOT {
            let folder = &self.folders[at as usize];
            names.push(folder.name.as_os_str());
            at = folder.parent;
        }
        let mut path = self.root.clone();
        path.extend(names.iter().rev());
        if let Some(name) = &id.file {
            // A name with a slash would lead somewhere else.
            let mut parts = Path::new(name).components();
            match (parts.next(), parts.next()) {
                (Some(Component::Normal(only)), None) if only == name => path.push(only),
                _ => return None,
            }
        }
        Some(path)
    }

    pub(super) fn subfolders(&self, id: FolderId) -> impl Iterator<Item = FolderId> {
        let (start, end) = self.folders[id as usize].subfolders;
        let all = &self.children[start as usize..end as usize];
        all.iter().copied().filter(|&child| !self.folders[child as usize].gone)
    }

    /// The folders directly in a folder, the largest first, with name, size on the disk
    /// and whether all of it could be read. Lists nothing again.
    pub(crate) fn largest(&self, id: FolderId) -> Vec<(FolderId, String, u64, bool)> {
        let mut folders: Vec<_> = self
            .subfolders(id)
            .map(|id| {
                let folder = &self.folders[id as usize];
                let name = folder.name.to_string_lossy().into_owned();
                (id, name, folder.bytes.allocated, folder.gaps == 0)
            })
            .collect();
        folders.sort_by(|a, b| (Reverse(a.2), &a.1).cmp(&(Reverse(b.2), &b.1)));
        folders
    }

    /// Size on the disk of the whole tree, and whether all of it could be read.
    pub(crate) fn whole(&self) -> (u64, bool) {
        let root = &self.folders[ROOT as usize];
        (root.bytes.allocated, root.gaps == 0)
    }

    /// What is directly in a folder. Lists its files again.
    pub(super) fn contents(&self, id: FolderId, lister: &mut Lister) -> Contents {
        let folder = &self.folders[id as usize];
        let mut folders: Vec<FolderId> = self.subfolders(id).collect();
        // Things may have been forgotten since they were sorted.
        folders.sort_by(|&a, &b| {
            let key = |id: FolderId| {
                let folder = &self.folders[id as usize];
                (Reverse(folder.bytes.allocated), &folder.name)
            };
            key(a).cmp(&key(b))
        });

        let mut contents = Contents { folders, files: Vec::new(), unlisted: (0, Bytes::default()) };
        // Also keeps Undust out of folders that it could not or should not look into.
        if folder.own_files == 0 || folder.unreadable.is_some() {
            return contents;
        }
        let place = self.path(&NodeId::folder(id)).unwrap_or_default();
        let wanted = walk::Folder { path: place, id: folder.id, number: id };
        let Ok(listing) = lister.list(&wanted, self.walker) else {
            contents.unlisted = (folder.own_files, folder.own_bytes);
            return contents;
        };
        let shared = self.shared.get(&id);
        contents.files = listing
            .entries
            .into_iter()
            .filter(|entry| entry.kind != Kind::Folder && !entry.covered)
            .map(|entry| File {
                bytes: shared
                    .and_then(|shared| shared.get(&entry.name))
                    .copied()
                    .unwrap_or_else(|| Bytes::of(SharedFile::new(&entry))),
                kind: entry.kind,
                name: entry.name,
            })
            .collect();
        contents.files.sort_by(|a, b| {
            (Reverse(a.bytes.allocated), &a.name).cmp(&(Reverse(b.bytes.allocated), &b.name))
        });
        contents
    }

    /// Takes something out after it was moved away, without another scan. `bytes` is
    /// the size of a file; the tree knows that of folders.
    pub(super) fn forget(&mut self, id: &NodeId, bytes: Bytes) -> Option<Forgotten> {
        self.get(id.folder)?;
        let bytes = match &id.file {
            None if id.folder == ROOT => return None,
            None => self.folders[id.folder as usize].bytes,
            Some(name) => {
                let shared = self.shared.get(&id.folder).and_then(|shared| shared.get(name));
                shared.copied().unwrap_or(bytes)
            }
        };
        let forgotten = Forgotten { id: id.clone(), bytes };
        self.change(&forgotten, true);
        Some(forgotten)
    }

    /// Undoes [`SizeTree::forget`], for something that is back in its place.
    pub fn remember(&mut self, forgotten: &Forgotten) {
        self.change(forgotten, false);
    }

    fn change(&mut self, Forgotten { id, bytes }: &Forgotten, remove: bool) {
        let Some(folder) = self.folders.get_mut(id.folder as usize) else { return };
        let (files, folders, gaps) = if id.file.is_some() {
            if remove {
                folder.own_files = folder.own_files.saturating_sub(1);
                folder.own_bytes.remove(*bytes);
            } else {
                folder.own_files += 1;
                folder.own_bytes.add(*bytes);
            }
            (1, 0, 0)
        } else {
            if folder.gone == remove {
                return;
            }
            folder.gone = remove;
            (folder.files, folder.folders + 1, folder.gaps)
        };
        let mut at = id.folder;
        // A folder that is gone keeps its own numbers for when it comes back.
        let mut skip = id.file.is_none();
        loop {
            let folder = &mut self.folders[at as usize];
            if !std::mem::take(&mut skip) {
                if remove {
                    folder.bytes.remove(*bytes);
                    folder.files = folder.files.saturating_sub(files);
                    folder.folders = folder.folders.saturating_sub(folders);
                    folder.gaps = folder.gaps.saturating_sub(gaps);
                } else {
                    folder.bytes.add(*bytes);
                    folder.files += files;
                    folder.folders += folders;
                    folder.gaps += gaps;
                }
            }
            if at == ROOT {
                break;
            }
            at = folder.parent;
        }
    }
}

/// What the walk found, in no particular order.
#[derive(Default)]
pub(super) struct Found {
    folders: Vec<(FolderId, FoundFolder)>,
    /// One per folder with files: how many, and the size of those without links or
    /// clones.
    files: Vec<(FolderId, u64, Bytes)>,
    /// Files with links or clones.
    shared: Vec<SharedEntry>,
    gaps: Vec<(Option<FolderId>, PathBuf, UnmeasuredReason)>,
    unknown_sharing: bool,
}

struct FoundFolder {
    name: OsString,
    parent: Option<FolderId>,
    id: FileId,
    allocated: u64,
}

struct SharedEntry {
    folder: FolderId,
    name: OsString,
    id: FileId,
    file: SharedFile,
}

impl Sink for Found {
    fn add(&mut self, entry: &Entry, place: Place) {
        if entry.kind == Kind::Folder {
            return;
        }
        // Only a root that is no folder has no folder.
        let Some(folder) = place.folder else { return };
        self.unknown_sharing |= is_sharing_unknown(entry);
        // The contents of a folder come together, so it can only be the last one.
        if self.files.last().is_none_or(|last| last.0 != folder) {
            self.files.push((folder, 0, Bytes::default()));
        }
        let Some((_, files, bytes)) = self.files.last_mut() else { return };
        *files += 1;
        let file = SharedFile::new(entry);
        if entry.links > 1 || file.sharing.is_some() {
            let name = entry.name.clone();
            self.shared.push(SharedEntry { folder, name, id: entry.id, file });
        } else {
            bytes.add(Bytes::of(file));
        }
    }

    fn enter(&mut self, id: FolderId, folder: &Entry, place: Place) {
        let folder = FoundFolder {
            name: folder.name.clone(),
            parent: place.folder,
            id: folder.id,
            allocated: folder.allocated,
        };
        self.folders.push((id, folder));
    }

    fn gap(&mut self, path: PathBuf, reason: UnmeasuredReason, folder: Option<FolderId>) {
        self.gaps.push((folder, path, reason));
    }

    fn forbid(&mut self, _path: PathBuf) {}

    fn merge(&mut self, other: Self) {
        self.folders.extend(other.folders);
        self.files.extend(other.files);
        self.shared.extend(other.shared);
        self.gaps.extend(other.gaps);
        self.unknown_sharing |= other.unknown_sharing;
    }
}

impl Found {
    pub fn into_tree(mut self, root: PathBuf, options: &WalkOptions) -> io::Result<SizeTree> {
        if self.folders.is_empty() {
            // It cannot be read at all, is not a folder, or is gone.
            return Err(match self.gaps.first() {
                Some((_, _, UnmeasuredReason::PermissionDenied)) => {
                    io::ErrorKind::PermissionDenied.into()
                }
                Some((_, _, reason)) => io::Error::other(reason.label()),
                None => io::ErrorKind::NotADirectory.into(),
            });
        }
        // Every number is used once, so afterwards a folder is at its number.
        self.folders.sort_unstable_by_key(|(id, _)| *id);
        let mut folders: Vec<Folder> = self
            .folders
            .into_iter()
            .map(|(_, folder)| Folder {
                name: folder.name,
                parent: folder.parent.unwrap_or(ROOT),
                id: folder.id,
                subfolders: (0, 0),
                own_files: 0,
                own_bytes: Bytes::default(),
                bytes: Bytes { logical: 0, allocated: folder.allocated },
                files: 0,
                folders: 0,
                gaps: 0,
                unreadable: None,
                gone: false,
            })
            .collect();
        let mut children = group_by_parent(&mut folders);

        let mut shared: HashMap<FolderId, HashMap<OsString, Bytes>> = HashMap::new();
        for (entry, bytes) in settle(self.shared, &folders, &children) {
            folders[entry.folder as usize].own_bytes.add(bytes);
            shared.entry(entry.folder).or_default().insert(entry.name, bytes);
        }
        for (folder, files, bytes) in self.files {
            let folder = &mut folders[folder as usize];
            folder.own_files += files;
            folder.own_bytes.add(bytes);
        }
        let mut gaps = Vec::new();
        for (folder, path, reason) in self.gaps {
            let folder = folder.unwrap_or(ROOT);
            folders[folder as usize].gaps += 1;
            gaps.push(Gap { path, reason, folder });
        }
        gaps.sort_by(|a, b| a.path.cmp(&b.path));

        // A folder comes after the one it is in, so backwards everything is complete
        // before it is added to its parent.
        for at in (0..folders.len()).rev() {
            let folder = &mut folders[at];
            folder.bytes.add(folder.own_bytes);
            folder.files += folder.own_files;
            let (parent, bytes) = (folder.parent as usize, folder.bytes);
            let (files, inside, missing) = (folder.files, folder.folders + 1, folder.gaps);
            if at != ROOT as usize {
                let parent = &mut folders[parent];
                parent.bytes.add(bytes);
                parent.files += files;
                parent.folders += inside;
                parent.gaps += missing;
            }
        }
        children.shrink_to_fit();
        let mut tree = SizeTree {
            root,
            folders,
            children,
            shared,
            gaps,
            walker: options.walker,
            off_limits: options.off_limits.clone(),
            clones_detected: cfg!(target_os = "macos") && !self.unknown_sharing,
        };
        for i in 0..tree.gaps.len() {
            let gap = &tree.gaps[i];
            if tree.path(&NodeId::folder(gap.folder)).as_ref() == Some(&gap.path) {
                tree.folders[gap.folder as usize].unreadable = Some(gap.reason);
            }
        }
        Ok(tree)
    }
}

/// Lists the folders by the one they are in, and tells each where its part starts and
/// ends.
fn group_by_parent(folders: &mut [Folder]) -> Vec<FolderId> {
    let mut counts = vec![0u32; folders.len()];
    for folder in folders.iter().skip(1) {
        counts[folder.parent as usize] += 1;
    }
    let mut start = 0;
    for (folder, count) in folders.iter_mut().zip(&counts) {
        // The end moves on while the children are filled in below.
        folder.subfolders = (start, start);
        start += count;
    }
    let mut children = vec![ROOT; folders.len().saturating_sub(1)];
    for id in 1..folders.len() {
        let parent = folders[id].parent as usize;
        let end = &mut folders[parent].subfolders.1;
        children[*end as usize] = id as FolderId;
        *end += 1;
    }
    children
}

/// Decides where files with several links or clones count, the same way as
/// [`crate::measure::Meter`] does for a whole item: a file once, and data that clones
/// share once.
fn settle(
    mut entries: Vec<SharedEntry>,
    folders: &[Folder],
    children: &[FolderId],
) -> Vec<(SharedEntry, Bytes)> {
    if entries.is_empty() {
        return Vec::new();
    }
    // The first by path gets it, so that every scan gives the same answer.
    let rank = ranks(folders, children);
    entries.sort_by(|a, b| {
        let key = |e: &SharedEntry| rank[e.folder as usize];
        key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
    });

    let mut seen = HashSet::new();
    let mut counted = vec![Bytes::default(); entries.len()];
    // The first file of each group of clones, and the most that one of them shares.
    let mut groups: HashMap<(u64, u64), (usize, u64)> = HashMap::new();
    for (i, entry) in entries.iter().enumerate() {
        if !seen.insert(entry.id) {
            continue;
        }
        let file = &entry.file;
        counted[i] = Bytes::of(*file);
        if let Some(sharing) = file.sharing.filter(|sharing| sharing.clone_id != 0) {
            counted[i].allocated = private(file);
            let common = file.allocated - private(file);
            let group = groups.entry((entry.id.0, sharing.clone_id)).or_insert((i, 0));
            group.1 = group.1.max(common);
        }
    }
    for (first, common) in groups.into_values() {
        counted[first].allocated += common;
    }
    entries.into_iter().zip(counted).collect()
}

/// The position of every folder when they are listed by path.
fn ranks(folders: &[Folder], children: &[FolderId]) -> Vec<u32> {
    let mut ranks = vec![0; folders.len()];
    let mut next = 0;
    let mut stack = vec![ROOT];
    while let Some(id) = stack.pop() {
        ranks[id as usize] = next;
        next += 1;
        let (start, end) = folders[id as usize].subfolders;
        let mut inside = children[start as usize..end as usize].to_vec();
        let name = |id: &FolderId| -> &OsStr { &folders[*id as usize].name };
        inside.sort_unstable_by(|a, b| name(b).cmp(name(a)));
        stack.extend(inside);
    }
    ranks
}
