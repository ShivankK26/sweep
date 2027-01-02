//! A Smart Scan from start to finish in fake home folders.
#![allow(clippy::disallowed_methods)]

use std::{
    cell::RefCell,
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use undust_core::{
    CancelToken, Catalog, CleanReport, Cleaner, Commands, FolderTrash, FullDiskAccess, GuardedPath,
    InUseProbe, Journal, OpenPath, PathGuard, Preview, Rule, ScanError, ScanOptions, Selection,
    SkipReason, SmartScan, SmartScanError, StepProgress, Tier, Tools, Trash, UndoTarget, Watch,
    progress::Phase,
    rule::{ActionType, Category},
    smart_scan::{PreviewItem, Selected},
};

/// Programs that run, and something to do whenever Undust asks for them.
#[derive(Default)]
struct Machine {
    running: RefCell<Vec<String>>,
    when_asked: Option<Box<dyn Fn()>>,
}

impl InUseProbe for Machine {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        if let Some(action) = &self.when_asked {
            action();
        }
        Ok(self.running.borrow().clone())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        Ok(Vec::new())
    }
}

/// `kind` is the action. Verified, so that tier 1 stays tier 1.
fn rule(id: &str, tier: u8, category: &str, targets: &str, kind: &str, extra: &str) -> String {
    let cost = if tier <= 2 { "low" } else { "high" };
    format!(
        "id: {id}\napp: {{name: App {id}}}\ncategory: {category}\ntier: {tier}\n\
         targets: {targets}\naction: {{type: {kind}}}\nrebuild: {{cost: {cost}}}\n\
         explanation: Test\n\
         verified: {{macos: '15.2', measured_bytes: 1, date: '2026-12-24'}}\n{extra}"
    )
}

const GO: &str = "\
id: t.go
app: {name: Go}
category: developer
tier: 1
targets: [{path: ~/go-build}]
tool: {name: go, version_command: [go, version], versions: '>=1.10, <2', locations: [{command: [go, env, GOCACHE]}]}
action: {type: native_command, command: [go, clean, -cache], undoable: false}
rebuild: {cost: low}
explanation: Test
verified: {macos: '15.2', measured_bytes: 1, date: '2026-12-24'}
";

const DOCKER: &str = "\
id: t.docker
app: {name: Docker}
category: developer
tier: 2
size: {method: command, command: [docker, system, df, --format, '{{json .}}'], parse: docker_build_cache}
tool: {name: docker, version_command: [docker, version, --format, '{{.Server.Version}}'], versions: '>=20, <30'}
action: {type: native_command, command: [docker, builder, prune, --force], undoable: false}
rebuild: {cost: medium}
explanation: Test
";

fn everything() -> Vec<String> {
    let children = |path: &str| format!("[{{path: {path}, search: children}}]");
    vec![
        rule("t.safe", 1, "system", &children("~/safe"), "trash", "in_use: {processes: [Busy]}\n"),
        rule("t.browser", 2, "browsers", &children("~/browser"), "trash", ""),
        rule("t.logs", 2, "system", &children("~/logs"), "trash", ""),
        rule("t.model", 3, "ai_models", "[{path: ~/model}]", "review_only", ""),
        rule("t.keep", 4, "system", "[{path: ~/keep}]", "review_only", ""),
        GO.into(),
        DOCKER.into(),
    ]
}

const FILES: [&str; 8] = [
    "safe/a/x",
    "safe/b/x",
    "browser/cache/x",
    "logs/1/x",
    "model/x",
    "keep/x",
    "go-build/x",
    ".ssh/id",
];

struct Home {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    tools: Tools,
    catalog: Catalog,
    machine: Machine,
    access: FullDiskAccess,
    outside: PathBuf,
}

