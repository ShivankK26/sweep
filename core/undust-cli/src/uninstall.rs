//! `undust uninstall`: remove an app together with the files it leaves behind.

use std::{error::Error, fmt::Write, path::PathBuf};

use clap::Args;
use serde::Serialize;
use undust_core::{
    Catalog, History, Journal, PathGuard, SystemProbe, SystemSignatures, Uninstaller,
    full_disk_access, system_trash,
    uninstall::{
        App, AppList, Blocked, Gap, Leftover, Orphans, Places, Selection, Size, SystemRegistry,
        UninstallPlan, UninstallReport, app_size,
    },
};

use crate::{
    Output,
    table::{SPACE_NOTE, columns, count, journal_notes, printable, size},
};

#[derive(Args)]
pub struct UninstallArgs {
    /// Name, bundle id or path of the app
    #[arg(required_unless_present_any = ["list", "orphans"])]
    app: Option<String>,
    /// List the installed apps. Read-only
    #[arg(long, conflicts_with_all = ["app", "orphans", "yes", "include", "app_only"])]
    list: bool,
    /// List files of apps that are no longer installed. To remove some, name them
    /// with --include
    #[arg(long, conflicts_with_all = ["app", "app_only"])]
    orphans: bool,
    /// Really move everything to the Trash
    #[arg(long)]
    yes: bool,
    /// Only show what would happen. This is the default
    #[arg(long, conflicts_with = "yes")]
    dry_run: bool,
    /// Also remove this leftover from the list (can be repeated)
    #[arg(long, value_name = "PATH")]
    include: Vec<PathBuf>,
    /// Keep all leftovers, except those named with --include. That is what happens anyway:
    /// leftovers move only when named
    #[arg(long, hide = true)]
    app_only: bool,
    /// Print the list, the preview or the result as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct ListedApp<'a> {
    #[serde(flatten)]
    app: &'a App,
    #[serde(flatten)]
    size: Size,
}

pub fn run(args: &UninstallArgs, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    let places = Places::new(guard.home());
    let catalog = Catalog::embedded()?;
    let trash = system_trash(guard.home());
    let uninstaller = Uninstaller {
        places: &places,
        catalog: &catalog,
        guard,
        probe: &SystemProbe,
        trash: &*trash,
        signatures: &SystemSignatures,
        registry: &SystemRegistry,
        full_disk_access: full_disk_access(guard.home()),
    };
    let all = uninstaller.apps();
    if args.list {
        let apps: Vec<ListedApp> =
            all.apps.iter().map(|app| ListedApp { app, size: app_size(&app.path) }).collect();
        return Ok(if args.json { crate::json(&apps)? } else { list(&apps, &all.gaps) }.into());
    }

    let paths = args.include.iter().map(std::path::absolute).collect::<Result<Vec<_>, _>>()?;
    let plan = match &args.app {
        Some(app) => {
            let selection = Selection { paths };
            uninstaller.plan(&all, all.find(app)?, &selection)?
        }
        None if paths.is_empty() && !args.yes => {
            let found = uninstaller.orphans(&all)?;
            return Ok(if args.json { crate::json(&found)? } else { orphans(&found) }.into());
        }
        None => uninstaller.plan_orphans(&all, &paths)?,
    };
    if !args.yes {
        return Ok(if args.json { crate::json(&plan)? } else { preview(&plan, &all) }.into());
    }

    let mut journal = Journal::open(guard.home())?;
    let report = uninstaller.run(&plan, &mut journal)?;
    let text = if args.json { crate::json(&report)? } else { result(&report, &journal) };
    Ok(Output { text, ok: report.is_ok() })
}

fn list(apps: &[ListedApp], gaps: &[Gap]) -> String {
    let mut out = String::new();
    if apps.is_empty() {
        out.push_str("No apps found.\n");
    } else {
        let mut rows =
            vec![["APP", "SIZE", "VERSION", "BUNDLE ID", "TEAM ID", ""].map(String::from).to_vec()];
        for ListedApp { app, size } in apps {
            let or_dash = |text: &Option<String>| text.as_deref().map_or("-".into(), printable);
            rows.push(vec![
                printable(&app.name),
                known_size(size),
                or_dash(&app.version),
                or_dash(&app.bundle_id),
                or_dash(&app.team_id),
                match app.blocked {
                    None => "",
                    Some(Blocked::Apple) => "made by Apple, stays",
                    Some(Blocked::Guard(_)) => "protected, stays",
                    Some(Blocked::NeedsAdmin) => "needs an administrator",
                }
                .into(),
            ]);
        }
        columns(&mut out, &rows);
    }
    unreadable(&mut out, gaps);
    out.push_str("\nSee what belongs to an app with: undust uninstall <app> --dry-run\n");
    out.push_str("Nothing was changed.\n");
    out
}

fn known_size(of: &Size) -> String {
    let bytes = size(of.reclaimable_bytes);
    if of.complete { bytes } else { format!("≥ {bytes}") }
}

