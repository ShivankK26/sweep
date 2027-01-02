//! Cleaning and undoing in fake home folders, including attempts to trick it.
#![allow(clippy::disallowed_methods)]

use std::{
    cell::Cell,
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use undust_core::{
    Catalog, CleanReport, Cleaner, Commands, FolderTrash, GuardedPath, History, InUseProbe, ItemId,
    Journal, OpenPath, PathGuard, Plan, ScanOptions, Selection, SkipReason, Tier, Tools, Trash,
    UndoError, UndoOutcome, UndoTarget,
    journal::Event,
    scan,
    undo::{Undone, undoable_items},
};

/// A machine where these programs run and these files are open.
#[derive(Default)]
struct Machine {
    running: Vec<&'static str>,
    open: Vec<PathBuf>,
    /// Open files cannot be listed, like on Linux.
    blind: bool,
}

impl InUseProbe for Machine {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(self.running.iter().map(|s| s.to_string()).collect())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        if self.blind {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let open = |path: &PathBuf| OpenPath { process: "editor".into(), path: path.clone() };
        Ok(self.open.iter().map(open).collect())
    }
}

fn rule(id: &str, tier: u8, targets: &str, extra: &str) -> String {
    let (kind, cost) = if tier <= 2 { ("trash", "low") } else { ("review_only", "high") };
    format!(
        "id: {id}\napp: {{name: Test}}\ncategory: system\ntier: {tier}\ntargets: {targets}\n\
         action: {{type: {kind}}}\nrebuild: {{cost: {cost}}}\nexplanation: Test\n\
         verified: {{macos: '15.2', measured_bytes: 1, date: '2026-12-24'}}\n{extra}"
    )
}

fn catalog(rules: &[String]) -> Catalog {
    let sources: Vec<(String, &str)> = rules
        .iter()
        .map(|yaml| {
            (format!("{}.yaml", yaml.lines().next().unwrap().replace("id: ", "")), yaml.as_str())
        })
        .collect();
    Catalog::from_sources(sources.iter().map(|(f, y)| (f.as_str(), *y))).unwrap()
}

struct Home {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    tools: Tools,
    outside: PathBuf,
}

impl Home {
    /// Every file contains its own path.
    fn new(files: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("home")).unwrap();
        fs::create_dir_all(tmp.path().join("outside")).unwrap();
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let home = Self {
            trash: FolderTrash::new(guard.home()),
            tools: Tools::in_dirs(guard.home(), []),
            outside: tmp.path().canonicalize().unwrap().join("outside"),
            guard,
            _tmp: tmp,
        };
        for file in files {
            home.write(file);
        }
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }

    fn write(&self, file: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, file).unwrap();
    }

    #[track_caller]
    fn assert_intact(&self, files: &[&str]) {
        for file in files {
            assert_eq!(fs::read_to_string(self.path(file)).unwrap(), *file);
        }
    }

    fn plan(&self, catalog: &Catalog, machine: &Machine) -> Plan {
        let report = scan(catalog, &ScanOptions::new(self.guard.home()), machine).unwrap();
        let selection = Selection { tiers: Tier::ALL.to_vec(), rules: None };
        self.cleaner(catalog, machine, &self.trash).plan(&report, &selection)
    }

    fn cleaner<'a>(
        &'a self,
        catalog: &'a Catalog,
        probe: &'a dyn InUseProbe,
        trash: &'a dyn Trash,
    ) -> Cleaner<'a> {
        Cleaner { catalog, guard: &self.guard, probe, trash, tools: &self.tools }
    }

    fn run(&self, catalog: &Catalog, plan: &Plan, machine: &Machine) -> CleanReport {
        self.cleaner(catalog, machine, &self.trash)
            .run(plan, &mut self.journal(), Commands::Allowed)
            .unwrap()
    }

    /// Scan, plan and run in one go.
    fn clean(&self, rules: &[String]) -> CleanReport {
        let catalog = catalog(rules);
        let machine = Machine::default();
        self.run(&catalog, &self.plan(&catalog, &machine), &machine)
    }

    fn undo(&self, target: &str) -> Result<Vec<Undone>, UndoError> {
        let target = match target {
            "last" => UndoTarget::Last,
            id => UndoTarget::Id(id.into()),
        };
        undust_core::undo(&self.guard, &self.trash, &mut self.journal(), &target)
    }

    fn outcome(&self, target: &str) -> UndoOutcome {
        let mut done = self.undo(target).unwrap();
        assert_eq!(done.len(), 1);
        done.remove(0).outcome
    }

    fn journal(&self) -> Journal {
        Journal::open(self.guard.home()).unwrap()
    }

    fn journal_file(&self) -> PathBuf {
        self.path("Library/Application Support/Undust/journal.jsonl")
    }

    fn trashed(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.trash.folder()) else { return Vec::new() };
        let mut names: Vec<_> =
            entries.map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

