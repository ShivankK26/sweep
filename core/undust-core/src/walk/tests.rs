#![allow(clippy::disallowed_methods)]

use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
};

use super::*;
use crate::measure::Measurement;

fn options(walker: Walker, threads: usize) -> WalkOptions {
    WalkOptions { walker, threads: NonZeroUsize::new(threads).unwrap(), ..Default::default() }
}

/// Every way to walk. All must agree.
fn all_options() -> [WalkOptions; 4] {
    [
        options(Walker::Portable, 1),
        options(Walker::Portable, 8),
        options(Walker::Fast, 1),
        options(Walker::Fast, 8),
    ]
}

fn measure(root: &Path, options: &WalkOptions) -> Measurement {
    Meter::new(options.clone()).measure(root, &PathSet::default()).unwrap()
}

/// Measures every way, compares the results and returns one.
fn agreed(root: &Path) -> Measurement {
    // Somebody may read a file of the system in between.
    let mut all =
        all_options().map(|options| Measurement { last_used: None, ..measure(root, &options) });
    let text = |m: &Measurement| format!("{m:#?}");
    for (options, m) in all_options().iter().zip(&all) {
        assert_eq!(text(m), text(&all[0]), "{options:?}");
    }
    std::mem::take(&mut all[0])
}

fn blocks(path: &Path) -> u64 {
    fs::symlink_metadata(path).unwrap().blocks() * 512
}

/// Many folders, so that every thread gets some, with one of everything.
fn fixture(root: &Path) {
    for i in 0..150 {
        let dir = root.join(format!("{}/{}/dir {i}", i % 5, i % 11));
        fs::create_dir_all(&dir).unwrap();
        for j in 0..i % 7 {
            fs::write(dir.join(format!("Dätei {j}")), vec![1; i * 97 + j * 5000]).unwrap();
        }
    }
    fs::write(root.join("0/first"), vec![2; 100_000]).unwrap();
    fs::hard_link(root.join("0/first"), root.join("4/second")).unwrap();
    symlink("first", root.join("0/link")).unwrap();
    symlink("/", root.join("0/root")).unwrap();
    symlink("missing", root.join("0/dangling")).unwrap();
    fs::File::create(root.join("0/sparse")).unwrap().set_len(50_000_000).unwrap();
    std::os::unix::net::UnixListener::bind(root.join("s")).unwrap();
    fs::set_permissions(root.join("0/first"), fs::Permissions::from_mode(0o400)).unwrap();
    // More than fits in one answer of `getattrlistbulk`.
    fs::create_dir(root.join("many")).unwrap();
    for i in 0..3000 {
        fs::write(root.join(format!("many/{}{i}", "long name ".repeat(5))), "").unwrap();
    }
}

#[test]
fn both_walkers_agree_with_any_number_of_threads() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path());
    let mut expected = TreeSize::default();
    let mut linked = false;
    let mut stack = vec![tmp.path().to_path_buf()];
    while let Some(path) = stack.pop() {
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() {
            expected.folders += 1;
            stack.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        } else {
            expected.files += 1;
            if meta.nlink() > 1 && std::mem::replace(&mut linked, true) {
                continue;
            }
            expected.logical += if meta.is_file() { meta.len() } else { 0 };
        }
        expected.allocated += meta.blocks() * 512;
    }
    expected.reclaimable = expected.allocated;
    expected.clones_detected = cfg!(target_os = "macos");

    assert!(agreed(tmp.path()).fingerprint != 0);
    for options in all_options() {
        assert_eq!(tree_size(tmp.path(), &options).unwrap(), expected, "{options:?}");
    }
}

#[test]
fn many_items_are_measured_like_one_after_the_other() {
    let tmp = tempfile::tempdir().unwrap();
    let mut roots = Vec::new();
    for i in 0..40 {
        // One in ten is too large for a single thread.
        let root = tmp.path().join(format!("item {i}"));
        for j in 0..if i % 10 == 0 { 150 } else { i % 4 + 1 } {
            fs::create_dir_all(root.join(format!("{j}"))).unwrap();
            fs::write(root.join(format!("{j}/x")), vec![1; 5000 + i]).unwrap();
        }
        // Shared by all, so it counts for the first item only.
        let shared = tmp.path().join("item 0/0/x");
        fs::hard_link(shared, root.join("shared")).unwrap();
        roots.push(root);
    }
    let text = |m: &Measurement| format!("{m:#?}");
    for options in all_options() {
        let nothing = PathSet::default();
        let mut meter = Meter::new(options.clone());
        let expected: Vec<_> =
            roots.iter().map(|root| text(&meter.measure(root, &nothing).unwrap())).collect();
        let items = Progress::default();
        let mut meter = Meter::new(WalkOptions { progress: items.clone(), ..options.clone() });
        let mut all = Vec::new();
        meter
            .measure_all(
                &roots,
                |root| (root.as_path(), &nothing),
                |root, m| {
                    assert_eq!(*root, roots[all.len()]);
                    all.push(text(&m));
                },
            )
            .unwrap();
        assert_eq!(all, expected, "{options:?}");
        assert_eq!(items.items(), options.progress.items(), "nothing is counted twice");
    }
}

