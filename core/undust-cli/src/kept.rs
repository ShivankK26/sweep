//! `undust kept`: sizes of what Undust never cleans, and what the user can do instead.

use std::{error::Error, fmt::Write};

use clap::Args;
use serde::Serialize;
use undust_core::{
    FullDiskAccess, InUse, PathGuard, SystemProbe, Tier, UnmeasuredReason, WalkOptions,
    full_disk_access,
    kept::{KeptPlace, KeptPlaces},
};

use crate::table::{ago, hedged_size, printable};

/// Compiled graphics programs are in one folder for each app.
const MAX_PATHS: usize = 3;

#[derive(Args)]
pub struct KeptArgs {
    /// Print the list as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct Report {
    report_version: u32,
    full_disk_access: FullDiskAccess,
    /// The largest first. One can be a part of another, so there is no total.
    places: Vec<KeptPlace>,
}

pub fn run(args: &KeptArgs, guard: &PathGuard) -> Result<String, Box<dyn Error>> {
    let access = full_disk_access(guard.home());
    let places = KeptPlaces::new(guard.home(), access)
        .look(&SystemProbe, &WalkOptions::default())
        .map_err(|_| "the scan was cancelled")?;
    let report = Report { report_version: 1, full_disk_access: access, places };
    if args.json { crate::json(&report) } else { Ok(text(&report)) }
}

fn text(report: &Report) -> String {
    let mut out = String::from(
        "What Undust never cleans, with its size. One can be a part of another, so do not add \
         them up.\n",
    );
    if report.places.is_empty() {
        out.push_str("\nNothing of it is on this computer.\n");
    }
    for place in &report.places {
        let _ = writeln!(out, "\n{}: {}", place.name, how_large(place));
        for path in place.paths.iter().take(MAX_PATHS) {
            let _ = writeln!(out, "      {}", printable(&path.display().to_string()));
        }
        if place.paths.len() > MAX_PATHS {
            let _ = writeln!(out, "      … and {} more, see --json", place.paths.len() - MAX_PATHS);
        }
        let _ = writeln!(out, "      {}", place.explanation);
        let _ = writeln!(out, "      Instead: {}", place.instead);
    }
    if report.places.iter().any(|p| p.problem == Some(UnmeasuredReason::NeedsFullDiskAccess)) {
        out.push_str("\nSome need Full Disk Access, see 'undust doctor'.\n");
    }
    out.push_str("\nNothing was changed.\n");
    out
}

/// For example "≥ 1.2 GB, personal, changed today, in use (Messages is using it)".
fn how_large(place: &KeptPlace) -> String {
    let mut parts = vec![match place.problem {
        Some(why) if place.files == 0 => why.label().into(),
        why => hedged_size(place.reclaimable_bytes, why.is_none(), false),
    }];
    if place.tier == Tier::Personal {
        parts.push("personal".into());
    }
    parts.extend(place.changed_unix_ms.map(|time| format!("changed {}", ago(time))));
    if let InUse::Yes { evidence } = &place.in_use {
        parts.push(printable(evidence));
    }
    parts.join(", ")
}
