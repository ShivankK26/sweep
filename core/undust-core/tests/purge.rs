//! Build artifacts in made-up projects, including attempts to reach what is not one.
#![allow(clippy::disallowed_methods)]

use std::{
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use undust_core::{
    Catalog, FolderTrash, InUseProbe, Journal, OpenPath, PathGuard, Tier, Tools, UndoOutcome,
    UndoTarget, WalkOptions, Watch,
    purge::{
        Artifact, DEFAULT_MIN_AGE, KINDS, PurgeError, PurgeReport, PurgeResult, Purger,
        RootProblem, Roots, RootsError, Stays,
    },
    undo,
};

const DAY: Duration = Duration::from_secs(86_400);

/// A machine where programs use these paths.
#[derive(Default)]
struct Machine {
    used: Vec<PathBuf>,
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
        let used = |path: &PathBuf| OpenPath { process: "node".into(), path: path.clone() };
        Ok(self.used.iter().map(used).collect())
    }
}

struct Home {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    catalog: Catalog,
    machine: Machine,
    tools: Tools,
    /// Days from now. Nothing is older than the test, so the test looks from the future.
    days_later: u32,
}

impl Home {
    fn new(files: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let guard = PathGuard::for_home(tmp.path()).unwrap();
        let home = Self {
            trash: FolderTrash::new(guard.home()),
            tools: Tools::in_dirs(guard.home(), ["/usr/bin", "/bin"].map(PathBuf::from)),
            guard,
            catalog: Catalog::embedded().unwrap(),
            machine: Machine::default(),
            days_later: 100,
            _tmp: tmp,
        };
        home.add(files);
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }

    fn add(&self, files: &[&str]) {
        for file in files {
            let path = self.path(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, vec![1; 5000]).unwrap();
            // Before that, macOS does not know the size on the disk.
            fs::File::open(path).unwrap().sync_all().unwrap();
        }
    }

    fn git(&self, folder: &str, args: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=a", "-c", "user.email=a@example.com"])
            .args(args)
            .current_dir(self.path(folder))
            .env("HOME", self.guard.home())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdout(std::process::Stdio::null())
            .status();
        assert!(status.unwrap().success(), "git {args:?}");
    }

    /// Commits everything in the repository at `folder` and pushes it to a repository of
    /// its own, so that all work in it is also somewhere else.
    fn save(&self, folder: &str) {
        let remote = self.path(&format!(".remotes/{}.git", folder.replace('/', "-")));
        fs::create_dir_all(&remote).unwrap();
        let remote = remote.to_str().unwrap();
        self.git(folder, &["add", "-A"]);
        self.git(folder, &["commit", "-q", "--allow-empty", "-m", "saved"]);
        self.git(folder, &["init", "-q", "--bare", remote]);
        self.git(folder, &["remote", "add", "origin", remote]);
        self.git(folder, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    }

    fn purger(&self) -> Purger<'_> {
        Purger {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &self.machine,
            trash: &self.trash,
            tools: &self.tools,
            walk: WalkOptions::default(),
        }
    }

    fn find_older_than(&self, min_age: Duration) -> PurgeReport {
        let roots = Roots::new(&self.guard).resolve().unwrap().used;
        let now = SystemTime::now() + DAY * self.days_later;
        self.purger().find(&roots, min_age, now).unwrap()
    }

    fn find(&self) -> PurgeReport {
        self.find_older_than(DEFAULT_MIN_AGE)
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(self.guard.home()).unwrap().to_str().unwrap().into()
    }

    /// Everything in the list, and why it stays.
    fn list(&self, report: &PurgeReport) -> Vec<(String, Option<Stays>)> {
        report.artifacts().map(|a| (self.relative(a.path()), a.stays.clone())).collect()
    }

    fn ready(&self) -> Vec<String> {
        let mut ready: Vec<_> =
            self.find().ready().map(|artifact| self.relative(artifact.path())).collect();
        ready.sort();
        ready
    }

    fn why(&self, artifact: &str) -> Option<Stays> {
        let list = self.list(&self.find());
        let found = list.iter().find(|(path, _)| path == artifact);
        found.unwrap_or_else(|| panic!("no {artifact} in {list:?}")).1.clone()
    }

    fn run(&self, report: &PurgeReport, picks: &[&str]) -> Result<PurgeResult, PurgeError> {
        let picks: Vec<PathBuf> = picks.iter().map(|pick| self.path(pick)).collect();
        let mut journal = Journal::open(self.guard.home()).unwrap();
        self.purger().run(report, &picks, &mut journal, &Watch::default())
    }