fn cache_rule() -> Vec<String> {
    vec![rule("t.cache", 1, "[{path: ~/cache, search: children}]", "")]
}

#[test]
fn a_cleanup_and_its_undo_leave_everything_as_it_was() {
    let files = ["cache/a/deep/x", "cache/b", "other/b", "bystander"];
    let home = Home::new(&files);
    symlink(home.path("bystander"), home.path("cache/a/link")).unwrap();
    let rules = [
        rule("t.cache", 1, "[{path: ~/cache, search: children}]", ""),
        rule("t.other", 2, "[{path: ~/other/b}]", ""),
    ];
    let report = home.clean(&rules);
    assert_eq!((report.moved.len(), report.skipped.len(), &report.stopped), (3, 0, &None));
    assert_eq!(home.trashed(), ["a", "b", "b.2"]);
    assert!(home.path("cache").exists() && !home.path("cache/a").exists());
    home.assert_intact(&["bystander"]);

    let moved = &report.moved[0];
    let history = History::read(home.guard.home()).unwrap();
    let listed = undoable_items(&history);
    assert_eq!(listed.len(), 3);
    assert!(listed.iter().all(|i| i.in_trash && i.run_id == report.run_id));
    // Announced first, recorded after.
    let events = history.entries();
    assert!(matches!(&events[0].event, Event::TrashIntent { original_path, .. }
        if *original_path == moved.original_path));
    assert!(matches!(&events[1].event, Event::Trashed { intent_id, trashed_path, .. }
        if *intent_id == events[0].id && *trashed_path == moved.trashed_path));
    assert_eq!((events[1].rule_id.as_str(), events[1].id.as_str()), ("t.cache", &*moved.id));

    let done = home.undo("last").unwrap();
    assert!(done.iter().all(|item| item.outcome == UndoOutcome::Restored));
    home.assert_intact(&files);
    assert_eq!(fs::read_link(home.path("cache/a/link")).unwrap(), home.path("bystander"));
    assert!(home.trashed().is_empty());
    assert_eq!(fs::read_dir(home.path(".local/share/Trash/info")).unwrap().count(), 0);

    assert!(matches!(home.undo("last"), Err(UndoError::NothingToUndo)));
    assert!(matches!(home.undo(&report.run_id), Err(UndoError::AlreadyUndone(_))));
    assert!(matches!(home.undo("nope"), Err(UndoError::UnknownId(_))));
}

#[test]
fn single_items_and_older_cleanups_can_be_undone() {
    let home = Home::new(&["cache/a", "cache/b"]);
    let first = home.clean(&cache_rule());
    home.write("cache/c");
    home.clean(&cache_rule());

    assert_eq!(home.outcome(&first.moved[0].id), UndoOutcome::Restored);
    assert!(matches!(home.undo(&first.moved[0].id), Err(UndoError::AlreadyUndone(_))));
    assert_eq!(home.undo("last").unwrap()[0].original_path, home.path("cache/c").to_str().unwrap());
    assert_eq!(home.outcome("last"), UndoOutcome::Restored);
    home.assert_intact(&["cache/a", "cache/b", "cache/c"]);
}

