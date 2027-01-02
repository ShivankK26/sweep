//! What the Developer screen shows, with the rules Undust ships.
#![allow(clippy::disallowed_methods)]

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use undust_core::{
    Catalog, Cleaner, DeveloperPreview, FolderTrash, FullDiskAccess, InUseProbe, Journal, OpenPath,
    PathGuard, Rule, ScanOptions, SmartScan, SmartScanError, Tier, Tools, Watch,
    developer::{DeveloperGroup, DeveloperTool},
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

/// The built-in rules, without those that also look outside of the home folder. A Mac has
/// real files there.
fn rules_for_a_home() -> Catalog {
    let in_home = |rule: &Rule| rule.targets.iter().all(|target| target.path.starts_with("~/"));
    Catalog::embedded().unwrap().filtered(in_home)
}

struct Home {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    tools: Tools,
    catalog: Catalog,
    access: FullDiskAccess,
}

impl Home {
    fn new(files: &[(&str, usize)], tools: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        for tool in tools {
            // Never started.
            std::os::unix::fs::symlink("/bin/sh", bin.join(tool)).unwrap();
        }
        for (file, size) in files {
            let path = tmp.path().join("home").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, vec![1; *size]).unwrap();
            fs::File::open(path).unwrap().sync_all().unwrap();
        }
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        Self {
            trash: FolderTrash::new(guard.home()),
            tools: Tools::in_dirs(guard.home(), [bin]),
            catalog: rules_for_a_home(),
            access: FullDiskAccess::Granted,
            guard,
            _tmp: tmp,
        }
    }

    fn scan(&self) -> (SmartScan, DeveloperPreview) {
        let mut options = ScanOptions::new(self.guard.home());
        options.tools = self.tools.clone();
        options.full_disk_access = self.access;
        let scan = SmartScan::run(&self.catalog, &options, &Idle).unwrap();
        let preview = scan.developer(&self.cleaner());
        (scan, preview)
    }

    fn cleaner(&self) -> Cleaner<'_> {
        Cleaner {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &Idle,
            trash: &self.trash,
            tools: &self.tools,
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }
}

const FILES: &[(&str, usize)] = &[
    ("Library/Developer/Xcode/DerivedData/App/x", 100_000),
    ("Library/Developer/Xcode/DerivedData/Old/x", 200_000),
    ("Library/Developer/Xcode/Archives/2026/App.xcarchive/x", 50_000),
    (".gradle/caches/modules-2/x", 900_000),
    (".gradle/gradle.properties", 10),
    ("Library/Caches/go-build/00/x", 300_000),
    ("Library/Caches/pip/http/x", 10_000),
    // Of other screens.
    ("Library/Caches/Google/Chrome/Default/Cache/x", 700_000),
    (".lmstudio/models/org/Tiny/x.gguf", 700_000),
];

fn group<'a>(preview: &'a DeveloperPreview, app: &str) -> &'a DeveloperGroup {
    preview.groups.iter().find(|group| group.app == app).unwrap()
}

fn tool<'a>(preview: &'a DeveloperPreview, rule: &str) -> &'a DeveloperTool {
    preview.tools.iter().find(|tool| tool.rule.rule_id == rule).unwrap()
}