impl Home {
    fn new(rules: &[String], files: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        for dir in ["home", "outside", "bin"] {
            fs::create_dir_all(tmp.path().join(dir)).unwrap();
        }
        // Would leave a trace if anything started them.
        for tool in ["go", "docker"] {
            let script = format!("#!/bin/sh\ntouch '{}'\n", tmp.path().join("started").display());
            let written = std::process::Command::new("sh")
                .args(["-c", r#"printf %s "$1" > "$2" && chmod 755 "$2""#, "sh", &script])
                .arg(tmp.path().join("bin").join(tool))
                .status();
            assert!(written.unwrap().success());
        }
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let sources: Vec<_> = rules
            .iter()
            .map(|yaml| {
                let id = yaml.lines().next().unwrap().replace("id: ", "");
                (format!("{id}.yaml"), yaml.as_str())
            })
            .collect();
        let home = Self {
            trash: FolderTrash::new(guard.home()),
            tools: Tools::in_dirs(guard.home(), [root.join("bin")]),
            catalog: Catalog::from_sources(sources.iter().map(|(f, y)| (f.as_str(), *y))).unwrap(),
            machine: Machine::default(),
            access: FullDiskAccess::Granted,
            outside: root.join("outside"),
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

    fn text(&self, relative: &str) -> String {
        self.path(relative).to_str().unwrap().into()
    }

    /// Every file contains its own path, and then 5 kB.
    fn write(&self, file: &str) {
        fs::create_dir_all(self.path(file).parent().unwrap()).unwrap();
        fs::write(self.path(file), format!("{file:5000}")).unwrap();
    }

    #[track_caller]
    fn assert_intact(&self, files: &[&str]) {
        for file in files {
            assert_eq!(fs::read_to_string(self.path(file)).unwrap().trim(), *file);
        }
    }

    fn options(&self) -> ScanOptions {
        let mut options = ScanOptions::new(self.guard.home());
        options.tools = self.tools.clone();
        options.full_disk_access = self.access;
        options
    }

    fn scan(&self) -> SmartScan {
        SmartScan::run(&self.catalog, &self.options(), &self.machine).unwrap()
    }

    fn cleaner<'a>(&'a self, trash: &'a dyn Trash) -> Cleaner<'a> {
        Cleaner {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &self.machine,
            trash,
            tools: &self.tools,
        }
    }

    fn preview(&self, scan: &SmartScan) -> Preview {
        scan.preview(&self.cleaner(&self.trash))
    }

    fn clean(&self, scan: &SmartScan, paths: &[&str]) -> Result<CleanReport, SmartScanError> {
        let paths: Vec<String> = paths.iter().map(|path| self.text(path)).collect();
        self.clean_paths(scan, &paths)
    }

    fn clean_paths(
        &self,
        scan: &SmartScan,
        paths: &[String],
    ) -> Result<CleanReport, SmartScanError> {
        scan.clean(&self.cleaner(&self.trash), paths, &mut self.journal(), &Watch::default())
    }

    fn journal(&self) -> Journal {
        Journal::open(self.guard.home()).unwrap()
    }

    fn started_a_tool(&self) -> bool {
        self._tmp.path().join("started").exists()
    }
}

fn items(preview: &Preview) -> Vec<&PreviewItem> {
    preview.rules().flat_map(|rule| &rule.items).collect()
}

fn selected(preview: &Preview) -> Vec<&str> {
    items(preview).into_iter().filter(|i| i.selected).map(|i| i.path.as_str()).collect()
}

#[test]
fn findings_are_grouped_by_tier_and_category() {
    let home = Home::new(&everything(), &FILES);
    let scan = home.scan();
    let preview = home.preview(&scan);

    let groups: Vec<_> = preview
        .tiers
        .iter()
        .map(|tier| {
            let categories = tier.categories.iter().map(|c| (c.category, c.rules.len())).collect();
            (tier.tier, tier.actionable, tier.items, categories)
        })
        .collect::<Vec<(_, _, _, Vec<_>)>>();
    assert_eq!(
        groups,
        [
            (Tier::Safest, true, 3, vec![(Category::System, 1), (Category::Developer, 1)]),
            (
                Tier::CheckFirst,
                true,
                2,
                vec![(Category::Browsers, 1), (Category::System, 1), (Category::Developer, 1)]
            ),
            (Tier::Personal, false, 1, vec![(Category::AiModels, 1)]),
            (Tier::Keep, false, 1, vec![(Category::System, 1)]),
        ]
    );
    for (tier, total) in preview.tiers.iter().zip(&scan.report().tiers) {
        assert_eq!((tier.items, tier.reclaimable_bytes), (total.items, total.reclaimable_bytes));
        let parts: u64 = tier.categories.iter().map(|c| c.reclaimable_bytes).sum();
        assert_eq!(parts, tier.reclaimable_bytes);
        assert!(parts >= 5000 * tier.items as u64);
    }
    assert!(!home.started_a_tool(), "a preview starts no programs");
}

#[test]
fn only_idle_items_of_tier_1_are_selected() {
    let home = Home::new(&everything(), &FILES);
    let scan = home.scan();
    let preview = home.preview(&scan);
    assert_eq!(selected(&preview), [home.text("safe/a"), home.text("safe/b")]);
    let bytes = items(&preview).iter().filter(|i| i.selected).map(|i| i.reclaimable_bytes).sum();
    assert_eq!(preview.selected, Selected { items: 2, reclaimable_bytes: bytes });

    // The same as `undust clean` without flags, apart from commands.
    let cleaner = home.cleaner(&home.trash);
    let plan = cleaner.plan(scan.report(), &Selection::default_policy());
    let planned: Vec<_> = plan.moves().iter().map(|m| m.path().to_string()).collect();
    assert_eq!(planned, selected(&preview));

    let selectable = |tier: Tier| {
        let tier = &preview.tiers[usize::from(tier.number()) - 1];
        let rules = tier.categories.iter().flat_map(|c| &c.rules);
        rules.flat_map(|rule| &rule.items).filter(|item| item.selectable).count()
    };
    assert_eq!(Tier::ALL.map(selectable), [2, 2, 0, 0]);

    // The user starts the app, looks again, quits it and looks again.
    home.machine.running.borrow_mut().push("Busy".into());
    let busy = home.preview(&scan);
    assert_eq!(busy.selected, Selected::default());
    let item = items(&busy)[0];
    assert!(!item.selectable && matches!(item.kept_because, Some(SkipReason::InUse(_))));
    home.machine.running.borrow_mut().clear();
    assert_eq!(home.preview(&scan).selected, preview.selected);
}

#[test]
fn commands_are_shown_but_never_selected_or_started() {
    let home = Home::new(&everything(), &FILES);
    let scan = home.scan();
    let preview = home.preview(&scan);
    let find = |id: &str| preview.rules().find(|rule| rule.rule_id == id).unwrap();
    let go = find("t.go");
    assert_eq!((go.action, go.undoable), (ActionType::NativeCommand, Some(false)));
    assert_eq!(go.command.as_ref().unwrap().join(" "), "go clean -cache");
    assert!(go.reclaimable_bytes.unwrap() >= 5000);
    assert!(!go.command_selected && !go.items[0].selectable && !go.items[0].selected);
    let docker = find("t.docker");
    assert_eq!((docker.reclaimable_bytes, docker.items.len()), (None, 0));
    assert_eq!(preview.unmeasured_places, 0, "it is in the list already");

    let error = home.clean(&scan, &["go-build"]).unwrap_err();
    assert!(matches!(error, SmartScanError::NotOffered(_)), "{error}");
    home.assert_intact(&["go-build/x"]);
    assert!(!home.started_a_tool());
}

#[test]
fn a_preview_can_show_another_selection() {
    let home = Home::new(&everything(), &FILES);
    let scan = home.scan();
    let selection = Selection {
        tiers: Tier::ALL.to_vec(),
        rules: Some(vec!["t.logs".into(), "t.keep".into()]),
    };
    let plan = home.cleaner(&home.trash).plan(scan.report(), &selection);
    let mut preview = home.preview(&scan);
    preview.select(&plan);
    assert_eq!(selected(&preview), [home.text("logs/1")]);
    assert_eq!(preview.selected.items, 1);
    assert!(preview.rules().all(|rule| !rule.command_selected));
}

#[test]
fn cleaning_moves_the_chosen_items_and_can_be_undone() {
    let home = Home::new(&everything(), &FILES);
    let scan = home.scan();
    let watch = Watch::default();
    let paths = [home.text("safe/a"), home.text("logs/1"), home.text("safe/a")];
    let report =
        scan.clean(&home.cleaner(&home.trash), &paths, &mut home.journal(), &watch).unwrap();
    assert!(report.is_ok() && report.skipped.is_empty(), "{report:?}");
    let moved: Vec<_> = report.moved.iter().map(|m| m.original_path.as_str()).collect();
    assert_eq!(moved, [&paths[0], &paths[1]]);
    assert!(report.moved_bytes() >= 10_000);
    let step = watch.progress.get();
    assert_eq!((step.phase, step.total), (Phase::Moving, 2));
    assert_eq!(step.reclaimable_bytes, report.moved_bytes());
    assert!(!home.path("safe/a").exists() && !home.path("logs/1").exists());
    home.assert_intact(&["safe/b/x", "browser/cache/x", "model/x", "keep/x", "go-build/x"]);

    let journal = home.journal();
    assert_eq!(journal.undoable().len(), 2);
    assert!(journal.entries().iter().all(|entry| entry.run_id == report.run_id));
    drop(journal);

    // The same scan cannot move it twice.
    let again = home.clean(&scan, &["safe/a"]).unwrap();
    assert_eq!((again.moved.len(), again.skipped.len()), (0, 1));

    let target = UndoTarget::Id(report.run_id);
    undust_core::undo(&home.guard, &home.trash, &mut home.journal(), &target).unwrap();
    home.assert_intact(&FILES);
}

#[test]
fn only_what_the_scan_offers_can_be_cleaned() {
    let home = Home::new(&everything(), &FILES);
    fs::write(home.outside.join("precious"), "x").unwrap();
    let scan = home.scan();
    let outside = home.outside.join("precious").to_str().unwrap().to_string();
    let strangers = [
        outside,
        "/".into(),
        "/etc/passwd".into(),
        String::new(),
        home.text(""),
        home.text(".ssh/id"),
        home.text("safe"),
        home.text("safe/a/x"),
        home.text("safe/a/../../.ssh"),
        home.text("safe/b/"),
        home.text("model"),
        home.text("keep"),
    ];
    for stranger in strangers {
        // Together with a good one, which has to stay too.
        let paths = [home.text("safe/a"), stranger.clone()];
        let error = home.clean_paths(&scan, &paths).unwrap_err();
        assert!(matches!(&error, SmartScanError::NotOffered(path) if *path == stranger));
    }
    assert!(matches!(home.clean(&scan, &[]), Err(SmartScanError::NothingSelected)));
    home.assert_intact(&FILES);
    assert!(home.outside.join("precious").exists());
    assert!(home.journal().entries().is_empty());
}

#[test]
fn a_rule_that_reaches_a_protected_place_offers_nothing_there() {
    let greedy = rule("t.greedy", 1, "system", "[{path: '~/.[s]*', search: glob}]", "trash", "");
    let home = Home::new(&[greedy], &[".ssh/id", ".stuff/x"]);
    let scan = home.scan();
    assert_eq!(selected(&home.preview(&scan)), [home.text(".stuff")]);
    assert!(matches!(home.clean(&scan, &[".ssh"]), Err(SmartScanError::NotOffered(_))));
    home.assert_intact(&[".ssh/id"]);
}

/// Between the scan and the click, the folder becomes a link to somewhere else.
#[test]
fn the_guard_refuses_an_item_that_leads_outside_by_now() {
    let home = Home::new(&everything(), &FILES);
    let scan = home.scan();
    fs::create_dir_all(home.outside.join("a")).unwrap();
    fs::rename(home.path("safe"), home.path("aside")).unwrap();
    symlink(&home.outside, home.path("safe")).unwrap();

    let report = home.clean(&scan, &["safe/a", "logs/1"]).unwrap();
    assert_eq!(report.moved.len(), 1);
    assert_eq!(report.skipped.len(), 1);
    assert!(matches!(report.skipped[0].reason, SkipReason::Guard(_)), "{report:?}");
    assert!(home.outside.join("a").exists());
}

#[test]
fn what_partial_mode_skipped_is_listed_and_never_cleaned() {
    let caches = "[{path: ~/Library/Caches, search: children, include: ['^(CloudKit|other)$']}]";
    let rules = [
        rule("t.caches", 1, "system", caches, "trash", ""),
        rule("t.safari", 1, "browsers", "[{path: ~/Library/Caches/com.apple.Safari}]", "trash", ""),
    ];
    let caches = ["CloudKit/x", "com.apple.Safari/x", "other/x"];
    let files = caches.map(|file| format!("Library/Caches/{file}"));
    let files = files.each_ref().map(String::as_str);
    let mut home = Home::new(&rules, &files);
    home.access = FullDiskAccess::NotGranted;
    let scan = home.scan();
    let preview = home.preview(&scan);
    assert_eq!(preview.full_disk_access, FullDiskAccess::NotGranted);
    let areas: Vec<_> = preview.skipped_areas.iter().map(|area| area.name.as_str()).collect();
    assert_eq!(areas, ["Safari", "iCloud sync data"]);
    assert_eq!(items(&preview).len(), 1);
    assert_eq!(selected(&preview), [home.text("Library/Caches/other")]);
    for skipped in ["Library/Caches/CloudKit", "Library/Caches/com.apple.Safari"] {
        let error = home.clean(&scan, &[skipped]).unwrap_err();
        assert!(matches!(error, SmartScanError::NotOffered(_)));
    }
    home.assert_intact(&files);
}

/// Partial mode skips a place inside it, so nobody knows everything it holds.
#[test]
fn an_incomplete_item_cannot_be_chosen() {
    let rules = [rule("t.all", 1, "system", "[{path: ~/Library/Metadata}]", "trash", "")];
    let files = ["Library/Metadata/x", "Library/Metadata/CoreSpotlight/x"];
    let mut home = Home::new(&rules, &files);
    home.access = FullDiskAccess::NotGranted;
    let scan = home.scan();
    let preview = home.preview(&scan);
    let item = items(&preview)[0];
    assert!(!item.complete && !item.selectable && !item.selected);
    assert_eq!(item.kept_because, Some(SkipReason::Incomplete));
    assert_eq!((preview.skipped_areas.len(), preview.unmeasured_places), (1, 0));
    // Even if someone asks for it anyway.
    let report = home.clean(&scan, &["Library/Metadata"]).unwrap();
    assert_eq!((report.moved.len(), &report.skipped[0].reason), (0, &SkipReason::Incomplete));
    home.assert_intact(&files);
}

#[test]
fn a_scan_reports_progress_and_stops_when_asked() {
    let mut home = Home::new(&everything(), &FILES);
    let options = home.options();
    let seen = std::rc::Rc::new(RefCell::new(Vec::new()));
    // Undust asks for the running programs between searching and measuring.
    home.machine.when_asked = Some(Box::new({
        let (progress, seen) = (options.progress.clone(), seen.clone());
        move || seen.borrow_mut().push(progress.get())
    }));
    SmartScan::run(&home.catalog, &options, &home.machine).unwrap();
    let step = seen.borrow()[0].clone();
    assert_eq!((step.phase, step.done, step.total), (Phase::Searching, 6, 7));
    let end = options.progress.get();
    assert_eq!((end.phase, end.total), (Phase::Measuring, 7));
    assert!(end.reclaimable_bytes >= 7 * 5000 && end.current.is_some());

    let mut options = home.options();
    options.progress = StepProgress::default();
    let cancel: CancelToken = options.walk.cancel.clone();
    home.machine.when_asked = Some(Box::new(move || cancel.cancel()));
    let result = SmartScan::run(&home.catalog, &options, &home.machine);
    assert!(matches!(result, Err(ScanError::Cancelled)));
    home.assert_intact(&FILES);
}

/// Asks to stop while the first item moves.
struct StopAfterOne<'a>(&'a FolderTrash, CancelToken);

impl Trash for StopAfterOne<'_> {
    fn folder(&self) -> PathBuf {
        self.0.folder()
    }

    fn put(&self, item: &GuardedPath) -> io::Result<PathBuf> {
        self.1.cancel();
        self.0.put(item)
    }

    fn holds(&self, path: &Path) -> bool {
        self.0.holds(path)
    }

    fn forget(&self, trashed: &Path) {
        self.0.forget(trashed);
    }
}

#[test]
fn a_cleanup_can_be_stopped_between_items() {
    let home = Home::new(&everything(), &FILES);
    let scan = home.scan();
    let watch = Watch::default();
    let trash = StopAfterOne(&home.trash, watch.cancel.clone());
    let paths = [home.text("safe/a"), home.text("safe/b")];
    let report = scan.clean(&home.cleaner(&trash), &paths, &mut home.journal(), &watch).unwrap();
    assert_eq!(report.moved.len(), 1);
    assert!(report.stopped.as_ref().unwrap().contains("you stopped it"));
    home.assert_intact(&["safe/b/x"]);

    let done = undust_core::undo(&home.guard, &home.trash, &mut home.journal(), &UndoTarget::Last)
        .unwrap();
    assert_eq!(done.len(), 1);
    home.assert_intact(&FILES);
}

/// A command that follows is not started either.
#[test]
fn a_stopped_cleanup_starts_no_command() {
    let home = Home::new(&everything(), &FILES);
    let scan = home.scan();
    let cleaner = home.cleaner(&home.trash);
    let plan = cleaner.plan(scan.report(), &Selection::default_policy());
    let watch = Watch::default();
    watch.cancel.cancel();
    let report =
        cleaner.run_watched(&plan, &mut home.journal(), Commands::Allowed, &watch).unwrap();
    assert!(report.moved.is_empty() && report.ran.is_empty() && report.stopped.is_some());
    home.assert_intact(&FILES);
}

#[test]
fn the_built_in_rules_select_nothing_until_one_is_verified() {
    let home = Home::new(&[], &["Library/Developer/Xcode/DerivedData/App/x"]);
    // Without rules that also look outside of the home folder: a Mac has real files there.
    let in_home = |rule: &Rule| rule.targets.iter().all(|target| target.path.starts_with("~/"));
    let catalog = Catalog::embedded().unwrap().filtered(in_home);
    let scan = SmartScan::run(&catalog, &home.options(), &home.machine).unwrap();
    let cleaner = Cleaner { catalog: &catalog, ..home.cleaner(&home.trash) };
    let preview = scan.preview(&cleaner);
    let item = items(&preview)[0];
    assert!(item.selectable);
    assert_eq!(preview.selected, Selected::default());

    let json = serde_json::to_value(&preview).unwrap();
    assert_eq!(json["space_returns"], "when_trash_is_emptied");
    let rule = &json["tiers"][1]["categories"][0]["rules"][0];
    assert_eq!(
        (&rule["rule_id"], &rule["action"]),
        (&"xcode.derived_data".into(), &"trash".into())
    );
    assert_eq!(rule["items"][0]["selectable"], true);
}
