//! Measures what a file or folder occupies on disk. Reads metadata only.
//!
//! * Allocated blocks, like `du`, not logical length.
//! * Symlinks are never followed and other volumes are never entered.
//! * Hard links are counted once per scan, and are only "reclaimable" when all
//!   links to the file are inside the measured item.
//! * APFS clones are not detected yet, so clones can be over-counted.

use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::{pattern::PathSet, scan::UnmeasuredReason};

/// Unique file identity: (device, inode).
type FileId = (u64, u64);

#[derive(Debug, Default)]
pub struct Measurement {
    pub allocated: u64,
    /// Part of `allocated` that stays in use through hard links elsewhere.
    pub shared: u64,
    pub files: u64,
    pub newest: Option<SystemTime>,
    pub gaps: Vec<(PathBuf, UnmeasuredReason)>,
    /// First path found inside that the rule must never touch.
    pub forbidden: Option<PathBuf>,
    /// Changes when anything inside is added, removed, replaced or written to.
    /// Only comparable within one run of the program.
    pub fingerprint: u64,
}

/// Shared by all items of a scan so nothing is counted twice.
#[derive(Default)]
pub struct Meter {
    seen: HashSet<FileId>,
}

impl Meter {
    /// Measures `root` and everything in it.
    pub fn measure(&mut self, root: &Path, never_touch: &PathSet) -> Measurement {
        let mut m = Measurement::default();
        // Hard-linked files: links seen in this item, links in total, bytes.
        let mut linked: HashMap<FileId, (u64, u64, u64)> = HashMap::new();
        // An item that is itself a mount point is on another volume than its parent.
        let mut device =
            root.parent().and_then(|p| fs::symlink_metadata(p).ok()).map(|meta| meta.dev());
        let mut stack = vec![root.to_path_buf()];
        let mut hasher = DefaultHasher::new();

        while let Some(path) = stack.pop() {
            if m.forbidden.is_none() && never_touch.matches(&path) {
                m.forbidden = Some(path.clone());
            }
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                // Removed by its owner while we were looking.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    m.gaps.push((path, reason_for(&e)));
                    continue;
                }
            };
            if *device.get_or_insert(meta.dev()) != meta.dev() {
                m.gaps.push((path, UnmeasuredReason::OtherVolume));
                continue;
            }

            (&path, meta.dev(), meta.ino(), meta.mode(), meta.len()).hash(&mut hasher);
            // The change time cannot be set by programs, unlike the modification time.
            (meta.mtime(), meta.mtime_nsec(), meta.ctime(), meta.ctime_nsec()).hash(&mut hasher);

            let bytes = meta.blocks() * 512;
            let id = (meta.dev(), meta.ino());
            if !meta.is_dir() && meta.nlink() > 1 {
                linked.entry(id).or_insert((0, meta.nlink(), 0)).0 += 1;
                if self.seen.insert(id) {
                    m.allocated += bytes;
                    linked.entry(id).and_modify(|entry| entry.2 = bytes);
                }
            } else {
                m.allocated += bytes;
            }
            if let Ok(modified) = meta.modified() {
                m.newest = m.newest.max(Some(modified));
            }

            if meta.is_dir() {
                if is_cloud_placeholder(&meta) {
                    m.gaps.push((path, UnmeasuredReason::CloudPlaceholder));
                    continue;
                }
                match list(&path) {
                    Ok(children) => stack.extend(children),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => m.gaps.push((path, reason_for(&e))),
                }
            } else {
                m.files += 1;
            }
        }

        m.shared = linked
            .values()
            .filter(|(seen, total, _)| seen < total)
            .map(|(_, _, bytes)| bytes)
            .sum();
        m.fingerprint = hasher.finish();
        m
    }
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
    use std::process::Command;

    use super::*;

    fn measure(root: &Path) -> Measurement {
        Meter::default().measure(root, &PathSet::new(&[], root).unwrap())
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
        assert_eq!((inside.shared, inside.files), (0, 2));

        fs::hard_link(&file, tmp.path().join("project/pkg")).unwrap();
        assert_eq!(measure(&tmp.path().join("store")).shared, size);

        let none = PathSet::new(&[], tmp.path()).unwrap();
        let mut meter = Meter::default();
        let first = meter.measure(&tmp.path().join("store"), &none);
        let second = meter.measure(&tmp.path().join("project"), &none);
        assert!(first.allocated >= size);
        assert!(second.allocated < size, "already counted in the first item");
        assert_eq!(second.shared, 0);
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
}
