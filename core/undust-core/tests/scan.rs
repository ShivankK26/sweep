//! Scanner behaviour with made-up rules.
#![allow(clippy::disallowed_methods)]

use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
};

use undust_core::{
    Catalog, Cleaner, FullDiskAccess, InUse, InUseProbe, PathGuard, PlannedAction, Rule, ScanError,
    ScanOptions, ScanReport, Selection, SkipReason, Tier, Tools, Unmeasured, UnmeasuredReason,
    rule::ActionType,
    scan,
    scan::{Withheld, WithheldReason},
    system_trash,
};

struct Running(&'static [&'static str]);

impl InUseProbe for Running {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(self.0.iter().map(|s| s.to_string()).collect())
    }
}

struct Unsupported;

impl InUseProbe for Unsupported {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

const VERIFIED: &str = "verified: {macos: '15.2', measured_bytes: 1, date: '2026-12-24'}\n";

/// A verified rule that trashes `path`; `extra` adds or needs other fields.
fn rule(id: &str, tier: u8, targets: &str, extra: &str) -> (String, String) {
    let (kind, cost) = if tier <= 2 { ("trash", "low") } else { ("review_only", "high") };
    let yaml = format!(
        "id: {id}\napp: {{name: Test}}\ncategory: system\ntier: {tier}\ntargets: {targets}\n\
         action: {{type: {kind}}}\nrebuild: {{cost: {cost}}}\nexplanation: Test\n{VERIFIED}{extra}"
    );
    (format!("{id}.yaml"), yaml)
}

fn catalog(rules: &[(String, String)]) -> Catalog {
    Catalog::from_sources(rules.iter().map(|(f, y)| (f.as_str(), y.as_str()))).unwrap()
}

struct Home(tempfile::TempDir);

impl Home {
    fn new(files: &[&str]) -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        for file in files {
            let path = home.path(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![1; 5000]).unwrap();
        }
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.path().canonicalize().unwrap().join(relative)
    }

    fn scan(&self, rules: &[(String, String)], probe: &dyn InUseProbe) -> ScanReport {
        scan(&catalog(rules), &ScanOptions::new(self.0.path()), probe).unwrap()
    }

    fn items(&self, report: &ScanReport) -> Vec<String> {
        let root = self.path("");
        let mut items: Vec<String> = report
            .findings
            .iter()
            .flat_map(|f| &f.items)
            .map(|i| i.path.as_path().strip_prefix(&root).unwrap().display().to_string())
            .collect();
        items.sort();
        items
    }
}

#[test]
fn a_verified_idle_tier_1_finding_is_preselected() {
    let home = Home::new(&["cache/a"]);
    let rules = [rule("t.a", 1, "[{path: ~/cache}]", "in_use: {processes: [App]}\n")];

    let finding = |probe: &dyn InUseProbe| home.scan(&rules, probe).findings.remove(0);
    let idle = finding(&Running(&["Other"]));
    assert_eq!((idle.tier, idle.preselected, idle.in_use), (Tier::Safest, true, InUse::No));

    let running = finding(&Running(&["App"]));
    assert!(!running.preselected);
    assert_eq!(running.in_use, InUse::Yes { evidence: "App is running".into() });

    let unknown = finding(&Unsupported);
    assert!(!unknown.preselected, "not knowing must not pre-select");
    assert!(matches!(unknown.in_use, InUse::Unknown { .. }));
}

#[test]
fn an_unverified_tier_1_rule_is_shown_as_check_first() {
    let home = Home::new(&["cache/a"]);
    let (file, yaml) = rule("t.a", 1, "[{path: ~/cache}]", "");
    let report = home.scan(&[(file, yaml.replace(VERIFIED, ""))], &Running(&[]));
    let finding = &report.findings[0];
    assert_eq!((finding.tier, finding.declared_tier), (Tier::CheckFirst, Tier::Safest));
    assert!(!finding.preselected);
    assert_eq!((report.tier(Tier::Safest).items, report.tier(Tier::CheckFirst).items), (0, 1));
}