fn preview(plan: &UninstallPlan, all: &AppList) -> String {
    let mut out = String::new();
    let _ = match &plan.app {
        Some(app) => {
            let version = app.version.as_ref().map(|v| format!(" {}", printable(v)));
            writeln!(
                out,
                "Would uninstall {}{} ({})\n",
                printable(&app.name),
                version.unwrap_or_default(),
                app.bundle_id.as_deref().map_or("no bundle id".into(), printable)
            )
        }
        None => writeln!(out, "Would remove leftovers of apps that are gone\n"),
    };
    let total = plan.moves().iter().map(|item| item.size.reclaimable_bytes).sum();
    let _ = writeln!(out, "To the Trash: {}, {}", count(plan.moves().len()), size(total));
    let rows: Vec<_> = plan
        .moves()
        .iter()
        .map(|item| {
            vec![
                item.location.map_or("App", |location| location.label()).to_string(),
                known_size(&item.size),
                printable(&item.path().to_string()),
            ]
        })
        .collect();
    columns(&mut out, &rows);

    // For orphans, everything else on the Mac would be in this list.
    if plan.app.is_some() && !plan.kept.is_empty() {
        let _ = writeln!(out, "\nStays, unless you name it with --include (Exact: recommended):");
        leftovers(&mut out, plan.kept.iter().filter(|item| item.blocked.is_none()));
        if plan.kept.iter().any(|item| item.blocked.is_some()) {
            let _ = writeln!(out, "\nAlways stays:");
            leftovers(&mut out, plan.kept.iter().filter(|item| item.blocked.is_some()));
        }
    }
    unreadable(&mut out, &plan.gaps);
    out.push('\n');
    match (&plan.refusal, &plan.app) {
        (Some(refusal), app) => {
            let name = app.as_ref().map_or("this", |app| &app.name);
            let _ = writeln!(
                out,
                "Undust would refuse to uninstall {} now: {}.",
                printable(name),
                printable(&refusal.to_string())
            );
        }
        (None, Some(app)) => {
            let unique = all.apps.iter().filter(|other| other.name == app.name).count() == 1;
            let name = if unique { app.name.clone() } else { app.path.display().to_string() };
            let _ =
                writeln!(out, "Do it with: undust uninstall {} --yes", quoted(&printable(&name)));
        }
        (None, None) => out.push_str("Do it by adding --yes\n"),
    }
    out.push_str("Nothing was changed.\n");
    out
}

/// For a shell. Nothing is expanded in single quotes.
fn quoted(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./".contains(c);
    if !text.is_empty() && !text.starts_with('-') && text.chars().all(plain) {
        text.into()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

fn leftovers<'a>(out: &mut String, items: impl Iterator<Item = &'a Leftover>) {
    for item in items {
        let _ = writeln!(
            out,
            "  {:<9}  {:>10}  {}\n      {}",
            item.confidence.label(),
            known_size(&item.size),
            printable(&item.path.display().to_string()),
            printable(item.blocked.as_ref().unwrap_or(&item.reason))
        );
        if !item.shared_with.is_empty() {
            let _ = writeln!(
                out,
                "      May also be used by {}",
                printable(&item.shared_with.join(", "))
            );
        }
    }
}

fn orphans(found: &Orphans) -> String {
    let mut out = String::new();
    if found.orphans.is_empty() {
        out.push_str("Found no files of apps that are gone.\n");
    } else {
        out.push_str(
            "Files of apps that seem to be gone. They may still belong to a command line tool or \
             to an app that Undust cannot see.\n",
        );
        for orphan in &found.orphans {
            let _ = writeln!(out, "\n{}", printable(&orphan.bundle_id));
            leftovers(&mut out, orphan.items.iter());
        }
        out.push_str("\nRemove some with: undust uninstall --orphans --include <path>... --yes\n");
    }
    unreadable(&mut out, &found.gaps);
    out.push_str("Nothing was changed.\n");
    out
}

fn unreadable(out: &mut String, gaps: &[Gap]) {
    if gaps.is_empty() {
        return;
    }
    out.push_str("\nUndust could not look here, so something may be missing:\n");
    for gap in gaps {
        let _ = writeln!(
            out,
            "  {} ({})",
            printable(&gap.path.display().to_string()),
            printable(&gap.problem)
        );
    }
}

fn result(report: &UninstallReport, history: &History) -> String {
    let mut out = String::new();
    let total = report.moved.iter().map(|item| item.reclaimable_bytes).sum();
    let _ = writeln!(out, "Moved {} to the Trash, {}", count(report.moved.len()), size(total));
    for item in &report.moved {
        let _ = writeln!(out, "  {}", printable(&item.original_path));
    }
    if !report.skipped.is_empty() {
        out.push_str("\nStayed where it is:\n");
        for item in &report.skipped {
            let _ = writeln!(
                out,
                "  {}\n      {}",
                printable(&item.path),
                printable(&item.reason.to_string())
            );
        }
    }
    if let Some(why) = &report.stopped {
        let _ = writeln!(out, "\nStopped early. {}", printable(why));
    }
    if !report.moved.is_empty() {
        let _ = writeln!(out, "\nPut everything back with: undust undo {}", report.run_id);
        out.push_str(SPACE_NOTE);
    }
    out + &journal_notes(history)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_to_paste() {
        for (name, expected) in [
            ("Slack", "Slack"),
            ("Visual Studio Code", "'Visual Studio Code'"),
            ("$(rm -rf)", "'$(rm -rf)'"),
            ("it's", r"'it'\''s'"),
            ("--yes", "'--yes'"),
        ] {
            assert_eq!(quoted(name), expected);
        }
    }
}
