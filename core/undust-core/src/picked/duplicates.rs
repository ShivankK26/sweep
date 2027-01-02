//! Files with the same content.
//!
//! The usual funnel, so that most files are never opened: files of the same length, then
//! those that also start and end the same, and only then the whole content (BLAKE3).
//!
//! Hard links and APFS clones have the same content too, but use the same storage.
//! Removing one of two clones gives back nothing. So files that share their storage are
//! one *copy*, and only files with at least two copies are listed.
//!
//! TODO: similar images (a perceptual hash). That needs decoders for JPEG, HEIC and
//! others, which are large dependencies and read untrusted files. On a Mac, ImageIO and
//! Vision can do it. Similar is not equal, so nothing may be selected for the user there.

use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use serde::Serialize;

use super::find::{FindError, FoundFile, Gap, Places, is_same, list_files};
use crate::{
    CancelToken, Catalog, PathGuard, ScanError, disk,
    guard::path_key,
    lens::trash::Limits,
    measure::{reason_for, reclaimable},
    walk::{Entry, FileId, WalkOptions, entry_of},
};

/// How much of the start and of the end of a file is compared first.
const PART: u64 = 16 * 1024;
const BUFFER: usize = 256 * 1024;

#[derive(Clone, Debug, Default)]
pub struct DuplicateOptions {
    pub folders: Vec<PathBuf>,
    /// Smaller files are not looked at. Empty ones never are.
    pub min_bytes: u64,
    pub walk: WalkOptions,
    pub progress: CompareProgress,
}

/// How far the comparison is, for another thread to look at. Clones share the numbers.
#[derive(Clone, Debug, Default)]
pub struct CompareProgress(Arc<(AtomicU64, AtomicU64)>);

impl CompareProgress {
    /// Bytes read so far, and how many there are to read at most. Both are 0 while the
    /// files are still being listed.
    pub fn bytes(&self) -> (u64, u64) {
        (self.0.0.load(Ordering::Relaxed), self.0.1.load(Ordering::Relaxed))
    }

    fn begin(&self, total: u64) {
        self.0.0.store(0, Ordering::Relaxed);
        self.0.1.store(total, Ordering::Relaxed);
    }