    /// What stays although it could go when the list was made.
    fn run_after(&self, report: &PurgeReport, artifact: &str) -> Option<Stays> {
        let result = self.run(report, &[artifact]).unwrap();
        assert_eq!(result.moved.len() + result.stayed.len(), 1);
        assert_eq!(self.path(artifact).symlink_metadata().is_ok(), result.moved.is_empty());
        result.stayed.into_iter().next().map(|stayed| stayed.why)
    }
}

/// An example of a name for a marker such as `*.csproj`.
fn example(marker: &str) -> String {
    marker.replace('*', "Example")
}

/// Every kind with every one of its markers, and without.
#[test]
fn every_marker_makes_an_artifact_and_no_other_file_does() {
    let home = Home::new(&[]);
    let mut expected = Vec::new();
    for (i, kind) in KINDS.iter().enumerate() {
        let content = kind.contents.first().map_or("x", |name| name);
        let markers: Vec<&str> =
            if kind.markers.is_empty() { vec!["any.py"] } else { kind.markers.to_vec() };
        for (j, marker) in markers.iter().enumerate() {
            let project = format!("code/p{i}-{j}");
            home.add(&[
                &format!("{project}/{}", example(marker)),
                &format!("{project}/{}/{content}", kind.name),
            ]);
            expected.push(format!("{project}/{}", kind.name));
        }
        if !kind.markers.is_empty() {
            home.add(&[
                &format!("code/none{i}/README.md"),
                &format!("code/none{i}/{}/{content}", kind.name),
            ]);
        }
    }
    expected.sort();
    let report = home.find();
    let mut ready: Vec<String> =
        report.ready().map(|artifact| home.relative(artifact.path())).collect();
    ready.sort();
    assert_eq!(ready, expected);
    assert!(report.artifacts().all(|artifact| artifact.tier() == Tier::CheckFirst));

    // Without a marker, a name that people use too is not even listed.
    for artifact in report.artifacts().filter(|a| a.stays.is_some()) {
        assert!(!artifact.kind().is_generic, "{}", artifact.path().display());
        assert!(matches!(artifact.stays, Some(Stays::NoMarker(_))));
    }
    let generic: Vec<_> = KINDS.iter().filter(|k| k.is_generic).map(|k| k.name).collect();
    for name in ["target", "build", "dist", "out", "coverage", "vendor", "bin", "obj"] {
        assert!(generic.contains(&name), "{name}");
    }
}

/// Spelled out separately, so that a change of the list cannot widen it unnoticed.
#[test]
fn a_marker_of_another_tool_does_not_count() {
    let home = Home::new(&[
        // `target` is Rust's only next to Cargo.toml.
        "code/maven/pom.xml",
        "code/maven/target/x",
        // Go and Rails keep their own code in `vendor`.
        "code/go/go.mod",
        "code/go/vendor/modules.txt",
        "code/rails/Gemfile",
        "code/rails/vendor/javascript/x.js",
        "code/php-own/composer.json",
        "code/php-own/vendor/my-code.php",
        "code/go/vendor/lib/package.json",
        "code/go/vendor/lib/dist/x",
        // Not made by Python.
        "code/py/pyproject.toml",
        "code/py/venv/notes.txt",
        "code/py/.venv/package.json",
        "code/py/.venv/dist/x",
        // A hidden folder stays one.
        "code/plain/.output/package.json",
        "code/plain/.output/dist/x",
        // Scripts, not .NET.
        "code/tool/package.json",
        "code/tool/bin/tool.js",
        "code/dotnet/A.csproj",
        "code/dotnet/bin/deploy.sh",
        // The marker has to be right next to it, and a file.
        "code/deep/package.json",
        "code/deep/src/build/x",
        "code/folder/package.json/x",
        "code/folder/build/x",
        "code/case/package.json",
        "code/case/Build/x",
    ]);
    symlink(home.path("code/deep/package.json"), home.path("code/folder/deno.json")).unwrap();
    assert_eq!(home.list(&home.find()), []);
}

