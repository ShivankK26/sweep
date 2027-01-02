//! Repairs that macOS has commands for, such as flushing the DNS cache.
//!
//! None of this is a cleanup: it frees next to nothing, and it helps only if something is
//! wrong. So Undust plans everything and runs nothing by itself. The user starts each task,
//! the journal notes every command before it runs, and none of it can be undone.
//!
//! The list started as that of Mole V1.42.0 (`lib/optimize/tasks.sh`, MIT, see NOTICE).
//! [`LEFT_OUT`] says why most of it is missing here. `docs/OPTIMIZE.md` has both lists.
//!
//! The commands themselves are in `tool.rs`, and only there. A task picks from them.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{
    Tier, Tools,
    audit::plist::{ReadError, read},
    journal::{Event, Journal, JournalError},
    measure::list,
    tool::SystemCommand,
};

/// What the journal says instead of a rule. The id of the task follows.
pub const RULE_PREFIX: &str = "optimize:";

/// Harmless, but the user should have a reason.
const TIER: Tier = Tier::CheckFirst;

/// Something that the user can start.
#[derive(Clone, Copy, Debug)]
pub struct Task {
    pub id: &'static str,
    pub title: &'static str,
    /// When it helps.
    pub helps: &'static str,
    /// What to expect, also what is unpleasant about it.
    pub effect: &'static str,
    /// One after the other. If one fails, the rest does not run.
    pub commands: &'static [SystemCommand],
    /// Runs only if the user names it, never as part of all tasks: it takes hours, or macOS
    /// forgets something that the user chose.
    pub opt_in: bool,
}

pub const TASKS: &[Task] = &[
    Task {
        id: "dns",
        title: "Flush the DNS cache",
        helps: "A website moved, and only this Mac does not find it",
        effect: "Takes a second. The first visit to each website is a little slower",
        commands: &[SystemCommand::FLUSH_DNS, SystemCommand::RELOAD_DNS],
        opt_in: false,
    },
    Task {
        id: "launch-services",
        title: "Rebuild the list of apps (Launch Services)",
        helps: "\"Open With\" shows apps twice or apps that are gone, or files have wrong icons",
        effect: "Takes up to a few minutes. Which app opens which file stays as you set it",
        commands: &[SystemCommand::FORGET_GONE_APPS, SystemCommand::REGISTER_APPS],
        opt_in: false,
    },
    Task {
        id: "quick-look",
        title: "Empty the cache of Quick Look",
        helps: "Previews and thumbnails are wrong, or show files that are gone",
        effect: "Takes a second and frees some space. Finder makes thumbnails again when it \
                 shows a folder",
        commands: &[SystemCommand::RESET_QUICK_LOOK],
        opt_in: false,
    },
    Task {
        id: "fonts",
        title: "Clear your font caches",
        helps: "Text is garbled, or a font that you installed does not show up",
        // Says the manual page of `atsutil`.
        effect: "Log out afterwards. macOS forgets which fonts you turned off, your font \
                 libraries, and fonts outside of the usual folders",
        commands: &[SystemCommand::RESET_FONTS],
        opt_in: true,
    },
    Task {
        id: "periodic",
        title: "Run the maintenance scripts of macOS",
        helps: "The Mac is never on at night, so macOS did not run them",
        effect: "Takes up to a few minutes. Rotates logs of the system and removes its old \
                 temporary files",
        commands: &[SystemCommand::PERIODIC],
        opt_in: false,
    },
    Task {
        id: "spotlight",
        title: "Build the search index again (Spotlight)",
        helps: "Spotlight does not find files that are there",
        effect: "Takes hours in the background. Until then the search is incomplete and the Mac \
                 slower and warmer",
        commands: &[SystemCommand::REINDEX_SPOTLIGHT],
        opt_in: true,
    },
    Task {
        id: "dock",
        title: "Restart the Dock",
        helps: "The Dock or Launchpad shows icons that are wrong, missing or of apps that are gone",
        effect: "The Dock and the desktop disappear for a moment. Windows stay open",
        commands: &[SystemCommand::RESTART_DOCK],
        opt_in: false,
    },
    Task {
        id: "memory",
        title: "Empty the disk cache in memory (purge)",
        helps: "You want to measure how fast something starts without cached files",
        effect: "Takes up to a minute, and the Mac may not react until it is done. macOS fills \
                 the memory again soon, so this frees nothing for long. To end what wastes \
                 memory, use 'undust mem free'",
        commands: &[SystemCommand::PURGE_MEMORY],
        opt_in: true,
    },
];

