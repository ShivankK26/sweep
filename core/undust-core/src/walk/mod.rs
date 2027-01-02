//! Walks a folder tree and measures it. Reads metadata only.
//!
//! * Folders are shared out between a fixed number of threads.
//! * Symbolic links are never followed, and other volumes are reported instead
//!   of entered unless [`WalkOptions::cross_volumes`] is set.
//! * What cannot be read becomes a gap in the result, never an error or a zero.
//!
//! There are two ways to list a folder, see [`Walker`]. Everything else is
//! shared, so both give the same result.
//!
//! The walk knows nothing about rules or the path guard, and what it returns are
//! sizes, not paths to act on. Only [`crate::PathGuard`] makes those.

#[cfg(target_os = "macos")]
mod bulk;
mod portable;
#[cfg(test)]
mod tests;

pub(crate) use self::portable::{entry_at, entry_of};

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    num::NonZeroUsize,
    os::{fd::AsFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
};

use crate::{
    PathGuard,
    access::OffLimits,
    disk,
    measure::{Meter, reason_for},
    pattern::PathSet,
    scan::UnmeasuredReason,
};

/// More threads than this mostly wait for the same locks in the kernel.
const MAX_THREADS: usize = 8;

/// Threads also wait for the disk, so more than one per core pays off.
const THREADS_PER_CORE: usize = 2;

/// Folders to walk before starting threads. Most items are smaller than this and
/// done sooner than a thread starts.
const FOLDERS_BEFORE_THREADS: usize = 32;

/// How folders are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Walker {
    /// `getattrlistbulk` on macOS: names and metadata of many files per call.
    /// A folder where that fails is listed the portable way. Elsewhere the same
    /// as [`Walker::Portable`].
    #[default]
    Fast,
    /// `readdir`, then one `stat` per file.
    Portable,
}

/// Stops a scan from another thread. Clones share the same switch.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// The walk was stopped with a [`CancelToken`]. There is no partial result,
/// because it would look like a small folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("cancelled")]
pub struct Cancelled;

/// How far a walk is, for another thread to look at. Clones share the same
/// numbers. They only go up.
#[derive(Clone, Debug, Default)]
pub struct Progress(Arc<Counters>);

#[derive(Debug, Default)]
struct Counters {
    items: AtomicU64,
    allocated: AtomicU64,
}

impl Progress {
    /// Files and folders seen so far.
    pub fn items(&self) -> u64 {
        self.0.items.load(Ordering::Relaxed)
    }

    /// Their size on the disk. Shared data is counted more than once here.
    pub fn allocated_bytes(&self) -> u64 {
        self.0.allocated.load(Ordering::Relaxed)
    }

    fn add(&self, items: u64, allocated: u64) {
        self.0.items.fetch_add(items, Ordering::Relaxed);
        self.0.allocated.fetch_add(allocated, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug)]
pub struct WalkOptions {
    pub walker: Walker,
    pub threads: NonZeroUsize,
    /// Also measure other volumes that are mounted inside.
    pub cross_volumes: bool,
    /// Folders not to enter, because macOS would refuse or ask the user.
    pub off_limits: OffLimits,
    /// Measure the root even if it is a mount point itself. For a place that the
    /// user picked, not for one that a rule found.
    pub mounted_root: bool,
    /// Set for finding files that the user may pick, otherwise `None`.
    pub picks: Option<PickFilter>,
    /// Left out of the result, as if they did not exist.
    pub excluded: Excluded,
    pub cancel: CancelToken,
    pub progress: Progress,
}

impl Default for WalkOptions {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        let threads = cores.saturating_mul(THREADS_PER_CORE).min(MAX_THREADS);
        Self {
            walker: Walker::default(),
            threads: NonZeroUsize::new(threads).unwrap_or(NonZeroUsize::MIN),
            cross_volumes: false,
            off_limits: OffLimits::default(),
            mounted_root: false,
            picks: None,
            excluded: Excluded::default(),
            cancel: CancelToken::default(),
            progress: Progress::default(),
        }
    }
}

