//! What the scan finds in a home folder: which paths exist, whose they are, whether
//! anybody uses them, and which large folders no rule knows.
#![allow(clippy::disallowed_methods)]

use std::{
    collections::BTreeSet,
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use undust_core::{
    Catalog, Cleaner, FolderTrash, FullDiskAccess, InUse, InUseProbe, OpenPath, PathGuard, Rule,
    ScanOptions, ScanReport, Selection, Tier, Tools, UnmeasuredReason, scan,
    scan::{KnownBy, UnknownFolder, UnmatchedReason},
};

#[derive(Default)]
struct Machine {
    running: Vec<&'static str>,
    /// Programs with what they have open.
    open: Vec<(&'static str, PathBuf)>,
}

impl InUseProbe for Machine {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(self.running.iter().map(|name| name.to_string()).collect())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        let open = |(process, path): &(&str, PathBuf)| OpenPath {
            process: process.to_string(),
            path: path.clone(),
        };
        Ok(self.open.iter().map(open).collect())
    }
}

const KB: usize = 1000;

struct Home {
    tmp: tempfile::TempDir,
    path: PathBuf,
}

impl Home {
    fn new(files: &[(&str, usize)]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap().join("home");
        fs::create_dir(&path).unwrap();
        let home = Self { tmp, path };
        for (file, size) in files {
            home.add(file, *size);
        }
        home
    }

    fn add(&self, file: &str, size: usize) {
        let path = self.path.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1; size]).unwrap();
    }

    fn options(&self) -> ScanOptions {
        let mut options = ScanOptions::new(&self.path);
        options.tools = Tools::in_dirs(&self.path, []);
        options.applications = vec![self.path.join("Applications")];
        options
    }

    fn scan(&self, rules: &[&str], machine: &Machine) -> ScanReport {
        scan(&catalog(rules), &self.options(), machine).unwrap()
    }

    /// Folders of at least `min` bytes that the built-in rules do not know. Without rules
    /// that also look outside of the home folder: a Mac has real files there.
    fn unknown(&self, min: usize) -> ScanReport {
        let mut options = self.options();
        options.unknown_min_bytes = Some(min as u64);
        let in_home = |rule: &Rule| rule.targets.iter().all(|target| target.path.starts_with("~/"));
        let catalog = Catalog::embedded().unwrap().filtered(in_home);
        scan(&catalog, &options, &Machine::default()).unwrap()
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.path).unwrap().display().to_string()
    }

    fn items(&self, report: &ScanReport) -> Vec<String> {
        let items = report.findings.iter().flat_map(|finding| &finding.items);
        let mut items: Vec<_> = items.map(|item| self.relative(item.path.as_path())).collect();
        items.sort();
        items
    }
}

/// Rules of tier 2 from `id: rest`.
fn catalog(rules: &[&str]) -> Catalog {
    let sources: Vec<_> = rules
        .iter()
        .map(|rule| {
            let (id, rest) = rule.split_once(": ").unwrap();
            let yaml = format!(
                "id: {id}\napp: {{name: Test}}\ncategory: system\ntier: 2\n{rest}\n\
                 action: {{type: trash}}\nrebuild: {{cost: low}}\nexplanation: Test\n"
            );
            (format!("{id}.yaml"), yaml)
        })
        .collect();
    Catalog::from_sources(sources.iter().map(|(f, y)| (f.as_str(), y.as_str()))).unwrap()
}

fn unknown(report: &ScanReport) -> &[UnknownFolder] {
    &report.unknown.as_ref().unwrap().folders
}

