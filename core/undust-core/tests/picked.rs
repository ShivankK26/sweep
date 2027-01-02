//! Duplicates and large files in fake home folders, including attempts to reach what the
//! user did not pick or must not pick.
#![allow(clippy::disallowed_methods)]

use std::{
    collections::BTreeMap,
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use undust_core::{
    Catalog, FolderTrash, GuardedPath, History, InUseProbe, ItemId, Journal, OpenPath, PathGuard,
    ScanError, SkipReason, Tier, Trash, UndoOutcome, UndoTarget, WalkOptions, Watch,
    journal::Event,
    lens::Kept,
    picked::{
        DUPLICATES, DuplicateOptions, DuplicateReport, FindError, Keep, LARGE_FILES, LargeOptions,
        LargeReport, PickError, PickPlan, PickReport, PickedTrash, UsedBasis, find_duplicates,
        find_large,
    },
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

struct Home {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    catalog: Catalog,
    machine: Machine,
}

impl Home {
    /// With files of this content.
    fn new(files: &[(&str, &[u8])]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let guard = PathGuard::for_home(tmp.path()).unwrap();
        let home = Self {
            trash: FolderTrash::new(guard.home()),
            guard,
            catalog: Catalog::embedded().unwrap(),
            machine: Machine::default(),
            _tmp: tmp,
        };
        for (file, content) in files {
            home.write(file, content);
        }
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }

    fn write(&self, file: &str, content: &[u8]) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        // Before that, macOS does not know the size on the disk.
        fs::File::open(path).unwrap().sync_all().unwrap();
    }

    fn set_times(&self, file: &str, accessed: SystemTime, modified: SystemTime) {
        let times = fs::FileTimes::new().set_accessed(accessed).set_modified(modified);
        let file = fs::File::options().write(true).open(self.path(file)).unwrap();
        file.set_times(times).unwrap();
    }

    fn try_duplicates(&self, folders: &[&str]) -> Result<DuplicateReport, FindError> {
        let options = DuplicateOptions {
            folders: folders.iter().map(|folder| self.path(folder)).collect(),
            ..Default::default()
        };
        find_duplicates(&self.guard, &self.catalog, &options)
    }

    fn duplicates(&self) -> DuplicateReport {
        self.try_duplicates(&[""]).unwrap()
    }

    fn large(&self, min_bytes: u64, unused_for: Option<Duration>) -> LargeReport {
        let options = LargeOptions {
            folders: vec![self.path("")],
            min_bytes,
            unused_for,
            limit: 100,
            walk: WalkOptions::default(),
        };
        find_large(&self.guard, &self.catalog, &options).unwrap()
    }

    fn mover(&self) -> PickedTrash<'_> {
        PickedTrash {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &self.machine,
            trash: &self.trash,
            walk: WalkOptions::default(),
        }
    }

    fn plan(&self, report: &DuplicateReport, picks: &[&str]) -> Result<PickPlan, PickError> {
        let paths: Vec<PathBuf> = picks.iter().map(|pick| self.path(pick)).collect();
        self.mover().plan_duplicates(report, &paths)
    }

    fn run(&self, plan: PickPlan) -> PickReport {
        let mut journal = Journal::open(self.guard.home()).unwrap();
        self.mover().run(plan, &mut journal, &Watch::default()).unwrap()
    }

    fn undo(&self, id: &str) -> Vec<UndoOutcome> {
        let mut journal = Journal::open(self.guard.home()).unwrap();
        let target = UndoTarget::Id(id.into());
        let done = undo(&self.guard, &self.trash, &mut journal, &target).unwrap();
        done.into_iter().map(|undone| undone.outcome).collect()
    }

    /// The files of each group, below the home folder.
    fn groups(&self, report: &DuplicateReport) -> Vec<Vec<String>> {
        let mut groups: Vec<Vec<String>> = report
            .groups
            .iter()
            .map(|group| group.files.iter().map(|f| self.relative(&f.file.path)).collect())
            .collect();
        groups.sort();
        groups
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(self.guard.home()).unwrap().to_str().unwrap().into()
    }

    fn suggest(&self, report: &DuplicateReport, keep: &Keep) -> Vec<String> {
        report.suggest(keep).into_iter().map(|path| self.relative(path)).collect()
    }
}

fn day(n: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000 + n * 86_400)
}