#[test]
fn a_lock_file_means_in_use_even_as_a_dangling_link() {
    let home = Home::new(&["cache/a"]);
    symlink("host-1234", home.path("Lock")).unwrap();
    let rules = [rule("t.a", 1, "[{path: ~/cache}]", "in_use: {lock_files: ['~/Lo*']}\n")];
    assert!(matches!(home.scan(&rules, &Unsupported).findings[0].in_use, InUse::Yes { .. }));
}

#[test]
fn never_touch_withholds_the_item_and_everything_around_it() {
    let home = Home::new(&["a/x", "b/deep/Login Data", "c/x"]);
    let rules =
        [rule("t.a", 1, "[{path: '~/{a,b,c}'}]", "never_touch: ['~/a', '**/Login Data*']\n")];
    let report = home.scan(&rules, &Running(&[]));
    assert_eq!(home.items(&report), ["c"]);
    let reasons: Vec<_> = report.withheld.iter().map(|w| &w.reason).collect();
    assert_eq!(
        reasons,
        [
            &WithheldReason::NeverTouch(home.path("a").display().to_string()),
            &WithheldReason::NeverTouch(home.path("b/deep/Login Data").display().to_string()),
        ]
    );
}

#[test]
fn the_more_protective_rule_wins_an_overlap() {
    let home = Home::new(&["a/keep/x", "a/other", "b/x", "c/inner/x"]);
    let rules = [
        rule("t.loose", 1, "[{path: '~/{a,b,c}'}]", ""),
        rule("t.strict", 4, "[{path: ~/a/keep}, {path: ~/b}]", ""),
        rule("t.twin", 1, "[{path: ~/c/inner}]", ""),
    ];
    let report = home.scan(&rules, &Running(&[]));
    assert_eq!(home.items(&report), ["a/keep", "b", "c"]);
    let covered = |rule: &str, path: &str, by: &str| Withheld {
        rule_id: rule.into(),
        path: home.path(path).display().to_string(),
        reason: WithheldReason::CoveredByRule(by.into()),
    };
    assert_eq!(
        report.withheld,
        [
            covered("t.loose", "a", "t.strict"),
            covered("t.loose", "b", "t.strict"),
            covered("t.twin", "c/inner", "t.loose"),
        ]
    );
}

#[test]
fn findings_are_grouped_by_tier_and_category_with_the_largest_first() {
    let home = Home::new(&["a/1", "b/1", "b/2", "b/3", "c/1", "c/2", "d/1"]);
    let rule = |id: &str, tier, path: &str, category: &str| {
        let (file, yaml) = rule(id, tier, &format!("[{{path: {path}}}]"), "");
        (file, yaml.replace("category: system", &format!("category: {category}")))
    };
    let report = home.scan(
        &[
            rule("t.a", 1, "~/a", "browsers"),
            rule("t.b", 1, "~/b", "developer"),
            rule("t.c", 1, "~/c", "browsers"),
            rule("t.d", 3, "~/d", "ai_models"),
        ],
        &Running(&[]),
    );
    let order: Vec<_> = report.findings.iter().map(|f| f.rule_id.as_str()).collect();
    // Two browser rules together may be as large as the developer rule or
    // larger, depending on how big folders are on this disk.
    let browsers = report.categories[0].tiers[0].reclaimable_bytes;
    let developer = report.categories[1].tiers[0].reclaimable_bytes;
    let expected = if browsers >= developer {
        ["t.c", "t.a", "t.b", "t.d"]
    } else {
        ["t.b", "t.c", "t.a", "t.d"]
    };
    assert_eq!(order, expected);

    let labels: Vec<_> = report.categories.iter().map(|c| c.label).collect();
    assert_eq!(labels, ["Browsers", "Developer", "AI Models", "System"]);
    let items: Vec<Vec<_>> =
        report.categories.iter().map(|c| c.tiers.iter().map(|t| t.items).collect()).collect();
    assert_eq!(items, [[2, 0, 0, 0], [1, 0, 0, 0], [0, 0, 1, 0], [0, 0, 0, 0]]);
    for (i, tier) in report.tiers.iter().enumerate() {
        let sum: u64 = report.categories.iter().map(|c| c.tiers[i].reclaimable_bytes).sum();
        assert_eq!(sum, tier.reclaimable_bytes);
    }
}