#[test]
fn only_selected_trash_rules_of_tiers_1_and_2_are_planned() {
    let home = Home::new(&["one/x", "two/x", "personal/x", "keep/x", "admin/x"]);
    let admin = rule("t.admin", 2, "[{path: ~/admin}]", "")
        .replace("{type: trash}", "{type: trash, requires_admin: true}");
    let catalog = catalog(&[
        rule("t.one", 1, "[{path: ~/one}]", ""),
        rule("t.two", 2, "[{path: ~/two}]", ""),
        rule("t.personal", 3, "[{path: ~/personal}]", ""),
        rule("t.keep", 4, "[{path: ~/keep}]", ""),
        admin,
    ]);
    let machine = Machine::default();
    let plan = home.plan(&catalog, &machine);
    let planned: Vec<_> = plan.moves().iter().map(|m| m.rule_id.as_str()).collect();
    assert_eq!(planned, ["t.one", "t.two"]);
    let why = |id: &str| &plan.skipped.iter().find(|s| s.rule_id == id).unwrap().reason;
    assert_eq!(why("t.personal"), &SkipReason::TierNeverCleaned);
    assert_eq!(why("t.keep"), &SkipReason::TierNeverCleaned);
    assert_eq!(why("t.admin"), &SkipReason::NeedsAdmin);

    let report = scan(&catalog, &ScanOptions::new(home.guard.home()), &machine).unwrap();
    let plan = |tiers: &[Tier], rules: Option<&str>| {
        let rules = rules.map(|id| vec![id.to_string()]);
        let selection = Selection { tiers: tiers.to_vec(), rules };
        home.cleaner(&catalog, &machine, &home.trash).plan(&report, &selection).moves().len()
    };
    assert_eq!(plan(&[Tier::Safest], None), 1);
    assert_eq!(plan(&Tier::ALL, Some("t.two")), 1);
    assert_eq!(plan(&[Tier::Safest], Some("t.two")), 0);
    assert_eq!(plan(&Tier::ALL, Some("t.keep")), 0);
}

#[test]
fn the_deny_list_holds_for_the_greediest_rule() {
    let files = ["Documents/a", "Desktop/a", "Downloads/a", ".ssh/id", ".aws/key", "Library/x"];
    let home = Home::new(&files);
    // Rules that name a protected place do not even load; these reach it.
    for (target, allowed) in
        [("~/D*", 0), ("~/.[as]*", 0), ("~/.s*/i*", 0), ("~/L*", 0), ("~/D*/a", 1)]
    {
        let targets = format!("[{{path: '{target}', search: glob}}]");
        let report = home.clean(&[rule("t.greedy", 1, &targets, "")]);
        assert_eq!(report.moved.len(), allowed, "{target}");
        if allowed > 0 {
            assert_eq!(report.moved[0].original_path, home.path("Downloads/a").to_str().unwrap());
            home.undo("last").unwrap();
        }
    }
    home.assert_intact(&files);
}

#[test]
fn the_journal_and_a_protective_rule_are_safe_from_other_rules() {
    let home = Home::new(&["cache/a", "place/keep/x", "place/y"]);
    home.clean(&cache_rule());
    let support = "[{path: '~/Library/Application Support', search: children, include: ['^S']}]";
    let report = home.clean(&[
        rule("t.support", 1, support, ""),
        rule("t.loose", 1, "[{path: ~/place}]", ""),
        rule("t.strict", 4, "[{path: ~/place/keep}]", ""),
    ]);
    assert_eq!(report.moved, []);
    assert!(home.journal_file().exists());
    home.assert_intact(&["place/keep/x", "place/y"]);
}

