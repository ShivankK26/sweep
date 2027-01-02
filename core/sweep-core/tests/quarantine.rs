//! Sweep's own quarantine: undo survives an emptied Trash, and items go on to the Trash
//! after their days there.
#![allow(clippy::disallowed_methods)]

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use sweep_core::{
    Catalog, Cleaner, Commands, FolderTrash, History, InUseProbe, Journal, OpenPath, PathGuard,
    ScanOptions, Selection, Tier, Tools, Trash, UndoOutcome, UndoTarget,
    journal::Event,
    quarantine::{self, Held, KEEP_BYTES, KEEP_DAYS, Quarantine, Status},
    scan,
};

struct Idle;

impl InUseProbe for Idle {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        Ok(Vec::new())
    }
}

const RULE: &str = "id: test.cache\napp: {name: Test}\ncategory: system\ntier: 1\n\
    targets: [{path: ~/cache, search: children}]\naction: {type: trash}\nrebuild: {cost: low}\nexplanation: Test\n\
    verified: {macos: '15.2', measured_bytes: 1, date: '2026-12-24'}\n";

struct Home {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    quarantine: Quarantine,
}

impl Home {
    fn new(files: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("home")).unwrap();
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let quarantine = Quarantine::new(guard.home(), Box::new(FolderTrash::new(guard.home())));
        for file in files {
            let path = guard.home().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
        Self { _tmp: tmp, guard, quarantine }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }

    fn journal(&self) -> Journal {
        Journal::open(self.guard.home()).unwrap()
    }

    fn clean(&self) -> Vec<String> {
        let catalog = Catalog::from_sources([("test.cache.yaml", RULE)]).unwrap();
        let report = scan(&catalog, &ScanOptions::new(self.guard.home()), &Idle).unwrap();
        let tools = Tools::in_dirs(self.guard.home(), []);
        let cleaner = Cleaner {
            catalog: &catalog,
            guard: &self.guard,
            probe: &Idle,
            trash: &self.quarantine,
            tools: &tools,
        };
        let selection = Selection { tiers: Tier::ALL.to_vec(), rules: None };
        let plan = cleaner.plan(&report, &selection);
        let report = cleaner.run(&plan, &mut self.journal(), Commands::Forbidden).unwrap();
        report.moved.into_iter().map(|moved| moved.trashed_path).collect()
    }

    fn undo(&self) -> Vec<UndoOutcome> {
        let done =
            sweep_core::undo(&self.guard, &self.quarantine, &mut self.journal(), &UndoTarget::Last)
                .unwrap();
        done.into_iter().map(|undone| undone.outcome).collect()
    }

    fn status(&self) -> Status {
        quarantine::status(&self.quarantine, &History::read(self.guard.home()).unwrap())
    }

    fn trash_files(&self) -> PathBuf {
        self.path(".local/share/Trash/files")
    }

    fn released(&self) -> Vec<String> {
        let history = History::read(self.guard.home()).unwrap();
        let released = history.entries().iter().filter_map(|entry| match &entry.event {
            Event::Released { trashed_path, .. } => Some(trashed_path.clone()),
            _ => None,
        });
        released.collect()
    }
}

fn days(n: u64) -> Duration {
    Duration::from_secs(n * 86_400)
}

fn is_in(path: &str, folder: &Path) -> bool {
    Path::new(path).parent() == Some(folder)
}

#[test]
fn a_cleaned_item_waits_in_the_quarantine_and_undo_works_after_the_trash_was_emptied() {
    let home = Home::new(&["cache/a", ".local/share/Trash/files/older"]);
    let moved = home.clean();
    assert_eq!(moved.len(), 1);
    assert!(is_in(&moved[0], &home.quarantine.folder()), "{moved:?}");
    assert_eq!(home.status().items.len(), 1);
    assert_eq!(home.status().keep_days, KEEP_DAYS);

    // Emptied by the user or by another cleaner.
    fs::remove_dir_all(home.trash_files()).unwrap();
    assert_eq!(home.undo(), [UndoOutcome::Restored]);
    assert_eq!(fs::read_to_string(home.path("cache/a")).unwrap(), "cache/a");
    assert!(home.status().items.is_empty());
}

