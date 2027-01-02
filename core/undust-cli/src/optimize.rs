//! `undust optimize`: repairs that macOS has commands for.

use std::{error::Error, fmt::Write, path::PathBuf};

use clap::Args;
use serde::Serialize;
use undust_core::{
    Journal, PathGuard, Tools,
    optimize::{self, LEFT_OUT, LeftOut, PlannedTask, TaskResult, damaged_settings},
};

use crate::{
    Output, ask,
    table::{journal_notes, printable},
};

#[derive(Args)]
pub struct OptimizeArgs {
    /// Really run the tasks. Asks before each one
    #[arg(long)]
    run: bool,
    /// Together with --run: do not ask. 'sudo' may still ask for your password
    #[arg(long, requires = "run")]
    yes: bool,
    /// Only this task (can be repeated). Without it all but 'fonts', 'spotlight' and 'memory',
    /// which have a price
    #[arg(long = "task", value_name = "ID")]
    tasks: Vec<String>,
    /// Only show what would run. This is the default
    #[arg(long, conflicts_with = "run")]
    dry_run: bool,
    /// Also list what Mole does here and Undust does not, and why
    #[arg(long, conflicts_with = "run")]
    left_out: bool,
    /// Print the plan or the result as JSON
    #[arg(long)]
    json: bool,
}

/// `optimize --json`.
#[derive(Serialize)]
struct Plan<'a> {
    report_version: u32,
    tasks: &'a [PlannedTask],
    left_out: &'a [LeftOut],
    /// Settings files that cannot be read. Only shown.
    damaged_settings: &'a [PathBuf],
}

/// `optimize --run --yes --json`.
#[derive(Serialize)]
struct Report<'a> {
    report_version: u32,
    /// As in the history. `None` if there was nothing to do.
    run_id: Option<&'a str>,
    tasks: &'a [TaskResult],
    /// Always `false`.
    undoable: bool,
}

pub fn run(args: &OptimizeArgs, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    if args.run && args.json && !args.yes {
        return Err("--json cannot ask you anything, so --run needs --yes with it".into());
    }
    let tools = Tools::system(guard.home());
    let planned = optimize::plan(&tools, &args.tasks)?;
    if !args.run {
        let damaged = damaged_settings(guard.home());
        let text = if args.json {
            let damaged_settings = &damaged;
            crate::json(&Plan {
                report_version: 1,
                tasks: &planned,
                left_out: LEFT_OUT,
                damaged_settings,
            })?
        } else {
            plan(&planned, &damaged, args)
        };
        return Ok(text.into());
    }

    let selected: Vec<_> = planned.iter().filter(|task| task.selected).collect();
    if selected.is_empty() {
        let text = if args.json {
            crate::json(&Report { report_version: 1, run_id: None, tasks: &[], undoable: false })?
        } else {
            "None of the tasks can run on this system. Nothing was changed.\n".into()
        };
        return Ok(text.into());
    }
    // Before the first question. Without a journal nothing runs.
    let mut journal = Journal::open(guard.home())?;
    let run_id = journal.new_run();
    let mut results = Vec::new();
    for task in selected {
        if !args.json {
            let mut text = String::new();
            describe(&mut text, task);
            if task.needs_sudo {
                text.push_str(SUDO_NOTE);
            }
            crate::print(&text)?;
        }
        if !args.yes && !ask::yes("Run it? It cannot be undone.")? {
            crate::print("Skipped.\n\n")?;
            continue;
        }
        let result = optimize::run(&tools, task, &run_id, &mut journal)?;
        if !args.json {
            crate::print(&match result.error() {
                None => "Done.\n\n".into(),
                Some(why) => format!("FAILED: {}\n\n", printable(why)),
            })?;
        }
        results.push(result);
    }

    let failed = results.iter().filter(|result| result.error().is_some()).count();
    let text = if args.json {
        let run_id = Some(run_id.as_str());
        crate::json(&Report { report_version: 1, run_id, tasks: &results, undoable: false })?
    } else if results.is_empty() {
        "Nothing was changed.\n".into()
    } else {
        let done = results.len() - failed;
        let mut text = format!("{done} of {} done. This cannot be undone", tasks(results.len()));
        let _ = writeln!(text, ". See what ran with: undust history {run_id}");
        text + &journal_notes(&journal)
    };
    Ok(Output { text, ok: failed == 0 })
}

const SUDO_NOTE: &str = "    This needs an administrator. 'sudo' asks for your password itself, and \
                         Undust does not see it.\n";

fn tasks(n: usize) -> String {
    if n == 1 { "1 task".into() } else { format!("{n} tasks") }
}

fn describe(out: &mut String, task: &PlannedTask) {
    let _ = writeln!(out, "  {}  {}", task.id, task.title);
    let _ = writeln!(out, "    Helps if: {}.", task.helps);
    let _ = writeln!(out, "    Effect: {}.", task.effect);
    for command in &task.commands {
        let _ = writeln!(out, "    Runs: {}", command.join(" "));
    }
}

/// Damaged settings files beyond this are only counted.
const MAX_DAMAGED: usize = 10;

fn plan(planned: &[PlannedTask], damaged: &[PathBuf], args: &OptimizeArgs) -> String {
    let mut out = String::from(
        "These help only if something is wrong. They free next to nothing, and cannot be undone.\n\n",
    );
    let is_named = |task: &PlannedTask| args.tasks.iter().any(|id| id == task.id);
    for task in planned.iter().filter(|task| args.tasks.is_empty() || is_named(task)) {
        describe(&mut out, task);
        let sudo = if task.needs_sudo { "yes, asks for your password" } else { "no" };
        let _ = writeln!(out, "    Needs an administrator: {sudo}");
        if let Some(why) = &task.unavailable {
            let _ = writeln!(out, "    Cannot run here: {}.", printable(why));
        } else if task.opt_in && !task.selected {
            let _ = writeln!(out, "    Runs only with --task {}.", task.id);
        }
        out.push('\n');
    }
    if !damaged.is_empty() {
        out.push_str(
            "Settings files that no program can read. Undust only names them: the app may still \
             have the right settings, so remove one yourself only if the app misbehaves:\n",
        );
        for path in damaged.iter().take(MAX_DAMAGED) {
            let _ = writeln!(out, "  {}", printable(&path.display().to_string()));
        }
        if damaged.len() > MAX_DAMAGED {
            let _ = writeln!(out, "  … and {} more, see --json", damaged.len() - MAX_DAMAGED);
        }
        out.push('\n');
    }
    if args.left_out {
        out.push_str("What Mole V1.42.0 does here and Undust does not:\n");
        for left_out in LEFT_OUT {
            let _ = writeln!(out, "  {}: {}.", left_out.mole_task, left_out.why);
        }
        out.push('\n');
    }
    let selected = planned.iter().filter(|task| task.selected).count();
    if selected > 0 {
        let _ = writeln!(
            out,
            "Would run {}. Add --run to do it, which asks before each one. Choose with --task <id>.",
            tasks(selected)
        );
    }
    out.push_str("Nothing was changed.\n");
    out
}