#[test]
fn a_build_folder_without_a_project_is_never_touched() {
    let home = Home::new(&["code/photos/build/house.jpg", "code/build/x", "code/notes/dist/x"]);
    let report = home.find();
    assert_eq!(home.list(&report), []);
    for path in ["code/photos/build", "code/build", "code", ""] {
        let refused = home.run(&report, &[path]);
        assert!(matches!(refused, Err(PurgeError::NotListed(_))), "{path}");
    }
    assert!(matches!(home.run(&report, &[]), Err(PurgeError::NothingSelected)));
}

#[test]
fn artifacts_go_to_the_trash_and_come_back() {
    let home = Home::new(&[
        "code/app/package.json",
        "code/app/node_modules/a/build/x",
        "code/app/node_modules/a/package.json",
        "code/app/dist/x",
        "code/app/src/main.js",
    ]);
    let report = home.find();
    assert_eq!(home.ready(), ["code/app/dist", "code/app/node_modules"], "nothing inside");
    let project = &report.projects[0];
    assert_eq!(home.relative(&project.path), "code/app");
    let sum: u64 = report.artifacts().map(|artifact| artifact.reclaimable_bytes).sum();
    assert!(sum >= 15_000 && project.reclaimable_bytes == sum);

    // One wrong one refuses all of them.
    let wrong = home.run(&report, &["code/app/dist", "code/app/src"]);
    assert!(matches!(wrong, Err(PurgeError::NotListed(path)) if path.ends_with("src")));
    assert!(home.path("code/app/dist").exists());

    let result = home.run(&report, &["code/app/dist", "code/app/node_modules"]).unwrap();
    assert!(result.is_ok() && result.stayed.is_empty());
    assert_eq!((result.moved.len(), result.moved_bytes), (2, sum));
    assert!(!home.path("code/app/dist").exists() && !home.path("code/app/node_modules").exists());
    assert!(home.path("code/app/src/main.js").exists());

    let mut journal = Journal::open(home.guard.home()).unwrap();
    let rules: Vec<_> = journal.undoable().iter().map(|e| (e.rule_id.clone(), e.tier)).collect();
    let tier = Tier::CheckFirst;
    assert_eq!(rules, [("purge:dist".into(), tier), ("purge:node_modules".into(), tier)]);
    let undone = undo(&home.guard, &home.trash, &mut journal, &UndoTarget::Last).unwrap();
    assert!(undone.iter().all(|item| item.outcome == UndoOutcome::Restored));
    assert!(home.path("code/app/node_modules/a/build/x").exists());
    assert!(home.path("code/app/dist/x").exists());
}

#[test]
fn what_git_tracks_or_does_not_know_stays() {
    let home = Home::new(&[
        "code/app/package.json",
        "code/app/dist/published.js",
        "code/app/build/webpack.config.js",
        "code/app/coverage/x",
        "code/app/node_modules/x",
        "code/app/[id] é/package.json",
        "code/app/[id] é/dist/x",
        "code/app/[id] é/out/x",
    ]);
    fs::write(home.path("code/app/.gitignore"), "coverage\nout\n").unwrap();
    home.git("code/app", &["init", "-q"]);
    home.git("code/app", &["add", "dist", "package.json", ":(literal)[id] é/dist"]);
    assert_eq!(home.why("code/app/dist"), Some(Stays::GitTracks));
    assert_eq!(home.why("code/app/[id] é/dist"), Some(Stays::GitTracks));
    // This may be new work. `node_modules` is not, whatever git says.
    assert_eq!(home.why("code/app/build"), Some(Stays::GitDoesNotIgnore));
    // Nothing else goes while the project has work that is only on this Mac.
    assert!(matches!(home.why("code/app/coverage"), Some(Stays::NotSaved(_))));
    assert!(matches!(home.why("code/app/node_modules"), Some(Stays::NotSaved(_))));
    assert!(home.ready().is_empty());

    fs::write(home.path("code/app/.gitignore"), "coverage\nout\nbuild\nnode_modules\n").unwrap();
    home.save("code/app");
    assert_eq!(
        home.ready(),
        ["code/app/[id] é/out", "code/app/build", "code/app/coverage", "code/app/node_modules"]
    );

    // It is asked again right before the move.
    let report = home.find();
    home.git("code/app", &["add", "-f", "coverage"]);
    assert_eq!(home.run_after(&report, "code/app/coverage"), Some(Stays::GitTracks));
}

