//! Owner commands, tried with fake tools: shell scripts that write down how they
//! were called. The rules are the ones Undust ships.
#![allow(clippy::disallowed_methods)]

use std::{
    cell::RefCell,
    fs, io,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use undust_core::{
    Catalog, CleanReport, Cleaner, Commands, FolderTrash, InUseProbe, Journal, OpenPath, PathGuard,
    Plan, PlannedCommand, ScanOptions, Selection, SkipReason, Tier, Tools, UndoError, UndoTarget,
    journal::Event, scan, undo::past_commands,
};

/// Programs that run at the moment.
#[derive(Default)]
struct Machine {
    running: RefCell<Vec<String>>,
    blind: bool,
}

impl InUseProbe for Machine {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(self.running.borrow().clone())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        if self.blind { Err(io::ErrorKind::Unsupported.into()) } else { Ok(Vec::new()) }
    }
}

struct Home {
    tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    tools: Tools,
    machine: Machine,
}

const GO: &str = "go.build_cache";
const CACHED: &str = "Library/Caches/go-build/00/a";

/// Every answer of a healthy `go`. Earlier lines win, so tests can put their own
/// in front.
const GO_ANSWERS: &str = r#"
  "version") echo "go version go1.27.5 darwin/arm64" ;;
  "env GOCACHE") echo "$HOME/Library/Caches/go-build" ;;
  "clean -n -cache") echo "rm -r 00"; echo "rm -r 01" ;;
  "clean -cache") rm -r "$HOME/Library/Caches/go-build/00" ;;
"#;

