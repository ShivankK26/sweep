//! `undust dupes` and `undust large`: the user's own files, and moving picked ones.

use std::{error::Error, fmt::Write, path::PathBuf, time::Duration};

use clap::Args;
use serde::Serialize;
use undust_core::{
    Catalog, Journal, PathGuard, SystemProbe, WalkOptions, Watch,
    access::OffLimits,
    action::SpaceReturns,
    full_disk_access,
    picked::{
        DuplicateGroup, DuplicateOptions, DuplicateReport, Keep, LargeOptions, LargeReport,
        PickPlan, PickReport, PickedTrash, Places, UsedBasis, find_duplicates, find_large,
    },
    system_trash,
};

use crate::{
    Output,
    table::{SPACE_NOTE, ago, columns, journal_notes, notes, printable, size, skipped},
};

#[derive(Args)]
pub struct DupesArgs {
    /// Folders to look into: your home folder, folders in it, or other disks
    #[arg(required = true, value_name = "FOLDER")]
    folders: Vec<PathBuf>,
    /// Ignore smaller files, e.g. 500kB, 10MB or 1GB
    #[arg(long, value_name = "SIZE", default_value = "1MB", value_parser = parse_size)]
    min_size: u64,
    /// Select every copy except the newest or the oldest one
    #[arg(long, value_name = "WHICH", conflicts_with = "keep_in")]
    keep: Option<KeepArg>,
    /// Select every copy outside of this folder, if there is one inside
    #[arg(long, value_name = "FOLDER")]
    keep_in: Option<PathBuf>,
    /// Select this file (can be repeated)
    #[arg(long = "pick", value_name = "FILE", conflicts_with_all = ["keep", "keep_in"])]
    picks: Vec<PathBuf>,
    /// Not available yet: also find images that look alike
    #[arg(long, hide = true)]
    similar_images: bool,
    #[command(flatten)]
    action: Action,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum KeepArg {
    Newest,
    Oldest,
}

#[derive(Args)]
pub struct LargeArgs {
    /// Folders to look into: your home folder, folders in it, or other disks
    #[arg(required = true, value_name = "FOLDER")]
    folders: Vec<PathBuf>,
    /// Ignore smaller files, e.g. 500kB, 10MB or 1GB [default: 100MB, or 1MB with
    /// --older-than]
    #[arg(long, value_name = "SIZE", value_parser = parse_size)]
    min_size: Option<u64>,
    /// Only files that were not used for this long, e.g. 90d, 6m or 1y
    #[arg(long, value_name = "AGE", value_parser = parse_age)]
    older_than: Option<Duration>,
    /// List at most this many
    #[arg(long, value_name = "N", default_value_t = 100,
          value_parser = clap::value_parser!(u32).range(1..))]
    top: u32,
    /// Select this file (can be repeated)
    #[arg(long = "pick", value_name = "FILE")]
    picks: Vec<PathBuf>,
    #[command(flatten)]
    action: Action,
}

#[derive(Args)]
struct Action {
    /// Really move the selected files to the Trash
    #[arg(long)]
    yes: bool,
    /// Only show what would happen. This is the default
    #[arg(long, conflicts_with = "yes")]
    dry_run: bool,
    /// Print the list, the preview or the result as JSON
    #[arg(long)]
    json: bool,
}

/// Decimal units, like Finder. A number alone means bytes.
pub fn parse_size(text: &str) -> Result<u64, String> {
    let digits = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let (number, unit) = text.split_at(digits);
    let factor = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.0,
        "k" | "kb" => 1e3,
        "m" | "mb" => 1e6,
        "g" | "gb" => 1e9,
        "t" | "tb" => 1e12,
        _ => return Err("use a number with B, kB, MB, GB or TB".into()),
    };
    let bytes = number.parse::<f64>().map_err(|e| e.to_string())? * factor;
    // Far more than any disk, and still exact enough.
    if (0.0..=1e18).contains(&bytes) { Ok(bytes as u64) } else { Err("that is too much".into()) }
}

/// A month counts as 30 days and a year as 365.
pub fn parse_age(text: &str) -> Result<Duration, String> {
    let help = "use a number with d, w, m or y, for days, weeks, months or years";
    let unit = text.chars().last().ok_or(help)?;
    let days = match unit {
        'd' => 1,
        'w' => 7,
        'm' => 30,
        'y' => 365,
        _ => return Err(help.into()),
    };
    let number: u64 = text[..text.len() - 1].parse().map_err(|_| help)?;
    if number == 0 || number > 100_000 {
        return Err("that is not a sensible age".into());
    }
    Ok(Duration::from_secs(number * days * 86_400))
}