/// The settings of a repository can start programs.
#[test]
fn asking_git_starts_nothing_and_writes_nothing() {
    let home = Home::new(&["code/app/package.json", "code/app/dist/x"]);
    home.git("code/app", &["init", "-q"]);
    home.git("code/app", &["add", "package.json"]);
    fs::write(home.path("code/app/.git/info/exclude"), "dist\n").unwrap();
    home.save("code/app");
    let ran = home.path("ran");
    let hook = home.path("hook");
    fs::write(&hook, format!("#!/bin/sh\necho x >> '{}'\n", ran.display())).unwrap();
    let script = hook.to_str().unwrap();
    assert!(Command::new("chmod").args(["755", script]).status().unwrap().success());
    home.git("code/app", &["config", "core.fsmonitor", script]);
    let index = home.path("code/app/.git/index");
    let before = (fs::read(&index).unwrap(), fs::metadata(&index).unwrap().modified().unwrap());
    let _ = fs::remove_file(&ran);

    assert_eq!(home.ready(), ["code/app/dist"]);
    assert!(!ran.exists());
    let after = (fs::read(&index).unwrap(), fs::metadata(&index).unwrap().modified().unwrap());
    assert_eq!(before, after);
}

#[test]
fn without_an_answer_from_git_everything_in_a_repository_stays() {
    let mut home = Home::new(&[
        "code/broken/package.json",
        "code/broken/node_modules/x",
        "code/broken/.git/nonsense",
        "code/plain/package.json",
        "code/plain/node_modules/x",
    ]);
    let is_unknown = |why| matches!(why, Some(Stays::GitUnknown(_)));
    assert!(is_unknown(home.why("code/broken/node_modules")));
    assert_eq!(home.why("code/plain/node_modules"), None);

    fs::remove_dir_all(home.path("code/broken/.git")).unwrap();
    home.git("code/broken", &["init", "-q"]);
    assert!(matches!(home.why("code/broken/node_modules"), Some(Stays::NotSaved(_))));
    fs::write(home.path("code/broken/.gitignore"), "node_modules\n").unwrap();
    home.save("code/broken");
    assert_eq!(home.why("code/broken/node_modules"), None);
    home.tools = Tools::in_dirs(home.guard.home(), []);
    assert!(is_unknown(home.why("code/broken/node_modules")));
}

#[test]
fn a_repository_inside_of_an_artifact_stays() {
    let home = Home::new(&[
        "code/app/package.json",
        "code/app/node_modules/mine/.git/HEAD",
        "code/swift/Package.swift",
        "code/swift/.build/checkouts/dependency/.git/HEAD",
    ]);
    assert!(matches!(home.why("code/app/node_modules"), Some(Stays::HasRepository(_))));
    // Swift's package manager clones what a project depends on.
    assert_eq!(home.why("code/swift/.build"), None);
}

#[test]
fn links_are_not_followed_and_do_not_go() {
    let home = Home::new(&[
        "code/app/package.json",
        "elsewhere/project/package.json",
        "elsewhere/project/node_modules/x",
    ]);
    symlink(home.path("elsewhere/project"), home.path("code/link")).unwrap();
    symlink(home.path("elsewhere/project/node_modules"), home.path("code/app/node_modules"))
        .unwrap();
    symlink(home.path("elsewhere"), home.path("work")).unwrap();
    assert_eq!(home.list(&home.find()), []);
    let resolved = Roots::new(&home.guard).resolve().unwrap();
    assert_eq!(resolved.unused[0].why, RootProblem::SymbolicLink);

    // A link inside goes as a link.
    home.add(&["code/b/package.json", "code/b/dist/x"]);
    symlink(home.path("elsewhere"), home.path("code/b/dist/out")).unwrap();
    assert_eq!(home.run_after(&home.find(), "code/b/dist"), None);
    assert!(home.path("elsewhere/project/node_modules/x").exists());

    // Swapped after the list was made: the folder itself, and one above it.
    home.add(&["code/c/package.json", "code/c/dist/x"]);
    let report = home.find();
    fs::rename(home.path("code/c/dist"), home.path("code/c/old")).unwrap();
    symlink(home.path("elsewhere/project"), home.path("code/c/dist")).unwrap();
    assert_eq!(home.run_after(&report, "code/c/dist"), Some(Stays::Changed));

    home.add(&["code/d/package.json", "code/d/dist/x"]);
    let report = home.find();
    fs::rename(home.path("code/d"), home.path("moved")).unwrap();
    symlink(home.path("moved"), home.path("code/d")).unwrap();
    assert_eq!(home.run_after(&report, "code/d/dist"), Some(Stays::Changed));
    assert!(home.path("moved/dist/x").exists());
}