/// Different at one place only.
fn content(length: usize, at: usize) -> Vec<u8> {
    let mut content = vec![7; length];
    content[at] = 1;
    content
}

#[test]
fn only_equal_content_counts() {
    let big = 200_000;
    let home = Home::new(&[
        ("Documents/a", &content(big, 0)),
        ("Downloads/deep/er/a copy", &content(big, 0)),
        ("Pictures/a", &content(big, 0)),
        // The same length and mostly the same content.
        ("Documents/start", &content(big, 1)),
        ("Documents/middle", &content(big, big / 2)),
        ("Documents/middle2", &content(big, big / 2 + 1)),
        ("Documents/end", &content(big, big - 1)),
        // Short files are read as a whole at once.
        ("x/small", b"small"),
        ("x/small2", b"small"),
        ("x/other", b"SMALL"),
        ("x/empty", b""),
        ("x/empty2", b""),
    ]);
    let report = home.duplicates();
    assert_eq!(
        home.groups(&report),
        [
            vec!["Documents/a", "Downloads/deep/er/a copy", "Pictures/a"],
            vec!["x/small", "x/small2"]
        ]
    );
    // The most to gain first.
    let first = &report.groups[0];
    assert_eq!((first.logical_bytes, first.hash.len()), (200_000, 64));
    assert_eq!(first.reclaimable_bytes, 2 * first.files[0].file.allocated_bytes);
    assert!(first.files.iter().all(|f| f.file.kept_because.is_none()));
    assert_eq!(report.sharing_already, 0);
    assert_eq!(report.places.files_checked, 10);
    assert!(report.places.unmeasured.is_empty());

    let options =
        DuplicateOptions { folders: vec![home.path("")], min_bytes: 1000, ..Default::default() };
    let report = find_duplicates(&home.guard, &home.catalog, &options).unwrap();
    assert_eq!((report.groups.len(), report.places.files_checked), (1, 7));
    // Those with equal ends were read as a whole: the three copies and the two "middle".
    assert_eq!(options.progress.bytes(), (1_000_000, 1_000_000));
}

#[test]
fn a_file_is_never_a_duplicate_of_itself() {
    let home = Home::new(&[("Documents/in/a", b"same"), ("Documents/b", b"same")]);
    // The same places in several ways.
    let folders =
        ["Documents", "Documents/in", "Documents/in/", "Documents/./in", "Documents/../Documents"];
    let report = home.try_duplicates(&folders).unwrap();
    assert_eq!(home.groups(&report), [["Documents/b", "Documents/in/a"]]);
    assert_eq!(report.places.folders, [home.path("Documents")]);

    symlink(home.path("Documents"), home.path("link")).unwrap();
    symlink(home.path("Documents/b"), home.path("Documents/link")).unwrap();
    let report = home.try_duplicates(&["link", "Documents/in"]).unwrap();
    assert_eq!(home.groups(&report), [["Documents/b", "Documents/in/a"]]);
}

#[test]
fn hard_links_are_one_copy() {
    let home =
        Home::new(&[("only/a", &[1; 50_000]), ("both/a", &[2; 50_000]), ("both/z", &[2; 50_000])]);
    fs::hard_link(home.path("only/a"), home.path("only/link")).unwrap();
    fs::hard_link(home.path("both/a"), home.path("both/link")).unwrap();
    let report = home.duplicates();
    assert_eq!(home.groups(&report), [["both/a", "both/link", "both/z"]]);
    assert_eq!(report.sharing_already, 1, "the two in 'only'");
    let group = &report.groups[0];
    assert_eq!(group.files.iter().map(|f| f.copy).collect::<Vec<_>>(), [0, 0, 1]);
    let size = group.files[2].file.allocated_bytes;
    assert_eq!(group.reclaimable_bytes, size, "one of the two copies stays");
    assert_eq!(group.files[0].file.reclaimable_bytes, 0, "its other link keeps the data");
    assert_eq!(group.files[2].file.reclaimable_bytes, size);

    // Removing a link of the file that stays would give nothing back.
    home.set_times("both/a", day(9), day(9));
    home.set_times("both/z", day(1), day(1));
    let report = home.duplicates();
    assert_eq!(home.suggest(&report, &Keep::Newest), ["both/z"]);
    assert_eq!(home.suggest(&report, &Keep::Oldest), ["both/a", "both/link"]);

    // The other links touch each other's change time. That is no reason to stop.
    let plan = home.plan(&report, &["both/a", "both/link"]).unwrap();
    assert_eq!(plan.reclaimable_bytes, size);
    let result = home.run(plan);
    assert_eq!((result.moved.len(), result.moved_bytes), (2, size), "{:?}", result.skipped);
    assert!(home.path("both/z").exists() && !home.path("both/link").exists());
}

