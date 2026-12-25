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
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use crate::{
    access::OffLimits,
    disk,
    measure::{Meter, Tally, reason_for},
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

#[derive(Clone, Debug)]
pub struct WalkOptions {
    pub walker: Walker,
    pub threads: NonZeroUsize,
    /// Also measure other volumes that are mounted inside.
    pub cross_volumes: bool,
    /// Folders not to enter, because macOS would refuse or ask the user.
    pub off_limits: OffLimits,
    pub cancel: CancelToken,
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
            cancel: CancelToken::default(),
        }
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

/// Contents of a folder. Files that vanished in the meantime are left out.
#[derive(Default)]
struct Listing {
    entries: Vec<Entry>,
    failed: Vec<(OsString, io::Error)>,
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
struct Folder {
    path: PathBuf,
    /// What has to be at `path`.
    id: FileId,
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

/// Walks `root` and adds up what is in it.
pub(crate) fn walk(
    root: &Path,
    never_touch: &PathSet,
    options: &WalkOptions,
) -> Result<Tally, Cancelled> {
    let walk = Walk {
        options,
        never_touch,
        off_limits: options.off_limits.within(root),
        queue: Mutex::default(),
        more: Condvar::new(),
        hungry: AtomicUsize::new(0),
        entered: Mutex::default(),
    };
    let mut tally = Tally::default();
    let mut folders = Vec::new();
    walk.root(root, &mut tally, &mut folders);

    let mut lister = Lister::default();
    let mut listed = 0;
    let threads = options.threads.get();
    while threads == 1 || listed < FOLDERS_BEFORE_THREADS {
        let Some(folder) = folders.pop().filter(|_| !options.cancel.is_cancelled()) else { break };
        walk.folder(folder, &mut lister, &mut tally, &mut folders);
        listed += 1;
    }
    if !folders.is_empty() && !options.cancel.is_cancelled() {
        *lock(&walk.queue) = Queue { folders, workers: threads, ..Default::default() };
        std::thread::scope(|scope| {
            let mut helpers = Vec::new();
            // This thread works too, so everything also gets done without helpers.
            for _ in 1..threads {
                let work = || walk.work(&mut Lister::default());
                match std::thread::Builder::new().spawn_scoped(scope, work) {
                    Ok(helper) => helpers.push(helper),
                    Err(_) => lock(&walk.queue).workers -= 1,
                }
            }
            tally.merge(walk.work(&mut lister));
            for thread in helpers {
                match thread.join() {
                    Ok(part) => tally.merge(part),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
        });
    }
    if options.cancel.is_cancelled() { Err(Cancelled) } else { Ok(tally) }
}

/// A panic elsewhere does not make the data unusable, and it is passed on anyway.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Walk<'_> {
    fn root(&self, path: &Path, tally: &mut Tally, folders: &mut Vec<Folder>) {
        if self.never_touch.matches(path) {
            tally.forbid(path.to_path_buf());
        }
        let entry = match portable::entry_at(path) {
            Ok(entry) => entry,
            // Removed by its owner while we were looking.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(e) => return tally.gap(path.to_path_buf(), reason_for(&e)),
        };
        // An item that is itself a mount point is on another volume than its parent.
        let volume = path.parent().and_then(|p| fs::symlink_metadata(p).ok()).map(|m| m.dev());
        let volume = volume.unwrap_or(entry.id.0);
        self.entry(path.to_path_buf(), entry, volume, &DefaultHasher::new(), tally, folders);
    }

    /// Lists folders until there are none left anywhere.
    fn work(&self, lister: &mut Lister) -> Tally {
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

        let mut tally = Tally::default();
        // Newest first, so this stays short. The oldest are the biggest subtrees
        // and are what others get.
        let mut own = Vec::new();
        while let Some(folder) = own.pop().or_else(|| self.next()) {
            if self.options.cancel.is_cancelled() {
                self.stop();
                break;
            }
            self.folder(folder, lister, &mut tally, &mut own);
            if own.len() > 1 && self.hungry.load(Ordering::Relaxed) > 0 {
                let half = own.len() / 2;
                lock(&self.queue).folders.extend(own.drain(..half));
                self.more.notify_all();
            }
        }
        tally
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
        tally: &mut Tally,
        folders: &mut Vec<Folder>,
    ) {
        let listing = match lister.list(&folder, self.options.walker) {
            Ok(listing) => listing,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(e) => return tally.gap(folder.path, reason_for(&e)),
        };
        let mut hasher = DefaultHasher::new();
        folder.path.hash(&mut hasher);
        for entry in listing.entries {
            let path = || folder.path.join(&entry.name);
            if !self.never_touch.is_empty() && self.never_touch.matches(&path()) {
                tally.forbid(path());
            }
            // Only build paths where they are needed: most entries are files.
            if entry.kind == Kind::File && entry.id.0 == folder.id.0 {
                tally.add(&entry, &hasher);
            } else {
                self.entry(path(), entry, folder.id.0, &hasher, tally, folders);
            }
        }
        for (name, error) in listing.failed {
            let path = folder.path.join(name);
            if self.never_touch.matches(&path) {
                tally.forbid(path.clone());
            }
            tally.gap(path, reason_for(&error));
        }
    }

    /// Counts anything at `path`, and queues it if it is a folder to look into.
    fn entry(
        &self,
        path: PathBuf,
        mut entry: Entry,
        volume: u64,
        hasher: &DefaultHasher,
        tally: &mut Tally,
        folders: &mut Vec<Folder>,
    ) {
        if entry.covered {
            entry = match portable::entry_at(&path) {
                Ok(on_top) => Entry { name: entry.name, ..on_top },
                Err(e) if e.kind() == io::ErrorKind::NotFound => return,
                Err(e) => return tally.gap(path, reason_for(&e)),
            };
        }
        if entry.id.0 != volume && !self.options.cross_volumes {
            return tally.gap(path, UnmeasuredReason::OtherVolume);
        }
        if entry.kind == Kind::Folder
            && self.options.cross_volumes
            && !lock(&self.entered).insert(entry.id)
        {
            return;
        }
        tally.add(&entry, hasher);
        if entry.kind == Kind::Folder {
            if self.off_limits.covering(&path).is_some() {
                tally.gap(path, UnmeasuredReason::NeedsFullDiskAccess);
            } else if entry.cloud_only {
                tally.gap(path, UnmeasuredReason::CloudPlaceholder);
            } else {
                folders.push(Folder { path, id: entry.id });
            }
        }
    }
}

/// Lists folders. Each thread has its own, with a buffer to reuse.
#[derive(Default)]
struct Lister {
    #[cfg(target_os = "macos")]
    bulk: bulk::Buffer,
}

impl Lister {
    fn list(&mut self, folder: &Folder, walker: Walker) -> io::Result<Listing> {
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