#[test]
fn excluded_files_and_folders_are_as_if_they_were_not_there() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path());
    let path = |name: &str| tmp.path().join(name);
    let excluded = [path("many"), path("0/first"), path("missing")];
    let excluded = Excluded::new(excluded.iter().map(PathBuf::as_path));
    let results = all_options()
        .map(|options| measure(tmp.path(), &WalkOptions { excluded: excluded.clone(), ..options }));
    fs::remove_dir_all(path("many")).unwrap();
    fs::remove_file(path("0/first")).unwrap();
    // The other name of the same file.
    fs::remove_file(path("4/second")).unwrap();
    let expected = measure(tmp.path(), &options(Walker::Portable, 1));
    for m in results {
        assert_eq!(
            (m.files, m.folders, m.logical),
            (expected.files, expected.folders, expected.logical)
        );
    }
    let options = WalkOptions { excluded: Excluded::new([tmp.path()]), ..Default::default() };
    assert_eq!(measure(tmp.path(), &options).folders, 0, "also the root");
}

#[test]
fn reading_a_file_is_using_it_and_listing_a_folder_is_not() {
    let tmp = tempfile::tempdir().unwrap();
    let time = |secs| std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs);
    let file = tmp.path().join("x");
    fs::write(&file, "x").unwrap();
    let set = |accessed, modified| {
        let times = fs::FileTimes::new().set_accessed(time(accessed)).set_modified(time(modified));
        fs::File::options().write(true).open(&file).unwrap().set_times(times).unwrap();
        fs::File::open(tmp.path()).unwrap().set_modified(time(1)).unwrap();
    };
    for (accessed, modified) in [(5000, 3000), (3000, 5000)] {
        set(accessed, modified);
        for options in all_options() {
            let m = measure(tmp.path(), &options);
            assert_eq!(m.last_used, Some(time(5000)), "{options:?}");
            assert_eq!(m.newest, Some(time(modified)));
        }
    }
}

#[test]
fn sparse_files_count_what_they_use() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sparse");
    fs::File::create(&path).unwrap().set_len(1 << 30).unwrap();
    let m = agreed(&path);
    assert_eq!((m.files, m.folders, m.logical), (1, 0, 1 << 30));
    assert_eq!((m.allocated, m.reclaimable), (blocks(&path), blocks(&path)));
    assert!(m.allocated < 1 << 20);
}

#[test]
fn links_are_counted_but_not_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let item = tmp.path().join("item");
    fs::create_dir(&item).unwrap();
    fs::write(tmp.path().join("big"), vec![1; 1 << 20]).unwrap();
    symlink(tmp.path().join("big"), item.join("file")).unwrap();
    symlink(tmp.path(), item.join("loop")).unwrap();
    let m = agreed(&item);
    assert_eq!((m.files, m.folders, m.logical), (2, 1, 0));
    assert!(m.allocated < 1 << 20);

    // Not even as the root.
    let m = agreed(&item.join("loop"));
    assert_eq!((m.files, m.folders), (1, 0));
}

#[test]
fn a_folder_swapped_for_a_link_is_not_entered() {
    let tmp = tempfile::tempdir().unwrap();
    for dir in ["old", "new"] {
        fs::create_dir(tmp.path().join(dir)).unwrap();
    }
    symlink("new", tmp.path().join("link")).unwrap();
    let old = portable::entry_at(&tmp.path().join("old")).unwrap();
    for walker in [Walker::Fast, Walker::Portable] {
        for (name, ok) in [("old", true), ("new", false), ("link", false)] {
            let folder = Folder { path: tmp.path().join(name), id: old.id, number: 0 };
            assert_eq!(Lister::default().list(&folder, walker).is_ok(), ok, "{name}");
        }
    }
}