/// The default macOS volume ignores case, so both rules mean the same folder.
#[cfg(target_os = "macos")]
#[test]
fn a_different_spelling_does_not_escape_a_protective_rule() {
    let home = Home::new(&["cache/x"]);
    let rules =
        [rule("t.loose", 1, "[{path: ~/cache}]", ""), rule("t.strict", 4, "[{path: ~/CACHE}]", "")];
    let report = home.scan(&rules, &Running(&[]));
    assert_eq!(report.findings.len(), 1);
    assert_eq!((report.findings[0].tier, report.findings[0].items.len()), (Tier::Keep, 1));
    assert_eq!(report.withheld[0].reason, WithheldReason::CoveredByRule("t.strict".into()));
}

#[test]
fn the_guard_stops_a_glob_that_reaches_a_protected_folder() {
    let home = Home::new(&["Documents/x", "Downloads/x", "Dev/x"]);
    let report = home.scan(&[rule("t.a", 2, "[{path: '~/D*', search: glob}]", "")], &Running(&[]));
    assert_eq!(home.items(&report), ["Dev"]);
    assert_eq!(report.withheld.len(), 2);
    assert!(report.withheld.iter().all(|w| matches!(w.reason, WithheldReason::Guard(_))));
}

#[test]
fn symlinks_are_reported_not_followed() {
    let home = Home::new(&["real/x", "cache/y"]);
    symlink(home.path("real"), home.path("link")).unwrap();
    symlink(home.path("real"), home.path("cache/link")).unwrap();
    let rules = [rule(
        "t.a",
        1,
        "[{path: ~/link/x}, {path: ~/link, search: children}, {path: ~/cache, search: children}]",
        "",
    )];
    let report = home.scan(&rules, &Running(&[]));
    assert_eq!(home.items(&report), ["cache/y"]);
    assert_eq!(report.unmeasured.len(), 3);
    assert!(report.unmeasured.iter().all(|u| u.reason == UnmeasuredReason::SymbolicLink));
}

#[test]
fn unreadable_space_is_unmeasured_and_never_preselected() {
    let home = Home::new(&["cache/open/x", "cache/locked/x"]);
    let locked = home.path("cache/locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&locked).is_ok() {
        return; // running as root, which can read everything
    }
    let report = home.scan(&[rule("t.a", 1, "[{path: ~/cache}]", "")], &Running(&[]));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

    let finding = &report.findings[0];
    assert!(!finding.items[0].complete && !finding.preselected);
    assert_eq!(report.unmeasured.len(), 1);
    assert_eq!(report.unmeasured[0].path.as_deref(), Some(locked.to_str().unwrap()));
    assert_eq!(report.unmeasured[0].reason, UnmeasuredReason::PermissionDenied);
}