    fn add(&self, bytes: u64) {
        self.0.0.fetch_add(bytes, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct DuplicateReport {
    #[serde(flatten)]
    pub places: Places,
    /// What comes back at least if one copy per group stays.
    pub reclaimable_bytes: u64,
    /// Sets of equal files that already share their storage, so there is nothing to
    /// gain. Not in `groups`.
    pub sharing_already: u64,
    /// The most to gain first.
    pub groups: Vec<DuplicateGroup>,
}

/// Files with the same content, and at least two copies of it.
#[derive(Clone, Debug, Serialize)]
pub struct DuplicateGroup {
    /// Length of each file.
    pub logical_bytes: u64,
    /// BLAKE3 of the content.
    pub hash: String,
    /// What comes back at least if one copy stays, whichever it is.
    pub reclaimable_bytes: u64,
    /// By path.
    pub files: Vec<Duplicate>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Duplicate {
    /// Files of a group with the same number share their storage: they are hard links or
    /// clones of each other. Counts from 0.
    pub copy: usize,
    #[serde(flatten)]
    pub file: FoundFile,
}

/// Which file of a group stays when Undust selects the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keep {
    /// By the time of the last change of the content.
    Newest,
    Oldest,
    /// All files in this folder stay. Groups without a file in there are left alone.
    InFolder(PathBuf),
}

impl DuplicateReport {
    /// What would go if one copy per group stays. A suggestion for the user, not a
    /// permission.
    pub fn suggest(&self, keep: &Keep) -> Vec<&Path> {
        self.groups.iter().flat_map(|group| group.suggest(keep)).collect()
    }
}

impl DuplicateGroup {
    /// See [`DuplicateReport::suggest`]. Leaves files alone that share their storage with
    /// one that stays, because removing those gives nothing back.
    pub fn suggest(&self, keep: &Keep) -> Vec<&Path> {
        let staying: Vec<usize> = match keep {
            // Of several with the same time, the first by path.
            Keep::Newest => {
                self.files.iter().rev().max_by_key(|f| f.file.entry.modified).into_iter().collect()
            }
            Keep::Oldest => {
                self.files.iter().min_by_key(|f| f.file.entry.modified).into_iter().collect()
            }
            Keep::InFolder(folder) => {
                self.files.iter().filter(|f| is_in(&f.file.path, folder)).collect::<Vec<_>>()
            }
        }
        .into_iter()
        .map(|f| f.copy)
        .collect();
        if staying.is_empty() {
            return Vec::new();
        }
        let goes = |f: &&Duplicate| f.file.kept_because.is_none() && !staying.contains(&f.copy);
        self.files.iter().filter(goes).map(|f| f.file.path.as_path()).collect()
    }
}

fn is_in(path: &Path, folder: &Path) -> bool {
    match (path_key(path), path_key(folder)) {
        (Ok(path), Ok(folder)) => path.len() > folder.len() && path.starts_with(&folder),
        _ => false,
    }
}

/// Finds files with the same content. Only reads.
///
/// `catalog` has to be the whole one: its tier 4 rules say what has to stay.
pub fn find_duplicates(
    guard: &PathGuard,
    catalog: &Catalog,
    options: &DuplicateOptions,
) -> Result<DuplicateReport, FindError> {
    let (mut places, files) =
        list_files(guard, &options.folders, options.min_bytes, &options.walk)?;
    let mut by_size: BTreeMap<u64, Vec<File>> = BTreeMap::new();
    for file in files {
        by_size.entry(file.1.logical).or_default().push(file);
    }

    let mut funnel = Funnel {
        cancel: &options.walk.cancel,
        progress: &options.progress,
        threads: options.walk.threads.get(),
        sharing_already: 0,
        gaps: Vec::new(),
    };
    let mut sets = funnel.candidates(by_size.into_values().map(|files| Set { hash: None, files }));
    for part in [Part::Ends, Part::Whole] {
        let split = funnel.split(sets, part)?;
        sets = funnel.candidates(split);
    }

    let limits = Limits::new(guard, catalog, &options.walk.off_limits)?;
    let mut groups: Vec<_> = sets.into_iter().map(|set| set.into_group(&limits)).collect();
    groups.sort_by(|a, b| {
        let key = |group: &DuplicateGroup| {
            let extra = group.files.len() as u64 - 1;
            (group.reclaimable_bytes, group.logical_bytes.saturating_mul(extra))
        };
        key(b).cmp(&key(a)).then_with(|| a.files[0].file.path.cmp(&b.files[0].file.path))
    });
    places.unmeasured.append(&mut funnel.gaps);
    places.unmeasured.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(DuplicateReport {
        places,
        reclaimable_bytes: groups.iter().map(|group| group.reclaimable_bytes).sum(),
        sharing_already: funnel.sharing_already,
        groups,
    })
}

type File = (PathBuf, Entry);

/// Files that may have the same content, as far as is known.
struct Set {
    /// Of the whole content, once that was read.
    hash: Option<blake3::Hash>,
    files: Vec<File>,
}

impl Set {
    fn into_group(self, limits: &Limits) -> DuplicateGroup {
        let mut numbers: HashMap<Storage, usize> = HashMap::new();
        let mut copies: Vec<Vec<&Entry>> = Vec::new();
        let mut copy_of = Vec::new();
        for (_, entry) in &self.files {
            let number = *numbers.entry(Storage::of(entry)).or_insert(copies.len());
            if number == copies.len() {
                copies.push(Vec::new());
            }
            copies[number].push(entry);
            copy_of.push(number);
        }
        // One copy stays. Nobody knows yet which, so assume the one with the most to gain.
        let gains: Vec<u64> = copies.into_iter().map(reclaimable).collect();
        let most = gains.iter().max().copied().unwrap_or(0);
        DuplicateGroup {
            logical_bytes: self.files.first().map_or(0, |(_, entry)| entry.logical),
            hash: self.hash.map(|hash| hash.to_hex().to_string()).unwrap_or_default(),
            reclaimable_bytes: gains.iter().sum::<u64>() - most,
            files: self
                .files
                .into_iter()
                .zip(copy_of)
                .map(|((path, entry), copy)| Duplicate {
                    copy,
                    file: FoundFile::new(path, entry, limits),
                })
                .collect(),
        }
    }
}

/// What two files have in common if they use the same blocks on the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Storage {
    /// Hard links.
    File(FileId),
    /// A volume, and the number that all clones of a file share.
    Clones(u64, u64),
}

impl Storage {
    fn of(entry: &Entry) -> Self {
        match entry.sharing {
            Some(sharing) if sharing.shared && sharing.clone_id != 0 => {
                Self::Clones(entry.id.0, sharing.clone_id)
            }
            _ => Self::File(entry.id),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The first and the last [`PART`]. All of a short file.
    Ends,
    Whole,
}

struct Funnel<'a> {
    cancel: &'a CancelToken,
    progress: &'a CompareProgress,
    threads: usize,
    sharing_already: u64,
    gaps: Vec<Gap>,
}

impl Funnel<'_> {
    /// Drops what cannot be duplicates any more, before anything is read for it.
    fn candidates(&mut self, sets: impl IntoIterator<Item = Set>) -> Vec<Set> {
        let mut left = Vec::new();
        for set in sets {
            let mut storage = set.files.iter().map(|(_, entry)| Storage::of(entry));
            let first = storage.next();
            if storage.any(|other| Some(other) != first) {
                left.push(set);
            } else if set.files.len() > 1 {
                self.sharing_already += 1;
            }
        }
        left
    }

    /// Reads this part of every file and splits the sets by it.
    fn split(&mut self, sets: Vec<Set>, part: Part) -> Result<Vec<Set>, ScanError> {
        // Hard links are one file and are read once.
        let mut files: HashMap<FileId, &File> = HashMap::new();
        for set in sets.iter().filter(|set| set.hash.is_none()) {
            for file in &set.files {
                files.entry(file.1.id).or_insert(file);
            }
        }
        let files: Vec<&File> = files.into_values().collect();
        if part == Part::Whole {
            self.progress.begin(files.iter().map(|(_, entry)| entry.logical).sum());
        }
        let hashes = self.read_all(&files, part);
        if self.cancel.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        let hashes: HashMap<FileId, io::Result<blake3::Hash>> =
            files.iter().map(|(_, entry)| entry.id).zip(hashes).collect();

        let mut split = Vec::new();
        for set in sets {
            if set.hash.is_some() {
                split.push(set);
                continue;
            }
            let mut by_hash: BTreeMap<[u8; 32], Vec<File>> = BTreeMap::new();
            for (path, entry) in set.files {
                match &hashes[&entry.id] {
                    Ok(hash) => by_hash.entry(*hash.as_bytes()).or_default().push((path, entry)),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => self.gaps.push(Gap { path, reason: reason_for(e) }),
                }
            }
            split.extend(by_hash.into_iter().map(|(hash, files)| {
                let was_whole = part == Part::Whole || files[0].1.logical <= 2 * PART;
                Set { hash: was_whole.then(|| blake3::Hash::from_bytes(hash)), files }
            }));
        }
        Ok(split)
    }

    /// In the order of `files`. Uses only threads of its own, see [`leave_no_trace`].
    fn read_all(&self, files: &[&File], part: Part) -> Vec<io::Result<blake3::Hash>> {
        let next = AtomicUsize::new(0);
        let work = || {
            leave_no_trace();
            let mut buffer = vec![0; BUFFER];
            let mut done = Vec::new();
            while let Some((path, entry)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                done.push((entry.id, self.read(path, entry, part, &mut buffer)));
            }
            done
        };
        let mut hashes: HashMap<FileId, io::Result<blake3::Hash>> = HashMap::new();
        std::thread::scope(|scope| {
            let threads: Vec<_> =
                (0..self.threads.min(files.len())).map(|_| scope.spawn(work)).collect();
            for thread in threads {
                match thread.join() {
                    Ok(done) => hashes.extend(done),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
        });
        let missing = || Err(io::Error::other("it was not read"));
        files.iter().map(|(_, entry)| hashes.remove(&entry.id).unwrap_or_else(missing)).collect()
    }

    /// Fails if the file is not, or not all the time, the one that was listed.
    fn read(
        &self,
        path: &Path,
        listed: &Entry,
        part: Part,
        buffer: &mut [u8],
    ) -> io::Result<blake3::Hash> {
        let mut file = disk::open_file_to_read(path)?;
        let check = |file: &fs::File| match is_same(&entry_of(file)?, listed) {
            true => Ok(()),
            false => Err(io::Error::other("it changed")),
        };
        check(&file)?;
        let mut hasher = blake3::Hasher::new();
        if part == Part::Ends && listed.logical > 2 * PART {
            self.feed(&mut file, PART, &mut hasher, buffer)?;
            file.seek(SeekFrom::End(-(PART as i64)))?;
            self.feed(&mut file, PART, &mut hasher, buffer)?;
        } else {
            self.feed(&mut file, listed.logical, &mut hasher, buffer)?;
        }
        if part == Part::Whole {
            self.progress.add(listed.logical);
        }
        check(&file)?;
        Ok(hasher.finalize())
    }

    /// Hashes exactly `length` bytes.
    fn feed(
        &self,
        file: &mut fs::File,
        mut length: u64,
        hasher: &mut blake3::Hasher,
        buffer: &mut [u8],
    ) -> io::Result<()> {
        while length > 0 {
            if self.cancel.is_cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let most = buffer.len().min(usize::try_from(length).unwrap_or(usize::MAX));
            file.read_exact(&mut buffer[..most])?;
            hasher.update(&buffer[..most]);
            length -= most as u64;
        }
        Ok(())
    }
}

/// For this thread, reading a file does not count as opening it, which would spoil the
/// list of files that were not opened for long. And macOS fails instead of downloading a
/// file that it moved to iCloud just now. If macOS does not know one of these settings,
/// it does what it always does.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(crate) fn leave_no_trace() {
    // From <sys/resource.h>; not in the libc crate.
    const IOPOL_TYPE_VFS_ATIME_UPDATES: libc::c_int = 2;
    const IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES: libc::c_int = 3;
    const IOPOL_SCOPE_THREAD: libc::c_int = 1;
    const OFF: libc::c_int = 1;
    unsafe extern "C" {
        fn setiopolicy_np(
            kind: libc::c_int,
            scope: libc::c_int,
            policy: libc::c_int,
        ) -> libc::c_int;
    }
    for kind in [IOPOL_TYPE_VFS_ATIME_UPDATES, IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES] {
        // SAFETY: takes plain numbers and changes only how this thread reads files.
        unsafe { setiopolicy_np(kind, IOPOL_SCOPE_THREAD, OFF) };
    }
}

/// `disk.rs` asks for that when it opens a file.
#[cfg(not(target_os = "macos"))]
pub(crate) fn leave_no_trace() {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walk::{Kind, Sharing};

    const MB: u64 = 1 << 20;

    /// A file of 10 MB. With a clone id it shares all its blocks with this many others.
    fn file(inode: u64, clones: Option<(u64, u32)>) -> File {
        let sharing = Sharing {
            shared: clones.is_some(),
            private: if clones.is_some() { 0 } else { 10 * MB },
            clone_id: clones.map_or(inode, |(id, _)| id),
            clones: clones.map(|(_, count)| count),
        };
        let entry = Entry {
            name: "x".into(),
            kind: Kind::File,
            id: (1, inode),
            mode: 0o644,
            links: 1,
            logical: 10 * MB,
            allocated: 10 * MB,
            modified: (0, 0),
            changed: (0, 0),
            accessed: None,
            cloud_only: false,
            covered: false,
            sharing: Some(sharing),
        };
        (format!("/home/alex/{inode}").into(), entry)
    }

    fn candidates(files: Vec<File>) -> (usize, u64) {
        let mut funnel = Funnel {
            cancel: &CancelToken::default(),
            progress: &CompareProgress::default(),
            threads: 1,
            sharing_already: 0,
            gaps: Vec::new(),
        };
        (funnel.candidates([Set { hash: None, files }]).len(), funnel.sharing_already)
    }

    #[test]
    fn clones_alone_are_no_duplicates() {
        assert_eq!(candidates(vec![file(1, None)]), (0, 0));
        assert_eq!(candidates(vec![file(1, None), file(2, None)]), (1, 0));
        assert_eq!(candidates(vec![file(1, Some((7, 2))), file(2, Some((7, 2)))]), (0, 1));
        assert_eq!(candidates(vec![file(1, Some((7, 1))), file(2, Some((8, 1)))]), (1, 0));
    }

    #[test]
    fn what_a_group_gives_back_is_never_too_high() {
        let guard = PathGuard::lexical(Path::new("/home/alex")).unwrap();
        let catalog = Catalog::embedded().unwrap();
        let limits = Limits::new(&guard, &catalog, &Default::default()).unwrap();
        let group = |files: Vec<File>| {
            let group = Set { hash: None, files }.into_group(&limits);
            let copies: Vec<_> = group.files.iter().map(|f| f.copy).collect();
            (copies, group.reclaimable_bytes / MB)
        };
        let clone = |inode| file(inode, Some((7, 2)));
        assert_eq!(group(vec![file(1, None), file(2, None), file(3, None)]), (vec![0, 1, 2], 20));
        assert_eq!(group(vec![clone(1), file(2, None), clone(3)]), (vec![0, 1, 0], 10));
        // Another clone is somewhere else, so removing this one may give back nothing.
        assert_eq!(group(vec![clone(1), file(2, None)]), (vec![0, 1], 0));
    }
}