/// Leaves out what the user cannot pick anyway, see [`crate::picked`].
#[derive(Clone, Debug)]
pub struct PickFilter {
    /// Folders in which its guard for picks refuses everything are not entered.
    pub guard: PathGuard,
    /// Smaller files are left out.
    pub min_size: u64,
}

/// Files and folders that a walk leaves out, for measuring the rest of a folder. Known
/// by device and inode, so it does not matter how their paths are written.
#[derive(Clone, Debug, Default)]
pub struct Excluded(Arc<HashSet<FileId>>);

impl Excluded {
    /// What is at these paths now. A link is itself, not what it points to.
    pub(crate) fn new<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Self {
        let ids = paths.into_iter().filter_map(|path| fs::symlink_metadata(path).ok());
        Self(Arc::new(ids.map(|meta| (meta.dev(), meta.ino())).collect()))
    }

    pub(crate) fn contains(&self, id: FileId) -> bool {
        !self.0.is_empty() && self.0.contains(&id)
    }
}

/// What [`tree_size`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeSize {
    /// Everything that is not a folder.
    pub files: u64,
    /// Includes the root.
    pub folders: u64,
    /// See [`crate::scan::Item`] for the three sizes.
    pub logical: u64,
    pub allocated: u64,
    pub reclaimable: u64,
    /// Whether APFS clones could be told apart from other files.
    pub clones_detected: bool,
    /// What could not be measured, by path.
    pub gaps: Vec<(PathBuf, UnmeasuredReason)>,
}

/// Measures one folder or file.
pub fn tree_size(root: &Path, options: &WalkOptions) -> Result<TreeSize, Cancelled> {
    let m = Meter::new(options.clone()).measure(root, &PathSet::default())?;
    Ok(TreeSize {
        files: m.files,
        folders: m.folders,
        logical: m.logical,
        allocated: m.allocated,
        reclaimable: m.reclaimable,
        clones_detected: m.clones_detected,
        gaps: m.gaps,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    File,
    Folder,
    /// Links, sockets, devices.
    Other,
}

/// Unique file identity: (device, inode).
pub(crate) type FileId = (u64, u64);

/// Metadata of one file or folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub name: OsString,
    pub kind: Kind,
    pub id: FileId,
    /// Permission bits.
    pub mode: u32,
    pub links: u64,
    /// Length of the content.
    pub logical: u64,
    pub allocated: u64,
    /// Seconds and nanoseconds since 1970.
    pub modified: (i64, i64),
    pub changed: (i64, i64),
    /// When a file was last read. `None` for folders, because looking at them counts too.
    pub accessed: Option<(i64, i64)>,
    /// In the cloud only. Listing such a folder would download it.
    pub cloud_only: bool,
    /// This is what is under a mount point or firmlink, not what shows up there.
    pub covered: bool,
    /// `None` if the system does not tell.
    pub sharing: Option<Sharing>,
}

/// How a file shares its data with APFS clones of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sharing {
    /// Whether other files or snapshots may use the same data.
    pub shared: bool,
    /// Bytes nothing else uses.
    pub private: u64,
    /// The same for files that are full clones of each other.
    pub clone_id: u64,
    /// Files with exactly the same data on the whole volume, including this one.
    /// Clones that were changed since are not counted.
    pub clones: Option<u32>,
}

/// The number of a folder within one walk. The root is 0, every number is used, and
/// a folder has a higher one than the folder it is in.
pub(crate) type FolderId = u32;

/// Where the walk found something.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    /// `None` for the root.
    pub folder: Option<FolderId>,
    /// Knows the path of the folder.
    pub hasher: &'a DefaultHasher,
}

/// Takes in what a walk finds. Every thread has its own, so the order of calls means
/// nothing, except that the contents of a folder come together.
pub(crate) trait Sink: Default + Send {
    /// A file or folder.
    fn add(&mut self, entry: &Entry, place: Place);

    /// Follows [`Sink::add`] for a folder.
    fn enter(&mut self, _id: FolderId, _folder: &Entry, _place: Place) {}

