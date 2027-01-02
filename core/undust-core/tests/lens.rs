//! Space Lens in fake home folders, including attempts to trick it.
#![allow(clippy::disallowed_methods)]

use std::{
    fs, io,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
};

use undust_core::{
    Catalog, FolderTrash, FullDiskAccess, GuardedPath, History, InUseProbe, ItemId, ItemStatus,
    Journal, LensError, LensTrash, OpenPath, PathGuard, ScanError, SizeTree, SkipReason, Trash,
    UndoTarget, UnmeasuredReason, WalkOptions,
    access::OffLimits,
    journal::Event,
    lens::{Kept, Node, NodeId, NodeKind, RULE_ID, ViewOptions},
    sessions, undo,
};

/// A machine where these files are open.
#[derive(Default)]
struct Machine {
    open: Vec<PathBuf>,
    /// Open files cannot be listed, like on Linux.
    blind: bool,
}

impl InUseProbe for Machine {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        if self.blind {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let open = |path: &PathBuf| OpenPath { process: "editor".into(), path: path.clone() };
        Ok(self.open.iter().map(open).collect())
    }
}

/// Moves nothing, and fails the test if it is asked to.
struct NoTrash;

impl Trash for NoTrash {
    fn folder(&self) -> PathBuf {
        "/none".into()
    }

    fn put(&self, item: &GuardedPath) -> io::Result<PathBuf> {
        panic!("{item} must not be moved");
    }

    fn holds(&self, _: &std::path::Path) -> bool {
        false
    }
}

struct Home {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    catalog: Catalog,
    machine: Machine,
}

impl Home {
    /// With files of these sizes.
    fn new(files: &[(&str, usize)]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let guard = PathGuard::for_home(tmp.path()).unwrap();
        let home = Self {
            trash: FolderTrash::new(guard.home()),
            guard,
            catalog: Catalog::embedded().unwrap(),
            machine: Machine::default(),
            _tmp: tmp,
        };
        for (file, size) in files {
            home.write(file, *size);
        }
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }

    fn write(&self, file: &str, size: usize) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![1; size]).unwrap();
        // Before that, macOS does not know the size on the disk.
        fs::File::open(path).unwrap().sync_all().unwrap();
    }

    fn scan(&self) -> SizeTree {
        SizeTree::scan(self.guard.home(), &WalkOptions::default()).unwrap()
    }

    fn view(&self, tree: &SizeTree, folder: u32, options: &ViewOptions) -> Node {
        tree.view(folder, options, &self.guard, &self.catalog).unwrap()
    }

    /// Everything, by its path below the home folder.
    fn node(&self, tree: &SizeTree, relative: &str) -> Node {
        let mut node = self.view(tree, 0, &ALL);
        for name in relative.split('/') {
            let child = node.children.into_iter().find(|child| child.name == name);
            node = child.unwrap_or_else(|| panic!("{name} of {relative} is not in the tree"));
        }
        node
    }

    fn lens<'a>(&'a self, trash: &'a dyn Trash) -> LensTrash<'a> {
        LensTrash {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &self.machine,
            trash,
            walk: WalkOptions::default(),
        }
    }

    fn journal(&self) -> Journal {
        Journal::open(self.guard.home()).unwrap()
    }
}

const ALL: ViewOptions = ViewOptions { depth: 20, top: usize::MAX, min_share: 0.0 };

fn names(node: &Node) -> Vec<&str> {
    node.children.iter().map(|child| child.name.as_str()).collect()
}

#[test]
fn the_largest_come_first_and_the_rest_is_folded() {
    let home = Home::new(&[
        ("dir/inner/big", 400_000),
        ("dir/small", 10),
        ("file", 200_000),
        ("b", 50_000),
        ("a", 50_000),
        ("c", 20_000),
    ]);
    let tree = home.scan();
    let options = ViewOptions { depth: 1, top: 3, min_share: 0.0 };
    let root = home.view(&tree, 0, &options);
    assert_eq!(names(&root), ["dir", "file", "a", "other"]);
    assert_eq!((root.files, root.folders, root.items), (6, 2, 5));
    assert_eq!(root.logical_bytes, 720_010);

    let dir = &root.children[0];
    assert_eq!((dir.kind, dir.files, dir.folders, dir.items), (NodeKind::Folder, 2, 1, 2));
    assert!(dir.children.is_empty(), "deeper than asked for");
    let other = &root.children[3];
    assert_eq!((other.kind, other.items, other.logical_bytes), (NodeKind::Other, 2, 70_000));
    assert_eq!((&other.id, &other.path), (&None, &None));
    assert_eq!(other.kept_because, Some(Kept::SeveralItems));

    // Drilling down needs no other scan.
    let inner = home.view(&tree, dir.id.as_ref().unwrap().folder, &ALL);
    assert_eq!(names(&inner), ["inner", "small"]);
    assert_eq!(names(&inner.children[0]), ["big"]);
    let trail = tree.trail(inner.children[0].id.as_ref().unwrap().folder);
    let trail: Vec<_> = trail.iter().map(|(_, name)| name.as_str()).skip(1).collect();
    assert_eq!(trail, ["dir", "inner"]);

    let options = ViewOptions { depth: 1, top: 10, min_share: 0.1 };
    let root = home.view(&tree, 0, &options);
    assert_eq!(names(&root), ["dir", "file", "other"]);
    assert_eq!(root.children[2].items, 3);
    let options = ViewOptions { depth: 0, ..ALL };
    let root = home.view(&tree, 0, &options);
    assert_eq!((root.items, root.children.len()), (5, 0));
}