#[test]
fn folders_without_permission_are_gaps_and_the_rest_is_measured() {
    let tmp = tempfile::tempdir().unwrap();
    let dirs: Vec<_> = (0..60).map(|i| tmp.path().join(format!("{i:02}"))).collect();
    for dir in &dirs {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join("x"), "12345").unwrap();
    }
    // One cannot be listed, and the other can but does not let anyone look at
    // what is in it.
    let locked = [(&dirs[7], 0o000), (&dirs[50], 0o400)];
    for (dir, mode) in locked {
        fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
    }
    let as_root = fs::read_dir(&dirs[7]).is_ok();
    let m = (!as_root).then(|| agreed(tmp.path()));
    for (dir, _) in locked {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let Some(m) = m else { return };
    assert_eq!((m.files, m.folders, m.logical), (58, 61, 58 * 5));
    let denied = UnmeasuredReason::PermissionDenied;
    assert_eq!(m.gaps, [(dirs[7].clone(), denied), (dirs[50].clone(), denied)]);
}

#[test]
fn deep_trees_are_fine_until_the_system_refuses_the_path() {
    let tmp = tempfile::tempdir().unwrap();
    let mut path = tmp.path().to_path_buf();
    for _ in 0..300 {
        path.push("d");
    }
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("x"), "12345").unwrap();
    let m = agreed(tmp.path());
    assert_eq!((m.files, m.folders, m.logical), (1, 301, 5));
    assert!(m.gaps.is_empty());

    // Longer than any path can be (1024 on macOS, 4096 on Linux).
    let mut dir = disk::open_dir_to_read(tmp.path()).unwrap();
    let name = "n".repeat(250);
    for _ in 0..20 {
        rustix::fs::mkdirat(&dir, &name, rustix::fs::Mode::RWXU).unwrap();
        let flags = rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::DIRECTORY;
        dir = rustix::fs::openat(&dir, &name, flags, rustix::fs::Mode::empty()).unwrap();
    }
    let m = agreed(tmp.path());
    assert_eq!(m.gaps.len(), 1, "the rest is reported, not left out");
    assert_eq!(m.files, 1);
}

#[test]
fn a_cancelled_walk_has_no_result() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path());
    for options in all_options() {
        assert!(tree_size(tmp.path(), &options).is_ok());
        options.cancel.cancel();
        assert_eq!(tree_size(tmp.path(), &options), Err(Cancelled));
    }
}

#[test]
fn a_walk_can_be_cancelled_from_another_thread() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path());
    for options in all_options() {
        std::thread::scope(|scope| {
            let walking = scope.spawn(|| {
                // Ends only because of the cancellation.
                while tree_size(tmp.path(), &options).is_ok() {}
            });
            std::thread::sleep(std::time::Duration::from_millis(20));
            options.cancel.cancel();
            walking.join().unwrap();
        });
    }
}

#[test]
fn a_protected_path_is_found_by_every_thread_count() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path());
    let never = PathSet::new(&["**/dir 14*/Dätei 0".into()], tmp.path()).unwrap();
    for options in all_options() {
        let m = Meter::new(options).measure(tmp.path(), &never).unwrap();
        assert_eq!(m.forbidden, Some(tmp.path().join("0/2/dir 145/D\u{e4}tei 0")));
    }
}

#[test]
fn a_repeated_name_is_an_error() {
    let mut guard = RepeatGuard::default();
    assert!(guard.check(OsStr::new("a")).is_ok() && guard.check(OsStr::new("b")).is_ok());
    assert!(guard.check(OsStr::new("a")).is_err());
}

