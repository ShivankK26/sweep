//! Adds up what a file or folder occupies on disk, from what [`walk`] reads.
//!
//! * Logical size is the length of the files. Allocated size is the blocks they
//!   use, like `du`. Reclaimable size is what removing the item gives back.
//! * Hard links are counted once per scan, and are only reclaimable when all
//!   links to the file are inside the measured item.
//! * The same goes for APFS clones, which share blocks until one is changed. If
//!   there may be a clone elsewhere, only the blocks a file has for itself are
//!   reclaimable.

use std::{
    collections::{HashMap, HashSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use crate::{
    access::is_privacy_refusal,
    pattern::PathSet,
    pool,
    scan::UnmeasuredReason,
    walk::{
        Cancelled, Entry, FileId, FolderId, Kind, Place, Sharing, Sink, WalkOptions, walk,
        walk_small,
    },
};

/// Folders in an item that one thread reads alone. If there are more, that was in vain,
/// so this has to stay cheap.
const SMALL_ITEM: usize = 64;

/// How many items [`Meter::measure_all`] takes on at once.
const ITEMS_PER_THREAD: usize = 16;

#[derive(Debug, Default)]
pub struct Measurement {
    pub logical: u64,
    pub allocated: u64,
    /// Never more than `allocated`.
    pub reclaimable: u64,
    /// Everything that is not a folder.
    pub files: u64,
    pub folders: u64,
    /// `false` if some files may be clones without us knowing.
    pub clones_detected: bool,
    pub newest: Option<SystemTime>,
    /// The latest of `newest` and when a file in it was read.
    pub last_used: Option<SystemTime>,
    /// By path.
    pub gaps: Vec<(PathBuf, UnmeasuredReason)>,
    /// A path inside that the rule must never touch.
    pub forbidden: Option<PathBuf>,
    /// Changes when anything inside is added, removed, replaced or written to.
    /// Only comparable within one run of the program.
    pub fingerprint: u64,
}

/// A file that shares data, or whose links are not all found yet.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SharedFile {
    pub logical: u64,
    pub allocated: u64,
    pub sharing: Option<Sharing>,
}

impl SharedFile {
    pub fn new(entry: &Entry) -> Self {
        Self {
            // The length of a link or socket means nothing.
            logical: if entry.kind == Kind::File { entry.logical } else { 0 },
            allocated: entry.allocated,
            sharing: entry.sharing.filter(|sharing| sharing.shared),
        }
    }
}

/// Whether the system does not say if this file is a clone.
pub(crate) fn is_sharing_unknown(entry: &Entry) -> bool {
    entry.kind == Kind::File && entry.allocated > 0 && entry.sharing.is_none()
}

#[derive(Clone, Copy, Debug)]
struct LinkedFile {
    seen: u64,
    links: u64,
    file: SharedFile,
}

/// Running totals of one thread. The order of files makes no difference.
#[derive(Debug, Default)]
pub(crate) struct Tally {
    files: u64,
    folders: u64,
    /// Without the files below.
    logical: u64,
    allocated: u64,
    linked: HashMap<FileId, LinkedFile>,
    /// Possible clones, with their volume.
    clones: Vec<(u64, SharedFile)>,
    unknown_sharing: bool,
    newest: Option<(i64, i64)>,
    accessed: Option<(i64, i64)>,
    fingerprint: u64,
    forbidden: Option<PathBuf>,
    gaps: Vec<(PathBuf, UnmeasuredReason)>,
}

impl Sink for Tally {
    fn add(&mut self, entry: &Entry, place: Place) {
        let is_folder = entry.kind == Kind::Folder;
        let mut hasher = place.hasher.clone();
        (&entry.name, entry.kind, entry.id, entry.mode).hash(&mut hasher);
        // The change time cannot be set by programs, unlike the modification time.
        (entry.modified, entry.changed).hash(&mut hasher);
        if !is_folder {
            entry.logical.hash(&mut hasher);
        }
        // A sum, because threads find files in any order.
        self.fingerprint = self.fingerprint.wrapping_add(hasher.finish());
        self.newest = self.newest.max(Some(entry.modified));
        // Not part of the fingerprint: reading a file does not change it.
        self.accessed = self.accessed.max(entry.accessed);

        if is_folder {
            self.folders += 1;
            self.allocated += entry.allocated;
            return;
        }
        self.files += 1;
        self.unknown_sharing |= is_sharing_unknown(entry);
        let file = SharedFile::new(entry);
        if entry.links > 1 {
            self.linked
                .entry(entry.id)
                .or_insert(LinkedFile { seen: 0, links: entry.links, file })
                .seen += 1;
        } else if file.sharing.is_some() {
            self.clones.push((entry.id.0, file));
        } else {
            self.logical += file.logical;
            self.allocated += entry.allocated;
        }
    }

    fn gap(&mut self, path: PathBuf, reason: UnmeasuredReason, _folder: Option<FolderId>) {
        self.gaps.push((path, reason));
    }

    fn forbid(&mut self, path: PathBuf) {
        self.forbidden = Some(match self.forbidden.take() {
            Some(other) => other.min(path),
            None => path,
        });
    }

    fn merge(&mut self, other: Tally) {
        self.files += other.files;
        self.folders += other.folders;
        self.logical += other.logical;
        self.allocated += other.allocated;
        for (id, theirs) in other.linked {
            self.linked.entry(id).and_modify(|ours| ours.seen += theirs.seen).or_insert(theirs);
        }
        self.clones.extend(other.clones);
        self.unknown_sharing |= other.unknown_sharing;
        self.newest = self.newest.max(other.newest);
        self.accessed = self.accessed.max(other.accessed);
        self.fingerprint = self.fingerprint.wrapping_add(other.fingerprint);
        if let Some(path) = other.forbidden {
            self.forbid(path);
        }
        self.gaps.extend(other.gaps);
    }
}

/// Files with the same data. Each entry says whether removing the item removes
/// the file, which it does not if it has a hard link elsewhere.
type CloneGroup = Vec<(SharedFile, Sharing, bool)>;

/// Shared by all items of a scan so nothing is counted twice.
#[derive(Default)]
pub struct Meter {
    options: WalkOptions,
    seen: HashSet<FileId>,
    /// Data of clones counted so far: (volume, clone id).
    seen_clones: HashSet<(u64, u64)>,
}

impl Meter {
    pub fn new(options: WalkOptions) -> Self {
        Self { options, ..Self::default() }
    }

    /// For what is measured from now on. What was counted already stays counted.
    pub fn set_options(&mut self, options: WalkOptions) {
        self.options = options;
    }

    /// Measures `root` and everything in it.
    pub fn measure(
        &mut self,
        root: &Path,
        never_touch: &PathSet,
    ) -> Result<Measurement, Cancelled> {
        walk(root, never_touch, &self.options).map(|tally| self.settle(tally))
    }

    /// Measures many items and passes each result on, in their order. Small ones are
    /// read side by side, and large ones one after the other with all threads.
    pub fn measure_all<'s, T: Sync>(
        &mut self,
        items: &[T],
        what: impl Fn(&T) -> (&Path, &'s PathSet) + Sync,
        mut then: impl FnMut(&T, Measurement),
    ) -> Result<(), Cancelled> {
        // Not all at once, so that whoever watches sees it move.
        for part in items.chunks(self.options.threads.get() * ITEMS_PER_THREAD) {
            let small = pool::map(part, self.options.threads, |item| {
                let (root, never_touch) = what(item);
                walk_small(root, never_touch, &self.options, SMALL_ITEM)
            });
            for (item, tally) in part.iter().zip(small) {
                let tally = match tally? {
                    Some(tally) => tally,
                    None => {
                        let (root, never_touch) = what(item);
                        walk(root, never_touch, &self.options)?
                    }
                };
                // One by one and in order, because this decides who gets shared files.
                let measured = self.settle(tally);
                then(item, measured);
            }
        }
        Ok(())
    }

    /// Decides what files with several links or clones count for.
    fn settle(&mut self, mut tally: Tally) -> Measurement {
        let mut m = Measurement {
            logical: tally.logical,
            allocated: tally.allocated,
            reclaimable: tally.allocated,
            files: tally.files,
            folders: tally.folders,
            clones_detected: cfg!(target_os = "macos") && !tally.unknown_sharing,
            newest: tally.newest.and_then(system_time),
            last_used: tally.newest.max(tally.accessed).and_then(system_time),
            gaps: Vec::new(),
            forbidden: tally.forbidden,
            fingerprint: tally.fingerprint,
        };
        tally.gaps.sort_by(|a, b| a.0.cmp(&b.0));
        m.gaps = tally.gaps;

        let mut groups: HashMap<(u64, u64), CloneGroup> = HashMap::new();
        let mut count = |volume: u64, file: SharedFile, removed: bool| {
            m.logical += file.logical;
            match file.sharing {
                Some(sharing) if sharing.clone_id != 0 => {
                    let group = groups.entry((volume, sharing.clone_id)).or_default();
                    group.push((file, sharing, removed));
                }
                _ => {
                    m.allocated += file.allocated;
                    if removed {
                        m.reclaimable += private(&file);
                    }
                }
            }
        };
        for (id, linked) in tally.linked {
            if self.seen.insert(id) {
                count(id.0, linked.file, linked.seen >= linked.links);
            }
        }
        for (volume, file) in tally.clones {
            count(volume, file, true);
        }

        for (id, group) in groups {
            let private_sum: u64 = group.iter().map(|(file, ..)| private(file)).sum();
            // The data they share, once.
            let common =
                group.iter().map(|(file, ..)| file.allocated - private(file)).max().unwrap_or(0);
            m.allocated += private_sum;
            m.reclaimable +=
                group.iter().filter(|g| g.2).map(|(file, ..)| private(file)).sum::<u64>();
            if self.seen_clones.insert(id) {
                m.allocated += common;
                let removed = group.iter().filter(|g| g.2).count();
                // Not knowing how many clones there are means there may be more. A
                // file without full clones may still share a part with a changed
                // one, so then its private size is all there is to go by.
                let all_inside =
                    |s: &Sharing| s.clones.is_some_and(|n| n >= 2 && removed >= n as usize);
                if group.iter().all(|(_, sharing, _)| all_inside(sharing)) {
                    m.reclaimable += common;
                }
            }
        }
        m
    }
}

/// What removing all of these files together gives back.
pub(crate) fn reclaimable<'a>(files: impl IntoIterator<Item = &'a Entry>) -> u64 {
    let mut tally = Tally::default();
    for file in files {
        tally.add(file, Place { folder: None, hasher: &DefaultHasher::new() });
    }
    Meter::default().settle(tally).reclaimable
}

