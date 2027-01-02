//! `undust purge`: what build tools leave in the user's projects.

use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fmt::Write,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use clap::Args;
use serde::Serialize;
use undust_core::{
    Catalog, Journal, PathGuard, SystemProbe, Tools, WalkOptions, Watch,
    access::OffLimits,
    action::SpaceReturns,
    full_disk_access,
    purge::{
        Artifact, Project, PurgeReport, PurgeResult, Purger, ResolvedRoots, Root, Roots, Stays,
        UnusedRoot,
    },
    system_trash,
};

use crate::{
    Output, ask,
    picked::parse_age,
    style::{Cell, Column, Style, Table, gb},
    table::{SPACE_NOTE, ago, journal_notes, notes, printable},
};

#[derive(Args)]
pub struct PurgeArgs {
    /// Also look into this folder (can be repeated). It is remembered with --remember, or
    /// when something is cleaned. Always looked into, if they are there: ~/code ~/Projects
    /// ~/Developer ~/src ~/work ~/dev ~/GitHub
    #[arg(long = "root", value_name = "FOLDER")]
    roots: Vec<PathBuf>,
    /// Look into the folders of --root from now on, also in a list
    #[arg(long, requires = "roots")]
    remember: bool,
    /// No longer look into this folder that you added with --root (can be repeated)
    #[arg(long = "forget-root", value_name = "FOLDER")]
    forget: Vec<PathBuf>,
    /// Only projects that were not used for this long can go, e.g. 30d, 6m or 1y. Newer ones
    /// are listed, and stay. 0d takes all
    #[arg(long, value_name = "AGE", default_value = "7d", value_parser = parse_min_age)]
    older_than: Duration,
    /// Choose from a list what moves to the Trash
    #[arg(long, conflicts_with_all = ["yes", "json"])]
    pick: bool,
    /// Move everything that can go to the Trash, without asking
    #[arg(long)]
    yes: bool,
    /// Only show what is there. This is the default
    #[arg(long, conflicts_with_all = ["yes", "pick"])]
    dry_run: bool,
    /// Print the list or the result as JSON
    #[arg(long)]
    json: bool,
}

fn parse_min_age(text: &str) -> Result<Duration, String> {
    if text == "0d" { Ok(Duration::ZERO) } else { parse_age(text) }
}

#[derive(Serialize)]
struct Versioned<T: Serialize> {
    report_version: u32,
    #[serde(flatten)]
    content: T,
}

fn json(content: impl Serialize) -> Result<String, Box<dyn Error>> {
    crate::json(&Versioned { report_version: 1, content })
}

/// `purge --json`.
#[derive(Serialize)]
struct Listed<'a> {
    roots: &'a ResolvedRoots,
    /// Folders that seem to hold projects, but are not looked into.
    suggested_roots: Vec<PathBuf>,
    /// Folders in `roots.used` that Undust found because none was known. They are only
    /// looked into: `--yes` takes nothing from them until they are added with `--root`.
    detected_roots: &'a [PathBuf],
    #[serde(flatten)]
    report: &'a PurgeReport,
    /// What `--yes` would move.
    ready: Total,
}

#[derive(Serialize)]
struct Total {
    artifacts: usize,
    reclaimable_bytes: u64,
}

/// `purge --json --yes`.
#[derive(Serialize)]
struct Moved<'a> {
    /// `None` if there was nothing to do.
    #[serde(flatten)]
    result: Option<&'a PurgeResult>,
    /// When `moved_bytes` are free again.
    space_returns: SpaceReturns,
}