    /// Something that could not be measured. `folder` is the unreadable folder
    /// itself, or the one that contains `path`.
    fn gap(&mut self, path: PathBuf, reason: UnmeasuredReason, folder: Option<FolderId>);

    /// A folder that a [`PickFilter`] kept the walk out of.
    fn left_out(&mut self, _folder: PathBuf) {}

    /// A path that the rule must never touch.
    fn forbid(&mut self, path: PathBuf);

    fn merge(&mut self, other: Self);
}

/// Contents of a folder. Files that vanished in the meantime are left out.
#[derive(Default)]
pub(crate) struct Listing {
    pub entries: Vec<Entry>,
    failed: Vec<(OsString, io::Error)>,
}

impl Listing {
    /// Whether nothing about its entries is missing.
    pub fn is_complete(&self) -> bool {
        self.failed.is_empty()
    }
}

/// Notices when a folder reports the same name again. macOS 15 can repeat
/// entries without end on some network volumes.
#[derive(Default)]
struct RepeatGuard(HashSet<u64>);

impl RepeatGuard {
    fn check(&mut self, name: &OsStr) -> io::Result<()> {
        let mut hasher = DefaultHasher::new();
        name.hash(&mut hasher);
        if self.0.insert(hasher.finish()) {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::InvalidData, "the folder lists a name twice"))
        }
    }
}

/// A folder to list.
pub(crate) struct Folder {
    pub path: PathBuf,
    /// What has to be at `path`.
    pub id: FileId,
    pub number: FolderId,
}

struct Walk<'a> {
    options: &'a WalkOptions,
    never_touch: &'a PathSet,
    /// Those that can come up in this walk.
    off_limits: OffLimits,
    queue: Mutex<Queue>,
    more: Condvar,
    /// Copy of `Queue::waiting` that can be read without the lock.
    hungry: AtomicUsize,
    next_number: AtomicU32,
    /// Folders entered so far, only kept when crossing volumes: the same volume
    /// can be mounted twice, even inside itself.
    entered: Mutex<HashSet<FileId>>,
}

#[derive(Default)]
struct Queue {
    folders: Vec<Folder>,
    /// Threads in total, and those with nothing to do.
    workers: usize,
    waiting: usize,
    done: bool,
}