/// The part of a file that surely nothing else uses.
pub(crate) fn private(file: &SharedFile) -> u64 {
    file.sharing.map_or(file.allocated, |sharing| sharing.private.min(file.allocated))
}

pub(crate) fn system_time((seconds, nanos): (i64, i64)) -> Option<SystemTime> {
    let whole = Duration::from_secs(seconds.unsigned_abs());
    let time = if seconds < 0 {
        SystemTime::UNIX_EPOCH.checked_sub(whole)
    } else {
        SystemTime::UNIX_EPOCH.checked_add(whole)
    };
    time?.checked_add(Duration::from_nanos(u64::try_from(nanos).ok()?))
}

/// Lists a folder in name order. Any unreadable entry fails the whole listing,
/// because a partial list would look complete.
pub fn list(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut children =
        fs::read_dir(dir)?.map(|entry| Ok(entry?.path())).collect::<io::Result<Vec<_>>>()?;
    children.sort();
    Ok(children)
}

pub fn reason_for(error: &io::Error) -> UnmeasuredReason {
    match error.kind() {
        _ if is_privacy_refusal(error) => UnmeasuredReason::NeedsFullDiskAccess,
        io::ErrorKind::PermissionDenied => UnmeasuredReason::PermissionDenied,
        _ => UnmeasuredReason::ReadError,
    }
}