/// Moving one link touches the change time of the one that stays.
#[test]
fn a_link_that_stays_still_counts_as_unchanged() {
    let home = Home::new(&[("d/a", b"same"), ("d/x", b"same"), ("d/y", b"same")]);
    fs::hard_link(home.path("d/a"), home.path("d/b")).unwrap();
    let report = home.duplicates();
    let result = home.run(home.plan(&report, &["d/a", "d/x", "d/y"]).unwrap());
    assert_eq!(result.moved.len(), 3, "{:?}", result.skipped);
    assert_eq!(fs::read(home.path("d/b")).unwrap(), b"same");
}

/// Clones use the same blocks, so there is nothing to gain from them.
#[cfg(target_os = "macos")]
#[test]
fn clones_are_one_copy() {
    let home = Home::new(&[
        ("only/a", &[1; 500_000]),
        ("both/a", &[2; 500_000]),
        ("both/z", &[2; 500_000]),
    ]);
    let clone = |from: &str, to: &str| {
        let status = std::process::Command::new("cp")
            .args(["-c".as_ref(), home.path(from).as_os_str(), home.path(to).as_os_str()])
            .status();
        assert!(status.unwrap().success());
        fs::File::open(home.path(to)).unwrap().sync_all().unwrap();
    };
    clone("only/a", "only/clone");
    clone("both/a", "both/clone");
    let report = home.duplicates();
    assert!(report.places.apfs_clones_detected);
    assert_eq!(home.groups(&report), [["both/a", "both/clone", "both/z"]]);
    assert_eq!(report.sharing_already, 1);
    let group = &report.groups[0];
    assert_eq!(group.files.iter().map(|f| f.copy).collect::<Vec<_>>(), [0, 0, 1]);
    assert!(group.reclaimable_bytes >= 500_000 && group.reclaimable_bytes < 600_000);
    assert!(group.files[1].file.reclaimable_bytes < 100_000);
    let plan = home.plan(&report, &["both/clone"]).unwrap();
    assert!(plan.reclaimable_bytes < 100_000);
}

#[test]
fn suggestions_keep_what_they_say() {
    let home = Home::new(&[
        ("a/1", b"one"),
        ("b/1", b"one"),
        ("c/1", b"one"),
        ("b/2", b"two"),
        ("c/2", b"two"),
    ]);
    for (file, n) in [("a/1", 1), ("b/1", 3), ("c/1", 3), ("b/2", 5), ("c/2", 4)] {
        home.set_times(file, day(n), day(n));
    }
    let report = home.duplicates();
    let suggest = |keep: &Keep| {
        let mut paths = home.suggest(&report, keep);
        paths.sort();
        paths
    };
    // Two are equally new, so the first by path stays.
    assert_eq!(suggest(&Keep::Newest), ["a/1", "c/1", "c/2"]);
    assert_eq!(suggest(&Keep::Oldest), ["b/1", "b/2", "c/1"]);
    assert_eq!(suggest(&Keep::InFolder(home.path("a"))), ["b/1", "c/1"], "'2' is not in there");
    assert_eq!(suggest(&Keep::InFolder(home.path("b"))), ["a/1", "c/1", "c/2"]);
    assert!(suggest(&Keep::InFolder(home.path(""))).is_empty(), "all of them are in there");
    assert!(suggest(&Keep::InFolder(home.path("missing"))).is_empty());
    // Part of a name is not a folder.
    assert!(suggest(&Keep::InFolder("a".into())).is_empty());
}