#[test]
fn a_hard_linked_file_counts_once() {
    let home = Home::new(&[("b/first", 100_000), ("a/x", 1)]);
    fs::hard_link(home.path("b/first"), home.path("a/link")).unwrap();
    let tree = home.scan();
    assert_eq!(home.node(&tree, "a/link").logical_bytes, 100_000);
    assert_eq!(home.node(&tree, "b/first").logical_bytes, 0);
    assert_eq!(home.node(&tree, "b/first").allocated_bytes, 0);
    assert_eq!(home.view(&tree, 0, &ALL).logical_bytes, 100_001);
}

#[test]
fn protected_places_say_why_they_stay() {
    let home = Home::new(&[
        ("Documents/taxes", 1),
        (".ssh/id", 1),
        ("Library/Caches/com.example/x", 1),
        ("Library/Caches/ms-playwright/chrome/x", 1),
        ("Library/Containers/com.docker.docker/Data/vms/0/disk", 1),
        ("Library/Containers/com.docker.docker/Data/log", 1),
        ("Library/Containers/com.example/x", 1),
        ("Library/Application Support/Google/Chrome/Default/Login Data", 1),
        ("Downloads/a/b.zip", 1),
        ("code/app/target/x", 1),
        (".Trash/old", 1),
        (".local/share/Trash/files/old/x", 1),
    ]);
    symlink("/etc", home.path("code/link")).unwrap();
    let tree = home.scan();
    let why = |path: &str| home.node(&tree, path).kept_because;

    for path in [
        "Library/Caches/com.example",
        "Library/Caches/com.example/x",
        "Library/Containers/com.example",
        "Library/Containers/com.docker.docker/Data/log",
        "Downloads/a",
        "code",
        "code/app/target/x",
        "code/link",
    ] {
        assert_eq!(why(path), None, "{path}");
    }
    for path in [
        "Documents",
        "Documents/taxes",
        ".ssh",
        ".ssh/id",
        "Library",
        "Library/Caches",
        "Library/Containers",
        "Library/Application Support",
        "Library/Application Support/Google",
        "Library/Application Support/Google/Chrome/Default/Login Data",
        "Downloads",
    ] {
        assert!(matches!(why(path), Some(Kept::Guard(_))), "{path}: {:?}", why(path));
    }
    for path in [".Trash/old", ".local/share/Trash/files", ".local/share/Trash/files/old/x"] {
        assert_eq!(why(path), Some(Kept::InTrash), "{path}");
    }
    // The guard has nothing against these, but tier 4 rules do.
    for path in [
        "Library/Caches/ms-playwright",
        "Library/Caches/ms-playwright/chrome/x",
        "Library/Containers/com.docker.docker",
        "Library/Containers/com.docker.docker/Data/vms/0/disk",
    ] {
        assert!(matches!(why(path), Some(Kept::Rule(_))), "{path}: {:?}", why(path));
    }
    assert_eq!(home.view(&tree, 0, &ALL).kept_because, Some(Kept::Root));

    // And what is marked cannot be moved either, whatever the caller does.
    let lens = home.lens(&NoTrash);
    let mut stack = vec![home.view(&tree, 0, &ALL)];
    let mut refused = 0;
    while let Some(node) = stack.pop() {
        if let Some(why) = &node.kept_because {
            let error = lens.plan(&tree, node.id.as_ref().unwrap()).unwrap_err();
            assert!(matches!(&error, LensError::Kept(kept) if kept == why), "{error:?}");
            refused += 1;
        }
        stack.extend(node.children);
    }
    assert!(refused > 15);
}

