//! `undust mem free`: ends what wastes memory and nobody needs.

use std::{
    error::Error,
    fmt::Write,
    thread,
    time::{Duration, Instant},
};

use clap::Args;
use undust_core::{
    Choice, Commands, FreePlan, FreeReport, Journal, MemoryCleaner, PathGuard, Sampler,
    SystemControl, SystemFacts, Tools,
    free::{Candidate, Depth, Ending, FORGOTTEN, FreeKind, Patience},
    memory::{SystemMemory, format_memory},
};

use crate::{
    Output,
    table::{pressure, printable},
};

#[derive(Args)]
pub struct FreeArgs {
    /// Really end the selected ones, or those named with --only
    #[arg(long)]
    yes: bool,
    /// Only show what would happen. This is the default
    #[arg(long, conflicts_with_all = ["yes", "quick"])]
    dry_run: bool,
    /// End what Undust selects by itself right away, without a preview. Never restarts an
    /// app and never shuts down a simulator
    #[arg(long, conflicts_with_all = ["yes", "only", "allow_commands"])]
    quick: bool,
    /// Only this one, with the id from the preview (can be repeated)
    #[arg(long, value_name = "ID")]
    only: Vec<String>,
    /// Together with --yes: also run Xcode's 'simctl shutdown' for simulators
    #[arg(long)]
    allow_commands: bool,
    /// Watch for this many minutes first. Growing apps show up after 10, idle servers
    /// after 5, and Undust selects them after 15
    #[arg(long, value_name = "MINUTES", value_parser = clap::value_parser!(u64).range(1..=60))]
    watch: Option<u64>,
    /// Print the preview or the result as JSON
    #[arg(long)]
    json: bool,
}

/// Between two looks while watching.
const INTERVAL: Duration = Duration::from_secs(15);

pub fn run(args: FreeArgs, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    let tools = Tools::system(guard.home());
    let facts = SystemFacts::new(guard.home(), tools.clone());
    let control = SystemControl::new(tools);
    let cleaner = MemoryCleaner { facts: &facts, control: &control, patience: Patience::default() };

    let mut sampler = Sampler::new();
    sampler.sample()?;
    match args.watch {
        Some(minutes) => {
            eprintln!("Watching for {minutes} min. Ctrl-C stops it, and nothing happens.");
            let until = Instant::now() + Duration::from_secs(minutes * 60);
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                thread::sleep(left.min(INTERVAL));
                sampler.sample()?;
            }
        }
        None => thread::sleep(crate::FIRST_LOOK),
    }

    // Apps and Xcode are only asked if the answer can matter.
    let only_preselected = args.quick || (args.yes && args.only.is_empty());
    let depth = if only_preselected { Depth::Quick } else { Depth::Full };
    let plan = cleaner.plan(&sampler.look()?, depth);
    let choice = if args.only.is_empty() {
        Choice::Preselected
    } else {
        let known = |id: &&String| plan.candidates().iter().any(|c| c.id == **id);
        if let Some(unknown) = args.only.iter().find(|id| !known(id)) {
            return Err(unknown_id(unknown).into());
        }
        Choice::Ids(args.only)
    };
    if !args.yes && !args.quick {
        return Ok(if args.json { crate::json(&plan)? } else { preview(&plan, &choice) }.into());
    }
    let is_chosen = |c: &Candidate| matches!(&choice, Choice::Ids(ids) if ids.contains(&c.id));
    if !args.allow_commands && plan.candidates().iter().any(|c| c.needs_command && is_chosen(c)) {
        return Err("a simulator is shut down with 'xcrun simctl shutdown'. Add --allow-commands \
                    if you want that. Nothing was ended"
            .into());
    }

    let commands = if args.allow_commands { Commands::Allowed } else { Commands::Forbidden };
    let mut journal = Journal::open(guard.home())?;
    let report = cleaner.run(&plan, &choice, commands, &mut journal, &mut || sampler.look())?;
    let text = if args.json { crate::json(&report)? } else { result(&report) };
    Ok(Output { text, ok: report.is_ok() })
}