/// Every possible selection, with copies, a hard link, and files that changed after the
/// user looked.
#[test]
fn whatever_is_picked_one_copy_stays() {
    let files = ["d/a", "d/b", "d/c", "d/link"];
    for picks in 0..1u32 << files.len() {
        for changed in [None, Some("d/a"), Some("d/c")] {
            let home = Home::new(&[("d/a", b"same"), ("d/b", b"same"), ("d/c", b"same")]);
            fs::hard_link(home.path("d/b"), home.path("d/link")).unwrap();
            let report = home.duplicates();
            let picked: Vec<&str> =
                (0..files.len()).filter(|i| picks & (1 << i) != 0).map(|i| files[i]).collect();
            let plan = match home.plan(&report, &picked) {
                Ok(plan) => plan,
                Err(PickError::NothingSelected) if picked.is_empty() => continue,
                Err(PickError::LastCopy(_)) if picked.len() == files.len() => continue,
                Err(e) => panic!("{picked:?}: {e}"),
            };
            if let Some(changed) = changed {
                fs::write(home.path(changed), "other").unwrap();
            }
            let result = home.run(plan);
            let left = files.iter().filter(|f| fs::read(home.path(f)).is_ok_and(|c| c == b"same"));
            assert!(left.count() >= 1, "{picked:?}, {changed:?} changed: {result:?}");
            for file in files.iter().filter(|file| !picked.contains(file)) {
                assert!(home.path(file).exists(), "{file} was not picked");
            }
            if let Some(changed) = changed {
                assert_eq!(fs::read(home.path(changed)).unwrap(), b"other");
            }
        }
    }
}

#[test]
fn the_last_copy_is_refused_as_a_whole() {
    let home = Home::new(&[("a", b"1"), ("b", b"1"), ("c", b"2"), ("d", b"2")]);
    let report = home.duplicates();
    let error = home.plan(&report, &["a", "c", "d"]).unwrap_err();
    assert!(matches!(&error, PickError::LastCopy(path) if *path == home.path("c")), "{error}");

    // The copy that should stay goes away, or is not the same any more.
    for change in [
        (&|home: &Home| fs::remove_file(home.path("b")).unwrap()) as &dyn Fn(&Home),
        &|home| fs::write(home.path("b"), "2").unwrap(),
        &|home| {
            fs::remove_file(home.path("b")).unwrap();
            symlink(home.path("a"), home.path("b")).unwrap();
        },
        &|home| {
            fs::rename(home.path("b"), home.path("e")).unwrap();
            fs::write(home.path("b"), "1").unwrap();
        },
    ] {
        let home = Home::new(&[("a", b"1"), ("b", b"1")]);
        let report = home.duplicates();
        let plan = home.plan(&report, &["a"]).unwrap();
        assert_eq!(plan.files()[0].staying_copy, Some(home.path("b")));
        change(&home);
        let result = home.run(plan);
        assert_eq!(result.skipped[0].reason, SkipReason::LastCopy);
        assert!(result.moved.is_empty() && home.path("a").exists());
        // And a new plan sees it too.
        let plan = home.plan(&report, &["a"]).unwrap();
        assert!(plan.files().is_empty());
        assert_eq!(plan.skipped[0].reason, SkipReason::LastCopy);
    }
}

#[test]
fn picked_documents_move_and_come_back() {
    let home = Home::new(&[("Documents/a.pdf", b"same"), ("Desktop/a.pdf", b"same")]);
    let path = home.path("Documents/a.pdf");
    assert!(home.guard.admit(&path).is_err(), "closed for everything else");
    let report = home.duplicates();
    let plan = home.plan(&report, &["Documents/a.pdf"]).unwrap();
    assert_eq!(plan.files()[0].path(), path);
    assert!(path.exists(), "a plan changes nothing");
    let result = home.run(plan);
    assert!(result.is_ok() && !path.exists() && home.path("Desktop/a.pdf").exists());

    let history = History::read(home.guard.home()).unwrap();
    let sessions = sessions(&home.guard, &home.trash, &history);
    assert_eq!((sessions.len(), sessions[0].restorable_items), (1, 1));
    assert_eq!(sessions[0].rule_ids, [DUPLICATES]);
    assert_eq!(sessions[0].items[0].tier, Tier::Personal);
    assert_eq!(home.undo(&result.run_id), [UndoOutcome::Restored]);
    assert_eq!(fs::read(&path).unwrap(), b"same");
}