#[test]
fn system_folders_are_shown_and_never_offered() {
    let home = Home::new(&[]);
    // Exists on Linux and macOS, and is small.
    let tree = SizeTree::scan("/etc".as_ref(), &WalkOptions::default()).unwrap();
    let root = home.view(&tree, 0, &ViewOptions { depth: 1, top: 50, min_share: 0.0 });
    assert!(root.children.len() > 5);
    for child in &root.children {
        let why = child.kept_because.as_ref().unwrap();
        assert!(matches!(why, Kept::Guard(_) | Kept::SeveralItems), "{}: {why:?}", child.name);
        if let Some(id) = &child.id {
            assert!(matches!(home.lens(&NoTrash).plan(&tree, id), Err(LensError::Kept(_))));
        }
    }
}

#[test]
fn a_move_goes_through_the_journal_and_can_be_undone() {
    let home = Home::new(&[("code/app/target/x", 300_000), ("code/app/main", 10), ("b", 9_000)]);
    let mut tree = home.scan();
    let before = home.view(&tree, 0, &ALL);
    let target = home.node(&tree, "code/app/target");
    let lens = home.lens(&home.trash);

    let plan = lens.plan(&tree, target.id.as_ref().unwrap()).unwrap();
    assert_eq!(plan.path().as_path(), home.path("code/app/target"));
    assert_eq!((plan.files, plan.logical_bytes), (1, 300_000));
    assert_eq!(plan.allocated_bytes, target.allocated_bytes);
    assert!(home.path("code/app/target/x").exists(), "a plan changes nothing");
    assert!(History::read(home.guard.home()).unwrap().entries().is_empty());

    let mut journal = home.journal();
    let moved = lens.run(&mut tree, &plan, &mut journal).unwrap();
    assert!(!home.path("code/app/target").exists());
    assert!(PathBuf::from(&moved.trashed_path).join("x").exists());
    let events: Vec<_> = journal.entries().iter().map(|e| (e.rule_id.as_str(), &e.event)).collect();
    assert!(
        matches!(
            events.as_slice(),
            [(RULE_ID, Event::TrashIntent { .. }), (RULE_ID, Event::Trashed { .. })]
        ),
        "{events:?}"
    );

    // The tree knows without another scan.
    let after = home.view(&tree, 0, &ALL);
    assert_eq!(after.logical_bytes, before.logical_bytes - 300_000);
    assert_eq!(after.allocated_bytes, before.allocated_bytes - target.allocated_bytes);
    assert_eq!((after.files, after.folders), (before.files - 1, before.folders - 1));
    assert_eq!(names(&home.node(&tree, "code/app")), ["main"]);
    assert!(tree.path(target.id.as_ref().unwrap()).is_none());
    for error in [
        lens.plan(&tree, target.id.as_ref().unwrap()).map(drop),
        lens.run(&mut tree, &plan, &mut journal).map(drop),
    ] {
        assert!(matches!(error, Err(LensError::NoSuchItem)));
    }

    // The History screen lists it and puts it back.
    let sessions = sessions(&home.guard, &home.trash, &journal);
    assert_eq!((sessions[0].id.as_str(), sessions[0].restorable_items), (&*moved.run_id, 1));
    assert_eq!(sessions[0].items[0].status, ItemStatus::InTrash);
    let target_id = UndoTarget::Id(moved.run_id.clone());
    let undone = undo(&home.guard, &home.trash, &mut journal, &target_id).unwrap();
    assert!(undone[0].outcome.is_back());
    assert_eq!(fs::read(home.path("code/app/target/x")).unwrap().len(), 300_000);
    tree.remember(moved.forgotten.as_ref().unwrap());
    let again = home.view(&tree, 0, &ViewOptions { depth: 1, ..ALL });
    assert_eq!(
        (again.allocated_bytes, again.files, again.folders),
        (before.allocated_bytes, before.files, before.folders)
    );
}

#[test]
fn single_files_and_links_can_be_moved() {
    let home = Home::new(&[("dir/file", 5_000), ("dir/other", 1), ("keep", 1)]);
    symlink(home.path("keep"), home.path("dir/link")).unwrap();
    let mut tree = home.scan();
    let lens = home.lens(&home.trash);
    for name in ["dir/file", "dir/link"] {
        let node = home.node(&tree, name);
        let plan = lens.plan(&tree, node.id.as_ref().unwrap()).unwrap();
        lens.run(&mut tree, &plan, &mut home.journal()).unwrap();
        assert!(home.path(name).symlink_metadata().is_err());
    }
    assert!(home.path("keep").exists(), "only the link went");
    let dir = home.node(&tree, "dir");
    assert_eq!((dir.files, dir.logical_bytes, names(&dir)), (1, 1, vec!["other"]));
}