impl Home {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        for dir in ["home", "bin", "bin2"] {
            fs::create_dir(tmp.path().join(dir)).unwrap();
        }
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let bins = ["bin", "bin2"].map(|dir| tmp.path().canonicalize().unwrap().join(dir));
        Self {
            trash: FolderTrash::new(guard.home()),
            tools: Tools::in_dirs(guard.home(), bins),
            machine: Machine::default(),
            guard,
            tmp,
        }
    }

    /// A home with a Go cache and a `go` that gives these answers first.
    fn with_go(answers: &str) -> Self {
        let home = Self::new();
        home.write(CACHED);
        home.tool("bin/go", &format!("{answers}{GO_ANSWERS}"));
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }

    fn write(&self, file: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1; 50_000]).unwrap();
    }

    /// Installs a script with these `case` branches. It logs each call.
    fn tool(&self, path: &str, branches: &str) {
        let log = self.tmp.path().join("calls");
        let script = format!(
            "#!/bin/sh\necho \"$(basename \"$0\") $*\" >> '{}'\ncase \"$*\" in\n{branches}\n\
             *) echo \"unknown: $*\" >&2; exit 64 ;;\nesac\n",
            log.display()
        );
        // Written by another program: a file this one had open for writing could
        // not be started while another test starts something.
        let written = Command::new("sh")
            .args(["-c", r#"printf %s "$1" > "$2" && chmod 755 "$2""#, "sh", &script])
            .arg(self.tmp.path().join(path))
            .status();
        assert!(written.unwrap().success());
    }

    fn calls(&self) -> Vec<String> {
        let log = fs::read_to_string(self.tmp.path().join("calls")).unwrap_or_default();
        log.lines().map(String::from).collect()
    }

    fn did_clean(&self) -> bool {
        self.calls().iter().any(|call| {
            [
                "go clean -cache",
                "go clean -modcache",
                "uv cache prune",
                "brew cleanup --prune=all",
                "docker builder prune --force",
            ]
            .contains(&call.as_str())
        })
    }

    fn with_cleaner<T>(&self, then: impl FnOnce(&Cleaner) -> T) -> T {
        then(&Cleaner {
            catalog: &Catalog::embedded().unwrap(),
            guard: &self.guard,
            probe: &self.machine,
            trash: &self.trash,
            tools: &self.tools,
        })
    }

    fn plan(&self, rule: &str) -> Plan {
        let mut options = ScanOptions::new(self.guard.home());
        options.tools = self.tools.clone();
        let rules = Some(vec![rule.to_string()]);
        let selection = Selection { tiers: Tier::ALL.to_vec(), rules };
        self.with_cleaner(|cleaner| {
            cleaner.plan(&scan(cleaner.catalog, &options, &self.machine).unwrap(), &selection)
        })
    }

    #[track_caller]
    fn planned(&self, rule: &str) -> PlannedCommand {
        let plan = self.plan(rule);
        assert_eq!(plan.commands().len(), 1, "{:?}", plan.skipped);
        plan.commands()[0].clone()
    }

    /// Why the rule's command is not planned.
    #[track_caller]
    fn refusal(&self, rule: &str) -> SkipReason {
        let plan = self.plan(rule);
        assert!(plan.commands().is_empty(), "{:?}", plan.commands());
        assert!(!self.did_clean());
        plan.skipped.iter().find(|s| s.rule_id == rule).unwrap().reason.clone()
    }

    fn run(&self, plan: &Plan, commands: Commands) -> CleanReport {
        self.with_cleaner(|cleaner| cleaner.run(plan, &mut self.journal(), commands).unwrap())
    }

    /// Plans, then changes something, then runs. Returns why nothing happened.
    #[track_caller]
    fn refusal_after(&self, rule: &str, change: impl FnOnce()) -> SkipReason {
        let plan = self.plan(rule);
        assert_eq!(plan.commands().len(), 1, "{:?}", plan.skipped);
        change();
        let report = self.run(&plan, Commands::Allowed);
        assert!(report.ran.is_empty() && !self.did_clean());
        assert!(self.journal().entries().is_empty(), "nothing happened, so nothing is recorded");
        report.skipped.iter().find(|s| s.rule_id == rule).unwrap().reason.clone()
    }

    fn journal(&self) -> Journal {
        Journal::open(self.guard.home()).unwrap()
    }
}

#[test]
fn the_preview_only_asks_and_the_command_is_recorded_as_not_undoable() {
    let home = Home::with_go("");
    let planned = home.planned(GO);
    assert_eq!(planned.command, ["go", "clean", "-cache"]);
    assert_eq!(planned.version, "1.27.5");
    assert_eq!(planned.program, home.tmp.path().canonicalize().unwrap().join("bin/go"));
    assert_eq!(planned.paths[0].as_path(), home.path("Library/Caches/go-build"));
    assert!(planned.reclaimable_bytes.unwrap() >= 50_000);
    assert_eq!(planned.dry_run.as_ref().unwrap().lines, ["rm -r 00", "rm -r 01"]);
    let json = serde_json::to_value(&planned).unwrap();
    assert_eq!((&json["undoable"], &json["space_returns"]), (&false.into(), &"immediately".into()));
    let questions = ["go version", "go env GOCACHE", "go clean -n -cache"];
    assert_eq!(home.calls(), questions);

    let report = home.run(&home.plan(GO), Commands::Allowed);
    assert!(report.is_ok(), "{report:?}");
    let ran = &report.ran[0];
    assert_eq!((ran.exit_code, &ran.error), (Some(0), &None));
    assert!(ran.freed_bytes.unwrap() >= 50_000);
    assert!(!home.path(CACHED).exists());
    assert_eq!(home.calls().iter().filter(|call| *call == "go clean -cache").count(), 1);

    let mut journal = home.journal();
    let [intent, result] = journal.entries() else { panic!("{:?}", journal.entries()) };
    assert!(matches!(&intent.event, Event::CommandIntent { version, .. } if version == "1.27.5"));
    let Event::CommandRan { intent_id, command, freed_bytes, .. } = &result.event else {
        panic!("{result:?}")
    };
    assert_eq!((intent_id, command, freed_bytes), (&intent.id, &ran.command, &ran.freed_bytes));
    assert!(!intent.event.undoable() && !result.event.undoable());
    assert_eq!((&result.id, &result.run_id), (&ran.id, &report.run_id));

    for (target, nothing) in [(UndoTarget::Last, true), (UndoTarget::Id(ran.id.clone()), false)] {
        let error = undust_core::undo(&home.guard, &home.trash, &mut journal, &target).unwrap_err();
        assert_eq!(matches!(error, UndoError::NothingToUndo), nothing, "{error}");
        assert_eq!(matches!(error, UndoError::NotUndoable(_)), !nothing, "{error}");
    }
}

#[test]
fn a_cleanup_without_permission_for_commands_runs_none() {
    let home = Home::with_go("");
    let report = home.run(&home.plan(GO), Commands::Forbidden);
    assert!(report.ran.is_empty());
    let skipped = report.skipped.iter().find(|skipped| skipped.rule_id == GO).unwrap();
    assert_eq!(skipped.reason, SkipReason::CommandNotAllowed("go clean -cache".into()));
    assert!(!home.did_clean() && home.path(CACHED).exists());
    assert!(home.journal().entries().is_empty());
}

#[test]
fn a_missing_or_unsafe_tool_does_not_count_as_installed() {
    let home = Home::new();
    home.write(CACHED);
    let missing = SkipReason::ToolNotFound("go".into());
    assert_eq!(home.refusal(GO), missing);

    home.tool("bin/go", GO_ANSWERS);
    let program = home.tmp.path().join("bin/go");
    // Not a program, or one that anybody could have changed.
    for mode in [0o644, 0o757] {
        fs::set_permissions(&program, fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(home.refusal(GO), missing, "{mode:o}");
    }
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    home.planned(GO);

    let bin = home.tmp.path().join("bin");
    let found = |dir: &Path| Tools::in_dirs(home.guard.home(), [dir.into()]).find("go").len();
    assert_eq!(found(&bin), 1);
    assert_eq!(found(Path::new("bin")), 0, "a relative folder");
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o777)).unwrap();
    assert_eq!(found(&bin), 0, "a folder anybody can write to");
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn only_versions_the_rule_knows_are_used() {
    for (output, found) in [("go version go1.4", "1.4"), ("go version go2.0.1", "2.0.1")] {
        let home = Home::with_go(&format!("version) echo {output} ;;"));
        let wanted = ">=1.11, <2".into();
        assert_eq!(home.refusal(GO), SkipReason::ToolVersion { found: found.into(), wanted });
        assert_eq!(home.calls(), ["go version"], "nothing else is asked");
    }
    let home = Home::with_go("version) echo devel ;;");
    assert!(home.refusal(GO).to_string().contains("does not say its version"));
}

#[test]
fn a_copy_that_does_not_work_is_passed_over() {
    let home = Home::with_go("version) echo 'error: no version set' >&2; exit 126 ;;");
    let refusal = home.refusal(GO).to_string();
    assert!(refusal.contains("exit code 126: error: no version set"), "{refusal}");
    home.tool("bin2/go", GO_ANSWERS);
    assert!(home.planned(GO).program.ends_with("bin2/go"));
}

#[test]
fn a_question_that_takes_too_long_is_a_no() {
    let mut home = Home::with_go("version) sleep 30 & sleep 30 ;;");
    home.tools.question_timeout = Duration::from_millis(200);
    let started = Instant::now();
    assert!(home.refusal(GO).to_string().contains("was stopped after 0.2 seconds"));
    // Less than the tool would have slept. Most of it is loading and running all rules.
    assert!(started.elapsed() < Duration::from_secs(25));
}

#[test]
fn a_command_that_fails_or_hangs_is_reported_and_recorded() {
    let half = r#"rm "$HOME/Library/Caches/go-build/00/a""#;
    for (rest, exit_code, message) in [
        ("echo 'error: disk on fire' >&2; exit 3", Some(3), "exit code 3: error: disk on fire"),
        ("kill -9 $$", None, "by signal 9"),
        ("exec sleep 30", None, "was stopped after 0.5 seconds"),
    ] {
        let mut home = Home::with_go(&format!("\"clean -cache\") {half}; {rest} ;;"));
        home.tools.cleanup_timeout = Duration::from_millis(500);
        let report = home.run(&home.plan(GO), Commands::Allowed);
        assert!(!report.is_ok());
        let ran = &report.ran[0];
        assert_eq!(ran.exit_code, exit_code, "{rest}");
        assert!(ran.error.as_ref().unwrap().contains(message), "{:?}", ran.error);
        assert!(ran.freed_bytes.unwrap() >= 50_000, "what it did still counts");
        let past = past_commands(&home.journal());
        assert_eq!((past.len(), &past[0].error), (1, &ran.error));
    }
}

#[test]
fn a_tool_that_works_somewhere_else_is_refused() {
    let set_to = |folder: &str| Home::with_go(&format!("\"env GOCACHE\") echo \"{folder}\" ;;"));
    for (folder, message) in [
        ("$HOME/Documents/cache", "path guard"),
        ("$HOME", "path guard"),
        ("/", "path guard"),
        ("/System/Library/Caches", "path guard"),
        ("Library/Caches/go-build", "not absolute"),
        ("$HOME/Library/Caches/go-build/../../..", "'..'"),
        ("$HOME/elsewhere", "does not cover"),
        ("$HOME/Library/Caches/go-build/link", "does not cover"),
        ("$HOME/Library/Caches/go-build/missing", "nothing to clean"),
        ("$HOME/Library/Caches/go-build\n$HOME", "did not name one folder"),
        ("", "did not name one folder"),
    ] {
        let home = set_to(folder);
        home.write("elsewhere/x");
        symlink(home.path("elsewhere"), home.path("Library/Caches/go-build/link")).unwrap();
        let refusal = home.refusal(GO).to_string();
        assert!(refusal.contains(message), "{folder}: {refusal}");
    }
    set_to("$HOME/Library/Caches/go-build/00").planned(GO);
}

#[test]
fn a_linked_cache_is_left_alone() {
    let home = Home::new();
    home.write("Documents/x");
    fs::create_dir_all(home.path("Library/Caches")).unwrap();
    symlink(home.path("Documents"), home.path("Library/Caches/go-build")).unwrap();
    home.tool("bin/go", GO_ANSWERS);
    let plan = home.plan(GO);
    assert!(plan.commands().is_empty() && home.calls().is_empty());
}

#[test]
fn everything_is_checked_again_before_the_command() {
    let home = Home::with_go("");
    let refusal = home.refusal_after(GO, || {
        home.tool("bin/go", &format!("version) echo go1.28 ;;\n{GO_ANSWERS}"));
    });
    assert!(refusal.to_string().contains("another version"), "{refusal}");

    let home = Home::with_go("");
    let refusal = home.refusal_after(GO, || {
        let moved = format!("\"env GOCACHE\") echo \"$HOME/Documents\" ;;\n{GO_ANSWERS}");
        home.tool("bin/go", &moved);
    });
    assert!(matches!(refusal, SkipReason::Guard(_)), "{refusal}");

    let home = Home::with_go("");
    let refusal = home.refusal_after(GO, || {
        fs::rename(home.path("Library/Caches/go-build"), home.path("old")).unwrap();
        home.write("Documents/x");
        symlink(home.path("Documents"), home.path("Library/Caches/go-build")).unwrap();
    });
    assert!(refusal.to_string().contains("does not cover"), "{refusal}");

    let home = Home::with_go("");
    let refusal = home.refusal_after(GO, || home.machine.running.borrow_mut().push("go".into()));
    assert_eq!(refusal, SkipReason::InUse("go is running".into()));
}

#[test]
fn a_tool_in_use_or_possibly_in_use_is_not_even_asked() {
    let home = Home::with_go("");
    home.machine.running.borrow_mut().push("gopls".into());
    assert_eq!(home.refusal(GO), SkipReason::InUse("gopls is running".into()));

    let mut home = Home::with_go("");
    home.machine.blind = true;
    assert!(matches!(home.refusal(GO), SkipReason::InUseUnknown(_)));
    home.tool("bin/docker", "*) exit 1 ;;");
    assert!(matches!(home.refusal("docker.build_cache"), SkipReason::InUseUnknown(_)));
    assert!(home.calls().is_empty());
}

/// A tool deletes everything in its folder, whatever other rules say about it.
#[test]
fn a_folder_that_holds_something_protected_is_not_given_to_a_tool() {
    let home = Home::with_go("");
    home.write("second/keep/x");
    let go = include_str!("../../../rules/catalog/go.build_cache.yaml")
        .replace("targets:\n", "targets:\n  - {path: ~/second, search: file}\n");
    let keep = "id: t.keep\napp: {name: Test}\ncategory: system\ntier: 4\ntargets: [{path: ~/second/keep}]\n\
        action: {type: review_only}\nrebuild: {cost: high}\nexplanation: Test\n";
    let never = format!("{go}never_touch: [~/second/keep]\n");
    let selection = Selection { tiers: Tier::ALL.to_vec(), rules: None };
    let plan = |sources: &[(&str, &str)]| {
        let catalog = Catalog::from_sources(sources.iter().copied()).unwrap();
        let mut options = ScanOptions::new(home.guard.home());
        options.tools = home.tools.clone();
        let report = scan(&catalog, &options, &home.machine).unwrap();
        assert!(report.findings.iter().any(|f| f.rule_id == GO), "the other folder is fine");
        home.with_cleaner(|c| Cleaner { catalog: &catalog, ..*c }.plan(&report, &selection))
    };
    let rule = "go.build_cache.yaml";
    assert_eq!(plan(&[(rule, &go)]).commands().len(), 1);
    let calls = home.calls().len();
    for sources in [&[(rule, go.as_str()), ("t.keep.yaml", keep)][..], &[(rule, &never)]] {
        let plan = plan(sources);
        assert!(plan.commands().is_empty());
        let skipped = plan.skipped.iter().find(|s| s.rule_id == GO).unwrap();
        assert!(matches!(&skipped.reason, SkipReason::ToolReach(path) if path.contains("second")));
    }
    assert_eq!(home.calls().len(), calls, "the tool is not even asked");
}

const BREW: &str = "homebrew.cache";

fn with_brew(dry_run: &str) -> Home {
    let home = Home::new();
    home.write("Library/Caches/Homebrew/downloads/a");
    brew(&home, dry_run);
    home
}

fn brew(home: &Home, dry_run: &str) {
    home.tool(
        "bin/brew",
        &format!(
            r#"
  --version) echo "Homebrew 7.0.22" ;;
  --cache) echo "$HOME/Library/Caches/Homebrew" ;;
  "cleanup --prune=all --dry-run") {dry_run} ;;
  "cleanup --prune=all") env > "$HOME/env"; pwd > "$HOME/cwd" ;;