pub fn run(args: &PurgeArgs, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    let roots = Roots::new(guard);
    for folder in &args.forget {
        roots.forget(&absolute(folder)?)?;
    }
    // A list changes nothing, not even the settings, unless the user says so.
    let remember = args.remember || args.yes || args.pick;
    let mut resolved = if remember {
        roots.add(&args.roots)?;
        roots.resolve()?
    } else {
        roots.resolve_with(&args.roots)?
    };
    // Found, not added: looked into for this list or for picking, never for --yes.
    let mut detected = Vec::new();
    if resolved.used.is_empty() && !args.yes {
        let found = roots.detected(&resolved.used);
        if !found.is_empty() && (!args.pick || ask::yes(&look_into(&found))?) {
            detected = found.iter().map(|root| root.path.clone()).collect();
            resolved.used = found;
        }
    }

    let catalog = Catalog::embedded()?;
    let trash = system_trash(guard.home());
    let tools = Tools::system(guard.home());
    let off_limits = OffLimits::new(full_disk_access(guard.home()), guard.home());
    let purger = Purger {
        catalog: &catalog,
        guard,
        probe: &SystemProbe,
        trash: &*trash,
        tools: &tools,
        walk: WalkOptions { off_limits, ..Default::default() },
    };
    let report = purger.find(&resolved.used, args.older_than, SystemTime::now())?;

    let picks = if args.yes {
        let found = if resolved.used.is_empty() { roots.suggest(&[]) } else { Vec::new() };
        if !found.is_empty() && !args.json {
            let found: Vec<_> = found.iter().map(|path| shown(path)).collect();
            let text = format!(
                "No folder with projects is known, and --yes only cleans in folders that you \
                 added.\nThese seem to hold projects: {}\nLook at them with 'undust purge', or \
                 add them with --root.\nNothing was changed.\n",
                found.join(", ")
            );
            return Ok(text.into());
        }
        let (count, bytes) = total(report.ready());
        if needs_confirmation(args, bytes, is_interactive())
            && !ask::yes(&format!(
                "This moves {} in {} to the Trash. Go on?",
                gb(bytes),
                folders(count)
            ))?
        {
            return Ok("Nothing was changed.\n".to_string().into());
        }
        paths(report.ready())
    } else if args.pick {
        match choose(&report)? {
            Choice::Move(paths) => paths,
            Choice::Nothing(text) => return Ok(text.into()),
        }
    } else {
        let suggested = roots.suggest(&resolved.used);
        let text = if args.json {
            let (artifacts, reclaimable_bytes) = total(report.ready());
            json(Listed {
                roots: &resolved,
                suggested_roots: suggested,
                detected_roots: &detected,
                report: &report,
                ready: Total { artifacts, reclaimable_bytes },
            })?
        } else {
            let added = roots.added()?;
            let unsaved: Vec<PathBuf> = if remember {
                Vec::new()
            } else {
                let real = args.roots.iter().filter_map(|root| fs::canonicalize(root).ok());
                real.filter(|root| !added.contains(root)).collect()
            };
            list(&resolved, &suggested, &detected, &unsaved, &report)
        };
        return Ok(text.into());
    };

    if picks.is_empty() {
        let text = if args.json {
            json(Moved { result: None, space_returns: SpaceReturns::WhenTrashIsEmptied })?
        } else {
            staying(&report) + "Nothing can go right now. Nothing was changed.\n"
        };
        return Ok(text.into());
    }
    let mut journal = Journal::open(guard.home())?;
    let result = purger.run(&report, &picks, &mut journal, &Watch::default())?;
    let text = if args.json {
        json(Moved { result: Some(&result), space_returns: SpaceReturns::WhenTrashIsEmptied })?
    } else {
        moved(&result) + &journal_notes(&journal)
    };
    Ok(Output { text, ok: result.is_ok() })
}

/// From this much on, `--yes` asks once more in a terminal.
const CONFIRM_ABOVE: u64 = 5_000_000_000;

/// A person in a terminal who did not name the folders gets one more question before a lot
/// goes. Scripts, `--json` and an explicit `--root` do not.
fn needs_confirmation(args: &PurgeArgs, bytes: u64, interactive: bool) -> bool {
    interactive && !args.json && args.roots.is_empty() && bytes > CONFIRM_ABOVE
}

fn is_interactive() -> bool {
    use std::io::IsTerminal;
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// Of a folder that may be gone.
fn absolute(folder: &Path) -> io::Result<PathBuf> {
    Ok(if folder.is_absolute() { folder.into() } else { env::current_dir()?.join(folder) })
}

fn paths<'a>(artifacts: impl Iterator<Item = &'a Artifact>) -> Vec<PathBuf> {
    artifacts.map(|artifact| artifact.path().into()).collect()
}

fn total<'a>(artifacts: impl Iterator<Item = &'a Artifact>) -> (usize, u64) {
    artifacts.fold((0, 0), |(n, bytes), a| (n + 1, bytes + a.reclaimable_bytes))
}

fn folders(n: usize) -> String {
    if n == 1 { "1 folder".into() } else { format!("{n} folders") }
}

fn shown(path: &Path) -> String {
    printable(&path.display().to_string())
}

/// Artifacts of a project that people want to see as one: `__pycache__` can be in hundreds
/// of its folders.
struct Group<'a> {
    project: &'a Project,
    artifacts: Vec<&'a Artifact>,
}

impl Group<'_> {
    fn name(&self) -> String {
        match self.artifacts.as_slice() {
            [one] => shown(one.path().strip_prefix(&self.project.path).unwrap_or(one.path())),
            many => format!("{} × {}", many[0].kind().name, many.len()),
        }
    }

    fn size(&self) -> String {
        gb(total(self.artifacts.iter().copied()).1)
    }

    fn stays(&self) -> Option<&Stays> {
        self.artifacts[0].stays.as_ref()
    }
}