#[test]
fn what_changed_or_is_in_use_stays() {
    let mut home = Home::new(&[("dir/file", 5_000), ("busy/file", 1)]);
    let mut tree = home.scan();
    let id = |home: &Home, name| home.node(&tree, name).id.unwrap();
    let (dir, busy) = (id(&home, "dir"), id(&home, "busy"));

    let plan = home.lens(&NoTrash).plan(&tree, &dir).unwrap();
    home.write("dir/new", 1);
    let result = home.lens(&NoTrash).run(&mut tree, &plan, &mut home.journal());
    assert!(matches!(result, Err(LensError::Skipped(SkipReason::Changed))));

    // Something else took its name, and its parent became a link.
    let plan = home.lens(&NoTrash).plan(&tree, &dir).unwrap();
    fs::rename(home.path("dir"), home.path("moved")).unwrap();
    home.write("dir/file", 5_000);
    let result = home.lens(&NoTrash).run(&mut tree, &plan, &mut home.journal());
    assert!(matches!(result, Err(LensError::Skipped(SkipReason::Changed))));
    fs::remove_dir_all(home.path("dir")).unwrap();
    symlink(home.path("moved"), home.path("dir")).unwrap();
    let file = NodeId { folder: dir.folder, file: Some("file".into()) };
    let result = home.lens(&NoTrash).plan(&tree, &file);
    assert!(matches!(result, Err(LensError::Kept(Kept::Guard(_)))));

    home.machine.open = vec![home.path("busy/file")];
    let result = home.lens(&NoTrash).plan(&tree, &busy);
    assert!(matches!(result, Err(LensError::Skipped(SkipReason::InUse(_)))));
    home.machine = Machine { blind: true, ..Default::default() };
    let result = home.lens(&NoTrash).plan(&tree, &busy);
    assert!(matches!(result, Err(LensError::Skipped(SkipReason::InUseUnknown(_)))));

    fs::remove_dir_all(home.path("busy")).unwrap();
    assert!(home.lens(&NoTrash).plan(&tree, &busy).is_err());
    assert!(home.journal().entries().is_empty(), "nothing was even announced");
}

/// The rules are read again for every move.
#[test]
fn a_place_that_became_protected_stays() {
    let home = Home::new(&[("Library/Caches/tool/x", 1)]);
    let mut tree = home.scan();
    let id = home.node(&tree, "Library/Caches/tool").id.unwrap();
    let plan = home.lens(&NoTrash).plan(&tree, &id).unwrap();
    let rule = "id: tool.data\napp: {name: Tool}\ncategory: system\ntier: 4\n\
                targets: [{path: '~/Library/Caches/tool/x', search: file}]\n\
                action: {type: review_only}\nrebuild: {cost: high}\nexplanation: Test\n";
    let catalog = Catalog::from_sources([("tool.data.yaml", rule)]).unwrap();
    let lens = LensTrash { catalog: &catalog, ..home.lens(&NoTrash) };
    let result = lens.run(&mut tree, &plan, &mut home.journal());
    assert!(matches!(result, Err(LensError::Kept(Kept::Rule(app))) if app == "Tool"));
}

