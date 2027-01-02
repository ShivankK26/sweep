//! Realistic home folders of AI agents against every rule of the catalog. Nothing that
//! holds memory, chats, skills, plugins, settings or sign-ins may ever move, and the named
//! caches and logs still can. The layout is in `fixtures/agent_layouts.txt`.
#![allow(clippy::disallowed_methods)]

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use undust_core::{
    Catalog, Cleaner, Commands, FolderTrash, InUseProbe, Journal, OpenPath, PathGuard, ScanOptions,
    Selection, Tier, Tools, rule::ActionType, scan,
};

struct NothingRuns;

impl InUseProbe for NothingRuns {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(vec![])
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        Ok(vec![])
    }
}

struct Layout {
    cleanable: Vec<String>,
    kept: Vec<String>,
    /// In work trees, which git has to clear.
    in_work_trees: Vec<String>,
}

fn layout() -> Layout {
    let text = include_str!("fixtures/agent_layouts.txt");
    let mut layout = Layout { cleanable: Vec::new(), kept: Vec::new(), in_work_trees: Vec::new() };
    for line in text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
        match line.split_at(2) {
            ("+ ", path) => layout.cleanable.push(path.into()),
            ("- ", path) => layout.kept.push(path.into()),
            ("? ", path) => layout.in_work_trees.push(path.into()),
            _ => panic!("cannot read '{line}'"),
        }
    }
    layout
}

impl Layout {
    fn all(&self) -> impl Iterator<Item = &String> {
        self.cleanable.iter().chain(&self.kept).chain(&self.in_work_trees)
    }
}

fn catalog() -> Catalog {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules/catalog");
    let mut sources = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        // Nothing outside of the fake home folder.
        let text = fs::read_to_string(&path).unwrap().replace("\"/", "\"~/system/");
        sources.push((name, text));
    }
    Catalog::from_sources(sources.iter().map(|(name, text)| (name.as_str(), text.as_str())))
        .unwrap()
}

fn build(home: &Path, layout: &Layout) {
    let old = SystemTime::now() - Duration::from_secs(30 * 86_400);
    for file in layout.all() {
        let path = home.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, file).unwrap();
        fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
    }
    for file in layout.all() {
        for folder in Path::new(file).ancestors().skip(1).filter(|f| !f.as_os_str().is_empty()) {
            fs::File::open(home.join(folder)).unwrap().set_modified(old).unwrap();
        }
    }
}

fn is_inside(path: &Path, item: &Path) -> bool {
    path.starts_with(item) || item.starts_with(path)
}

#[test]
fn the_guard_refuses_every_kept_path_and_its_folders() {
    let layout = layout();
    let home = tempfile::tempdir().unwrap();
    build(home.path(), &layout);
    let guard = PathGuard::for_home(home.path()).unwrap();
    for kept in &layout.kept {
        // A project that has an agent folder is still the user's project: the guard reads
        // only paths, so it refuses from the agent folder down.
        let in_project = |p: &Path| p.starts_with("code") && !p.to_str().unwrap().contains("/.");
        for path in Path::new(kept).ancestors().filter(|p| !p.as_os_str().is_empty()) {
            if in_project(path) {
                continue;
            }
            let path = guard.home().join(path);
            assert!(guard.admit_change(&path).is_err(), "{} must be refused", path.display());
        }
    }
    for cleanable in &layout.cleanable {
        let path = guard.home().join(cleanable);
        assert!(guard.admit_change(&path).is_ok(), "{cleanable} must be allowed");
    }
}

#[test]
fn no_rule_offers_agent_data_and_a_full_clean_keeps_it() {
    let layout = layout();
    let home = tempfile::tempdir().unwrap();
    build(home.path(), &layout);
    let guard = PathGuard::for_home(home.path()).unwrap();
    let catalog = catalog();
    let report = scan(&catalog, &ScanOptions::new(guard.home()), &NothingRuns).unwrap();

    let mut offered: Vec<PathBuf> = Vec::new();
    for finding in &report.findings {
        if !matches!(finding.action, ActionType::Trash | ActionType::NativeCommand) {
            continue;
        }
        for item in &finding.items {
            let path = item.path.as_path();
            for kept in &layout.kept {
                assert!(
                    !is_inside(&guard.home().join(kept), path),
                    "{} offers {}, which holds {kept}",
                    finding.rule_id,
                    path.display()
                );
            }
            offered.push(path.into());
        }
    }
    for cleanable in &layout.cleanable {
        let path = guard.home().join(cleanable);
        assert!(offered.iter().any(|item| path.starts_with(item)), "no rule offers {cleanable}");
    }

    // Everything any tier would allow, and tiers 3 and 4 are never cleaned anyway.
    let trash = FolderTrash::new(guard.home());
    let tools = Tools::in_dirs(guard.home(), []);
    let cleaner = Cleaner {
        catalog: &catalog,
        guard: &guard,
        probe: &NothingRuns,
        trash: &trash,
        tools: &tools,
    };
    let plan = cleaner.plan(&report, &Selection { tiers: Tier::ALL.to_vec(), rules: None });
    let mut journal = Journal::open(guard.home()).unwrap();
    let cleaned = cleaner.run(&plan, &mut journal, Commands::Allowed).unwrap();
    assert!(!cleaned.moved.is_empty());

    // Without git nobody can tell whether the work trees are saved, so they stay too.
    for kept in layout.kept.iter().chain(&layout.in_work_trees) {
        assert_eq!(fs::read_to_string(guard.home().join(kept)).unwrap(), *kept, "{kept} changed");
    }
    for cleanable in &layout.cleanable {
        assert!(!guard.home().join(cleanable).exists(), "{cleanable} was not cleaned");
    }
}
