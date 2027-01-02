//! `undust privacy`: what apps may do, and traces that can be tidied up.

use std::{error::Error, fmt::Write};

use clap::{Args, Subcommand};
use serde::Serialize;
use undust_core::{
    Catalog, Cleaner, Journal, PathGuard, SystemProbe, full_disk_access,
    privacy::{
        AppAccess, PermissionPlaces, PermissionReport, TracePlan, TraceReport, TraceScan,
        permissions,
    },
    system_trash,
};

use crate::{
    BrowserArgs, CleanOutput, Output,
    table::{self, SPACE_NOTE, ago, columns, notes, printable, size},
};

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct PrivacyArgs {
    #[command(flatten)]
    browsers: BrowserArgs,
    /// Print the lists as JSON
    #[arg(long)]
    json: bool,
    #[command(subcommand)]
    command: Option<PrivacyCommand>,
}

#[derive(Subcommand)]
enum PrivacyCommand {
    /// Move one trace to the Trash. Only shows a preview unless you add --yes
    Remove(RemoveArgs),
}

#[derive(Args)]
struct RemoveArgs {
    /// Its id, as 'undust privacy' lists it. One at a time, because it is personal data
    #[arg(value_name = "ID")]
    id: String,
    /// Really move it to the Trash
    #[arg(long)]
    yes: bool,
    /// Only show what would happen. This is the default
    #[arg(long, conflicts_with = "yes")]
    dry_run: bool,
    /// Print the preview or the result as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct Review<'a> {
    permissions: &'a PermissionReport,
    traces: &'a TraceReport,
}

pub fn run(args: &PrivacyArgs, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    let catalog = Catalog::embedded()?;
    let options = crate::scan_options(guard.home());
    if let Some(PrivacyCommand::Remove(remove)) = &args.command {
        let trash = system_trash(guard.home());
        let cleaner = Cleaner {
            catalog: &catalog,
            guard,
            probe: &SystemProbe,
            trash: &*trash,
            tools: &options.tools,
        };
        let plan = cleaner.plan_trace(&remove.id, &options)?;
        if !remove.yes {
            return Ok(if remove.json { crate::json(&plan)? } else { preview(&plan) }.into());
        }
        let mut journal = Journal::open(guard.home())?;
        let result = cleaner.trash_trace(&plan, &mut journal)?;
        let text = if remove.json {
            crate::json(&CleanOutput::new(&result))?
        } else {
            table::cleaned(&result, table::Detail::picked(&guard.home().to_string_lossy()))
                + &table::journal_notes(&journal)
        };
        return Ok(Output { text, ok: result.is_ok() && !result.moved.is_empty() });
    }

    let access = full_disk_access(guard.home());
    let permissions = permissions(&PermissionPlaces::new(guard.home()), access);
    let scan = TraceScan {
        catalog: &catalog,
        options: &options,
        probe: &SystemProbe,
        browsers: args.browsers.access(),
    };
    let traces = scan.run()?;
    Ok(if args.json {
        crate::json(&Review { permissions: &permissions, traces: &traces })?
    } else {
        what_apps_may_do(&permissions) + &what_is_left(&traces)
    }
    .into())
}

fn what_apps_may_do(report: &PermissionReport) -> String {
    let mut out = String::from("What apps may do\n");
    for access in AppAccess::ALL {
        let _ = writeln!(out, "\n{}: {}", access.label(), access.meaning());
        let rows: Vec<_> = report
            .clients
            .iter()
            .filter(|client| client.access == access)
            .map(|client| {
                vec![
                    printable(client.name.as_ref().unwrap_or(&client.id)),
                    client.decision.label().into(),
                    client.changed_unix_ms.map_or_else(String::new, ago),
                    if client.exists == Some(false) {
                        "its file is gone".into()
                    } else {
                        printable(&client.id)
                    },
                ]
            })
            .collect();
        if rows.is_empty() {
            let known = report.coverage.iter().all(|c| c.problem.is_none());
            out.push_str(if known { "  No app asked for it.\n" } else { "  Not known.\n" });
        } else {
            columns(&mut out, &rows);
        }
    }
    out.push('\n');
    let problems: Vec<_> = report
        .coverage
        .iter()
        .filter_map(|c| Some(format!("{}: {}", c.what, printable(c.problem.as_ref()?))))
        .collect();
    notes(&mut out, "Not checked completely", problems.into_iter());
    out.push_str("Change this in System Settings > Privacy & Security.\n");
    out
}

fn what_is_left(report: &TraceReport) -> String {
    let mut out = String::from(
        "\nTraces\n\nRemoving these is tidying, not protection: apps and websites keep records \
         of their own.\n",
    );
    for trace in &report.traces {
        let size = match (trace.bytes, &trace.problem) {
            (Some(bytes), None) => size(bytes),
            (Some(bytes), Some(_)) => format!("at least {}", size(bytes)),
            (None, why) => why.as_deref().map_or("size unknown".into(), printable),
        };
        let contents = trace.contents.as_ref().map(|contents| format!(", {contents}"));
        let _ = writeln!(
            out,
            "\n{} ({}): {size}{}",
            trace.kind.label(),
            printable(&trace.name),
            contents.unwrap_or_default()
        );
        let _ = writeln!(out, "      {}", printable(&trace.path.display().to_string()));
        match (&trace.kept_because, &trace.instead) {
            (None, _) => {
                let _ = writeln!(out, "      undust privacy remove {}", printable(&trace.id));
            }
            (Some(why), instead) => {
                let _ = writeln!(out, "      Undust leaves it alone: {}", printable(why));
                if let Some(instead) = instead {
                    let _ = writeln!(out, "      {}", printable(instead));
                }
            }
        }
    }
    if !report.browsers_checked {
        out.push_str(
            "\nBrowser history and cookies: not checked. Undust looks into browser profiles only \
             if you add --read-profiles.\n",
        );
    }
    out.push_str("\nNothing was changed.\n");
    out
}

fn preview(plan: &TracePlan) -> String {
    let mut out = String::from("Preview: nothing was changed.\n\n");
    let trace = &plan.trace;
    let _ = writeln!(
        out,
        "Would move to the Trash: {} ({}), {}",
        trace.kind.label(),
        printable(&trace.name),
        size(plan.reclaimable_bytes())
    );
    let _ = writeln!(out, "    {}\n", printable(&plan.path().display().to_string()));
    let _ = writeln!(out, "{}", trace.explanation);
    if let Some(warning) = &trace.warning {
        let _ = writeln!(out, "{warning}");
    }
    out.push('\n');
    out.push_str(SPACE_NOTE);
    out.push_str("Add --yes to move it. 'undust undo last' puts it back.\n");
    out
}