/// Walks `root` and gives everything in it to a [`Sink`].
pub(crate) fn walk<S: Sink>(
    root: &Path,
    never_touch: &PathSet,
    options: &WalkOptions,
) -> Result<S, Cancelled> {
    let walk = Walk::new(root, never_touch, options);
    let mut sink = S::default();
    let mut folders = Vec::new();
    walk.root(root, &mut sink, &mut folders);

    let mut lister = Lister::default();
    let mut listed = 0;
    let threads = options.threads.get();
    while threads == 1 || listed < FOLDERS_BEFORE_THREADS {
        let Some(folder) = folders.pop().filter(|_| !options.cancel.is_cancelled()) else { break };
        walk.folder(folder, &mut lister, &mut sink, &mut folders);
        listed += 1;
    }
    if !folders.is_empty() && !options.cancel.is_cancelled() {
        *lock(&walk.queue) = Queue { folders, workers: threads, ..Default::default() };
        std::thread::scope(|scope| {
            let mut helpers = Vec::new();
            // This thread works too, so everything also gets done without helpers.
            for _ in 1..threads {
                let work = || walk.work::<S>(&mut Lister::default());
                match std::thread::Builder::new().spawn_scoped(scope, work) {
                    Ok(helper) => helpers.push(helper),
                    Err(_) => lock(&walk.queue).workers -= 1,
                }
            }
            sink.merge(walk.work(&mut lister));
            for thread in helpers {
                match thread.join() {
                    Ok(part) => sink.merge(part),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
        });
    }
    if options.cancel.is_cancelled() { Err(Cancelled) } else { Ok(sink) }
}

/// The same with this thread alone. `None` if there are more folders than that: then
/// [`walk`] is the better way.
pub(crate) fn walk_small<S: Sink>(
    root: &Path,
    never_touch: &PathSet,
    options: &WalkOptions,
    max_folders: usize,
) -> Result<Option<S>, Cancelled> {
    // What is given up on is seen again, and has to count once.
    let progress = Progress::default();
    let alone = WalkOptions { progress: progress.clone(), ..options.clone() };
    let walk = Walk::new(root, never_touch, &alone);
    let mut sink = S::default();
    let mut folders = Vec::new();
    walk.root(root, &mut sink, &mut folders);
    let mut lister = Lister::default();
    let mut listed = 0;
    while let Some(folder) = folders.pop() {
        if options.cancel.is_cancelled() {
            return Err(Cancelled);
        }
        if listed == max_folders {
            return Ok(None);
        }
        walk.folder(folder, &mut lister, &mut sink, &mut folders);
        listed += 1;
    }
    options.progress.add(progress.items(), progress.allocated_bytes());
    Ok(Some(sink))
}

/// A panic elsewhere does not make the data unusable, and it is passed on anyway.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<'a> Walk<'a> {
    fn new(root: &Path, never_touch: &'a PathSet, options: &'a WalkOptions) -> Self {
        Self {
            options,
            never_touch,
            off_limits: options.off_limits.within(root),
            queue: Mutex::default(),
            more: Condvar::new(),
            hungry: AtomicUsize::new(0),
            next_number: AtomicU32::new(0),
            entered: Mutex::default(),
        }
    }

    fn root(&self, path: &Path, sink: &mut impl Sink, folders: &mut Vec<Folder>) {
        if self.never_touch.matches(path) {
            sink.forbid(path.to_path_buf());
        }
        let entry = match portable::entry_at(path) {
            Ok(entry) => entry,
            // Removed by its owner while we were looking.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(e) => return sink.gap(path.to_path_buf(), reason_for(&e), None),
        };
        if self.options.excluded.contains(entry.id) {
            return;
        }
        // An item that is itself a mount point is on another volume than its parent.
        let parent = path.parent().filter(|_| !self.options.mounted_root);
        let volume = parent.and_then(|p| fs::symlink_metadata(p).ok()).map(|m| m.dev());
        let volume = volume.unwrap_or(entry.id.0);
        let place = Place { folder: None, hasher: &DefaultHasher::new() };
        self.entry(path.to_path_buf(), entry, volume, place, sink, folders);
    }

    /// Lists folders until there are none left anywhere.
    fn work<S: Sink>(&self, lister: &mut Lister) -> S {
        /// Lets the others stop too if this thread panics.
        struct StopOnPanic<'a, 'b>(&'a Walk<'b>);
        impl Drop for StopOnPanic<'_, '_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    self.0.stop();
                }
            }
        }
        let _guard = StopOnPanic(self);

        let mut sink = S::default();
        // Newest first, so this stays short. The oldest are the biggest subtrees
        // and are what others get.
        let mut own = Vec::new();
        while let Some(folder) = own.pop().or_else(|| self.next()) {
            if self.options.cancel.is_cancelled() {
                self.stop();
                break;
            }
            self.folder(folder, lister, &mut sink, &mut own);
            if own.len() > 1 && self.hungry.load(Ordering::Relaxed) > 0 {
                let half = own.len() / 2;
                lock(&self.queue).folders.extend(own.drain(..half));
                self.more.notify_all();
            }
        }
        sink
    }

    /// Waits for work. `None` once every thread is waiting for it.
    fn next(&self) -> Option<Folder> {
        let mut queue = lock(&self.queue);
        loop {
            if queue.done {
                return None;
            }
            if let Some(folder) = queue.folders.pop() {
                return Some(folder);
            }
            queue.waiting += 1;
            if queue.waiting == queue.workers {
                queue.done = true;
                self.more.notify_all();
                return None;
            }
            self.hungry.store(queue.waiting, Ordering::Relaxed);
            queue = self.more.wait(queue).unwrap_or_else(PoisonError::into_inner);
            queue.waiting -= 1;
            self.hungry.store(queue.waiting, Ordering::Relaxed);
        }
    }

    fn stop(&self) {
        lock(&self.queue).done = true;
        self.more.notify_all();
    }

    fn folder(
        &self,
        folder: Folder,
        lister: &mut Lister,
        sink: &mut impl Sink,
        folders: &mut Vec<Folder>,
    ) {
        let listing = match lister.list(&folder, self.options.walker) {
            Ok(listing) => listing,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(e) => return sink.gap(folder.path, reason_for(&e), Some(folder.number)),
        };
        let mut hasher = DefaultHasher::new();
        folder.path.hash(&mut hasher);
        let place = Place { folder: Some(folder.number), hasher: &hasher };
        let allocated = listing.entries.iter().map(|entry| entry.allocated).sum();
        self.options.progress.add(listing.entries.len() as u64, allocated);
        let min_size = self.options.picks.as_ref().map_or(0, |picks| picks.min_size);
        for entry in listing.entries {
            if self.options.excluded.contains(entry.id) {
                continue;
            }
            if entry.kind == Kind::File && entry.logical < min_size {
                continue;
            }
            let path = || folder.path.join(&entry.name);
            if !self.never_touch.is_empty() && self.never_touch.matches(&path()) {
                sink.forbid(path());
            }
            // Only build paths where they are needed: most entries are files.
            if entry.kind == Kind::File && entry.id.0 == folder.id.0 {
                sink.add(&entry, place);
            } else {
                self.entry(path(), entry, folder.id.0, place, sink, folders);
            }
        }
        for (name, error) in listing.failed {
            let path = folder.path.join(name);
            if self.never_touch.matches(&path) {
                sink.forbid(path.clone());
            }
            sink.gap(path, reason_for(&error), place.folder);
        }
    }

    /// Counts anything at `path`, and queues it if it is a folder to look into.
    fn entry(
        &self,
        path: PathBuf,
        mut entry: Entry,
        volume: u64,
        place: Place,
        sink: &mut impl Sink,
        folders: &mut Vec<Folder>,
    ) {
        if entry.covered {
            entry = match portable::entry_at(&path) {
                Ok(on_top) => Entry { name: entry.name, ..on_top },
                Err(e) if e.kind() == io::ErrorKind::NotFound => return,
                Err(e) => return sink.gap(path, reason_for(&e), place.folder),
            };
        }
        if entry.id.0 != volume && !self.options.cross_volumes {
            return sink.gap(path, UnmeasuredReason::OtherVolume, place.folder);
        }
        if entry.kind == Kind::Folder
            && self.options.cross_volumes
            && !lock(&self.entered).insert(entry.id)
        {
            return;
        }
        if entry.kind == Kind::Folder
            && place.folder.is_some()
            && let Some(picks) = &self.options.picks
            && !picks.guard.for_picks().enters(&path)
        {
            return sink.left_out(path);
        }
        sink.add(&entry, place);
        if entry.kind == Kind::Folder {
            let number = self.next_number.fetch_add(1, Ordering::Relaxed);
            sink.enter(number, &entry, place);
            if self.off_limits.covering(&path).is_some() {
                sink.gap(path, UnmeasuredReason::NeedsFullDiskAccess, Some(number));
            } else if entry.cloud_only {
                sink.gap(path, UnmeasuredReason::CloudPlaceholder, Some(number));
            } else {
                folders.push(Folder { path, id: entry.id, number });
            }
        }
    }
}

/// Lists folders. Each thread has its own, with a buffer to reuse.
#[derive(Default)]
pub(crate) struct Lister {
    #[cfg(target_os = "macos")]
    bulk: bulk::Buffer,
}

impl Lister {
    pub fn list(&mut self, folder: &Folder, walker: Walker) -> io::Result<Listing> {
        let dir = disk::open_dir_to_read(&folder.path)?;
        // Someone may have put another folder, or a link to one, in the way.
        if portable::id_of(&dir)? != folder.id {
            return Err(io::Error::other("the folder was replaced"));
        }
        match walker {
            #[cfg(target_os = "macos")]
            Walker::Fast => self.bulk.list(dir.as_fd()).or_else(|_| portable::list(dir.as_fd())),
            _ => portable::list(dir.as_fd()),
        }
    }
}