#[test]
fn every_kind_of_path_expands_to_what_exists() {
    let home = Home::new(&[
        ("Library/Containers/com.a/Data/Library/Caches/x", KB),
        ("Library/Containers/com.b/Data/Library/Caches/x", KB),
        ("Library/Containers/com.c/Data/Documents/x", KB),
        ("Library/Group Containers/ABCDE12345.com.a/Library/Caches/x", KB),
        ("Library/Caches/JetBrains/IntelliJIdea2024.1/index/x", KB),
        ("Library/Caches/JetBrains/IntelliJIdea2023.1/index/x", KB),
        ("Library/Caches/Browser/Default/Cache/x", KB),
        ("Library/Caches/Browser/Profile 1/Cache/x", KB),
        ("Library/Caches/Browser/System Profile/Cache/x", KB),
    ]);
    let report = home.scan(
        &[
            "t.containers: targets: [{path: ~/Library/Containers/*/Data/Library/Caches, search: glob, include: ['^Caches$']}]",
            "t.groups: targets: [{path: ~/Library/Group Containers/*/Library/Caches, search: glob, include: ['^Caches$']}]",
            "t.versions: targets: [{path: ~/Library/Caches/JetBrains/*2024*/index, search: glob}]",
            "t.profiles: targets: [{path: '~/Library/Caches/Browser/{Default,Profile *}/Cache', search: glob}]",
            "t.missing: targets: [{path: ~/Library/Caches/com.not.here}, {path: ~/.nothing/*/x, search: glob}]",
        ],
        &Machine::default(),
    );
    assert_eq!(
        home.items(&report),
        [
            "Library/Caches/Browser/Default/Cache",
            "Library/Caches/Browser/Profile 1/Cache",
            "Library/Caches/JetBrains/IntelliJIdea2024.1/index",
            "Library/Containers/com.a/Data/Library/Caches",
            "Library/Containers/com.b/Data/Library/Caches",
            "Library/Group Containers/ABCDE12345.com.a/Library/Caches",
        ]
    );
    assert_eq!(report.unmeasured, []);
    for item in report.findings.iter().flat_map(|finding| &finding.items) {
        assert_eq!(item.files, 1);
        assert!(item.allocated_bytes >= 1000 && item.complete);
        assert!(item.changed_unix_ms.is_some() && item.last_used_unix_ms >= item.changed_unix_ms);
    }
    let owners: BTreeSet<_> = report
        .findings
        .iter()
        .flat_map(|finding| &finding.items)
        .filter_map(|item| item.owner.as_ref()?.bundle_id.clone())
        .collect();
    assert_eq!(owners, ["com.a", "com.b"].map(String::from).into());
}

#[test]
fn rules_that_found_nothing_say_why() {
    let home = Home::new(&[("new/x", 1), ("Documents/x", 1), ("elsewhere/x", 1)]);
    symlink(home.path.join("elsewhere"), home.path.join("link")).unwrap();
    let report = home.scan(
        &[
            "t.found: targets: [{path: ~/elsewhere}]",
            "t.link: targets: [{path: ~/link}]",
            "t.missing: targets: [{path: ~/missing}, {path: ~/none}]",
            "t.recent: targets: [{path: ~/new, min_age_days: 3}]",
            "t.withheld: targets: [{path: '~/Doc*', search: glob}]",
        ],
        &Machine::default(),
    );
    let why: Vec<_> =
        report.unmatched.iter().map(|rule| (rule.rule_id.as_str(), rule.reason)).collect();
    assert_eq!(
        why,
        [
            ("t.link", UnmatchedReason::Unmeasured),
            ("t.missing", UnmatchedReason::NothingThere),
            ("t.recent", UnmatchedReason::TooRecent),
            ("t.withheld", UnmatchedReason::Withheld),
        ]
    );
    assert_eq!(report.unmatched[1].looked_at, ["~/missing", "~/none"]);

    let docker = Catalog::embedded().unwrap().filtered(|rule| rule.id == "docker.build_cache");
    let report = scan(&docker, &home.options(), &Machine::default()).unwrap();
    assert_eq!(report.unmatched[0].reason, UnmatchedReason::ToolNotInstalled);
}