#[test]
fn caches_are_grouped_by_app_and_commands_apart() {
    let home = Home::new(FILES, &["go", "docker", "npm"]);
    let (_, preview) = home.scan();
    let apps: Vec<_> = preview.groups.iter().map(|g| (g.app.as_str(), g.items)).collect();
    assert_eq!(apps, [("Gradle", 1), ("Xcode", 3)]);
    let xcode = group(&preview, "Xcode");
    let entries: Vec<_> = xcode
        .entries
        .iter()
        .map(|entry| (entry.rule.rule_id.as_str(), entry.tier, entry.actionable))
        .collect();
    let expected =
        [("xcode.derived_data", Tier::CheckFirst, true), ("xcode.archives", Tier::Personal, false)];
    assert_eq!(entries, expected);
    let items = &xcode.entries[0].rule.items;
    assert!(items[0].path.ends_with("/Old") && items[0].selectable && !items[0].selected);
    assert!(items[0].changed_unix_ms.is_some());
    assert!(xcode.entries[1].rule.items.iter().all(|item| !item.selectable));
    assert_eq!((preview.items, preview.unmeasured_places), (4, 0));
    assert_eq!(
        preview.reclaimable_bytes,
        preview.groups.iter().map(|group| group.reclaimable_bytes).sum::<u64>()
    );

    // Those that have something to do come first, and missing ones last.
    let order: Vec<_> = preview
        .tools
        .iter()
        .map(|t| (t.tool.as_str(), t.program.is_some(), t.worth_asking))
        .collect();
    assert_eq!(order[..2], [("go", true, true), ("docker", true, true)]);
    // One rule for its builds and one for its modules.
    assert_eq!(order[2..4], [("go", true, false), ("npm", true, false)]);
    assert!(order[4..].iter().all(|&(_, installed, ask)| !installed && !ask));
    assert_eq!(order.len(), 9);
    let go = tool(&preview, "go.build_cache");
    assert!(go.rule.reclaimable_bytes.unwrap() >= 300_000);
    assert_eq!(go.rule.undoable, Some(false));
    // Only Docker knows, and nobody asked it.
    assert_eq!(tool(&preview, "docker.build_cache").rule.reclaimable_bytes, None);
    assert_eq!(tool(&preview, "npm.cache").rule.reclaimable_bytes, Some(0));
    // The folder is there, but not the tool.
    let pip = tool(&preview, "pip.cache");
    assert!(pip.rule.reclaimable_bytes.unwrap() >= 10_000 && pip.program.is_none());
}

#[test]
fn only_offered_items_can_be_cleaned() {
    let home = Home::new(FILES, &["go"]);
    let (scan, preview) = home.scan();
    let chosen = group(&preview, "Xcode").entries[0].rule.items[0].path.clone();
    let clean = |paths: Vec<String>| {
        let mut journal = Journal::open(home.guard.home()).unwrap();
        scan.clean(&home.cleaner(), &paths, &mut journal, &Watch::default())
    };
    for stranger in [
        // For review only, private, another kind of removal, and a parent folder.
        "Library/Developer/Xcode/Archives/2026/App.xcarchive",
        ".gradle/gradle.properties",
        ".gradle",
        "Library/Caches/go-build",
        ".lmstudio/models/org/Tiny",
        "Library/Developer/Xcode/DerivedData",
        "Library/Developer/Xcode/DerivedData/App/../../Archives",
    ] {
        let stranger = home.path(stranger).display().to_string();
        let error = clean(vec![chosen.clone(), stranger.clone()]).unwrap_err();
        assert!(matches!(error, SmartScanError::NotOffered(path) if path == stranger));
    }
    assert!(Path::new(&chosen).exists());
    let report = clean(vec![chosen.clone()]).unwrap();
    assert_eq!(report.moved.len(), 1);
    assert!(!Path::new(&chosen).exists());
    for (file, _) in FILES.iter().filter(|(file, _)| !file.contains("DerivedData/Old")) {
        assert!(home.path(file).exists(), "{file}");
    }
}

#[test]
fn an_empty_home_and_partial_mode_are_no_errors() {
    let mut home = Home::new(&[("x", 1)], &[]);
    let (_, preview) = home.scan();
    assert!(preview.groups.is_empty() && preview.items == 0);
    assert!(preview.tools.iter().all(|tool| tool.program.is_none() && !tool.worth_asking));
    assert!(preview.skipped_areas.is_empty());

    // Containers of Apple's apps are always skipped without access.
    fs::create_dir_all(
        home.path("Library/Containers/com.apple.CoreDevice.CoreDeviceService/Data/x"),
    )
    .unwrap();
    home.access = FullDiskAccess::NotGranted;
    let (_, preview) = home.scan();
    assert!(!preview.skipped_areas.is_empty());
    assert_eq!(preview.unmeasured_places, 0);
}