#[derive(Serialize)]
struct Versioned<T: Serialize> {
    report_version: u32,
    #[serde(flatten)]
    content: T,
}

#[derive(Serialize)]
struct Moved<'a> {
    #[serde(flatten)]
    report: &'a PickReport,
    /// When `moved_bytes` are free again.
    space_returns: SpaceReturns,
}

fn json(content: impl Serialize) -> Result<String, Box<dyn Error>> {
    crate::json(&Versioned { report_version: 1, content })
}

fn walk_options(guard: &PathGuard) -> WalkOptions {
    let off_limits = OffLimits::new(full_disk_access(guard.home()), guard.home());
    WalkOptions { off_limits, ..Default::default() }
}

/// The lists have real paths, so a file has to be written the same way.
fn real_paths(picks: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let real = |path: &PathBuf| {
        let name = path.file_name().ok_or_else(|| format!("{} is no file", path.display()))?;
        let folder = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => ".".as_ref(),
        };
        // The file itself is not resolved: a link to it is something else.
        let folder = folder.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(folder.join(name))
    };
    picks.iter().map(real).collect()
}

pub fn dupes(args: DupesArgs, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    if args.similar_images {
        return Err("Undust cannot find similar images yet, only files that are equal".into());
    }
    let keep = match (args.keep, args.keep_in) {
        (Some(KeepArg::Newest), _) => Some(Keep::Newest),
        (Some(KeepArg::Oldest), _) => Some(Keep::Oldest),
        (None, Some(folder)) => Some(Keep::InFolder(
            folder.canonicalize().map_err(|e| format!("{}: {e}", folder.display()))?,
        )),
        (None, None) => None,
    };
    let selects = keep.is_some() || !args.picks.is_empty();
    if args.action.yes && !selects {
        return Err("say which copies may go, with --keep, --keep-in or --pick. \
                    Nothing was moved"
            .into());
    }
    let picks = real_paths(&args.picks)?;
    let catalog = Catalog::embedded()?;
    let walk = walk_options(guard);
    let options = DuplicateOptions {
        folders: args.folders,
        min_bytes: args.min_size,
        walk: walk.clone(),
        ..Default::default()
    };
    let report = find_duplicates(guard, &catalog, &options)?;
    if !selects {
        let text = if args.action.json { json(&report)? } else { list_duplicates(&report) };
        return Ok(text.into());
    }
    let paths = match &keep {
        Some(keep) => report.suggest(keep).into_iter().map(PathBuf::from).collect(),
        None => picks,
    };
    act(guard, &catalog, walk, &args.action, &report.places, &paths, |mover, paths| {
        mover.plan_duplicates(&report, paths)
    })
}

pub fn large(args: LargeArgs, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    if args.action.yes && args.picks.is_empty() {
        return Err("say which files may go, with --pick. Nothing was moved".into());
    }
    let paths = real_paths(&args.picks)?;
    let default_size = if args.older_than.is_some() { 1_000_000 } else { 100_000_000 };
    let catalog = Catalog::embedded()?;
    let walk = walk_options(guard);
    let options = LargeOptions {
        folders: args.folders,
        min_bytes: args.min_size.unwrap_or(default_size),
        unused_for: args.older_than,
        // A picked file may be further down the list.
        limit: if paths.is_empty() { args.top as usize } else { usize::MAX },
        walk: walk.clone(),
    };
    let report = find_large(guard, &catalog, &options)?;
    if paths.is_empty() {
        let text = if args.action.json { json(&report)? } else { list_large(&report) };
        return Ok(text.into());
    }
    act(guard, &catalog, walk, &args.action, &report.places, &paths, |mover, paths| {
        mover.plan_large(&report, paths)
    })
}