/// A link may lead anywhere, so nothing behind one is found, measured or listed, neither
/// by a rule nor among the unknown folders.
#[test]
fn no_link_leads_out_of_the_guard() {
    let home = Home::new(&[
        ("Documents/private/Cache/x", 500 * KB),
        ("Library/Caches/real/Cache/x", KB),
        ("Library/Caches/inside/x", KB),
    ]);
    let outside = home.tmp.path().canonicalize().unwrap().join("outside");
    fs::create_dir_all(outside.join("Cache")).unwrap();
    fs::write(outside.join("Cache/x"), vec![1; 500 * KB]).unwrap();
    for (target, link) in [
        (home.path.join("Documents/private"), "Library/Caches/to-documents"),
        (outside.clone(), "Library/Caches/to-outside"),
        (PathBuf::from("/"), "Library/Caches/to-root"),
        (PathBuf::from("../.."), "Library/Caches/up"),
        (outside.clone(), "Library/Caches/inside/link"),
        (outside.clone(), ".tool"),
        (outside.clone(), "Library/Logs"),
        (outside, ".cache"),
    ] {
        symlink(target, home.path.join(link)).unwrap();
    }
    let mut options = home.options();
    options.unknown_min_bytes = Some(0);
    let rules = catalog(&[
        "t.glob: targets: [{path: '~/Library/Caches/*/Cache', search: glob, include: ['^Cache$']}]",
        "t.whole: targets: [{path: ~/Library/Caches/inside}]",
        "t.deep: targets: [{path: ~/Library/Logs, search: walk, include: ['x']}]",
    ]);
    let report = scan(&rules, &options, &Machine::default()).unwrap();
    assert_eq!(home.items(&report), ["Library/Caches/inside", "Library/Caches/real/Cache"]);
    assert!(report.tier(Tier::CheckFirst).allocated_bytes < 100 * KB as u64);
    let links = report.unmeasured.iter().filter(|gap| gap.reason == UnmeasuredReason::SymbolicLink);
    assert_eq!(links.count(), 5, "{:?}", report.unmeasured);

    let folders: Vec<_> = unknown(&report).iter().map(|f| f.path.clone()).collect();
    assert_eq!(folders, [home.path.join("Library/Caches/real").display().to_string()]);
    let gaps = &report.unknown.as_ref().unwrap().unmeasured;
    let gaps: Vec<_> = gaps.iter().map(|gap| home.relative(Path::new(&gap.path))).collect();
    assert_eq!(gaps, ["Library/Logs", ".cache"]);
}

#[test]
fn an_item_is_in_use_if_its_app_runs_or_a_file_in_it_is_open() {
    let home = Home::new(&[("cache/a/x", KB), ("cache/b/x", KB), ("cache/b2/x", KB)]);
    let rules =
        ["t.a: targets: [{path: ~/cache, search: children}]\nin_use: {processes: [Test App]}"];
    let states = |machine: &Machine| -> Vec<InUse> {
        let report = home.scan(&rules, machine);
        let mut items = report.findings[0].items.clone();
        items.sort_by_key(|item| item.path.to_string());
        items.into_iter().map(|item| item.in_use).collect()
    };
    assert_eq!(states(&Machine::default()), [InUse::No, InUse::No, InUse::No]);

    let open = vec![("other", home.path.join("cache/b/x"))];
    let used = InUse::Yes { evidence: "other is using it".into() };
    assert_eq!(states(&Machine { open, ..Default::default() }), [InUse::No, used, InUse::No]);

    let runs = InUse::Yes { evidence: "Test App is running".into() };
    let machine = Machine { running: vec!["Test App"], ..Default::default() };
    assert_eq!(states(&machine), [runs.clone(), runs.clone(), runs]);
}

#[test]
fn an_item_somebody_uses_is_never_preselected() {
    let home = Home::new(&[("cache/x", KB)]);
    let verified = "verified: {macos: '15.2', measured_bytes: 1, date: '2026-12-24'}";
    let yaml = format!(
        "id: t.a\napp: {{name: Test}}\ncategory: system\ntier: 1\n\
         targets: [{{path: ~/cache}}]\naction: {{type: trash}}\nrebuild: {{cost: low}}\n\
         explanation: Test\n{verified}\n"
    );
    let catalog = Catalog::from_sources([("t.a.yaml", yaml.as_str())]).unwrap();
    let preselected = |machine: &Machine| {
        scan(&catalog, &home.options(), machine).unwrap().findings[0].preselected
    };
    assert!(preselected(&Machine::default()));
    let open = vec![("other", home.path.join("cache"))];
    assert!(!preselected(&Machine { open, ..Default::default() }));
}