#[test]
fn anything_that_changed_since_the_scan_stays() {
    type Change = fn(&Home);
    let changes: [(&str, Change); 6] = [
        ("new file", |h| h.write("cache/item/new")),
        ("new contents", |h| fs::write(h.path("cache/item/x"), "cache/ITEM/x").unwrap()),
        ("removed file", |h| fs::remove_file(h.path("cache/item/x")).unwrap()),
        ("replaced folder", |h| {
            fs::rename(h.path("cache/item"), h.path("aside")).unwrap();
            h.write("cache/item/x");
        }),
        ("replaced by a link", |h| {
            fs::rename(h.path("cache/item"), h.path("aside")).unwrap();
            symlink(&h.outside, h.path("cache/item")).unwrap();
        }),
        ("now a file", |h| {
            fs::rename(h.path("cache/item"), h.path("aside")).unwrap();
            h.write("cache/item");
        }),
    ];
    for (name, change) in changes {
        let home = Home::new(&["cache/item/x"]);
        let catalog = catalog(&cache_rule());
        let machine = Machine::default();
        let plan = home.plan(&catalog, &machine);
        assert_eq!(plan.moves().len(), 1);
        std::thread::sleep(std::time::Duration::from_millis(20));
        change(&home);
        let report = home.run(&catalog, &plan, &machine);
        assert_eq!(report.moved, [], "{name}");
        assert_eq!(report.skipped[0].reason, SkipReason::Changed, "{name}");
        assert!(fs::symlink_metadata(home.path("cache/item")).is_ok(), "{name}");
        assert!(home.trashed().is_empty() && home.journal().entries().is_empty(), "{name}");
    }
}

#[test]
fn an_item_that_disappeared_is_skipped() {
    let home = Home::new(&["cache/a", "cache/b"]);
    let catalog = catalog(&cache_rule());
    let machine = Machine::default();
    let plan = home.plan(&catalog, &machine);
    fs::remove_file(home.path("cache/a")).unwrap();
    let report = home.run(&catalog, &plan, &machine);
    assert_eq!((report.moved.len(), report.skipped.len()), (1, 1));
}

/// The classic attack: a folder that was checked becomes a link to a place that
/// must not be touched.
#[test]
fn a_parent_swapped_for_a_link_does_not_lead_outside() {
    let home = Home::new(&["cache/sub/item/x", ".ssh/item/x"]);
    let catalog = catalog(&[rule("t.a", 1, "[{path: ~/cache/sub/item}]", "")]);
    let machine = Machine::default();
    let plan = home.plan(&catalog, &machine);
    fs::create_dir(home.outside.join("item")).unwrap();
    for target in [home.outside.clone(), home.path(".ssh")] {
        fs::rename(home.path("cache/sub"), home.path("cache/aside")).unwrap();
        symlink(&target, home.path("cache/sub")).unwrap();
        let report = home.run(&catalog, &plan, &machine);
        assert_eq!(report.moved, []);
        assert!(matches!(report.skipped[0].reason, SkipReason::Guard(_)));
        assert!(target.join("item").exists());
        fs::remove_file(home.path("cache/sub")).unwrap();
        fs::rename(home.path("cache/aside"), home.path("cache/sub")).unwrap();
    }
    home.assert_intact(&["cache/sub/item/x", ".ssh/item/x"]);
}

/// Does something at the last possible moment, right before the move.
struct Sabotaged<'a> {
    inner: &'a FolderTrash,
    before: &'a dyn Fn(&Path),
    error: Option<&'static str>,
}

impl Trash for Sabotaged<'_> {
    fn folder(&self) -> PathBuf {
        self.inner.folder()
    }

    fn put(&self, item: &GuardedPath) -> io::Result<PathBuf> {
        (self.before)(item.as_path());
        let path = self.inner.put(item)?;
        self.error.map_or(Ok(path), |e| Err(io::Error::other(e)))
    }

    fn holds(&self, path: &Path) -> bool {
        self.inner.holds(path)
    }

    fn forget(&self, trashed: &Path) {
        self.inner.forget(trashed);
    }
}

#[test]
fn an_item_swapped_during_the_move_goes_back() {
    let home = Home::new(&["cache/item", "precious"]);
    let catalog = catalog(&cache_rule());
    let machine = Machine::default();
    let plan = home.plan(&catalog, &machine);
    let swap = |item: &Path| {
        fs::rename(item, home.path("aside")).unwrap();
        fs::rename(home.path("precious"), item).unwrap();
    };
    let trash = Sabotaged { inner: &home.trash, before: &swap, error: None };
    let mut journal = home.journal();
    let report = home
        .cleaner(&catalog, &machine, &trash)
        .run(&plan, &mut journal, Commands::Allowed)
        .unwrap();
    assert_eq!((report.moved.len(), &report.skipped[0].reason), (0, &SkipReason::Changed));
    assert_eq!(fs::read_to_string(home.path("cache/item")).unwrap(), "precious");
    assert!(home.trashed().is_empty() && journal.undoable().is_empty());
    assert!(journal.open_intents().is_empty());
}