/// `/sys/fs` usually has other file systems mounted in it.
#[cfg(target_os = "linux")]
#[test]
fn other_volumes_are_entered_only_on_request() {
    let (outer, inner) = (Path::new("/sys/fs"), Path::new("/sys/fs/cgroup"));
    let device = |path| fs::symlink_metadata(path).map(|meta| meta.dev()).ok();
    if device(inner).is_none() || device(inner) == device(outer) {
        return;
    }
    let other = (inner.to_path_buf(), UnmeasuredReason::OtherVolume);
    for mut options in all_options() {
        assert!(measure(outer, &options).gaps.contains(&other));
        options.cross_volumes = true;
        assert!(!measure(outer, &options).gaps.contains(&other));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn other_volumes_are_entered_only_on_request() {
    use std::process::Command;

    let run = |command: &mut Command| {
        let out = command.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    let tmp = tempfile::tempdir().unwrap();
    let (image, item) = (tmp.path().join("image.dmg"), tmp.path().join("item"));
    let volume = item.join("volume");
    fs::create_dir_all(&volume).unwrap();
    fs::write(item.join("x"), "123").unwrap();
    // Not APFS, so this also covers a volume that knows nothing about clones.
    run(Command::new("hdiutil")
        .args(["create", "-quiet", "-size", "5m", "-fs", "HFS+", "-volname", "UndustTest"])
        .arg(&image));
    run(Command::new("hdiutil")
        .args(["attach", "-quiet", "-nobrowse", "-mountpoint"])
        .args([&volume, &image]));

    let result = std::panic::catch_unwind(|| {
        fs::write(volume.join("inside"), vec![1; 100_000]).unwrap();
        for mut options in all_options() {
            let m = measure(&item, &options);
            assert_eq!((m.files, m.folders, m.logical), (1, 1, 3), "{options:?}");
            assert_eq!(m.gaps, [(volume.clone(), UnmeasuredReason::OtherVolume)]);
            options.cross_volumes = true;
            let m = measure(&item, &options);
            assert!(m.files >= 2 && m.logical >= 100_003, "{options:?}: {m:?}");
            assert!(m.gaps.iter().all(|(_, why)| *why != UnmeasuredReason::OtherVolume));
        }
    });
    run(Command::new("hdiutil").args(["detach", "-quiet", "-force"]).arg(&volume));
    result.unwrap();
}

/// The system has a firmlink in there, which the two ways to list a folder see
/// differently.
#[cfg(target_os = "macos")]
#[test]
fn firmlinks_are_followed_once_like_du_does() {
    let m = agreed(Path::new("/usr/share"));
    assert!(m.files > 0);
    assert!(m.gaps.iter().all(|(_, why)| *why != UnmeasuredReason::OtherVolume), "{:?}", m.gaps);
}

/// With real APFS clones.
#[cfg(target_os = "macos")]
mod clones {
    use super::*;

    const MB: usize = 1 << 20;

    /// Makes an APFS clone, and fails if that is not possible.
    fn clone_file(from: &Path, to: &Path) {
        rustix::fs::fclonefileat(
            fs::File::open(from).unwrap(),
            rustix::fs::CWD,
            to,
            rustix::fs::CloneFlags::empty(),
        )
        .unwrap();
    }

    /// `item` with a 4 MB file that does not compress.
    fn setup() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let item = tmp.path().join("item");
        fs::create_dir(&item).unwrap();
        fs::write(item.join("a"), vec![7; 4 * MB]).unwrap();
        (tmp, item)
    }

    /// Logical, allocated and reclaimable megabytes, after everything was written
    /// to the disk. Before that, sizes are not final.
    fn sizes(root: &Path) -> (u64, u64, u64) {
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    fs::File::open(path).unwrap().sync_all().unwrap();
                }
            }
        }
        let m = agreed(root);
        assert!(m.clones_detected);
        let mb = |bytes: u64| (bytes + MB as u64 / 2) / MB as u64;
        (mb(m.logical), mb(m.allocated), mb(m.reclaimable))
    }

    #[test]
    fn clones_inside_an_item_count_once() {
        let (_tmp, item) = setup();
        assert_eq!(sizes(&item), (4, 4, 4));
        clone_file(&item.join("a"), &item.join("b"));
        fs::create_dir(item.join("sub")).unwrap();
        clone_file(&item.join("b"), &item.join("sub/c"));
        assert_eq!(sizes(&item), (12, 4, 4));
    }

    #[test]
    fn data_that_a_clone_elsewhere_keeps_is_not_reclaimable() {
        let (tmp, item) = setup();
        let outside = tmp.path().join("outside");
        clone_file(&item.join("a"), &outside);
        assert_eq!(sizes(&item), (4, 4, 0));
        // As a single file, too.
        assert_eq!(agreed(&outside).reclaimable, 0);
        fs::remove_file(&outside).unwrap();
        assert_eq!(sizes(&item), (4, 4, 4));
    }

    #[test]
    fn a_clone_that_was_changed_gives_back_its_own_part() {
        use std::io::Write;

        let (tmp, item) = setup();
        clone_file(&item.join("a"), &tmp.path().join("outside"));
        let mut file = fs::File::options().write(true).open(item.join("a")).unwrap();
        file.write_all(&vec![9; MB]).unwrap();
        drop(file);
        assert_eq!(sizes(&item), (4, 4, 1));
    }

    #[test]
    fn a_clone_with_a_hard_link_elsewhere_stays() {
        let (tmp, item) = setup();
        clone_file(&item.join("a"), &item.join("b"));
        fs::hard_link(item.join("b"), tmp.path().join("link")).unwrap();
        assert_eq!(sizes(&item), (8, 4, 0));
    }
}