#[test]
fn large_folders_that_no_rule_knows_are_listed_with_their_owner() {
    let home = Home::new(&[
        ("Library/Application Support/Example/data", 900 * KB),
        ("Library/Caches/org.gone.app/data", 800 * KB),
        ("Library/Containers/com.example.app/Data/x", 700 * KB),
        (".unknown/x", 600 * KB),
        (".local/share/tool/x", 500 * KB),
        (".cache/tool/x", 400 * KB),
        (".local/state/x", 900 * KB),
        ("Library/Logs/small/x", KB),
        // Neither hidden nor in one of the places.
        ("Projects/x", 900 * KB),
        ("Library/Other/x", 900 * KB),
        // Files are not folders.
        ("Library/Caches/file", 900 * KB),
        (".file", 900 * KB),
        (".Trash/x", 900 * KB),
    ]);
    home.add("Applications/Example.app/Contents/Info.plist", 0);
    fs::write(
        home.path.join("Applications/Example.app/Contents/Info.plist"),
        "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key>\
         <string>com.example.app</string></dict></plist>",
    )
    .unwrap();
    let report = home.unknown(300 * KB);
    let found: Vec<_> = unknown(&report)
        .iter()
        .map(|folder| {
            assert_eq!(folder.tier, Tier::CheckFirst);
            assert!(folder.complete && !folder.partly_known && folder.files == 1);
            assert_eq!(folder.in_use, InUse::No);
            let owner = folder.owner.as_ref();
            (
                home.relative(Path::new(&folder.path)),
                owner.and_then(|owner| owner.name.clone()).unwrap_or_default(),
                owner.map(|owner| owner.known_by),
            )
        })
        .collect();
    let folder = |path: &str, name: &str, known_by| (path.to_string(), name.to_string(), known_by);
    assert_eq!(
        found,
        [
            folder("Library/Application Support/Example", "Example", Some(KnownBy::AppName)),
            folder("Library/Caches/org.gone.app", "", Some(KnownBy::BundleId)),
            folder("Library/Containers/com.example.app", "Example", Some(KnownBy::BundleId)),
            folder(".unknown", "", None),
            folder(".local/share/tool", "", None),
            folder(".cache/tool", "", None),
        ]
    );
    // They are in no total and in no finding.
    assert_eq!(home.items(&report), [".Trash/x"], "which has a rule");
    assert_eq!(report.tiers.iter().map(|tier| tier.items).sum::<usize>(), 1);
    assert_eq!(unknown(&home.unknown(650 * KB)).len(), 3);
    assert!(home.scan(&["t.a: targets: [{path: ~/x}]"], &Machine::default()).unknown.is_none());
}

#[test]
fn what_rules_know_or_the_guard_protects_is_not_unknown() {
    let home = Home::new(&[
        // Known as a whole, whatever the tier.
        ("Library/Caches/pip/x", 900 * KB),
        ("Library/Caches/ms-playwright/x", 900 * KB),
        // Known in parts. The rest counts.
        (".cargo/registry/cache/x", 900 * KB),
        (".cargo/bin/x", 500 * KB),
        (".gradle/caches/x", 900 * KB),
        (".gradle/native/x", 10 * KB),
        // Protected as a whole and in parts.
        ("Library/Application Support/Firefox/x", 900 * KB),
        ("Library/Application Support/Google/Chrome/Default/History", 900 * KB),
        ("Library/Application Support/Google/Other/x", 400 * KB),
        (".ssh/x", 900 * KB),
        ("Library/Containers/com.apple.mail/x", 900 * KB),
        // A rule knows these, although they are too recent for it.
        ("Library/Logs/App/a.log", 900 * KB),
    ]);
    let report = home.unknown(300 * KB);
    let found: Vec<_> = unknown(&report)
        .iter()
        .map(|folder| (home.relative(Path::new(&folder.path)), folder.partly_known))
        .collect();
    assert_eq!(
        found,
        [(".cargo".into(), true), ("Library/Application Support/Google".into(), false)]
    );
    let [cargo, google] = unknown(&report) else { unreachable!() };
    assert!((500 * KB as u64..600 * KB as u64).contains(&cargo.allocated_bytes), "{cargo:?}");
    assert!(google.kept_because.is_some(), "it contains a browser profile");
}