#[test]
fn a_move_that_claims_to_have_failed_is_still_undoable() {
    let home = Home::new(&["cache/item"]);
    let catalog = catalog(&cache_rule());
    let machine = Machine::default();
    let plan = home.plan(&catalog, &machine);
    let trash = Sabotaged { inner: &home.trash, before: &|_| {}, error: Some("odd") };
    let mut journal = home.journal();
    let report = home
        .cleaner(&catalog, &machine, &trash)
        .run(&plan, &mut journal, Commands::Allowed)
        .unwrap();
    assert!(report.skipped[0].reason.is_failure());
    assert_eq!(journal.open_intents().len(), 1);
    drop(journal);
    if ItemId::at(&home.path(".")).unwrap().created_unix_ms.is_some() {
        assert_eq!(home.outcome("last"), UndoOutcome::Restored);
        home.assert_intact(&["cache/item"]);
    }
}

#[test]
fn a_protected_file_that_appeared_after_the_scan_is_noticed() {
    let home = Home::new(&["cache/a/x"]);
    let catalog =
        catalog(&[rule("t.a", 1, "[{path: ~/cache}]", "never_touch: ['**/Login Data']\n")]);
    let machine = Machine::default();
    let plan = home.plan(&catalog, &machine);
    home.write("cache/a/Login Data");
    let report = home.run(&catalog, &plan, &machine);
    assert!(matches!(report.skipped[0].reason, SkipReason::NeverTouch(_)));
    home.assert_intact(&["cache/a/Login Data"]);
}

#[test]
fn anything_in_use_or_possibly_in_use_stays() {
    let home = Home::new(&["cache/a/deep/x", "cache/ab"]);
    let catalog = catalog(&[rule(
        "t.a",
        1,
        "[{path: ~/cache, search: children}]",
        "in_use: {processes: [App], lock_files: [~/lock]}\n",
    )]);
    let idle = Machine::default();
    let plan = home.plan(&catalog, &idle);
    assert_eq!(plan.moves().len(), 2);

    let running = Machine { running: vec!["App"], ..Default::default() };
    let blind = Machine { blind: true, ..Default::default() };
    for (machine, unknown) in [(&running, false), (&blind, true)] {
        // Both in the preview and when it started after the preview.
        for skipped in
            [home.plan(&catalog, machine).skipped, home.run(&catalog, &plan, machine).skipped]
        {
            assert_eq!(skipped.len(), 2);
            assert!(skipped.iter().all(|s| match s.reason {
                SkipReason::InUse(_) => !unknown,
                SkipReason::InUseUnknown(_) => unknown,
                _ => false,
            }));
        }
    }
    home.write("lock");
    assert_eq!(home.run(&catalog, &plan, &idle).moved, []);
    fs::remove_file(home.path("lock")).unwrap();

    // Only the item with the open file, not the one with a similar name.
    let editing = Machine { open: vec![home.path("cache/a/deep/x")], ..Default::default() };
    let report = home.run(&catalog, &plan, &editing);
    assert_eq!(report.moved.len(), 1);
    assert_eq!(report.skipped[0].reason, SkipReason::InUse("editor is using it".into()));
    home.assert_intact(&["cache/a/deep/x"]);
}