#[test]
fn a_project_that_was_used_lately_stays() {
    let mut home = Home::new(&["code/app/package.json", "code/app/dist/x"]);
    home.add(&["code/new/package.json", "code/new/node_modules/x"]);
    let set = |file: &str, days_ago: u32| {
        let file = fs::File::options().write(true).open(home.path(file)).unwrap();
        file.set_modified(SystemTime::now() - DAY * days_ago).unwrap();
    };
    set("code/app/package.json", 0);
    // Old files in a folder that was made just now are not old.
    set("code/new/package.json", 400);
    set("code/new/node_modules/x", 9000);

    home.days_later = 6;
    let late = Some(Stays::UsedLately(7));
    assert_eq!(
        (home.why("code/app/dist"), home.why("code/new/node_modules")),
        (late.clone(), late)
    );
    let all = home.find_older_than(Duration::ZERO);
    assert_eq!(all.ready().count(), 2);
    home.days_later = 8;
    assert_eq!(home.ready().len(), 2);
    assert_eq!(home.find_older_than(DAY * 9).ready().count(), 0);

    // The project is what counts: its code is newer than what was built from it.
    home.days_later = 100;
    home.add(&["code/app/src/deep/new.js"]);
    let file = fs::File::options().write(true).open(home.path("code/app/src/deep/new.js"));
    file.unwrap().set_modified(SystemTime::now() + DAY * 98).unwrap();
    assert_eq!(home.ready(), ["code/new/node_modules"]);
    let report = home.find();
    let order: Vec<_> = report.projects.iter().map(|p| home.relative(&p.path)).collect();
    assert_eq!(order, ["code/new", "code/app"], "the one that was used last comes last");

    // A time in the future says nothing.
    let file = fs::File::options().write(true).open(home.path("code/new/package.json"));
    file.unwrap().set_modified(SystemTime::now() + DAY * 9000).unwrap();
    assert_eq!(home.ready(), Vec::<String>::new());
}

/// What cannot be read may be newer than everything else.
#[test]
fn a_project_with_an_unreadable_folder_stays() {
    let home = Home::new(&["code/app/package.json", "code/app/dist/x", "code/app/src/x"]);
    assert_eq!(home.ready(), ["code/app/dist"]);
    let set_mode = |mode| {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(home.path("code/app/src"), fs::Permissions::from_mode(mode)).unwrap();
    };
    set_mode(0o000);
    let is_root = fs::read_dir(home.path("code/app/src")).is_ok();
    let (why, gaps) = (home.why("code/app/dist"), home.find().unmeasured.len());
    set_mode(0o755);
    if !is_root {
        assert_eq!((why, gaps), (Some(Stays::AgeUnknown), 1));
    }
}

#[test]
fn a_project_in_which_a_program_works_stays() {
    let mut home = Home::new(&[
        "code/shop/pnpm-workspace.yaml",
        "code/shop/packages/web/package.json",
        "code/shop/packages/web/node_modules/x",
        "code/shop/src/x",
        "code/shopping/package.json",
        "code/shopping/node_modules/x",
    ]);
    let report = home.find();
    let web = "code/shop/packages/web/node_modules";
    assert_eq!(home.ready(), [web, "code/shopping/node_modules"]);
    // At the top of the monorepo, elsewhere in it, and right in the artifact.
    for folder in ["code/shop", "code/shop/src", web] {
        home.machine.used = vec![home.path(folder)];
        assert!(matches!(home.why(web), Some(Stays::InUse(_))), "{folder}");
        assert!(matches!(home.run_after(&report, web), Some(Stays::InUse(_))), "{folder}");
        assert_eq!(home.ready(), ["code/shopping/node_modules"]);
    }
    // A terminal in the folder of all projects uses none of them.
    home.machine.used = vec![home.path("code")];
    assert_eq!(home.ready().len(), 2);

    home.machine.blind = true;
    assert!(matches!(home.why(web), Some(Stays::InUseUnknown(_))));
    assert!(matches!(home.run_after(&report, web), Some(Stays::InUseUnknown(_))));
}