/// Something that Mole's `optimize` does and Undust does not.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct LeftOut {
    /// As Mole calls it.
    pub mole_task: &'static str,
    pub why: &'static str,
}

const fn left_out(mole_task: &'static str, why: &'static str) -> LeftOut {
    LeftOut { mole_task, why }
}

pub const LEFT_OUT: &[LeftOut] = &[
    left_out(
        "saved_state_cleanup",
        "Deletes the windows that apps would open again. That is not a repair",
    ),
    left_out(
        "fix_broken_configs",
        "Deletes settings that it cannot read. That is no proof that they are useless. Undust \
         names them instead",
    ),
    left_out(
        "sqlite_vacuum",
        "Writes into the live databases of Mail, Messages and Safari, which the path guard \
         refuses",
    ),
    left_out(
        "prevent_network_dsstore",
        "Changes a setting of Finder for good, and is not maintenance",
    ),
    left_out(
        "network_stack_optimize",
        "Deletes network routes, which can cut VPNs and connections",
    ),
    left_out(
        "disk_permissions_repair",
        "Changes the permissions of the whole home folder, also those that somebody set on \
         purpose",
    ),
    left_out(
        "spotlight_orphan_rules_cleanup",
        "Rewrites settings of Spotlight in a format that Apple does not document",
    ),
    left_out(
        "shared_file_list_repair",
        "Deletes favourites of Finder and recent items if it cannot read them. Undust names them \
         instead",
    ),
    left_out(
        "disk_verify",
        "Can freeze the Mac, and Mole has it off as well. Disk Utility does it",
    ),
    left_out(
        "login_items_audit",
        "Only a list. 'undust audit' shows what starts by itself and whether it is still there",
    ),
    left_out(
        "quarantine_cleanup",
        "'undust privacy' shows the download history, and moves it to the Trash if you want",
    ),
    left_out(
        "launch_agents_cleanup",
        "'undust uninstall --orphans' lists launch agents whose program is gone",
    ),
    left_out("notification_cleanup", "Writes into a live database of macOS"),
    left_out(
        "coreduet_cleanup",
        "Writes into a live database of macOS and deletes its write-ahead log, which can damage \
         it",
    ),
];

/// Settings files that no program can read. Mole deletes them (`fix_broken_configs`,
/// `shared_file_list_repair`). Undust only names them: that a file cannot be read is no proof
/// that it is useless, and the app may still have the right settings in memory.
///
/// Reads only, and keeps nothing of what is in the files.
pub fn damaged_settings(home: &Path) -> Vec<PathBuf> {
    let library = home.join("Library");
    let mut files = Vec::new();
    let mut add = |folder: PathBuf, depth: usize, ends: &[&str]| {
        collect(&folder, depth, ends, &mut files);
    };
    add(library.join("Preferences"), 0, &["plist"]);
    add(library.join("Preferences/ByHost"), 2, &["plist"]);
    add(library.join("Application Support/com.apple.sharedfilelist"), 3, &["sfl2", "sfl3"]);
    files.retain(|file| matches!(read(file, MAX_SETTINGS), Err(ReadError::Malformed(_))));
    files
}

/// Large settings are rare. Larger files are left out rather than read.
const MAX_SETTINGS: u64 = 16 << 20;

/// Files with one of `ends` in `folder`, and in folders up to `depth` levels below it. Follows
/// no links.
fn collect(folder: &Path, depth: usize, ends: &[&str], out: &mut Vec<PathBuf>) {
    for path in list(folder).unwrap_or_default() {
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() && depth > 0 {
            collect(&path, depth - 1, ends, out);
        } else if meta.is_file()
            && path.extension().and_then(|end| end.to_str()).is_some_and(|end| ends.contains(&end))
        {
            out.push(path);
        }
    }
}

/// Starts the commands. A trait so that tests never start one.
pub trait CommandRunner {
    /// Whether this Mac has the program.
    fn has(&self, command: &SystemCommand) -> bool;

    /// Waits for its end. `Err` means that it did not start.
    fn run(&self, command: &SystemCommand) -> Result<Ended, String>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ended {
    /// `None` if it did not end by itself.
    pub exit_code: Option<i32>,
    /// Why it did not succeed.
    pub problem: Option<String>,
}

impl CommandRunner for Tools {
    fn has(&self, command: &SystemCommand) -> bool {
        self.has_system_command(command)
    }