#[test]
fn after_its_days_an_item_goes_on_to_the_trash_and_undo_finds_it_there() {
    let home = Home::new(&["cache/a", "cache/b"]);
    home.clean();
    let now = SystemTime::now();
    let early = quarantine::release(&home.quarantine, &mut home.journal(), now, false).unwrap();
    assert!(early.moved.is_empty() && early.stayed.is_empty(), "{early:?}");

    let later = now + days(KEEP_DAYS) + Duration::from_secs(60);
    let released = quarantine::release(&home.quarantine, &mut home.journal(), later, false);
    let released = released.unwrap();
    assert_eq!(released.moved.len(), 2, "{released:?}");
    assert!(home.status().items.is_empty());
    let now_in = home.released();
    assert!(now_in.iter().all(|path| is_in(path, &home.trash_files())), "{now_in:?}");
    assert_eq!(fs::read_dir(home.quarantine.folder()).unwrap().count(), 0);

    assert_eq!(home.undo(), [UndoOutcome::Restored, UndoOutcome::Restored]);
    assert_eq!(fs::read_to_string(home.path("cache/b")).unwrap(), "cache/b");
}

#[test]
fn asking_sends_everything_on_at_once() {
    let home = Home::new(&["cache/a"]);
    home.clean();
    let now = SystemTime::now();
    let released = quarantine::release(&home.quarantine, &mut home.journal(), now, true).unwrap();
    assert_eq!(released.moved.len(), 1);
    assert!(fs::read_dir(home.trash_files()).unwrap().count() == 1);
}

#[test]
fn an_item_that_changed_in_the_quarantine_stays_there() {
    let home = Home::new(&["cache/a"]);
    let moved = home.clean();
    // Written first, so that it cannot get the number of the old one.
    let other = home.path("other");
    fs::write(&other, "something else").unwrap();
    fs::rename(&other, &moved[0]).unwrap();
    let now = SystemTime::now();
    let released = quarantine::release(&home.quarantine, &mut home.journal(), now, true).unwrap();
    assert!(released.moved.is_empty(), "{released:?}");
    assert!(Path::new(&moved[0]).exists());
    assert!(home.released().is_empty());
}

#[test]
fn a_release_that_was_not_written_down_is_found_in_the_trash() {
    let home = Home::new(&["cache/a"]);
    let moved = home.clean();
    // Sweep stopped after the move and before the journal entry.
    fs::create_dir_all(home.trash_files()).unwrap();
    fs::rename(&moved[0], home.trash_files().join("a")).unwrap();
    home.quarantine.tidy(&mut home.journal()).unwrap();
    assert_eq!(home.released(), [home.trash_files().join("a").display().to_string()]);
    assert_eq!(home.undo(), [UndoOutcome::Restored]);
}

#[test]
fn no_rule_reaches_the_quarantine() {
    let home = Home::new(&["cache/a"]);
    let moved = home.clean();
    let inside = Path::new(&moved[0]);
    assert!(home.guard.check(inside).is_err());
    assert!(home.guard.check(&home.quarantine.folder()).is_err());
}

#[test]
fn beyond_its_size_the_oldest_go_on_first() {
    let held = |id: &str, moved: u64, bytes: u64| Held {
        id: id.into(),
        run_id: "r".into(),
        rule_id: "test.cache".into(),
        original_path: String::new(),
        path: String::new(),
        allocated_bytes: bytes,
        moved_unix_ms: moved,
        release_unix_ms: moved + KEEP_DAYS * 86_400_000,
    };
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let ms = 1_800_000_000_000;
    let items = vec![
        held("old", ms - 3_000, KEEP_BYTES / 2),
        held("middle", ms - 2_000, KEEP_BYTES / 2),
        held("new", ms - 1_000, KEEP_BYTES / 2),
    ];
    let total_bytes = items.iter().map(|held| held.allocated_bytes).sum();
    let status = Status { items, total_bytes, ..Status::default() };
    let ids = |due: Vec<&Held>| due.into_iter().map(|held| held.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(quarantine::due(&status, now, false)), ["old"]);
    assert_eq!(ids(quarantine::due(&status, now, true)), ["old", "middle", "new"]);
    assert_eq!(ids(quarantine::due(&status, now + days(KEEP_DAYS), false)).len(), 3);
}