#[test]
fn what_changed_since_the_list_stays() {
    let home = Home::new(&["code/app/package.json", "code/app/dist/x"]);
    let report = home.find();
    home.add(&["code/app/dist/new"]);
    assert_eq!(home.run_after(&report, "code/app/dist"), Some(Stays::Changed));

    let report = home.find();
    fs::remove_file(home.path("code/app/package.json")).unwrap();
    assert_eq!(home.run_after(&report, "code/app/dist"), Some(Stays::Changed));
}

#[test]
fn installed_programs_are_not_projects() {
    let home = Home::new(&[
        "code/Editor.app/Contents/Resources/app/package.json",
        "code/Editor.app/Contents/Resources/app/node_modules/x",
        "code/runtime/Contents/Info.plist",
        "code/runtime/Contents/lib/package.json",
        "code/runtime/Contents/lib/node_modules/x",
        "code/app/env/pyvenv.cfg",
        "code/app/env/share/lab/package.json",
        "code/app/env/share/lab/build/x",
        "code/app/lib/site-packages/lab/package.json",
        "code/app/lib/site-packages/lab/build/x",
        "code/app/.tool/package.json",
        "code/app/.tool/node_modules/x",
        "code/game/Library/PackageCache/a/package.json",
        "code/game/Library/PackageCache/a/dist/x",
        // Work trees are hidden, but they are projects.
        "code/app/.claude/worktrees/fix/package.json",
        "code/app/.claude/worktrees/fix/node_modules/x",
    ]);
    assert_eq!(home.ready(), ["code/app/.claude/worktrees/fix/node_modules"]);
}

#[test]
fn a_folder_that_only_says_that_it_is_a_cache_is_for_review() {
    let home = Home::new(&["code/app/package.json", "code/app/data/x", "code/app/fake/x"]);
    let tag = "Signature: 8a477f597d28d172789f06886806bc55\n# made by a test\n";
    fs::write(home.path("code/app/data/CACHEDIR.TAG"), tag).unwrap();
    fs::write(home.path("code/app/fake/CACHEDIR.TAG"), "something else").unwrap();
    let report = home.find();
    let data: Vec<&Artifact> = report.artifacts().collect();
    assert_eq!(home.list(&report), [("code/app/data".into(), Some(Stays::ReviewOnly))]);
    assert_eq!(data[0].tier(), Tier::Personal);
    assert!(data[0].reclaimable_bytes >= 5000);
    assert!(matches!(home.run(&report, &["code/app/data"]), Err(PurgeError::NotListed(_))));
}

/// Tier 3 and 4 rules win, wherever the user keeps projects.
#[test]
fn what_other_rules_protect_stays() {
    let mut home = Home::new(&[
        "code/a/package.json",
        "code/a/dist/x",
        "code/b/package.json",
        "code/b/dist/keep/x",
        "code/c/package.json",
        "code/c/dist/x",
    ]);
    assert_eq!(home.ready().len(), 3);
    let rules = tempfile::tempdir().unwrap();
    let catalog = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules/catalog");
    for (id, target) in [("ollama.models", "~/code/a"), ("docker.vm_disk", "~/code/b/dist/keep")] {
        let rule = fs::read_to_string(catalog.join(format!("{id}.yaml"))).unwrap();
        let (start, rest) = rule.split_once("targets:\n").unwrap();
        let end = rest.lines().skip_while(|line| line.starts_with([' ', '#']));
        let end: String = end.map(|line| format!("{line}\n")).collect();
        let target = format!("targets:\n  - {{path: \"{target}\", search: file}}\n");
        fs::write(rules.path().join(format!("{id}.yaml")), format!("{start}{target}{end}"))
            .unwrap();
    }
    home.catalog = Catalog::from_dir(rules.path()).unwrap();
    let tiers: Vec<_> = home.catalog.rules().iter().map(|r| r.effective_tier()).collect();
    assert!(tiers.iter().all(|tier| !tier.is_actionable()), "{tiers:?}");
    for artifact in ["code/a/dist", "code/b/dist"] {
        assert!(matches!(home.why(artifact), Some(Stays::Protected(_))), "{artifact}");
    }
    assert_eq!(home.ready(), ["code/c/dist"]);
}