/// By name and by why they stay, the largest first.
fn groups(project: &Project) -> Vec<Group<'_>> {
    let mut groups: BTreeMap<(&str, Option<String>), Vec<&Artifact>> = BTreeMap::new();
    for artifact in &project.artifacts {
        // Something that is shown because of itself is shown by itself.
        let name = if artifact.tier().is_actionable() {
            artifact.kind().name
        } else {
            artifact.path().to_str().unwrap_or_default()
        };
        let why = artifact.stays.as_ref().map(Stays::to_string);
        groups.entry((name, why)).or_default().push(artifact);
    }
    let mut groups: Vec<_> =
        groups.into_values().map(|artifacts| Group { project, artifacts }).collect();
    groups.sort_by_key(|group| std::cmp::Reverse(total(group.artifacts.iter().copied()).1));
    groups
}

fn last_used(project: &Project) -> String {
    project.last_used_unix_ms.map_or_else(|| "unknown".into(), ago)
}

fn look_into(found: &[Root]) -> String {
    let found: Vec<_> = found.iter().map(|root| shown(&root.path)).collect();
    format!(
        "No folder with projects is known. These seem to hold projects: {}\nLook into them this \
         time?",
        found.join(", ")
    )
}

fn list(
    roots: &ResolvedRoots,
    suggested: &[PathBuf],
    detected: &[PathBuf],
    unsaved: &[PathBuf],
    report: &PurgeReport,
) -> String {
    let mut out = String::new();
    if roots.used.is_empty() {
        out.push_str("No folder with projects is known. Add one with --root <folder>.\n\n");
    } else if !detected.is_empty() {
        let found: Vec<_> = detected.iter().map(|path| shown(path)).collect();
        let _ = writeln!(
            out,
            "No folder with projects is known, so Undust looked in those that seem to hold \
             them:\n{}\nTo look there every time, add them with --root.\n",
            found.join(", ")
        );
    } else {
        let used: Vec<_> = roots.used.iter().map(|root| shown(&root.path)).collect();
        let _ = writeln!(out, "Undust looked for projects in {}\n", used.join(", "));
    }
    if !report.projects.is_empty() {
        let style = Style::from_env();
        let mut table = Table::new(vec![
            Column::left("LAST USED"),
            Column::right("SIZE"),
            Column::flexible("PROJECT"),
        ]);
        table.indent = 1;
        for project in &report.projects {
            let all: u64 = project.artifacts.iter().map(|a| a.reclaimable_bytes).sum();
            table.row(vec![
                Cell::painted(last_used(project), "2"),
                Cell::painted(gb(all), "1"),
                Cell::painted(shown(&project.path), "1"),
            ]);
            for group in groups(project) {
                let why = group.stays().map_or_else(String::new, |why| {
                    format!("  [stays: {}]", printable(&why.to_string()))
                });
                table.row(vec![
                    Cell::default(),
                    group.size().into(),
                    format!("  {}{why}", group.name()).into(),
                ]);
            }
        }
        out.push_str(&table.render(style));
        out.push('\n');
    } else if !roots.used.is_empty() {
        out.push_str("No build artifacts.\n\n");
    }
    not_seen(&mut out, &roots.unused, suggested, report);

    let (n, bytes) = total(report.ready());
    let (all, all_bytes) = total(report.artifacts());
    if all > 0 {
        let ready = match (n, report.min_age_days) {
            (0, _) => "None can go now.".into(),
            (_, 0) => format!("{} with {} can go now.", folders(n), gb(bytes)),
            (_, days) => format!(
                "{} with {} can go now, of projects not used for {days} days.",
                folders(n),
                gb(bytes)
            ),
        };
        let _ = writeln!(out, "{} with {}. {ready}", folders(all), gb(all_bytes));
    }
    if !unsaved.is_empty() {
        let unsaved: Vec<_> = unsaved.iter().map(|path| shown(path)).collect();
        let _ = writeln!(
            out,
            "Not remembered: {}. Add --remember to look there every time.",
            unsaved.join(", ")
        );
    }
    if n > 0 {
        out.push_str(REBUILD_NOTE);
        out.push_str(SPACE_NOTE);
        out.push_str(if detected.is_empty() {
            "Choose with --pick, or move everything that can go with --yes.\n"
        } else {
            "Choose with --pick. --yes only cleans in folders that you added with --root.\n"
        });
    }
    out.push_str("Nothing was changed.\n");
    out
}

const REBUILD_NOTE: &str = "Tier 2: your tools make these again, but that takes time and often a \
                            download.\n";

/// What is missing from the list, and why.
fn not_seen(out: &mut String, unused: &[UnusedRoot], suggested: &[PathBuf], report: &PurgeReport) {
    let lines = unused
        .iter()
        .map(|root| format!("{}: {}", shown(&root.path), printable(&root.why.to_string())));
    notes(out, "Not looked into", lines);
    notes(
        out,
        "These seem to hold projects too. Add them with --root",
        suggested.iter().map(|path| shown(path)),
    );
    let gaps = report.unmeasured.iter();
    notes(out, "Not read", gaps.map(|gap| format!("{}: {}", shown(&gap.path), gap.reason.label())));
}