fn unknown_id(id: &str) -> String {
    let hint = if id.starts_with("server-") || id.starts_with("app-") {
        ". Undust has to watch for some minutes each time to see that it is idle or grows, so add \
         --watch"
    } else {
        ", see 'undust mem free'"
    };
    format!("nothing in the preview is named '{id}'{hint}")
}

fn preview(plan: &FreePlan, choice: &Choice) -> String {
    let mut out = String::from("Preview: nothing was changed.\n\n");
    let system = &plan.system;
    let _ = writeln!(out, "Memory pressure: {}", pressure(system));
    let _ = writeln!(out, "Swap used: {}\n", swap(system));

    let is_chosen = |c: &Candidate| match choice {
        Choice::Preselected => c.preselected,
        Choice::Ids(ids) => ids.contains(&c.id),
    };
    for kind in FreeKind::ALL {
        let mut candidates = plan.candidates().iter().filter(|c| c.kind == kind).peekable();
        if candidates.peek().is_none() {
            continue;
        }
        let _ = writeln!(out, "{}. {}", kind.label(), kind.effect());
        for c in candidates {
            let _ = writeln!(
                out,
                "  [{}] {}  {}  {}",
                if is_chosen(c) { 'x' } else { ' ' },
                printable(&c.id),
                format_memory(c.footprint_bytes),
                printable(&c.name),
            );
            let _ = writeln!(out, "      {}", printable(&c.reason));
            if let Some(why) = c.not_preselected_because.as_ref().filter(|_| !is_chosen(c)) {
                let _ = writeln!(out, "      Not selected: {}", printable(why));
            }
        }
        out.push('\n');
    }
    if plan.candidates().is_empty() {
        out.push_str("Nothing could go right now.\n\n");
    }

    if !plan.left_alone.is_empty() {
        out.push_str("These stay:\n");
        for left in &plan.left_alone {
            let _ = writeln!(
                out,
                "  {} (pid {}), {}: {}.",
                printable(&left.name),
                left.pid,
                format_memory(left.footprint_bytes),
                printable(&left.reason)
            );
        }
        out.push('\n');
    }
    let _ = writeln!(out, "Not available yet: {}\n", plan.purge.reason);

    if plan.watched_secs < FORGOTTEN.as_secs() {
        out.push_str(
            "Growing apps and idle servers only show over time. Add --watch 15 to look for \
             them.\n",
        );
    }
    if !plan.candidates().is_empty() {
        out.push_str(
            "Add --yes to end what is marked with [x], or --only <id> to pick. Nothing can undo \
             that.\n",
        );
        if plan.candidates().iter().any(|c| c.needs_command) {
            out.push_str("A simulator also needs --allow-commands.\n");
        }
    }
    out
}

fn result(report: &FreeReport) -> String {
    let mut out = String::new();
    if report.results.is_empty() && report.stopped.is_none() {
        out.push_str(
            "There was nothing to end. Undust only ends by itself what it has seen idle for 15 \
             minutes, see --watch.\n",
        );
        return out;
    }
    let _ = writeln!(
        out,
        "Ended {} of {} (not undoable):\n",
        report.ended(),
        crate::history::processes(report.results.len())
    );
    for freed in &report.results {
        let _ = writeln!(
            out,
            "  {}  {}  {}",
            printable(&freed.name),
            format_memory(freed.footprint_bytes),
            match &freed.ending {
                Ending::Done => "done".into(),
                other => printable(&other.to_string()),
            }
        );
    }
    if let Some(why) = &report.stopped {
        let _ = writeln!(out, "\nStopped early: {}.", printable(why));
    }
    if let Some(after) = &report.after {
        let before = &report.before;
        let _ = writeln!(out, "\nMemory pressure: {} -> {}", pressure(before), pressure(after));
        let _ = writeln!(
            out,
            "Used: {} -> {}",
            format_memory(before.used_bytes),
            format_memory(after.used_bytes)
        );
        let _ = writeln!(out, "Swap used: {} -> {}", swap(before), swap(after));
        out.push_str("Other programs change these numbers too.\n");
    }
    out
}

fn swap(system: &SystemMemory) -> String {
    system.swap.map_or_else(|| "unknown".into(), |swap| format_memory(swap.used_bytes))
}