#[test]
fn undo_never_replaces_or_guesses() {
    let home = Home::new(&["cache/dir/item"]);
    let rules = [rule("t.a", 1, "[{path: ~/cache/dir/item}]", "")];
    let moved = home.clean(&rules).moved.remove(0);
    let trashed = PathBuf::from(&moved.trashed_path);

    fs::write(home.path("cache/dir/item"), "newer").unwrap();
    assert_eq!(home.outcome("last"), UndoOutcome::PlaceTaken);
    assert_eq!(fs::read_to_string(home.path("cache/dir/item")).unwrap(), "newer");
    fs::remove_file(home.path("cache/dir/item")).unwrap();

    fs::remove_dir(home.path("cache/dir")).unwrap();
    assert_eq!(home.outcome("last"), UndoOutcome::FolderMissing);

    // The old folder is now a link that leads somewhere else.
    symlink(&home.outside, home.path("cache/dir")).unwrap();
    assert!(matches!(home.outcome("last"), UndoOutcome::Refused(_)));
    assert_eq!(fs::read_dir(&home.outside).unwrap().count(), 0);
    fs::remove_file(home.path("cache/dir")).unwrap();
    fs::create_dir(home.path("cache/dir")).unwrap();

    // The Trash was emptied and something else got the same name.
    fs::rename(&trashed, home.path("aside")).unwrap();
    fs::write(&trashed, "unrelated").unwrap();
    assert_eq!(home.outcome("last"), UndoOutcome::Replaced);
    fs::remove_file(&trashed).unwrap();
    assert_eq!(home.outcome("last"), UndoOutcome::Gone);

    // The user dragged it back.
    fs::rename(home.path("aside"), home.path("cache/dir/item")).unwrap();
    assert_eq!(home.outcome("last"), UndoOutcome::WasBack);
    home.assert_intact(&["cache/dir/item"]);
    assert!(matches!(home.undo("last"), Err(UndoError::NothingToUndo)));
}

/// The journal is a plain file, so someone could write anything into it.
#[test]
fn a_forged_journal_cannot_move_files_around() {
    let home = Home::new(&["cache/a", "secret", ".ssh/config"]);
    let moved = home.clean(&cache_rule()).moved.remove(0);
    let genuine = fs::read_to_string(home.journal_file()).unwrap();
    let forge = |from: &str, to: &str, item: &Path| {
        let id = ItemId::at(Path::new(&moved.trashed_path)).unwrap().inode.to_string();
        let forged = genuine
            .replace(&moved.trashed_path, from)
            .replace(&moved.original_path, to)
            .replace(&id, &ItemId::at(item).unwrap().inode.to_string());
        fs::write(home.journal_file(), forged).unwrap();
        home.outcome("last")
    };
    let text = |path: PathBuf| path.to_str().unwrap().to_string();
    let trash = text(home.trash.folder());

    for from in [text(home.path("secret")), format!("{trash}/../../../../secret")] {
        let outcome = forge(&from, &text(home.path("stolen")), &home.path("secret"));
        assert!(matches!(outcome, UndoOutcome::Refused(_)), "{from}: {outcome:?}");
    }
    let trashed = PathBuf::from(&moved.trashed_path);
    for to in [".ssh/authorized_keys", "Library/LaunchAgents/../../.ssh/x", "Documents/x"] {
        let outcome = forge(&moved.trashed_path, &text(home.path(to)), &trashed);
        assert!(matches!(outcome, UndoOutcome::Refused(_)), "{to}: {outcome:?}");
    }
    home.assert_intact(&["secret", ".ssh/config"]);
    assert!(trashed.exists());
}

/// Cuts the journal off as if Undust or the Mac had stopped at that moment.
#[test]
fn an_interrupted_cleanup_can_still_be_undone() {
    let home = Home::new(&["cache/a", "cache/b"]);
    if ItemId::at(&home.path(".")).unwrap().created_unix_ms.is_none() {
        return; // this file system cannot tell items apart
    }
    let report = home.clean(&cache_rule());
    let full = fs::read_to_string(home.journal_file()).unwrap();
    let lines: Vec<&str> = full.lines().collect();
    assert_eq!(lines.len(), 4);

    // Everything moved, but the last result is missing or half written.
    for half in ["", &lines[3][..50]] {
        let cut = format!("{}\n{half}", lines[..3].join("\n"));
        fs::write(home.journal_file(), cut).unwrap();
        let journal = home.journal();
        assert_eq!((journal.open_intents().len(), journal.undoable().len()), (1, 1));
        drop(journal);
        let done = home.undo(&report.run_id).unwrap();
        assert_eq!(done.len(), 2);
        assert!(done.iter().all(|item| item.outcome == UndoOutcome::Restored));
        home.assert_intact(&["cache/a", "cache/b"]);
        for moved in &report.moved {
            fs::rename(&moved.original_path, &moved.trashed_path).unwrap();
        }
    }

    // Stopped before the move, which the next cleanup notices.
    fs::write(home.journal_file(), format!("{}\n", lines[..3].join("\n"))).unwrap();
    let second = &report.moved[1];
    fs::rename(&second.trashed_path, &second.original_path).unwrap();
    let next = home.clean(&[]);
    assert_eq!(next.moved, []);
    let journal = home.journal();
    assert!(journal.open_intents().is_empty());
    assert!(matches!(journal.entries()[3].event, Event::TrashFailed { .. }));
    assert_eq!(journal.undoable().len(), 1);
}