/// The journal is a plain file, so someone could write anything into it.
#[test]
fn a_forged_journal_opens_no_protected_place() {
    let home =
        Home::new(&[("Documents/a", b"same"), ("Documents/b", b"same"), (".ssh/config", b"")]);
    fs::create_dir_all(home.path("Library/LaunchAgents")).unwrap();
    let report = home.duplicates();
    let result = home.run(home.plan(&report, &["Documents/a"]).unwrap());
    let trashed = PathBuf::from(&result.moved[0].trashed_path);
    let mut journal = Journal::open(home.guard.home()).unwrap();
    let mut ids = Vec::new();
    for (rule_id, place) in [
        (DUPLICATES, ".ssh/authorized_keys"),
        (DUPLICATES, "Library/LaunchAgents/evil.plist"),
        (LARGE_FILES, "Documents/.hidden"),
        // Without the mark of a pick, documents are closed for an undo as well.
        ("space_lens", "Documents/a"),
        ("picked:", "Documents/a"),
    ] {
        let event = Event::Trashed {
            intent_id: "x".into(),
            original_path: home.path(place).display().to_string(),
            trashed_path: trashed.display().to_string(),
            allocated_bytes: 0,
            item: ItemId::at(&trashed).unwrap(),
        };
        ids.push(journal.append("rx", rule_id, Tier::Personal, event).unwrap());
    }
    drop(journal);
    for id in ids {
        let outcome = home.undo(&id);
        assert!(matches!(outcome[..], [UndoOutcome::Refused(_)]), "{id}: {outcome:?}");
    }
    assert!(trashed.exists());
}

/// Whatever the list or the request says, these are out of reach.
#[test]
fn protected_places_are_neither_listed_nor_moved() {
    let protected = [
        ".ssh/id_ed25519",
        ".config/app/x",
        "Library/Mail/V10/a.mbox",
        "Library/Messages/chat.db",
        "Library/Keychains/login.keychain-db",
        "Library/Caches/com.example/x",
        "Applications/Tool.app/Contents/MacOS/Tool",
        "Dropbox/x",
        "Documents/project/.git/objects/x",
        "Documents/project/node_modules/x/index.js",
        "Documents/Odd.bundled/Contents/Info.plist",
        "Pictures/Photos Library.photoslibrary/originals/x.heic",
    ];
    let mut files: Vec<(&str, &[u8])> =
        protected.iter().map(|path| (*path, &b"same"[..])).collect();
    files.extend([
        ("Documents/a", &b"same"[..]),
        ("Documents/b", b"same"),
        ("Documents/keys.kdbx", b"same"),
    ]);
    let home = Home::new(&files);
    let report = home.duplicates();
    assert_eq!(home.groups(&report), [["Documents/a", "Documents/b", "Documents/keys.kdbx"]]);
    // Listed, so the user knows, but locked.
    let secret = &report.groups[0].files[2].file;
    assert!(matches!(secret.kept_because, Some(Kept::Guard(_))));
    assert_eq!(home.suggest(&report, &Keep::InFolder(home.path("Documents/b"))).len(), 0);
    let left_out: Vec<_> = report.places.left_out.iter().map(|p| home.relative(p)).collect();
    assert_eq!(
        left_out,
        [
            "Applications",
            "Documents/Odd.bundled",
            "Documents/project/node_modules",
            "Dropbox",
            "Library",
            "Pictures/Photos Library.photoslibrary",
        ]
    );
    let large = home.large(0, None);
    assert_eq!(large.matching_files, 3);

    let plan = home.plan(&report, &["Documents/keys.kdbx"]).unwrap();
    assert!(plan.files().is_empty());
    assert!(matches!(plan.skipped[0].reason, SkipReason::Guard(_)));

    // A path from somewhere else stops everything, the good ones too.
    for path in protected {
        let paths = [home.path("Documents/a"), home.path(path)];
        for error in [
            home.mover().plan_duplicates(&report, &paths).unwrap_err(),
            home.mover().plan_large(&large, &paths).unwrap_err(),
        ] {
            assert!(matches!(&error, PickError::NotListed(p) if *p == paths[1]), "{error}");
        }
        assert!(home.path(path).exists());
    }
    for path in ["/etc/hosts", "Documents/a", "", "/"] {
        let error = home.mover().plan_duplicates(&report, &[path.into()]).unwrap_err();
        assert!(matches!(error, PickError::NotListed(_)), "{path}");
    }
}

