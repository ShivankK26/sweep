#![allow(clippy::disallowed_methods)]

use std::{fs, hash::DefaultHasher, num::NonZeroUsize, path::Path};

use super::{
    tree::{Contents, Found},
    *,
};
use crate::{
    measure::Meter,
    pattern::PathSet,
    walk::{Entry, Place, Sharing, Sink, WalkOptions, Walker},
};

const MB: u64 = 1 << 20;

fn entry(name: &str, kind: Kind, inode: u64) -> Entry {
    Entry {
        name: name.into(),
        kind,
        id: (1, inode),
        mode: 0o644,
        links: 1,
        logical: 10 * MB,
        allocated: if kind == Kind::Folder { 0 } else { 10 * MB },
        modified: (0, 0),
        changed: (0, 0),
        accessed: None,
        cloud_only: false,
        covered: false,
        sharing: None,
    }
}

fn clone_of(id: u64, name: &str, inode: u64, private: u64) -> Entry {
    let sharing = Some(Sharing { shared: true, private, clone_id: id, clones: None });
    Entry { sharing, ..entry(name, Kind::File, inode) }
}

/// A tree of `/`, `/b` and `/a` (in this order), with these files in the folder of
/// that number. Every folder is found by another thread.
fn tree(files: &[(u32, Entry)]) -> SizeTree {
    let mut found = Found::default();
    let hasher = DefaultHasher::new();
    for (id, name) in [(0, "/"), (1, "b"), (2, "a")] {
        let place = Place { folder: (id > 0).then_some(0), hasher: &hasher };
        let folder = entry(name, Kind::Folder, 100 + u64::from(id));
        let mut part = Found::default();
        part.add(&folder, place);
        part.enter(id, &folder, place);
        for (_, file) in files.iter().filter(|(folder, _)| *folder == id) {
            part.add(file, Place { folder: Some(id), hasher: &hasher });
        }
        found.merge(part);
    }
    found.into_tree("/".into(), &WalkOptions::default()).unwrap()
}

/// Megabytes on the disk of `/`, `/b` and `/a`.
fn sizes(files: &[(u32, Entry)]) -> [u64; 3] {
    let tree = tree(files);
    [0, 1, 2].map(|id| tree.get(id).unwrap().bytes.allocated / MB)
}

#[test]
fn clones_count_once_where_they_come_first_by_path() {
    let one = (1, clone_of(7, "x", 1, 0));
    let two = (2, clone_of(7, "x", 2, 0));
    assert_eq!(sizes(std::slice::from_ref(&one)), [10, 10, 0]);
    assert_eq!(sizes(&[one.clone(), two.clone()]), [10, 0, 10], "/a is before /b");
    assert_eq!(tree(&[one, two]).get(0).unwrap().bytes.logical / MB, 20);
}

#[test]
fn a_changed_clone_counts_its_own_blocks_where_it_is() {
    let files = [(1, clone_of(7, "x", 1, 3 * MB)), (2, clone_of(7, "x", 2, MB))];
    // 3 of its own, and 1 of its own plus the most that one of them shares.
    assert_eq!(sizes(&files), [13, 3, 10]);
    let files = [(1, clone_of(0, "x", 1, 3 * MB)), (2, clone_of(8, "x", 2, MB))];
    assert_eq!(sizes(&files), [20, 10, 10], "not known to share the same data");
}

#[test]
fn a_linked_clone_counts_like_one_file() {
    let linked = Entry { links: 2, ..clone_of(7, "x", 1, 0) };
    let files = [(1, linked.clone()), (2, linked), (1, clone_of(7, "y", 2, 0))];
    assert_eq!(sizes(&files), [10, 0, 10]);
}

/// Many folders, with links and everything else that is counted in a special way.
fn fixture(root: &Path) {
    for i in 0..150 {
        let dir = root.join(format!("{}/{}/dir {i}", i % 5, i % 11));
        fs::create_dir_all(&dir).unwrap();
        for j in 0..i % 7 {
            fs::write(dir.join(format!("Dätei {j}")), vec![1; i * 97 + j * 5000]).unwrap();
        }
    }
    fs::write(root.join("4/first"), vec![2; 100_000]).unwrap();
    fs::hard_link(root.join("4/first"), root.join("0/second")).unwrap();
    fs::hard_link(root.join("4/first"), root.join("0/third")).unwrap();
    std::os::unix::fs::symlink("/", root.join("0/root")).unwrap();
    fs::File::create(root.join("0/sparse")).unwrap().set_len(50_000_000).unwrap();
}

/// Checks that the parts of every folder add up to it, and returns how many files and
/// folders there are.
fn check_sums(tree: &SizeTree, id: FolderId) -> (u64, u64) {
    let folder = tree.get(id).unwrap();
    let Contents { folders, files, unlisted } = tree.contents(id, &mut Lister::default());
    assert_eq!(unlisted, (0, Bytes::default()));
    let mut sum = Bytes::default();
    let mut counts = (files.len() as u64, 0);
    files.iter().for_each(|file| sum.add(file.bytes));
    for child in folders {
        sum.add(tree.get(child).unwrap().bytes);
        let (files, folders) = check_sums(tree, child);
        counts = (counts.0 + files, counts.1 + folders + 1);
    }
    let own = fs::symlink_metadata(tree.path(&NodeId::folder(id)).unwrap()).unwrap();
    sum.allocated += std::os::unix::fs::MetadataExt::blocks(&own) * 512;
    assert_eq!(folder.bytes, sum);
    assert_eq!((folder.files, folder.folders), counts);
    counts
}

#[test]
fn parts_add_up_and_the_whole_is_what_a_scan_measures() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path());
    let whole = Meter::default().measure(tmp.path(), &PathSet::default()).unwrap();
    for (walker, threads) in
        [(Walker::Portable, 1), (Walker::Portable, 8), (Walker::Fast, 1), (Walker::Fast, 8)]
    {
        let threads = NonZeroUsize::new(threads).unwrap();
        let options = WalkOptions { walker, threads, ..Default::default() };
        let tree = SizeTree::scan(tmp.path(), &options).unwrap();
        let root = tree.get(0).unwrap();
        assert_eq!(
            (root.bytes.logical, root.bytes.allocated, root.files, root.folders + 1),
            (whole.logical, whole.allocated, whole.files, whole.folders)
        );
        assert_eq!(tree.clones_detected(), whole.clones_detected);
        check_sums(&tree, 0);
        // All but the root itself.
        assert_eq!(options.progress.items(), whole.files + whole.folders - 1);
        assert!(options.progress.allocated_bytes() > 0);
    }
}

#[test]
fn an_id_from_outside_cannot_leave_its_folder() {
    let tree = tree(&[]);
    let file = |name: &str| tree.path(&NodeId { folder: 1, file: Some(name.into()) });
    assert_eq!(file("x"), Some("/b/x".into()));
    for name in ["", ".", "..", "/", "/etc", "../a", "x/y", "x/..", "x/", "./x"] {
        assert_eq!(file(name), None, "'{name}'");
    }
    assert_eq!(tree.path(&NodeId::folder(3)), None);
}