#[test]
fn an_undo_interrupted_before_its_record_is_recognised() {
    let home = Home::new(&["cache/a"]);
    let moved = home.clean(&cache_rule()).moved.remove(0);
    fs::rename(&moved.trashed_path, &moved.original_path).unwrap();
    assert_eq!(home.outcome("last"), UndoOutcome::WasBack);
}

#[test]
fn a_damaged_journal_still_undoes_the_rest() {
    let home = Home::new(&["cache/a", "cache/b", "cache/c"]);
    home.clean(&cache_rule());
    let mut lines: Vec<Vec<u8>> = fs::read(home.journal_file())
        .unwrap()
        .split_inclusive(|&b| b == b'\n')
        .map(<[u8]>::to_vec)
        .collect();
    // The intent and the result of the first item, and the intent of the second.
    lines[0] = b"\0\0\0\0\n".to_vec();
    lines[1].truncate(30);
    lines[1].push(b'\n');
    lines[2] = b"{\"v\":1}\n".to_vec();
    fs::write(home.journal_file(), lines.concat()).unwrap();
    assert_eq!(home.journal().damaged_lines(), 3);
    assert_eq!(home.undo("last").unwrap().len(), 2);
    home.assert_intact(&["cache/b", "cache/c"]);
    assert_eq!(home.trashed(), ["a"]);
}

/// Without a record there must be no move.
#[test]
fn nothing_moves_while_the_journal_is_unusable() {
    let home = Home::new(&["cache/a"]);
    let journal = home.journal();
    assert!(Journal::open(home.guard.home()).is_err(), "only one Undust at a time");
    drop(journal);

    // The intent is on the disk before the Trash is asked to do anything.
    let catalog = catalog(&cache_rule());
    let machine = Machine::default();
    let plan = home.plan(&catalog, &machine);
    let announced = Cell::new(false);
    let look = |item: &Path| {
        let history = History::read(home.guard.home()).unwrap();
        announced.set(matches!(&history.entries().last().unwrap().event,
            Event::TrashIntent { original_path, .. } if Path::new(original_path) == item));
    };
    let trash = Sabotaged { inner: &home.trash, before: &look, error: None };
    home.cleaner(&catalog, &machine, &trash)
        .run(&plan, &mut home.journal(), Commands::Allowed)
        .unwrap();
    assert!(announced.get());
}

/// Runs git in `folder` of the fake home, as the user would.
fn git(home: &Home, folder: &str, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@example.com",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(home.path(folder))
        .env("HOME", home.guard.home())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    assert!(status.unwrap().success(), "git {args:?} in {folder}");
}