"#
        ),
    );
}

#[test]
fn a_dry_run_that_lists_a_protected_path_is_refused() {
    let fine = r#"
      echo "Would remove: $HOME/Library/Caches/Homebrew/downloads/a (50KB)"
      echo "Would remove: /opt/homebrew/Cellar/wget/1.0 (92 files, 4.5MB)"
      echo "Would remove (broken link): /opt/homebrew/bin/old"
      echo "Would prune 3 files from: $HOME/Library/Caches/Homebrew/api"
      echo "==> This operation would free approximately 4.6MB of disk space.""#;
    let home = with_brew(fine);
    assert_eq!(home.planned(BREW).dry_run.unwrap().lines.len(), 5);

    for path in [
        "$HOME/Documents/a (b) (3 files, 1KB)",
        "/opt/homebrew",
        "/usr/lib/x (1B)",
        "$HOME/Library/Caches/../../.ssh/id (1B)",
        "$HOME/link/a (1B)",
    ] {
        for kind in
            ["Would remove:", "Would remove (empty directory):", "Would prune 2 files from:"]
        {
            let home = with_brew(&format!("{fine}; echo \"{kind} {path}\""));
            home.write("Documents/a");
            symlink(home.path("Documents"), home.path("link")).unwrap();
            assert!(matches!(home.refusal(BREW), SkipReason::ToolReach(_)), "{kind} {path}");
        }
    }

    let home = with_brew("echo Will delete /opt/homebrew/Cellar/x");
    let refusal = home.refusal(BREW).to_string();
    assert!(refusal.contains("cannot tell what this means"), "{refusal}");

    // The list may be different by the time the command would run.
    let home = with_brew(fine);
    let refusal =
        home.refusal_after(BREW, || brew(&home, r#"echo "Would remove: $HOME/Desktop/a (1B)""#));
    assert!(matches!(refusal, SkipReason::ToolReach(_)), "{refusal}");
}

#[test]
fn a_dry_run_that_fails_or_cannot_be_read_completely_is_refused() {
    let refusal = with_brew("echo 'Error: broken' >&2; exit 1").refusal(BREW).to_string();
    assert!(refusal.contains("exit code 1: Error: broken"), "{refusal}");
    let endless = "head -c 9000000 /dev/zero | tr '\\0' 'x'";
    let refusal = with_brew(endless).refusal(BREW).to_string();
    assert!(refusal.contains("too much to check"), "{refusal}");
}

#[test]
fn tools_get_a_clean_environment() {
    let home = with_brew("true");
    let report = home.run(&home.plan(BREW), Commands::Allowed);
    assert!(report.is_ok(), "{report:?}");
    let env = fs::read_to_string(home.path("env")).unwrap();
    let has = |line: &str| env.lines().any(|l| l == line);
    assert!(has(&format!("HOME={}", home.guard.home().display())), "{env}");
    assert!(has("HOMEBREW_NO_AUTOREMOVE=1"), "brew must not uninstall anything: {env}");
    // Cargo sets this for tests.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some() && !env.contains("CARGO"), "{env}");
    let cwd = fs::read_to_string(home.path("cwd")).unwrap();
    assert_eq!(cwd.trim_end(), home.guard.home().to_str().unwrap());
}

const DOCKER: &str = "docker.build_cache";

/// The modules of Go and the cache of uv, with a tool that works in the usual place and one
/// that was told to work somewhere else.
#[test]
fn stores_of_packages_are_only_cleaned_in_their_usual_place() {
    let home = Home::new();
    home.write("go/pkg/mod/cache/download/x");
    home.write("elsewhere/x");
    let go = |folder: &str| {
        let answers = format!(
            r#""version") echo "go version go1.27.5 darwin/arm64" ;;
            "env GOMODCACHE") echo "$HOME/{folder}" ;;
            "clean -n -modcache") echo "rm -rf $HOME/{folder}" ;;"#
        );
        home.tool("bin/go", &answers);
    };
    go("go/pkg/mod");
    let planned = home.planned("go.module_cache");
    assert_eq!(planned.command, ["go", "clean", "-modcache"]);
    assert_eq!(planned.paths[0].as_path(), home.path("go/pkg/mod"));
    go("elsewhere");
    assert!(home.refusal("go.module_cache").to_string().contains("does not cover"));

    home.write(".cache/uv/wheels-v5/x");
    let uv = |folder: &str| {
        let answers = format!(
            r#""--version") echo "uv 0.9.18 (0cee76417 2025-12-16)" ;;
            "cache dir") echo "$HOME/{folder}" ;;"#
        );
        home.tool("bin/uv", &answers);
    };
    uv(".cache/uv");
    let planned = home.planned("uv.cache");
    assert_eq!(planned.command, ["uv", "cache", "prune"]);
    assert!(planned.upper_bound && planned.dry_run.is_none(), "uv decides what goes");
    uv("elsewhere");
    assert!(home.refusal("uv.cache").to_string().contains("does not cover"));
}