#[test]
fn only_folders_for_projects_can_be_added() {
    let home = Home::new(&[
        "Documents/app/package.json",
        "Library/app/package.json",
        ".vscode/extensions/a/package.json",
        "Dropbox/app/package.json",
        "stuff/app/package.json",
        "stuff/app/node_modules/x",
        "code/x",
        "file",
    ]);
    let roots = Roots::new(&home.guard);
    for refused in [
        "",
        "..",
        "Documents",
        "Documents/app",
        "Library",
        "Library/app",
        ".vscode/extensions",
        "Dropbox/app",
        "missing",
        "file",
    ] {
        let error = roots.add(&[home.path("stuff"), home.path(refused)]);
        assert!(matches!(error, Err(RootsError::Unusable { .. })), "{refused}");
    }
    for refused in ["/", "/usr", "/usr/local/lib", "/tmp", "/opt"] {
        assert!(roots.add(&[refused.into()]).is_err(), "{refused}");
    }
    assert_eq!(roots.added().unwrap(), Vec::<PathBuf>::new(), "all or nothing");
    assert!(!home.path("Library/Application Support/Undust").exists());
    let used = |roots: &Roots| -> Vec<String> {
        roots.resolve().unwrap().used.iter().map(|root| home.relative(&root.path)).collect()
    };
    assert_eq!(used(&roots), ["code"]);
    assert_eq!(roots.suggest(&roots.resolve().unwrap().used), [home.path("stuff")]);
    assert_eq!(home.ready(), Vec::<String>::new());

    // A link leads to the folder. One inside of another is not looked through twice.
    symlink(home.path("stuff"), home.path("link")).unwrap();
    roots.add(&[home.path("link"), home.path("stuff"), home.path("stuff/app")]).unwrap();
    assert_eq!(roots.added().unwrap(), [home.path("stuff"), home.path("stuff/app")]);
    assert_eq!(used(&roots), ["code", "stuff"]);
    assert_eq!(home.ready(), ["stuff/app/node_modules"]);
    assert_eq!(roots.suggest(&roots.resolve().unwrap().used), Vec::<PathBuf>::new());

    // The file is only a file: whatever it says is checked again.
    let file = home.path("Library/Application Support/Undust/purge.json");
    let text = format!(r#"{{"format": 1, "roots": ["{}"]}}"#, home.path("Documents").display());
    fs::write(&file, text).unwrap();
    assert_eq!(used(&roots), ["code"]);
    let refused = &roots.resolve().unwrap().unused[0];
    assert!(matches!(refused.why, RootProblem::Refused(_)));
    roots.forget(&home.path("Documents")).unwrap();
    assert!(matches!(roots.forget(&home.path("stuff")), Err(RootsError::NotAdded(_))));
    fs::write(&file, r#"{"format": 2, "roots": []}"#).unwrap();
    assert!(matches!(roots.resolve(), Err(RootsError::NewerVersion(2))));
    fs::write(&file, "{").unwrap();
    assert!(matches!(roots.add(&[home.path("stuff")]), Err(RootsError::Damaged { .. })));
}

/// One stray file must not turn all projects into one.
#[test]
fn projects_are_told_apart() {
    let home = Home::new(&[
        "code/package.json",
        "code/node_modules/x",
        "code/a/package.json",
        "code/a/packages/b/package.json",
        "code/a/packages/b/node_modules/x",
        "code/clients/c/Cargo.toml",
        "code/clients/c/target/x",
        "code/scripts/lib/__pycache__/x",
    ]);
    let projects: Vec<_> =
        home.find().projects.iter().map(|p| (home.relative(&p.path), p.artifacts.len())).collect();
    let mut projects = projects;
    projects.sort();
    let expected = [("code", 1), ("code/a", 1), ("code/clients/c", 1), ("code/scripts", 1)];
    assert_eq!(projects, expected.map(|(path, n)| (path.to_string(), n)));
}

#[test]
fn builds_stay_while_a_commit_is_only_on_this_mac() {
    let home = Home::new(&["code/app/package.json", "code/app/node_modules/x"]);
    fs::write(home.path("code/app/.gitignore"), "node_modules\n").unwrap();
    home.git("code/app", &["init", "-q"]);
    home.save("code/app");
    assert_eq!(home.ready(), ["code/app/node_modules"]);

    home.add(&["code/app/src/new.js"]);
    home.git("code/app", &["add", "src"]);
    home.git("code/app", &["commit", "-q", "-m", "not pushed"]);
    let why = home.why("code/app/node_modules");
    assert!(
        matches!(&why, Some(Stays::NotSaved(s)) if s.contains("no branch of another repository")),
        "{why:?}"
    );
    home.git("code/app", &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    assert_eq!(home.ready(), ["code/app/node_modules"]);
}