/// A repository in `folder` whose one commit is pushed to `remote.git`.
fn saved_repository(home: &Home, folder: &str) {
    home.write(&format!("{folder}/file"));
    git(home, folder, &["init", "-q"]);
    git(home, folder, &["add", "file"]);
    git(home, folder, &["commit", "-q", "-m", "first"]);
    let remote = home.path(&format!("remotes/{}.git", folder.replace('/', "-")));
    fs::create_dir_all(&remote).unwrap();
    git(home, folder, &["init", "-q", "--bare", remote.to_str().unwrap()]);
    git(home, folder, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git(home, folder, &["push", "-q", "origin", "main"]);
}

#[test]
fn a_repository_goes_only_if_all_work_in_it_is_saved_elsewhere() {
    let mut home = Home::new(&["worktrees/no-repository/x", "builds/no-repository/x"]);
    home.tools = Tools::in_dirs(home.guard.home(), ["/usr/bin", "/bin"].map(PathBuf::from));
    for tree in
        ["saved", "changed", "new-file", "ignored-file", "unpushed", "no-remote", "detached"]
    {
        saved_repository(&home, &format!("worktrees/{tree}"));
    }
    home.write("worktrees/changed/file.more");
    fs::write(home.path("worktrees/changed/file"), "changed").unwrap();
    home.write("worktrees/new-file/notes.md");
    fs::write(home.path("worktrees/ignored-file/.git/info/exclude"), ".env\n").unwrap();
    home.write("worktrees/ignored-file/.env");
    home.write("worktrees/unpushed/second");
    git(&home, "worktrees/unpushed", &["add", "second"]);
    git(&home, "worktrees/unpushed", &["commit", "-q", "-m", "second"]);
    git(&home, "worktrees/no-remote", &["remote", "remove", "origin"]);
    git(&home, "worktrees/detached", &["checkout", "-q", "--detach"]);

    let rules = [
        rule("t.trees", 2, "[{path: ~/worktrees/*, search: glob}]", ""),
        rule("t.builds", 2, "[{path: ~/builds/*, search: glob}]", ""),
    ];
    let report = home.clean(&rules);
    let mut moved: Vec<_> = report.moved.iter().map(|m| m.original_path.clone()).collect();
    moved.sort();
    let path = |p: &str| home.path(p).display().to_string();
    assert_eq!(
        moved,
        [
            path("builds/no-repository"),
            path("worktrees/detached"),
            path("worktrees/ignored-file"),
            path("worktrees/saved"),
        ]
    );
    let why = |tree: &str| {
        let skipped = report.skipped.iter().find(|s| s.path.as_deref() == Some(&path(tree)));
        skipped.unwrap_or_else(|| panic!("{tree} was not skipped")).reason.clone()
    };
    for (tree, says) in [
        ("worktrees/changed", "not committed"),
        ("worktrees/new-file", "new files"),
        ("worktrees/unpushed", "no branch of another repository"),
        ("worktrees/no-remote", "no branch of another repository"),
        ("worktrees/no-repository", "no git work tree"),
    ] {
        let reason = why(tree);
        assert!(matches!(reason, SkipReason::NotSaved(_)), "{tree}: {reason:?}");
        assert!(reason.to_string().contains(says), "{tree}: {reason}");
    }
    assert!(home.path("worktrees/unpushed/second").exists());

    // Without git, nobody can tell.
    saved_repository(&home, "worktrees/again");
    let again = home.path("worktrees/again").display().to_string();
    home.tools = Tools::in_dirs(home.guard.home(), []);
    let report = home.clean(&rules);
    assert!(report.moved.is_empty());
    assert!(matches!(why_in(&report, &again), SkipReason::SavedUnknown(_)));
}

fn why_in(report: &CleanReport, path: &str) -> SkipReason {
    report.skipped.iter().find(|s| s.path.as_deref() == Some(path)).unwrap().reason.clone()
}

/// Something deep inside that macOS locks would make the whole folder impossible to delete
/// later, so the folder stays, before anything is written to the journal.
#[cfg(target_os = "macos")]
#[test]
fn a_locked_file_deep_inside_keeps_its_folder_where_it_is() {
    let home = Home::new(&["cache/a/deep/locked", "cache/b"]);
    let locked = home.path("cache/a/deep/locked");
    let chflags = |flag: &str| {
        let mut chflags = std::process::Command::new("chflags");
        assert!(chflags.args([flag, locked.to_str().unwrap()]).status().unwrap().success());
    };
    chflags("uchg");
    let report = home.clean(&cache_rule());
    chflags("nouchg");
    assert_eq!(report.moved.len(), 1, "{report:?}");
    let why = why_in(&report, &home.path("cache/a").display().to_string());
    assert!(matches!(&why, SkipReason::Protected(s) if s.contains("deep/locked")), "{why:?}");
    home.assert_intact(&["cache/a/deep/locked"]);
    let history = History::read(home.guard.home()).unwrap();
    assert_eq!(history.entries().len(), 2, "only b was announced and moved");
}