fn with_docker(answers: &str) -> Home {
    let home = Home::new();
    let healthy = r#"
  "version --format {{.Server.Version}}") echo 29.1.3 ;;
  "context inspect --format {{.Endpoints.docker.Host}}") echo unix:///var/run/docker.sock ;;
  "system df --format {{json .}}")
    if [ -e "$HOME/pruned" ]; then size=1GB; else size=3.5GB; fi
    echo '{"Reclaimable":"9GB (3%)","Type":"Images"}'
    echo "{\"Reclaimable\":\"$size\",\"Type\":\"Build Cache\"}" ;;
  "builder prune --force") : > "$HOME/pruned" ;;
"#;
    home.tool("bin/docker", &format!("{answers}{healthy}"));
    home
}

#[test]
fn docker_reports_its_own_size() {
    let home = with_docker("");
    let planned = home.planned(DOCKER);
    assert_eq!((planned.reclaimable_bytes, planned.upper_bound), (Some(3_500_000_000), true));
    assert!(planned.dry_run.is_none() && planned.paths.is_empty());
    let report = home.run(&home.plan(DOCKER), Commands::Allowed);
    assert_eq!(report.ran[0].freed_bytes, Some(2_500_000_000));
}

#[test]
fn a_size_docker_does_not_tell_stays_unknown() {
    let home = with_docker("system*) exit 1 ;;");
    assert_eq!(home.planned(DOCKER).reclaimable_bytes, None);
    let report = home.run(&home.plan(DOCKER), Commands::Allowed);
    assert_eq!((report.ran[0].exit_code, report.ran[0].freed_bytes), (Some(0), None));
}