fn staying(report: &PurgeReport) -> String {
    let mut out = String::new();
    let lines: Vec<_> = report
        .projects
        .iter()
        .flat_map(groups)
        .filter_map(|group| {
            let why = printable(&group.stays()?.to_string());
            let project = shown(&group.project.path);
            Some(format!("{} in {project} ({}): {why}", group.name(), group.size()))
        })
        .collect();
    notes(&mut out, "Staying where it is", lines.into_iter());
    out
}

enum Choice {
    Move(Vec<PathBuf>),
    /// What to say instead.
    Nothing(String),
}

/// Shows a numbered list and asks. The end of the input means "nothing".
fn choose(report: &PurgeReport) -> Result<Choice, Box<dyn Error>> {
    let nothing = |start: &str| Ok(Choice::Nothing(format!("{start}Nothing was changed.\n")));
    let groups: Vec<Group> =
        report.projects.iter().flat_map(groups).filter(|group| group.stays().is_none()).collect();
    let stays = staying(report);
    if groups.is_empty() {
        return nothing(&format!("{stays}Nothing can go right now. "));
    }
    let mut out = stays;
    let mut table = Table::new(vec![
        Column::right(""),
        Column::right("SIZE"),
        Column::left("WHAT"),
        Column::left("LAST USED"),
        Column::flexible("PROJECT"),
    ]);
    table.indent = 1;
    for (group, n) in groups.iter().zip(1..) {
        let project = shown(&group.project.path);
        table.row(vec![
            n.to_string().into(),
            group.size().into(),
            group.name().into(),
            last_used(group.project).into(),
            project.into(),
        ]);
    }
    out.push_str(&table.render(Style::from_env()));
    out.push('\n');
    out.push_str(REBUILD_NOTE);

    let Some(numbers) = ask::which(&out, groups.len())? else { return nothing("") };
    let chosen: Vec<&Artifact> =
        numbers.iter().flat_map(|n| groups[n - 1].artifacts.iter().copied()).collect();
    let (n, bytes) = total(chosen.iter().copied());
    if ask::yes(&format!("Move {} with {} to the Trash?", folders(n), gb(bytes)))? {
        Ok(Choice::Move(paths(chosen.into_iter())))
    } else {
        nothing("")
    }
}

fn moved(result: &PurgeResult) -> String {
    let mut out = String::new();
    if result.moved.is_empty() {
        out.push_str("Nothing was moved.\n\n");
    } else {
        let title = format!("Moved {} to the Trash", gb(result.moved_bytes));
        let lines = result.moved.iter().map(|moved| {
            format!("{} ({})", printable(&moved.original_path), gb(moved.reclaimable_bytes))
        });
        notes(&mut out, &title, lines);
    }
    let stayed = result.stayed.iter().map(|stayed| {
        let why = printable(&stayed.why.to_string());
        format!("{} ({}): {why}", shown(&stayed.path), gb(stayed.reclaimable_bytes))
    });
    notes(&mut out, "Staying where it is", stayed);
    if let Some(stopped) = &result.stopped {
        let _ = writeln!(out, "Stopped early: {}.\n", printable(stopped));
    }
    if !result.moved.is_empty() {
        out.push_str(SPACE_NOTE);
        let _ = writeln!(out, "Put everything back with: undust undo {}", result.run_id);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minimum_age_can_be_none() {
        assert_eq!(parse_min_age("0d"), Ok(Duration::ZERO));
        assert_eq!(parse_min_age("90d"), Ok(Duration::from_secs(90 * 86_400)));
        assert!(parse_min_age("0w").is_err() && parse_min_age("soon").is_err());
    }

    #[test]
    fn a_lot_at_once_is_asked_for_only_in_a_terminal() {
        let args = |roots: Vec<PathBuf>, json: bool| PurgeArgs {
            roots,
            remember: false,
            forget: Vec::new(),
            older_than: Duration::ZERO,
            pick: false,
            yes: true,
            dry_run: false,
            json,
        };
        let plain = args(Vec::new(), false);
        assert!(needs_confirmation(&plain, CONFIRM_ABOVE + 1, true));
        assert!(!needs_confirmation(&plain, CONFIRM_ABOVE, true), "not above the limit");
        assert!(!needs_confirmation(&plain, u64::MAX, false), "scripts are not asked");
        assert!(!needs_confirmation(&args(Vec::new(), true), u64::MAX, true), "--json");
        assert!(!needs_confirmation(&args(vec!["code".into()], false), u64::MAX, true), "--root");
    }
}