    fn run(&self, command: &SystemCommand) -> Result<Ended, String> {
        let finished = self.run_system_command(command)?;
        Ok(Ended { exit_code: finished.exit_code, problem: finished.problem })
    }
}

/// A task on this Mac. Only [`plan`] can make one.
#[derive(Clone, Debug, Serialize)]
pub struct PlannedTask {
    pub id: &'static str,
    pub title: &'static str,
    pub helps: &'static str,
    pub effect: &'static str,
    /// Exactly what would run.
    pub commands: Vec<Vec<String>>,
    /// `sudo` asks for the password of an administrator.
    pub needs_sudo: bool,
    pub opt_in: bool,
    /// Whether it would run.
    pub selected: bool,
    /// Why it cannot run on this Mac.
    pub unavailable: Option<String>,
    /// Always `false`.
    undoable: bool,
    #[serde(skip)]
    task: &'static Task,
}

#[derive(Debug, thiserror::Error)]
pub enum OptimizeError {
    #[error("no task is called '{0}'. There are: {all}", all = ids())]
    UnknownTask(String),
    #[error("'{0}' cannot run here: {1}")]
    Unavailable(&'static str, String),
    /// Nobody asked for it.
    #[error("'{0}' is not selected")]
    NotSelected(&'static str),
    #[error(transparent)]
    Journal(#[from] JournalError),
}

fn ids() -> String {
    TASKS.iter().map(|task| task.id).collect::<Vec<_>>().join(", ")
}

/// Every task, and which of them would run: those in `only`, or without any all that this Mac
/// has and that are not opt-in. Starts nothing.
pub fn plan(
    runner: &dyn CommandRunner,
    only: &[String],
) -> Result<Vec<PlannedTask>, OptimizeError> {
    if let Some(unknown) = only.iter().find(|id| TASKS.iter().all(|task| task.id != **id)) {
        return Err(OptimizeError::UnknownTask(unknown.clone()));
    }
    let planned: Vec<_> = TASKS
        .iter()
        .map(|task| {
            let missing = task.commands.iter().find(|command| !runner.has(command));
            let unavailable = missing.map(|command| {
                let program = command.program().file_name().unwrap_or_default();
                format!("this system has no '{}'", program.to_string_lossy())
            });
            let is_named = only.iter().any(|id| id == task.id);
            PlannedTask {
                id: task.id,
                title: task.title,
                helps: task.helps,
                effect: task.effect,
                commands: task.commands.iter().map(SystemCommand::argv).collect(),
                needs_sudo: task.commands.iter().any(SystemCommand::needs_sudo),
                opt_in: task.opt_in,
                selected: unavailable.is_none() && (is_named || (only.is_empty() && !task.opt_in)),
                unavailable,
                undoable: false,
                task,
            }
        })
        .collect();
    // Of all tasks some may be missing, but not one that the user wants.
    for planned in planned.iter().filter(|planned| only.iter().any(|id| id == planned.id)) {
        if let Some(why) = &planned.unavailable {
            return Err(OptimizeError::Unavailable(planned.id, why.clone()));
        }
    }
    Ok(planned)
}

/// What a task did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskResult {
    pub id: &'static str,
    /// Those that were started, or should have been. One that failed is the last.
    pub ran: Vec<RanCommand>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RanCommand {
    pub command: Vec<String>,
    pub exit_code: Option<i32>,
    /// Why it did not succeed.
    pub error: Option<String>,
}

impl TaskResult {
    pub fn error(&self) -> Option<&str> {
        self.ran.iter().find_map(|ran| ran.error.as_deref())
    }
}

/// Runs a task that is selected. Each command is in the journal before it starts, and again
/// with its result. If the journal fails, nothing more runs.
pub fn run(
    runner: &dyn CommandRunner,
    planned: &PlannedTask,
    run_id: &str,
    journal: &mut Journal,
) -> Result<TaskResult, OptimizeError> {
    if !planned.selected {
        return Err(OptimizeError::NotSelected(planned.id));
    }
    let rule_id = format!("{RULE_PREFIX}{}", planned.id);
    let mut result = TaskResult { id: planned.id, ran: Vec::new() };
    for command in planned.task.commands {
        let argv = command.argv();
        let intent_id = journal.append(
            run_id,
            &rule_id,
            TIER,
            Event::CommandIntent {
                command: argv.clone(),
                program: argv[0].clone(),
                // It is a part of macOS.
                version: String::new(),
            },
        )?;
        let ended = runner.run(command);
        let (exit_code, error) = match ended {
            Ok(ended) => (ended.exit_code, ended.problem),
            Err(not_started) => (None, Some(not_started)),
        };
        let ran = Event::CommandRan {
            intent_id,
            command: argv.clone(),
            exit_code,
            freed_bytes: None,
            error: error.clone(),
        };
        journal.append(run_id, &rule_id, TIER, ran)?;
        let failed = error.is_some();
        result.ran.push(RanCommand { command: argv, exit_code, error });
        if failed {
            break;
        }
    }
    Ok(result)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::{cell::RefCell, collections::BTreeSet};

    use super::*;
    use crate::{
        FolderTrash, PathGuard, sessions,
        undo::{past_commands, undoable_items},
    };

    /// Never starts anything. Notes what it should have started.
    #[derive(Default)]
    struct Pretend {
        missing: Vec<&'static str>,
        failing: Vec<&'static str>,
        started: RefCell<Vec<String>>,
    }

    impl CommandRunner for Pretend {
        fn has(&self, command: &SystemCommand) -> bool {
            !self.missing.iter().any(|name| command.program().ends_with(name))
        }

        fn run(&self, command: &SystemCommand) -> Result<Ended, String> {
            self.started.borrow_mut().push(command.argv().join(" "));
            Ok(if self.failing.iter().any(|name| command.program().ends_with(name)) {
                Ended { exit_code: Some(1), problem: Some("it ended with exit code 1".into()) }
            } else {
                Ended { exit_code: Some(0), problem: None }
            })
        }
    }

    fn selected(planned: &[PlannedTask]) -> Vec<&str> {
        planned.iter().filter(|task| task.selected).map(|task| task.id).collect()
    }

    fn named(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn a_plan_starts_nothing_and_says_what_needs_an_administrator() {
        let runner = Pretend::default();
        let planned = plan(&runner, &[]).unwrap();
        assert!(runner.started.borrow().is_empty());
        let sudo: Vec<_> = planned.iter().filter(|task| task.needs_sudo).map(|t| t.id).collect();
        assert_eq!(sudo, ["dns", "periodic", "spotlight", "memory"]);
        for task in &planned {
            let uses_sudo = task.commands.iter().any(|command| command[0] == "/usr/bin/sudo");
            assert_eq!(task.needs_sudo, uses_sudo, "{}", task.id);
            assert_eq!(serde_json::to_value(task).unwrap()["undoable"], false);
        }
    }

    #[test]
    fn what_costs_something_runs_only_if_somebody_names_it() {
        let runner = Pretend::default();
        let all = plan(&runner, &[]).unwrap();
        assert_eq!(selected(&all), ["dns", "launch-services", "quick-look", "periodic", "dock"]);
        let one = plan(&runner, &named(&["spotlight"])).unwrap();
        assert_eq!(selected(&one), ["spotlight"]);

        // Also if whoever calls this does not look at `selected`.
        let home = tempfile::tempdir().unwrap();
        let mut journal = Journal::open(&home.path().canonicalize().unwrap()).unwrap();
        let spotlight = all.iter().find(|task| task.id == "spotlight").unwrap();
        let error = run(&runner, spotlight, "r1", &mut journal).unwrap_err();
        assert!(matches!(error, OptimizeError::NotSelected("spotlight")));
        assert!(runner.started.borrow().is_empty() && journal.entries().is_empty());
    }

    #[test]
    fn what_this_mac_does_not_have_is_left_out_or_refused() {
        // macOS 26 has no `periodic`.
        let runner = Pretend { missing: vec!["periodic"], ..Pretend::default() };
        let planned = plan(&runner, &[]).unwrap();
        assert!(!selected(&planned).contains(&"periodic"));
        let periodic = planned.iter().find(|task| task.id == "periodic").unwrap();
        assert_eq!(periodic.unavailable.as_deref(), Some("this system has no 'periodic'"));
        let error = plan(&runner, &named(&["dns", "periodic"])).unwrap_err();
        assert!(matches!(error, OptimizeError::Unavailable("periodic", _)));
        let error = plan(&runner, &named(&["everything"])).unwrap_err().to_string();
        assert!(error.contains("no task is called 'everything'") && error.contains("dns, launch"));
    }

    #[test]
    fn every_command_is_in_the_journal_and_cannot_be_undone() {
        let tmp = tempfile::tempdir().unwrap();
        let guard = PathGuard::for_home(tmp.path()).unwrap();
        let mut journal = Journal::open(guard.home()).unwrap();
        let runner = Pretend { failing: vec!["dscacheutil"], ..Pretend::default() };
        let planned = plan(&runner, &named(&["dns", "launch-services"])).unwrap();
        let run_id = journal.new_run();
        let results: Vec<_> = planned
            .iter()
            .filter(|task| task.selected)
            .map(|task| run(&runner, task, &run_id, &mut journal).unwrap())
            .collect();
        // The first one failed, so the second half of it did not run.
        assert_eq!(results[0].ran.len(), 1);
        assert_eq!(results[0].error(), Some("it ended with exit code 1"));
        assert_eq!((results[1].ran.len(), results[1].error()), (2, None));
        let started = runner.started.borrow();
        assert_eq!(started.len(), 3);

        assert_eq!(journal.entries().len(), 6, "before and after each");
        assert!(journal.open_intents().is_empty() && undoable_items(&journal).is_empty());
        let past = past_commands(&journal);
        let commands: Vec<_> = past.iter().map(|past| past.command.join(" ")).collect();
        assert_eq!(commands, *started);
        assert_eq!(past[0].rule_id, "optimize:dns");
        assert!(past[0].error.is_some() && past[1].error.is_none());
        let sessions = sessions(&guard, &FolderTrash::new(guard.home()), &journal);
        assert_eq!((sessions.len(), sessions[0].commands.len()), (1, 3));
    }

    #[test]
    #[allow(clippy::disallowed_methods)]
    fn damaged_settings_are_named_and_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let write = |file: &str, content: &[u8]| {
            let path = home.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        let good = b"<?xml version=\"1.0\"?><plist version=\"1.0\"><dict/></plist>";
        write("Library/Preferences/com.example.good.plist", good);
        write("Library/Preferences/com.example.bad.plist", b"<plist><dict><key>");
        write("Library/Preferences/com.example.notes.txt", b"<plist><dict><key>");
        write("Library/Preferences/ByHost/com.example.bad.0000.plist", b"bplist00 broken");
        write("Library/Preferences/ByHost/com.example.good.0000.plist", good);
        let lists = "Library/Application Support/com.apple.sharedfilelist";
        write(
            &format!("{lists}/com.apple.LSSharedFileList.FavoriteItems.sfl3"),
            b"<plist><array><string>",
        );
        write(&format!("{lists}/x/com.example.RecentDocuments.sfl2"), good);
        let found = damaged_settings(home);
        let names: Vec<_> = found.iter().map(|p| p.strip_prefix(home).unwrap()).collect();
        assert_eq!(
            names,
            [
                Path::new("Library/Preferences/com.example.bad.plist"),
                Path::new("Library/Preferences/ByHost/com.example.bad.0000.plist"),
                Path::new(&format!("{lists}/com.apple.LSSharedFileList.FavoriteItems.sfl3")),
            ]
        );
        assert!(home.join("Library/Preferences/com.example.bad.plist").exists());
    }

    /// The names in `bin/optimize.sh` and `lib/check/health_json.sh` of Mole V1.42.0.
    #[test]
    fn everything_in_mole_is_here_or_explained_and_in_the_document() {
        let document = include_str!("../../../docs/OPTIMIZE.md");
        // What Undust does as well, by the task that has it.
        let here = [
            ("system_maintenance", "dns"),
            ("network_optimization", "dns"),
            ("cache_refresh", "quick-look"),
            ("launch_services_rebuild", "launch-services"),
            ("spotlight_index_optimize", "spotlight"),
            ("periodic_maintenance", "periodic"),
            ("dock_refresh", "dock"),
            ("memory_pressure_relief", "memory"),
        ];
        let known: BTreeSet<_> = here
            .iter()
            .map(|(mole, _)| *mole)
            .chain(LEFT_OUT.iter().map(|l| l.mole_task))
            .collect();
        assert_eq!(known.len(), 22);
        assert_eq!(here.len() + LEFT_OUT.len(), 22, "nothing twice");
        for name in known {
            assert!(document.contains(&format!("`{name}`")), "{name} is not in OPTIMIZE.md");
        }
        for (_, id) in here {
            assert!(TASKS.iter().any(|task| task.id == id), "{id}");
        }
        for task in TASKS {
            assert!(document.contains(&format!("| `{}` |", task.id)), "{}", task.id);
            for command in task.commands {
                let argv = command.argv();
                let shown = argv.iter().map(|part| part.rsplit('/').next().unwrap_or(part));
                // `mdutil -E /` ends in a path.
                let shown = shown.collect::<Vec<_>>().join(" ").trim_end().to_string();
                assert!(document.contains(&shown), "{shown} is not in OPTIMIZE.md");
            }
        }
    }
}