#[test]
fn docker_is_only_cleaned_if_it_runs_here_and_has_a_cache() {
    let refusal = with_docker("context*) echo tcp://build.example.com:2376 ;;").refusal(DOCKER);
    assert!(refusal.to_string().contains("not an engine on this Mac"), "{refusal}");
    let down = "version*) echo 'Cannot connect to the Docker daemon' >&2; exit 1 ;;";
    let refusal = with_docker(down).refusal(DOCKER);
    assert!(refusal.to_string().contains("Cannot connect"), "{refusal}");
    let empty = r#"system*) echo '{"Reclaimable":"0B","Type":"Build Cache"}' ;;"#;
    assert_eq!(with_docker(empty).refusal(DOCKER), SkipReason::NothingToClean);
    assert_eq!(Home::new().refusal(DOCKER), SkipReason::ToolNotFound("docker".into()));
}

#[test]
fn simulators_are_measured_by_undust() {
    const RULE: &str = "xcode.unavailable_simulators";
    let with_devices = |devices: &str| {
        let home = Home::new();
        home.write("Library/Developer/CoreSimulator/Devices/OLD/data/x");
        home.write("Library/Developer/CoreSimulator/Devices/NEW/data/x");
        home.write("Documents/data/x");
        home.tool(
            "bin/xcrun",
            &format!(
                r#"
  --version) echo "xcrun version 72." ;;
  "--find simctl") echo /Applications/Xcode.app/Contents/Developer/usr/bin/simctl ;;
  "simctl list devices unavailable") echo "OLD (unavailable)" ;;
  "simctl list -j devices") cat <<END
{{"devices": {{"r": [{devices}]}}}}
END
  ;;"#
            ),
        );
        home
    };
    let device = |folder: &str, available: bool| {
        format!(r#"{{"dataPath": "$HOME/{folder}/data", "isAvailable": {available}}}"#)
    };
    let all = "Library/Developer/CoreSimulator/Devices";
    let new = device(&format!("{all}/NEW"), true);
    let old = device(&format!("{all}/OLD"), false);

    let size = with_devices(&format!("{new}, {old}")).planned(RULE).reclaimable_bytes.unwrap();
    assert!((50_000..100_000).contains(&size), "only the old one: {size}");
    assert_eq!(with_devices(&new).refusal(RULE), SkipReason::NothingToClean);
    for elsewhere in ["Documents", all, &format!("{all}/OLD/data")] {
        let home = with_devices(&device(elsewhere, false));
        assert!(matches!(home.refusal(RULE), SkipReason::ToolReach(_)), "{elsewhere}");
    }
    let missing = with_devices(&device(&format!("{all}/GONE"), false));
    assert_eq!(missing.planned(RULE).reclaimable_bytes, None);
    assert_eq!(with_devices("{}").planned(RULE).reclaimable_bytes, None);
}

#[test]
fn an_interrupted_command_is_settled_by_the_next_cleanup() {
    let home = Home::with_go("");
    let intent = Event::CommandIntent {
        command: vec!["go".into(), "clean".into(), "-cache".into()],
        program: "/usr/local/go/bin/go".into(),
        version: "1.27.5".into(),
    };
    home.journal().append("r1", GO, Tier::CheckFirst, intent).unwrap();
    assert_eq!(home.journal().open_intents().len(), 1);
    home.run(&home.plan(GO), Commands::Forbidden);
    let journal = home.journal();
    assert!(journal.open_intents().is_empty());
    let past = past_commands(&journal);
    assert_eq!((past.len(), past[0].freed_bytes, past[0].run_id.as_str()), (1, None, "r1"));
    assert!(past[0].error.as_ref().unwrap().contains("interrupted"));
}