#[test]
fn folders_without_files_of_the_user_are_refused() {
    let home =
        Home::new(&[("Library/Caches/x", b"x"), (".ssh/id", b"x"), ("Documents/file", b"x")]);
    let refused = |folder: PathBuf| {
        let options = DuplicateOptions { folders: vec![folder], ..Default::default() };
        find_duplicates(&home.guard, &home.catalog, &options).unwrap_err()
    };
    let places = ["Library", "Library/Caches", ".ssh"].map(|folder| home.path(folder));
    for folder in places.into_iter().chain(["/".into(), "/etc".into(), "/usr/share".into()]) {
        let error = refused(folder);
        assert!(matches!(error, FindError::Refused { .. }), "{error}");
    }
    for folder in [home.path("missing"), home.path("Documents/file")] {
        assert!(matches!(refused(folder), FindError::Scan(ScanError::Root { .. })));
    }
    assert!(matches!(home.try_duplicates(&[]), Err(FindError::NoFolder)));
}

#[test]
fn a_file_that_changed_or_is_in_use_stays() {
    let changes: BTreeMap<&str, &dyn Fn(&mut Home)> = BTreeMap::from([
        ("content", (&|home: &mut Home| fs::write(home.path("Documents/a"), "SAME").unwrap()) as _),
        (
            "replaced",
            (&|home: &mut Home| {
                fs::write(home.path("Documents/new"), "same").unwrap();
                fs::rename(home.path("Documents/new"), home.path("Documents/a")).unwrap();
            }) as _,
        ),
        (
            "a link instead",
            (&|home: &mut Home| {
                fs::remove_file(home.path("Documents/a")).unwrap();
                symlink(home.path(".ssh/id"), home.path("Documents/a")).unwrap();
            }) as _,
        ),
        (
            "a folder instead",
            (&|home: &mut Home| {
                fs::remove_file(home.path("Documents/a")).unwrap();
                fs::create_dir(home.path("Documents/a")).unwrap();
                fs::write(home.path("Documents/a/precious"), "x").unwrap();
            }) as _,
        ),
        (
            "the parent is a link",
            (&|home: &mut Home| {
                fs::rename(home.path("Documents"), home.path("Moved")).unwrap();
                symlink(home.path("Moved"), home.path("Documents")).unwrap();
            }) as _,
        ),
        (
            "the parent is a link to a private folder",
            (&|home: &mut Home| {
                fs::rename(home.path("Documents"), home.path("Moved")).unwrap();
                fs::hard_link(home.path("Moved/a"), home.path(".ssh/a")).unwrap();
                symlink(home.path(".ssh"), home.path("Documents")).unwrap();
            }) as _,
        ),
        ("open", (&|home: &mut Home| home.machine.open.push(home.path("Documents/a"))) as _),
        ("not knowing", (&|home: &mut Home| home.machine.blind = true) as _),
    ]);
    for (name, change) in changes {
        let mut home =
            Home::new(&[("Documents/a", b"same"), ("Downloads/b", b"same"), (".ssh/id", b"same")]);
        let report = home.duplicates();
        let plan = home.plan(&report, &["Documents/a"]).unwrap();
        assert_eq!(plan.files().len(), 1);
        change(&mut home);
        let result = home.run(plan);
        assert!(result.moved.is_empty(), "{name}: {result:?}");
        assert_eq!(result.skipped.len(), 1, "{name}");
        assert!(home.path("Documents/a").symlink_metadata().is_ok(), "{name}");
        assert!(home.path(".ssh/id").exists());
        assert!(result.is_ok(), "{name}: being careful is no failure");
    }
}

/// Fails the test if something arrives here.
struct NoTrash;

impl Trash for NoTrash {
    fn folder(&self) -> PathBuf {
        "/none".into()
    }

    fn put(&self, item: &GuardedPath) -> io::Result<PathBuf> {
        panic!("{item} must not be moved");
    }

    fn holds(&self, _: &Path) -> bool {
        false
    }
}