/// Shows what would move, or moves it.
fn act(
    guard: &PathGuard,
    catalog: &Catalog,
    walk: WalkOptions,
    action: &Action,
    places: &Places,
    paths: &[PathBuf],
    plan: impl FnOnce(&PickedTrash, &[PathBuf]) -> Result<PickPlan, undust_core::picked::PickError>,
) -> Result<Output, Box<dyn Error>> {
    if paths.is_empty() {
        // Only possible with --keep and --keep-in, and no reason to fail.
        let text = if action.json {
            json(serde_json::json!({ "files": [], "moved": [], "skipped": [] }))?
        } else {
            "There are no copies to select. Nothing was changed.\n".into()
        };
        return Ok(text.into());
    }
    let trash = system_trash(guard.home());
    let mover = PickedTrash { catalog, guard, probe: &SystemProbe, trash: &*trash, walk };
    let plan = plan(&mover, paths)?;
    if !action.yes {
        let text = if action.json { json(&plan)? } else { preview(&plan, places) };
        return Ok(text.into());
    }
    let mut journal = Journal::open(guard.home())?;
    let report = mover.run(plan, &mut journal, &Watch::default())?;
    let text = if action.json {
        json(Moved { report: &report, space_returns: SpaceReturns::WhenTrashIsEmptied })?
    } else {
        result(&report) + &journal_notes(&journal)
    };
    Ok(Output { text, ok: report.is_ok() })
}

fn files(n: u64) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

fn list_duplicates(report: &DuplicateReport) -> String {
    let mut out = looked_at(&report.places);
    if report.groups.is_empty() {
        out.push_str("No duplicates.\n");
    } else {
        let extra: usize = report.groups.iter().map(|group| group.files.len()).sum();
        let _ = writeln!(
            out,
            "{} in {} group(s) of equal files. At least {} come back if one copy of each stays.",
            files(extra as u64),
            report.groups.len(),
            size(report.reclaimable_bytes)
        );
    }
    for group in &report.groups {
        one_group(&mut out, group);
    }
    if report.sharing_already > 0 {
        let _ = writeln!(
            out,
            "\n{} more group(s) share their storage already, as clones or hard links. Removing \
             those gives nothing back.",
            report.sharing_already
        );
    }
    out.push('\n');
    left_out(&mut out, &report.places);
    if !report.groups.is_empty() {
        out.push_str(
            "Preview a selection with --keep newest, --keep oldest, --keep-in <folder> or \
             --pick <file>.\n",
        );
    }
    out.push_str("Nothing was changed.\n");
    out
}

fn one_group(out: &mut String, group: &DuplicateGroup) {
    let _ = writeln!(
        out,
        "\n  {} × {}, {} to gain",
        group.files.len(),
        size(group.logical_bytes),
        size(group.reclaimable_bytes)
    );
    let mut rows = Vec::new();
    for duplicate in &group.files {
        let shares = group.files.iter().filter(|other| other.copy == duplicate.copy).count() > 1;
        let mut note = String::new();
        if shares {
            let _ = write!(note, "  [shares storage: copy {}]", duplicate.copy + 1);
        }
        if let Some(why) = &duplicate.file.kept_because {
            let _ = write!(note, "  [stays: {}]", printable(&why.to_string()));
        }
        rows.push(vec![
            "  ".into(),
            duplicate.file.modified_unix_ms.map_or_else(|| "unknown".into(), ago),
            printable(&duplicate.file.path.display().to_string()) + &note,
        ]);
    }
    columns(out, &rows);
}

fn list_large(report: &LargeReport) -> String {
    let mut out = looked_at(&report.places);
    let age = report
        .unused_for_days
        .map_or_else(String::new, |days| format!(", not used for {days} days"));
    let _ = writeln!(
        out,
        "{} of {} or more{age}: {} on the disk",
        files(report.matching_files),
        size(report.places.min_bytes),
        size(report.matching_bytes)
    );
    if !report.files.is_empty() {
        let header = ["SIZE", "FREES", "LAST SIGN OF USE", "FILE"];
        let mut rows = vec![header.map(String::from).to_vec()];
        rows.extend(report.files.iter().map(|large| {
            let kept = large.file.kept_because.as_ref();
            let kept = kept.map_or_else(String::new, |why| {
                format!("  [stays: {}]", printable(&why.to_string()))
            });
            vec![
                size(large.file.allocated_bytes),
                size(large.file.reclaimable_bytes),
                used(large.last_used_unix_ms, large.used_basis),
                printable(&large.file.path.display().to_string()) + &kept,
            ]
        }));
        out.push('\n');
        columns(&mut out, &rows);
        let more = report.matching_files - report.files.len() as u64;
        if more > 0 {
            let _ = writeln!(out, "  … and {} more. Show them with --top.", files(more));
        }
    }
    out.push('\n');
    left_out(&mut out, &report.places);
    if !report.files.is_empty() {
        out.push_str(
            "macOS does not note every use, so 'changed' or 'added' means that nothing newer is \
             known. 'read' can also be a backup.\n\
             Preview moving a file with --pick <file>.\n",
        );
    }
    out.push_str("Nothing was changed.\n");
    out
}