/// "At least 0 bytes" says nothing. A rule that could not read a single file says that
/// it could not look, and adds nothing to the totals.
#[test]
fn an_item_without_one_readable_file_is_no_finding() {
    let home = Home::new(&["locked/x", "around/locked/x", "open/x"]);
    let locked = [home.path("locked"), home.path("around/locked")];
    let chmod = |mode| {
        for path in &locked {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    chmod(0o000);
    if fs::read_dir(&locked[0]).is_ok() {
        chmod(0o755);
        return; // running as root, which can read everything
    }
    let report = home.scan(
        &[
            rule("t.locked", 1, "[{path: ~/locked}]", ""),
            rule("t.around", 1, "[{path: ~/around}]", ""),
            rule("t.open", 1, "[{path: ~/open}]", ""),
        ],
        &Running(&[]),
    );
    chmod(0o755);

    assert_eq!(home.items(&report), ["open"]);
    assert_eq!(report.tiers.iter().map(|total| total.items).sum::<usize>(), 1);
    let mut gaps: Vec<_> =
        report.unmeasured.iter().map(|u| (u.rule_id.as_str(), u.reason)).collect();
    gaps.sort_by_key(|gap| gap.0);
    let denied = UnmeasuredReason::PermissionDenied;
    assert_eq!(gaps, [("t.around", denied), ("t.locked", denied)]);
    for id in ["t.locked", "t.around"] {
        let unmatched = report.unmatched.iter().find(|u| u.rule_id == id).unwrap();
        assert_eq!(unmatched.reason.label(), "could not look here");
    }
}

/// File modes stand in for macOS here: without skipping, the locked folders would be
/// reported as "permission denied".
#[test]
fn without_full_disk_access_protected_places_are_skipped_and_reported() {
    let home = Home::new(&[
        "Library/Caches/com.example/x",
        "Library/Caches/com.apple.Safari/x",
        "Library/Containers/com.example/Data/Library/Caches/x",
        "Library/Mail/x",
        "Library/Calendars/x",
    ]);
    let rules = [
        rule(
            "t.caches",
            2,
            "[{path: ~/Library/Caches, search: children, include: ['^com\\.']}]",
            "",
        ),
        rule(
            "t.inside",
            2,
            "[{path: '~/Library/Containers/com.ex*/Data/Library/Caches', search: glob}, \
              {path: ~/Library/Containers/com.other/Data/tmp}]",
            "",
        ),
        // Protective rules in there do not get lost: nothing in there is offered.
        rule("t.keep", 4, "[{path: ~/Library/Mail}]", ""),
        // There is no such place.
        rule("t.none", 2, "[{path: ~/Library/Group Containers/com.example/Cache}]", ""),
    ];
    let locked = [home.path("Library/Containers"), home.path("Library/Mail")];
    let chmod = |mode| {
        for path in &locked {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    let scan_with = |access| {
        let mut options = ScanOptions::new(home.path(""));
        options.full_disk_access = access;
        chmod(0o000);
        let report = scan(&catalog(&rules), &options, &Running(&[])).unwrap();
        chmod(0o755);
        report
    };

    let report = scan_with(FullDiskAccess::NotGranted);
    assert_eq!(home.items(&report), ["Library/Caches/com.example"]);
    assert!(report.findings[0].items[0].complete);
    assert_eq!(report.full_disk_access, FullDiskAccess::NotGranted);
    let gaps: Vec<_> =
        report.unmeasured.iter().map(|u| (u.rule_id.as_str(), u.path.clone(), u.reason)).collect();
    let gap = |rule, path: &str| {
        let path = home.path(path).display().to_string();
        (rule, Some(path), UnmeasuredReason::NeedsFullDiskAccess)
    };
    assert_eq!(
        gaps,
        [
            gap("t.caches", "Library/Caches/com.apple.Safari"),
            gap("t.inside", "Library/Containers"),
            gap("t.keep", "Library/Mail"),
        ]
    );
    let areas: Vec<_> = report.skipped_areas.iter().map(|area| area.name.as_str()).collect();
    assert_eq!(areas, ["Data of sandboxed apps", "Safari", "Mail"]);

    // Otherwise everything is tried, and file permissions are only that.
    for access in [FullDiskAccess::Granted, FullDiskAccess::Unknown] {
        let report = scan_with(access);
        assert!(home.items(&report).contains(&"Library/Caches/com.apple.Safari".to_string()));
        assert_eq!(report.skipped_areas, []);
        let denied = |u: &Unmeasured| u.reason == UnmeasuredReason::PermissionDenied;
        assert!(report.unmeasured.iter().all(denied), "{:?}", report.unmeasured);
    }
}

#[test]
fn an_item_around_a_protected_place_is_incomplete_and_never_cleaned() {
    let home = Home::new(&["Library/Metadata/x", "Library/Metadata/CoreSpotlight/deep/x"]);
    let rules = [rule("t.a", 1, "[{path: ~/Library/Metadata}]", "")];
    let catalog = catalog(&rules);
    let mut options = ScanOptions::new(home.path(""));
    options.full_disk_access = FullDiskAccess::NotGranted;
    let report = scan(&catalog, &options, &Running(&[])).unwrap();

    let item = &report.findings[0].items[0];
    assert_eq!((item.files, item.complete), (1, false));
    assert!(!report.findings[0].preselected);
    assert_eq!(report.unmeasured[0].reason, UnmeasuredReason::NeedsFullDiskAccess);
    assert_eq!(report.skipped_areas.len(), 1);

    let guard = PathGuard::for_home(&home.path("")).unwrap();
    let cleaner = Cleaner {
        catalog: &catalog,
        guard: &guard,
        probe: &Running(&[]),
        trash: &*system_trash(guard.home()),
        tools: &options.tools,
    };
    let plan = cleaner.plan(&report, &Selection { tiers: Tier::ALL.to_vec(), rules: None });
    assert!(plan.moves().is_empty());
    assert_eq!(plan.skipped[0].reason, SkipReason::Incomplete);
}

#[test]
fn a_lock_file_in_a_skipped_place_means_unknown() {
    let home = Home::new(&["cache/a", "Library/Containers/com.apple.x/lock"]);
    let lock = "in_use: {lock_files: [~/Library/Containers/com.apple.x/lock]}\n";
    let mut options = ScanOptions::new(home.path(""));
    options.full_disk_access = FullDiskAccess::NotGranted;
    let catalog = catalog(&[rule("t.a", 1, "[{path: ~/cache}]", lock)]);
    let report = scan(&catalog, &options, &Running(&[])).unwrap();
    assert!(matches!(report.findings[0].in_use, InUse::Unknown { .. }));
    assert!(!report.findings[0].preselected);
}

#[test]
fn hard_links_elsewhere_are_not_promised() {
    let home = Home::new(&["cache/a", "cache/b", "project/x"]);
    fs::hard_link(home.path("cache/a"), home.path("project/a")).unwrap();
    let report = home.scan(&[rule("t.a", 1, "[{path: ~/cache}]", "")], &Running(&[]));
    let item = &report.findings[0].items[0];
    assert_eq!((item.files, item.logical_bytes), (2, 10_000));
    let linked = fs::metadata(home.path("cache/a")).unwrap().blocks() * 512;
    assert_eq!(item.allocated_bytes - item.reclaimable_bytes, linked);
    let total = report.tier(Tier::Safest);
    assert_eq!(
        (total.logical_bytes, total.allocated_bytes, total.reclaimable_bytes),
        (item.logical_bytes, item.allocated_bytes, item.reclaimable_bytes)
    );
}

#[test]
fn a_cancelled_scan_has_no_report() {
    let home = Home::new(&["cache/a"]);
    let options = ScanOptions::new(home.0.path());
    options.walk.cancel.cancel();
    let catalog = catalog(&[rule("t.a", 1, "[{path: ~/cache}]", "")]);
    let result = scan(&catalog, &options, &Running(&[]));
    assert!(matches!(result, Err(ScanError::Cancelled)));
}

#[test]
fn a_size_only_the_owner_tool_knows_is_unmeasured() {
    let home = Home::new(&["bin/docker", "elsewhere/x"]);
    fs::set_permissions(home.path("bin/docker"), fs::Permissions::from_mode(0o755)).unwrap();
    let catalog = Catalog::embedded().unwrap().filtered(|rule| rule.id == "docker.build_cache");
    let unmeasured = |dir: &str| {
        let mut options = ScanOptions::new(home.path(""));
        options.tools = Tools::in_dirs(&home.path(""), [home.path(dir)]);
        // The "tool" is not a program, so starting it would be noticed.
        scan(&catalog, &options, &Running(&[])).unwrap().unmeasured
    };
    assert_eq!(unmeasured("bin")[0].reason, UnmeasuredReason::NeedsCommand);
    assert_eq!(unmeasured("elsewhere"), [], "nothing is missing if the tool is not installed");
}

#[test]
fn planned_actions_cover_tiers_1_and_2_and_label_commands_as_not_undoable() {
    let home = Home::new(&["a/x", "b/x", "c/x"]);
    let tool = "tool: {name: pnpm, version_command: [pnpm, --version], versions: '>=8', \
         locations: [{command: [pnpm, store, path]}]}\n";
    let (file, yaml) = rule("t.b", 1, "[{path: ~/b}]", tool);
    let command = yaml.replace(
        "{type: trash}",
        "{type: native_command, command: [pnpm, store, prune], undoable: false}",
    );
    let rules =
        [rule("t.a", 1, "[{path: ~/a}]", ""), (file, command), rule("t.c", 3, "[{path: ~/c}]", "")];
    let report = home.scan(&rules, &Running(&[]));
    let plan = |id: &str| {
        let finding = report.findings.iter().find(|f| f.rule_id == id).unwrap();
        PlannedAction::for_finding(finding).map(|a| serde_json::to_value(a).unwrap())
    };

    let trash = plan("t.a").unwrap();
    assert_eq!(trash["type"], "move_to_trash");
    assert_eq!(trash["paths"][0], home.path("a").to_str().unwrap());
    assert_eq!(
        (&trash["undoable"], &trash["space_returns"]),
        (&true.into(), &"when_trash_is_emptied".into())
    );

    let command = plan("t.b").unwrap();
    assert_eq!(command["type"], "run_command");
    assert_eq!(
        (&command["undoable"], &command["space_returns"]),
        (&false.into(), &"immediately".into())
    );

    let preselected = |id: &str| report.findings.iter().any(|f| f.rule_id == id && f.preselected);
    assert!(preselected("t.a"));
    assert!(!preselected("t.b"), "a permanent deletion is never ticked for the user");

    assert!(plan("t.c").is_none(), "personal data gets no action");
    assert_eq!(report.findings[2].action, ActionType::ReviewOnly);
}

/// Path, type, mode, size, link count and modification time of everything.
fn snapshot(root: &Path) -> Vec<(PathBuf, u32, u64, u64, i64, i64)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(path) = stack.pop() {
        let m = fs::symlink_metadata(&path).unwrap();
        if m.is_dir() {
            stack.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        }
        out.push((path, m.mode(), m.len(), m.nlink(), m.mtime(), m.mtime_nsec()));
    }
    out.sort();
    out
}

/// The built-in rules, without those that also look outside of the home folder. A Mac has
/// real files there.
fn rules_for_a_home() -> Catalog {
    let in_home = |rule: &Rule| rule.targets.iter().all(|target| target.path.starts_with("~/"));
    Catalog::embedded().unwrap().filtered(in_home)
}

#[test]
fn a_scan_changes_nothing() {
    let home = Home::new(&[
        "Library/Caches/com.hnc.Discord/x",
        "Library/Caches/Homebrew/x",
        "Library/Developer/Xcode/DerivedData/A/x",
        ".npm/_cacache/x",
        ".cargo/registry/cache/x",
    ]);
    let before = snapshot(home.0.path());
    let options = ScanOptions::new(home.0.path());
    let report = scan(&rules_for_a_home(), &options, &Unsupported).unwrap();
    assert_eq!(report.findings.len(), 5);
    assert_eq!(snapshot(home.0.path()), before);
}

#[test]
fn a_bad_root_is_an_error_not_an_empty_report() {
    let home = Home::new(&["file"]);
    for root in [home.path("missing"), home.path("file"), "/".into(), "/usr".into()] {
        let result = scan(&Catalog::embedded().unwrap(), &ScanOptions::new(&root), &Unsupported);
        assert!(result.is_err(), "{}", root.display());
    }
}

#[test]
fn the_newest_version_and_the_one_in_use_are_never_offered() {
    let home = Home::new(&[
        "app/Versions/9.0.1/x",
        "app/Versions/10.0.0/x",
        "app/Versions/10.0.0-beta/x",
        "app/Versions/8.5/x",
        "cli/versions/1.2.0",
        "cli/versions/1.10.0",
        "cli/versions/1.9.9",
        "odd/1.0/x",
        "odd/2.0/x",
        "odd/2.0-nightly_build/x",
    ]);
    symlink("8.5", home.path("app/Versions/Current")).unwrap();
    fs::create_dir_all(home.path("bin")).unwrap();
    symlink(home.path("cli/versions/1.2.0"), home.path("bin/cli")).unwrap();
    let targets = "[{path: '~/app/Versions/[0-9]*', search: glob, keep_newest: true},
        {path: '~/cli/versions/*', search: glob, keep_newest: true, keep_linked_from: [~/bin/cli]},
        {path: '~/odd/*', search: glob, keep_newest: true}]";
    let rules = [rule("t.versions", 2, targets, "")];
    let report = home.scan(&rules, &Running(&[]));
    assert_eq!(
        home.items(&report),
        ["app/Versions/10.0.0-beta", "app/Versions/9.0.1", "cli/versions/1.9.9"]
    );
    let mut kept: Vec<(String, String)> = report
        .withheld
        .iter()
        .map(|w| match &w.reason {
            WithheldReason::KeptVersion(why) => {
                let path = Path::new(&w.path).strip_prefix(home.path("")).unwrap();
                (path.display().to_string(), why.clone())
            }
            other => panic!("{other:?}"),
        })
        .collect();
    kept.sort();
    let odd = "'2.0-nightly_build' is no version, so the newest is unknown and all are kept";
    let current = format!("in use: {} leads to it", home.path("app/Versions/Current").display());
    let linked = format!("in use: {} leads to it", home.path("bin/cli").display());
    let expected = [
        ("app/Versions/10.0.0", "the newest version, kept"),
        ("app/Versions/8.5", current.as_str()),
        ("cli/versions/1.10.0", "the newest version, kept"),
        ("cli/versions/1.2.0", linked.as_str()),
        ("odd/1.0", odd),
        ("odd/2.0", odd),
        ("odd/2.0-nightly_build", odd),
    ];
    let expected: Vec<(String, String)> =
        expected.iter().map(|(path, why)| (path.to_string(), why.to_string())).collect();
    assert_eq!(kept, expected);

    // Naming a kept version does not get it moved.
    let catalog = catalog(&rules);
    let options = ScanOptions::new(home.path(""));
    let guard = PathGuard::for_home(&home.path("")).unwrap();
    let cleaner = Cleaner {
        catalog: &catalog,
        guard: &guard,
        probe: &Running(&[]),
        trash: &*system_trash(guard.home()),
        tools: &options.tools,
    };
    let plan = cleaner.plan(&report, &Selection { tiers: Tier::ALL.to_vec(), rules: None });
    let moves = plan.moves().iter().map(|m| m.path().to_string());
    let planned: Vec<String> =
        moves.chain(plan.skipped.iter().filter_map(|s| s.path.clone())).collect();
    assert_eq!(planned.len(), 3, "{planned:?}");
    let kept = ["10.0.0", "8.5", "1.10.0", "1.2.0"];
    assert!(planned.iter().all(|path| !kept.iter().any(|k| path.ends_with(&format!("/{k}")))));
}

#[test]
fn keep_newest_is_only_for_lists_of_versions() {
    for (targets, error) in [
        ("[{path: ~/a, keep_newest: true}]", "keep_newest only applies"),
        ("[{path: '~/a/*', search: glob, keep_linked_from: [~/b]}]", "needs keep_newest"),
        (
            "[{path: '~/a/*', search: glob, keep_newest: true, keep_linked_from: ['~/b/*']}]",
            "one path",
        ),
        ("[{path: '~/a/*', search: glob, keep_newest: true, keep_linked_from: [b]}]", "one path"),
    ] {
        let (file, yaml) = rule("t.v", 2, targets, "");
        let error_text = match Catalog::from_sources([(file.as_str(), yaml.as_str())]) {
            Ok(_) => panic!("{targets} was accepted"),
            Err(e) => e.to_string(),
        };
        assert!(error_text.contains(error), "{targets}: {error_text}");
    }
}