#[test]
fn unreadable_folders_are_reported_and_stay() {
    let home = Home::new(&[("dir/locked/x", 100), ("dir/open", 7), ("free/x", 1)]);
    let locked = home.path("dir/locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let as_root = fs::read_dir(&locked).is_ok();
    let tree = home.scan();
    let view = home.view(&tree, 0, &ALL);
    let dir = home.node(&tree, "dir");
    let plan = home.lens(&NoTrash).plan(&tree, dir.id.as_ref().unwrap());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if as_root {
        return;
    }
    assert!(!view.complete && !dir.complete && home.node(&tree, "free").complete);
    assert_eq!(dir.logical_bytes, 7);
    let node = dir.children.iter().find(|child| child.name == "locked").unwrap();
    assert_eq!(node.unmeasured, Some(UnmeasuredReason::PermissionDenied));
    assert_eq!(tree.gaps().iter().map(|gap| &gap.path).collect::<Vec<_>>(), [&locked]);
    assert_eq!(dir.kept_because, Some(Kept::Incomplete));
    assert!(matches!(plan, Err(LensError::Kept(Kept::Incomplete))));
}

#[test]
fn partial_mode_skips_private_places_and_says_so() {
    let home = Home::new(&[
        ("Library/Containers/com.apple.example/x", 90_000),
        ("Library/Safari/History.db", 5_000),
        ("Library/Other/x", 7),
    ]);
    let off_limits = OffLimits::new(FullDiskAccess::NotGranted, home.guard.home());
    let walk = WalkOptions { off_limits, ..Default::default() };
    let tree = SizeTree::scan(home.guard.home(), &walk).unwrap();
    let library = home.node(&tree, "Library");
    assert_eq!((library.logical_bytes, library.complete), (7, false));
    // Containers are skipped one by one, and those of Apple's apps always are.
    for name in ["Containers/com.apple.example", "Safari"] {
        let node = home.node(&tree, &format!("Library/{name}"));
        assert_eq!(node.unmeasured, Some(UnmeasuredReason::NeedsFullDiskAccess), "{name}");
        assert!(node.children.is_empty() && !node.complete);
        let kept = matches!(node.kept_because, Some(Kept::Guard(_) | Kept::Incomplete));
        assert!(kept, "{name}: {:?}", node.kept_because);
    }
    let areas = tree.skipped_areas(home.guard.home());
    let names: Vec<_> = areas.iter().map(|area| area.name.as_str()).collect();
    assert_eq!(names, ["Data of sandboxed apps", "Safari"]);
    assert_eq!(home.scan().skipped_areas(home.guard.home()), []);

    // Looking right into such a place is no way around it.
    let tree = SizeTree::scan(&home.path("Library/Containers/com.apple.example"), &walk).unwrap();
    let root = home.view(&tree, 0, &ALL);
    assert_eq!((root.files, root.unmeasured.is_some()), (0, true));
}

#[test]
fn files_that_changed_since_the_scan_do_no_harm() {
    let home = Home::new(&[("dir/a", 5_000), ("dir/b", 6_000), ("gone/a", 9_000)]);
    let tree = home.scan();
    home.write("dir/a", 80_000);
    fs::remove_file(home.path("dir/b")).unwrap();
    fs::remove_dir_all(home.path("gone")).unwrap();
    let view = home.view(&tree, 0, &ALL);
    assert_eq!(view.logical_bytes, 20_000, "sizes of folders are from the scan");
    assert_eq!(names(&home.node(&tree, "dir")), ["a"]);
    let gone = home.node(&tree, "gone");
    assert_eq!((names(&gone), gone.children[0].items), (vec!["other"], 1));
}

#[test]
fn only_folders_can_be_scanned_and_a_scan_can_be_stopped() {
    let home = Home::new(&[("file", 1), ("dir/x", 1)]);
    for path in ["file", "missing"] {
        let result = SizeTree::scan(&home.path(path), &WalkOptions::default());
        assert!(matches!(result, Err(LensError::Scan(ScanError::Root { .. }))), "{path}");
    }
    // The real folder is what counts, also for the path guard.
    symlink(home.path("dir"), home.path("link")).unwrap();
    let tree = SizeTree::scan(&home.path("link"), &WalkOptions::default()).unwrap();
    assert_eq!(tree.root(), home.path("dir"));

    let options = WalkOptions::default();
    options.cancel.cancel();
    let result = SizeTree::scan(home.guard.home(), &options);
    assert!(matches!(result, Err(LensError::Scan(ScanError::Cancelled))));
}

/// Swaps the item for another one right when it is moved.
struct Swapping<'a>(&'a FolderTrash, PathBuf);

impl Trash for Swapping<'_> {
    fn folder(&self) -> PathBuf {
        self.0.folder()
    }

    fn put(&self, item: &GuardedPath) -> io::Result<PathBuf> {
        fs::rename(item.as_path(), item.as_path().with_extension("old"))?;
        fs::rename(&self.1, item.as_path())?;
        self.0.put(item)
    }

    fn holds(&self, path: &std::path::Path) -> bool {
        self.0.holds(path)
    }
}

#[test]
fn an_item_swapped_during_the_move_goes_back() {
    let home = Home::new(&[("dir/file", 10), ("precious", 20)]);
    let mut tree = home.scan();
    let precious = ItemId::at(&home.path("precious")).unwrap();
    let id = home.node(&tree, "dir/file").id.unwrap();
    let trash = Swapping(&home.trash, home.path("precious"));
    let lens = home.lens(&trash);
    let plan = lens.plan(&tree, &id).unwrap();
    let result = lens.run(&mut tree, &plan, &mut home.journal());
    assert!(matches!(result, Err(LensError::Skipped(SkipReason::Changed))));
    assert!(ItemId::at(&home.path("dir/file")).unwrap().matches(&precious));
    assert!(tree.path(&id).is_some());
}