fn used(at: Option<u64>, basis: UsedBasis) -> String {
    let Some(at) = at else { return "unknown".into() };
    let what = match basis {
        UsedBasis::Opened => "opened",
        UsedBasis::Read => "read",
        UsedBasis::Added => "added",
        UsedBasis::Changed => "changed",
    };
    format!("{what} {}", ago(at))
}

fn looked_at(places: &Places) -> String {
    let folders: Vec<_> =
        places.folders.iter().map(|f| printable(&f.display().to_string())).collect();
    format!("Undust looked at {} (read-only)\n\n", folders.join(", "))
}

/// What is missing from a list, and why.
fn left_out(out: &mut String, places: &Places) {
    let shown = |path: &PathBuf| printable(&path.display().to_string());
    notes(
        out,
        "Not looked into, because programs or apps manage them",
        places.left_out.iter().map(shown),
    );
    let gaps = places.unmeasured.iter();
    notes(out, "Not read", gaps.map(|gap| format!("{}: {}", shown(&gap.path), gap.reason.label())));
    if places.cloud_only > 0 {
        let _ = writeln!(
            out,
            "{} left out that are only in the cloud. Reading them would download them.\n",
            files(places.cloud_only)
        );
    }
}

fn preview(plan: &PickPlan, places: &Places) -> String {
    let mut out = String::from("Preview: nothing was changed.\n\n");
    if plan.files().is_empty() {
        out.push_str("Nothing would be moved.\n\n");
    } else {
        let _ = writeln!(
            out,
            "Would move {} to the Trash, {} come back once you empty it:\n",
            files(plan.files().len() as u64),
            size(plan.reclaimable_bytes)
        );
        for planned in plan.files() {
            let _ = writeln!(out, "  {}", printable(&planned.path().display().to_string()));
            if let Some(copy) = &planned.staying_copy {
                let _ =
                    writeln!(out, "    a copy stays: {}", printable(&copy.display().to_string()));
            }
        }
        out.push('\n');
    }
    skipped(&mut out, &plan.skipped);
    let synced: Vec<_> = places
        .synced_by_icloud
        .iter()
        .filter(|folder| plan.files().iter().any(|planned| planned.path().starts_with(folder)))
        .map(|folder| printable(&folder.display().to_string()))
        .collect();
    if !synced.is_empty() {
        let _ = writeln!(
            out,
            "iCloud Drive seems to sync {}. What goes to the Trash from there also disappears \
             from your other devices.\n",
            synced.join(" and ")
        );
    }
    if plan.files().iter().any(|planned| planned.staying_copy.is_some()) {
        out.push_str("A program or project may need its copy exactly where it is.\n");
    }
    if !plan.files().is_empty() {
        out.push_str(SPACE_NOTE);
        out.push_str("Add --yes to move them. 'undust undo last' puts them back.\n");
    }
    out
}

fn result(report: &PickReport) -> String {
    let mut out = format!("Moved {} to the Trash.\n", files(report.moved.len() as u64));
    for moved in &report.moved {
        let _ = writeln!(out, "  {}", printable(&moved.original_path));
    }
    out.push('\n');
    skipped(&mut out, &report.skipped);
    if let Some(stopped) = &report.stopped {
        let _ = writeln!(out, "Stopped early: {}\n", printable(stopped));
    }
    if !report.moved.is_empty() {
        let _ = writeln!(
            out,
            "{} wait 7 days in Undust's quarantine, then go on to the Trash.\n\
             The space returns once you empty the Trash. Sooner: undust quarantine --release",
            size(report.moved_bytes)
        );
        let _ =
            writeln!(out, "Put everything back with: undust undo {}", printable(&report.run_id));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_ages_are_read_like_people_write_them() {
        for (text, bytes) in [
            ("0", 0),
            ("1500", 1500),
            ("1.5kB", 1500),
            ("10 MB", 10_000_000),
            ("2g", 2_000_000_000),
        ] {
            assert_eq!(parse_size(text), Ok(bytes), "{text}");
        }
        for text in ["", "MB", "-1", "1 MiB", "1..2", "9999999999TB", "nan", "inf"] {
            assert!(parse_size(text).is_err(), "{text}");
        }
        let days = |text| parse_age(text).map(|age| age.as_secs() / 86_400);
        assert_eq!([days("10d"), days("2w"), days("6m"), days("1y")], [10, 14, 180, 365].map(Ok));
        for text in ["", "d", "6", "0d", "-1d", "1h", "1é", "99999999999999999999y"] {
            assert!(parse_age(text).is_err(), "{text}");
        }
    }
}