#[test]
fn a_stopped_move_and_a_stopped_search() {
    let home = Home::new(&[("a", b"same"), ("b", b"same")]);
    let report = home.duplicates();
    let watch = Watch::default();
    watch.cancel.cancel();
    let plan = home.plan(&report, &["a"]).unwrap();
    let mover = PickedTrash { trash: &NoTrash, ..home.mover() };
    let mut journal = Journal::open(home.guard.home()).unwrap();
    let result = mover.run(plan, &mut journal, &watch).unwrap();
    assert!(result.stopped.is_some() && result.moved.is_empty() && !result.is_ok());

    let walk = WalkOptions { cancel: watch.cancel, ..Default::default() };
    let options = DuplicateOptions { folders: vec![home.path("")], walk, ..Default::default() };
    let error = find_duplicates(&home.guard, &home.catalog, &options).unwrap_err();
    assert!(matches!(error, FindError::Scan(ScanError::Cancelled)));
}

#[test]
fn large_files_are_filtered_by_size_and_use() {
    let home = Home::new(&[
        ("Movies/film.mov", &[1; 900_000]),
        ("Downloads/new.dmg", &[2; 500_000]),
        ("Downloads/small", &[3; 1000]),
    ]);
    let report = home.large(100_000, None);
    let names = |report: &LargeReport| -> Vec<String> {
        report.files.iter().map(|f| home.relative(&f.file.path)).collect()
    };
    assert_eq!(names(&report), ["Movies/film.mov", "Downloads/new.dmg"]);
    assert_eq!((report.matching_files, report.unused_for_days), (2, None));

    // It was created just now, and that counts as well where the system knows it.
    let long_ago = day(0);
    home.set_times("Movies/film.mov", long_ago, long_ago);
    // Some systems move the creation time back together with the modification time.
    let created = fs::metadata(home.path("Movies/film.mov")).unwrap().created();
    let month = Duration::from_secs(30 * 86_400);
    let old = home.large(0, Some(month));
    if created.is_ok_and(|created| created > day(1)) {
        assert!(names(&old).is_empty());
    } else {
        assert_eq!(names(&old), ["Movies/film.mov"]);
        assert_eq!(old.unused_for_days, Some(30));
        assert_eq!(old.files[0].used_basis, UsedBasis::Changed);
    }
    // Somebody read it yesterday.
    let yesterday = SystemTime::now() - Duration::from_secs(86_400);
    home.set_times("Movies/film.mov", yesterday, long_ago);
    assert!(names(&home.large(0, Some(month))).is_empty());

    let options = LargeOptions {
        folders: vec![home.path("Movies"), home.path("Downloads")],
        min_bytes: 1,
        unused_for: None,
        limit: 1,
        walk: WalkOptions::default(),
    };
    let limited = find_large(&home.guard, &home.catalog, &options).unwrap();
    assert_eq!((limited.files.len(), limited.matching_files), (1, 3));
}

#[test]
fn picked_large_files_move_and_come_back() {
    let home =
        Home::new(&[("Movies/film.mov", &[1; 900_000]), ("Movies/other.mov", &[2; 900_000])]);
    let report = home.large(1000, None);
    let size = report.files[0].file.allocated_bytes;
    let film = home.path("Movies/film.mov");
    let plan = home.mover().plan_large(&report, std::slice::from_ref(&film)).unwrap();
    assert_eq!((plan.files().len(), plan.reclaimable_bytes), (1, size));
    assert_eq!(plan.files()[0].staying_copy, None);
    let result = home.run(plan);
    assert!(!film.exists() && home.path("Movies/other.mov").exists());
    assert_eq!(result.moved_bytes, size);
    // The same request again: it is gone, so there is nothing to move.
    let again = home.mover().plan_large(&report, std::slice::from_ref(&film)).unwrap();
    assert!(again.files().is_empty() && again.skipped.len() == 1);
    assert_eq!(home.undo(&result.run_id), [UndoOutcome::Restored]);
    assert!(film.exists());
    assert!(matches!(home.mover().plan_large(&report, &[]), Err(PickError::NothingSelected)));
}

#[test]
fn folders_in_icloud_are_pointed_out() {
    let home = Home::new(&[
        ("Documents/a", b"x"),
        ("Downloads/a", b"y"),
        ("Library/Mobile Documents/com~apple~CloudDocs/Documents/x", b"x"),
    ]);
    let synced = |folder: &str| home.try_duplicates(&[folder]).unwrap().places.synced_by_icloud;
    assert_eq!(synced(""), [home.path("Documents")]);
    assert_eq!(synced("Documents"), [home.path("Documents")]);
    assert!(synced("Downloads").is_empty());
}