/// They are only text. Even a cleanup of everything does not take one.
#[test]
fn unknown_folders_are_never_cleaned() {
    let home = Home::new(&[
        ("Library/Caches/com.unknown.app/x", 900 * KB),
        ("Library/Caches/com.hnc.Discord/x", 900 * KB),
    ]);
    let report = home.unknown(0);
    assert_eq!(unknown(&report).len(), 1);
    let catalog = Catalog::embedded().unwrap();
    let guard = PathGuard::for_home(&home.path).unwrap();
    let trash = FolderTrash::new(guard.home());
    let options = home.options();
    let cleaner = Cleaner {
        catalog: &catalog,
        guard: &guard,
        probe: &Machine::default(),
        trash: &trash,
        tools: &options.tools,
    };
    let plan = cleaner.plan(&report, &Selection { tiers: Tier::ALL.to_vec(), rules: None });
    let moves: Vec<_> = plan.moves().iter().map(|m| home.relative(m.path().as_path())).collect();
    assert_eq!(moves, ["Library/Caches/com.hnc.Discord"]);
    let known: &str = &unknown(&report)[0].path;
    assert!(plan.skipped.iter().all(|skipped| skipped.path.as_deref() != Some(known)));
}

#[test]
fn without_full_disk_access_containers_are_a_gap_and_not_unknown() {
    let home = Home::new(&[
        ("Library/Containers/com.apple.example/x", 900 * KB),
        ("Library/Caches/com.example/x", 900 * KB),
    ]);
    let mut options = home.options();
    options.unknown_min_bytes = Some(0);
    options.full_disk_access = FullDiskAccess::NotGranted;
    let report = scan(&catalog(&["t.a: targets: [{path: ~/x}]"]), &options, &Machine::default());
    let report = report.unwrap();
    assert_eq!(unknown(&report).len(), 1);
    let gaps = &report.unknown.as_ref().unwrap().unmeasured;
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].reason, UnmeasuredReason::NeedsFullDiskAccess);
    assert_eq!(report.skipped_areas[0].name, "Data of sandboxed apps");
}

/// A home with everything that the fixtures of the rules have, and as many files again as
/// a busy Mac has in such places. Far below a second on any machine, and the limit is
/// for a slow one that builds something else at the same time.
#[test]
fn the_whole_catalog_is_fast() {
    let home = Home::new(&[]);
    for i in 0..400 {
        for j in 0..10 {
            home.add(&format!("Library/Containers/com.example.app{i}/Data/Library/x{j}"), 100);
            home.add(&format!("Library/Caches/com.example.app{i}/{j}/x"), 100);
        }
        home.add(&format!("Library/Developer/Xcode/DerivedData/App-{i}/Build/x"), 100);
    }
    let catalog = Catalog::embedded().unwrap();
    let start = Instant::now();
    let report = scan(&catalog, &home.options(), &Machine::default()).unwrap();
    let rules = start.elapsed();
    let builds = report.findings.iter().find(|f| f.rule_id == "xcode.derived_data").unwrap();
    assert_eq!(builds.items.len(), 400);
    let start = Instant::now();
    assert_eq!(unknown(&home.unknown(1_000_000)).len(), 0);
    let all = start.elapsed();
    println!("rules: {rules:?}, with unknown folders: {all:?}");
    assert!(rules < Duration::from_secs(5), "{rules:?}");
    assert!(all < Duration::from_secs(15), "{all:?}");
}

#[test]
fn an_old_file_that_was_read_lately_is_old_and_was_used_lately() {
    let home = Home::new(&[("cache/x", KB)]);
    let day = Duration::from_secs(86_400);
    let (now, old) = (SystemTime::now(), SystemTime::now() - 100 * day);
    let times = fs::FileTimes::new().set_accessed(now).set_modified(old);
    let file = fs::File::options().write(true).open(home.path.join("cache/x")).unwrap();
    file.set_times(times).unwrap();
    let folder = fs::File::open(home.path.join("cache")).unwrap();
    folder.set_modified(old).unwrap();
    let report =
        home.scan(&["t.a: targets: [{path: ~/cache, min_age_days: 90}]"], &Machine::default());
    let item = &report.findings[0].items[0];
    let days = |ms: Option<u64>| {
        let at = SystemTime::UNIX_EPOCH + Duration::from_millis(ms.unwrap());
        now.duration_since(at).unwrap_or_default().as_secs() / 86_400
    };
    assert_eq!((days(item.changed_unix_ms), days(item.last_used_unix_ms)), (100, 0));
}