/// Listing an evicted iCloud folder would make macOS download it.
#[cfg(target_os = "macos")]
pub fn is_cloud_placeholder(meta: &fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    const SF_DATALESS: u32 = 0x4000_0000; // <sys/stat.h>
    meta.st_flags() & SF_DATALESS != 0
}

#[cfg(not(target_os = "macos"))]
pub fn is_cloud_placeholder(_: &fs::Metadata) -> bool {
    false
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::{os::unix::fs::MetadataExt, process::Command};

    use super::*;

    fn measure(root: &Path) -> Measurement {
        Meter::default().measure(root, &PathSet::default()).unwrap()
    }

    #[test]
    fn matches_du_within_a_kilobyte() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("a/b")).unwrap();
        for (i, size) in [0usize, 1, 4096, 100_000, 3_000_001].into_iter().enumerate() {
            fs::write(tmp.path().join(format!("a/b/{i}")), vec![7u8; size]).unwrap();
        }
        fs::hard_link(tmp.path().join("a/b/4"), tmp.path().join("a/link")).unwrap();
        // Sparse: 50 MB long, almost nothing allocated.
        fs::File::create(tmp.path().join("sparse")).unwrap().set_len(50_000_000).unwrap();

        let out = Command::new("du").arg("-sk").arg(tmp.path()).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let du_kib: u64 = text.split_whitespace().next().unwrap().parse().unwrap();

        let ours = measure(tmp.path()).allocated;
        assert!(ours.div_ceil(1024).abs_diff(du_kib) <= 1, "ours {ours}, du {du_kib} KiB");
    }

    #[test]
    fn hard_links_count_once_and_are_reclaimable_only_when_all_inside() {
        let tmp = tempfile::tempdir().unwrap();
        for dir in ["store", "project"] {
            fs::create_dir(tmp.path().join(dir)).unwrap();
        }
        let file = tmp.path().join("store/pkg");
        fs::write(&file, vec![1u8; 64 * 1024]).unwrap();
        let size = fs::metadata(&file).unwrap().blocks() * 512;

        fs::hard_link(&file, tmp.path().join("store/again")).unwrap();
        let inside = measure(&tmp.path().join("store"));
        assert_eq!((inside.reclaimable, inside.files), (inside.allocated, 2));
        assert_eq!(inside.logical, 64 * 1024, "counted once");

        fs::hard_link(&file, tmp.path().join("project/pkg")).unwrap();
        let shared = measure(&tmp.path().join("store"));
        assert_eq!(shared.allocated - shared.reclaimable, size);

        let none = PathSet::default();
        let mut meter = Meter::default();
        let first = meter.measure(&tmp.path().join("store"), &none).unwrap();
        let second = meter.measure(&tmp.path().join("project"), &none).unwrap();
        assert!(first.allocated >= size);
        assert!(second.allocated < size, "already counted in the first item");
        assert_eq!(second.logical, 0);
    }

    #[test]
    fn the_fingerprint_notices_every_kind_of_change() {
        let tmp = tempfile::tempdir().unwrap();
        let path = |name: &str| tmp.path().join(name);
        fs::create_dir(path("d")).unwrap();
        fs::write(path("d/a"), "one").unwrap();
        let mut last = measure(tmp.path()).fingerprint;
        assert_eq!(measure(tmp.path()).fingerprint, last);

        let changes: [&dyn Fn(); 5] = [
            &|| fs::write(path("d/a"), "two").unwrap(),
            &|| fs::write(path("d/b"), "").unwrap(),
            &|| fs::rename(path("d/b"), path("d/c")).unwrap(),
            &|| fs::remove_file(path("d/c")).unwrap(),
            // Same content and a faked age.
            &|| {
                let file = fs::File::options().write(true).open(path("d/a")).unwrap();
                file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
            },
        ];
        for (i, change) in changes.iter().enumerate() {
            // File times can be as coarse as a clock tick.
            std::thread::sleep(std::time::Duration::from_millis(20));
            change();
            let now = measure(tmp.path()).fingerprint;
            assert_ne!(now, last, "change {i}");
            last = now;
        }
    }

    #[test]
    fn symlinks_are_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("item")).unwrap();
        fs::write(tmp.path().join("big"), vec![1u8; 1 << 20]).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("big"), tmp.path().join("item/l")).unwrap();
        std::os::unix::fs::symlink(tmp.path(), tmp.path().join("item/loop")).unwrap();
        assert!(measure(&tmp.path().join("item")).allocated < 1 << 20);
    }

    #[test]
    fn only_a_refusal_for_privacy_is_about_full_disk_access() {
        use rustix::io::Errno;
        for (errno, reason) in [
            (Errno::PERM, UnmeasuredReason::NeedsFullDiskAccess),
            (Errno::ACCESS, UnmeasuredReason::PermissionDenied),
            (Errno::IO, UnmeasuredReason::ReadError),
        ] {
            assert_eq!(reason_for(&errno.into()), reason);
        }
    }

    const MB: u64 = 1 << 20;

    fn clone_of(id: u64, inode: u64, links: u64, private: u64, clones: Option<u32>) -> Entry {
        Entry {
            name: format!("{inode}").into(),
            kind: Kind::File,
            id: (1, inode),
            mode: 0o644,
            links,
            logical: 10 * MB,
            allocated: 10 * MB,
            modified: (0, 0),
            changed: (0, 0),
            accessed: None,
            cloud_only: false,
            covered: false,
            sharing: Some(Sharing { shared: true, private, clone_id: id, clones }),
        }
    }

    /// Logical, allocated and reclaimable megabytes.
    fn sizes(meter: &mut Meter, files: &[Entry]) -> (u64, u64, u64) {
        // As if every file had been found by another thread.
        let mut tally = Tally::default();
        for file in files {
            let mut part = Tally::default();
            part.add(file, Place { folder: None, hasher: &DefaultHasher::new() });
            tally.merge(part);
        }
        let m = meter.settle(tally);
        (m.logical / MB, m.allocated / MB, m.reclaimable / MB)
    }

    #[test]
    fn clones_are_reclaimable_only_when_all_are_inside() {
        let clones = |n: u64, total| -> Vec<Entry> {
            (1..=n).map(|inode| clone_of(7, inode, 1, 0, total)).collect()
        };
        let sizes = |files: &[Entry]| sizes(&mut Meter::default(), files);
        assert_eq!(sizes(&clones(3, Some(3))), (30, 10, 10));
        assert_eq!(sizes(&clones(2, Some(3))), (20, 10, 0), "one is elsewhere");
        assert_eq!(sizes(&clones(2, None)), (20, 10, 0), "one may be elsewhere");
        assert_eq!(sizes(&clones(1, Some(1))), (10, 10, 0), "a changed one is elsewhere");
    }

    #[test]
    fn a_changed_clone_gives_back_only_its_own_blocks() {
        let mut meter = Meter::default();
        assert_eq!(sizes(&mut meter, &[clone_of(7, 1, 1, 4 * MB, Some(1))]), (10, 10, 4));
        // Not known to have the same data, so its size on disk is counted in full.
        assert_eq!(sizes(&mut meter, &[clone_of(8, 2, 1, 4 * MB, None)]), (10, 10, 4));
        // A private size larger than the file must not count for more than it.
        assert_eq!(sizes(&mut meter, &[clone_of(9, 3, 1, 99 * MB, None)]), (10, 10, 10));
    }

    #[test]
    fn clones_in_two_items_are_counted_in_the_first_and_promised_in_neither() {
        let mut meter = Meter::default();
        assert_eq!(sizes(&mut meter, &[clone_of(7, 1, 1, 0, Some(2))]), (10, 10, 0));
        assert_eq!(sizes(&mut meter, &[clone_of(7, 2, 1, 0, Some(2))]), (10, 0, 0));
    }

    #[test]
    fn a_clone_with_a_hard_link_elsewhere_keeps_the_data() {
        let linked = clone_of(7, 1, 2, 0, Some(2));
        let other = clone_of(7, 2, 1, 0, Some(2));
        let sizes = |files: &[Entry]| sizes(&mut Meter::default(), files);
        assert_eq!(sizes(&[linked.clone(), other.clone()]), (20, 10, 0));
        assert_eq!(sizes(&[linked.clone(), linked, other]), (20, 10, 10));
    }
}
