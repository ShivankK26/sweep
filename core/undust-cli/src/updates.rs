//! `undust updates`: which apps have a newer version.

use std::{error::Error, fmt::Write};

use clap::Args;
use undust_core::{
    PathGuard, SystemSignatures,
    network::Online,
    uninstall::{Places, installed_apps},
    updates::{AppUpdate, Status, UpdatePlaces, UpdateReport, check, report},
};

use crate::table::{ago, columns, notes, printable};

#[derive(Args)]
pub struct UpdatesArgs {
    /// Go online and ask for the newest versions: the App Store for each app from there,
    /// the update feeds that apps name, and Homebrew's list of all apps. Without this,
    /// Undust shows what the last check found
    #[arg(long)]
    online: bool,
    /// Print the list as JSON
    #[arg(long)]
    json: bool,
}

pub fn run(args: &UpdatesArgs, guard: &PathGuard) -> Result<String, Box<dyn Error>> {
    let apps = installed_apps(&Places::new(guard.home()), guard, &SystemSignatures);
    let places = UpdatePlaces::new(guard.home());
    let report = if args.online {
        check(&places, &apps, &Online::with_consent())
    } else {
        report(&places, &apps)
    };
    if args.json { crate::json(&report) } else { Ok(text(&report)) }
}

fn text(report: &UpdateReport) -> String {
    let mut out = String::new();
    let _ = match report.checked_at_unix_ms {
        Some(at) => writeln!(out, "Last checked online: {}\n", ago(at)),
        None => writeln!(out, "Undust has not looked for new versions yet.\n"),
    };
    let version = |update: &AppUpdate| {
        update
            .app
            .version
            .as_ref()
            .or(update.app.build.as_ref())
            .map_or("-".into(), |v| printable(v))
    };
    let available: Vec<_> = report
        .apps
        .iter()
        .filter_map(|update| match &update.status {
            Status::Available(latest) => Some((update, latest)),
            _ => None,
        })
        .collect();
    if report.checked_at_unix_ms.is_some() {
        let _ = writeln!(out, "Newer versions: {}", available.len());
    }
    for (update, latest) in available {
        let _ = writeln!(
            out,
            "  {}  {} -> {}  (says {})",
            printable(&update.app.name),
            version(update),
            printable(&latest.version),
            latest.source.label()
        );
        // Undust checked that these are safe to paste.
        if let Some(how) = latest.command.as_ref().or(latest.page.as_ref()) {
            let _ = writeln!(out, "      {}", printable(how));
        }
    }
    for (title, wanted) in [
        ("Up to date", (|s| matches!(s, Status::UpToDate(_))) as fn(&Status) -> bool),
        ("Not checked yet", |s| matches!(s, Status::NotChecked)),
        ("Made by Apple, not checked", |s| matches!(s, Status::MadeByApple)),
    ] {
        let rows: Vec<_> = report
            .apps
            .iter()
            .filter(|update| wanted(&update.status))
            .map(|update| vec![printable(&update.app.name), version(update)])
            .collect();
        if !rows.is_empty() {
            let _ = writeln!(out, "\n{title}: {}", rows.len());
            columns(&mut out, &rows);
        }
    }
    let unknown: Vec<_> = report
        .apps
        .iter()
        .filter_map(|update| match &update.status {
            Status::Unknown(why) => {
                Some(vec![printable(&update.app.name), version(update), printable(why)])
            }
            _ => None,
        })
        .collect();
    if !unknown.is_empty() {
        let _ = writeln!(out, "\nNobody could say: {}", unknown.len());
        columns(&mut out, &unknown);
    }
    out.push('\n');
    notes(&mut out, "Problems", report.problems.iter().map(|problem| printable(problem)));
    let gaps = report.gaps.iter().map(|gap| {
        format!("{} ({})", printable(&gap.path.display().to_string()), printable(&gap.problem))
    });
    notes(&mut out, "Undust could not look here", gaps);
    out.push_str("Undust only tells. It downloads and installs no app.\n");
    if report.checked_at_unix_ms.is_none() {
        out.push_str("Look for new versions with: undust updates --online\n");
    }
    out
}
