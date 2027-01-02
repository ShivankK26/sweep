//! `undust installers`: disk images, packages and the like in the download folders.

use std::{
    error::Error,
    fmt::Write,
    path::{Path, PathBuf},
};

use clap::Args;
use serde::Serialize;
use undust_core::{
    Catalog, Journal, PathGuard, SystemProbe, Tier, Tools, WalkOptions, Watch,
    access::OffLimits,
    action::SpaceReturns,
    full_disk_access,
    installers::{
        Installed, InstalledPlaces, Installer, InstallerFinder, InstallerReport, InstallerResult,
        SystemInstallerProbe,
    },
    system_trash,
};

use crate::{
    Output, ask, cleanable_tier,
    table::{SPACE_NOTE, ago, columns, journal_notes, notes, printable, size},
};

#[derive(Args)]
pub struct InstallersArgs {
    /// Choose from a list what moves to the Trash
    #[arg(long)]
    clean: bool,
    /// Together with --clean: do not ask. Takes what is installed already (tier 1), or what
    /// --tier or --pick say
    #[arg(long, requires = "clean")]
    yes: bool,
    /// Together with --clean: only this tier, 1 or 2 (can be repeated)
    #[arg(long = "tier", value_name = "N", requires = "clean", value_parser = cleanable_tier)]
    tiers: Vec<Tier>,
    /// Together with --clean: only this file (can be repeated)
    #[arg(long = "pick", value_name = "FILE", requires = "clean", conflicts_with = "tiers")]
    picks: Vec<PathBuf>,
    /// Only show what is there. This is the default
    #[arg(long, conflicts_with = "clean")]
    dry_run: bool,
    /// Print the list or the result as JSON
    #[arg(long)]
    json: bool,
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

/// `installers --json`.
#[derive(Serialize)]
struct Listed<'a> {
    #[serde(flatten)]
    report: &'a InstallerReport,
    /// What could go right now, by tier.
    ready: Vec<Total>,
}

#[derive(Serialize)]
struct Total {
    tier: Tier,
    installers: usize,
    reclaimable_bytes: u64,
}

impl Total {
    fn of<'a>(tier: Tier, installers: impl Iterator<Item = &'a Installer>) -> Self {
        let (installers, reclaimable_bytes) = total(installers.filter(|i| i.tier() == tier));
        Self { tier, installers, reclaimable_bytes }
    }
}

/// `installers --clean --yes --json`.
#[derive(Serialize)]
struct Moved<'a> {
    /// `None` if there was nothing to do.
    #[serde(flatten)]
    result: Option<&'a InstallerResult>,
    /// When `moved_bytes` are free again.
    space_returns: SpaceReturns,
}

pub fn run(args: &InstallersArgs, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    if args.clean && args.json && !args.yes {
        return Err("--json cannot ask you anything, so --clean needs --yes with it".into());
    }
    let catalog = Catalog::embedded()?;
    let trash = system_trash(guard.home());
    let tools = Tools::system(guard.home());
    let off_limits = OffLimits::new(full_disk_access(guard.home()), guard.home());
    let finder = InstallerFinder {
        catalog: &catalog,
        guard,
        probe: &SystemProbe,
        images: &SystemInstallerProbe(&tools),
        trash: &*trash,
        installed: InstalledPlaces::system(guard.home()),
        walk: WalkOptions { off_limits, ..Default::default() },
        // `/Users/Shared` next to `/Users/<name>`. A home folder elsewhere has none.
        users_shared: guard.home().parent().map(|users| users.join("Shared")).unwrap_or_default(),
    };
    let report = finder.find()?;
    if !args.clean {
        let ready = [Tier::Safest, Tier::CheckFirst].map(|tier| Total::of(tier, report.ready()));
        let text = if args.json {
            json(Listed { report: &report, ready: ready.into() })?
        } else {
            list(&report)
        };
        return Ok(text.into());
    }

    let picks = if args.picks.is_empty() {
        let is_wanted = |installer: &&Installer| match (args.tiers.is_empty(), args.yes) {
            (false, _) => args.tiers.contains(&installer.tier()),
            (true, true) => installer.tier().may_preselect(),
            (true, false) => true,
        };
        report.ready().filter(is_wanted).collect()
    } else {
        named(&args.picks, &report)?
    };
    if picks.is_empty() {
        let text = if args.json {
            json(Moved { result: None, space_returns: SpaceReturns::WhenTrashIsEmptied })?
        } else {
            staying(&report) + "Nothing can go right now. Nothing was changed.\n"
        };
        return Ok(text.into());
    }
    let picks = if args.yes {
        picks
    } else {
        let chosen = choose(&report, picks, args.picks.is_empty())?;
        if chosen.is_empty() {
            return Ok("Nothing was changed.\n".to_string().into());
        }
        chosen
    };

    let paths: Vec<_> = picks.iter().map(|installer| installer.path().to_path_buf()).collect();
    let mut journal = Journal::open(guard.home())?;
    let result = finder.run(&report, &paths, &mut journal, &Watch::default())?;
    let text = if args.json {
        json(Moved { result: Some(&result), space_returns: SpaceReturns::WhenTrashIsEmptied })?
    } else {
        moved(&result) + &journal_notes(&journal)
    };
    Ok(Output { text, ok: result.is_ok() })
}

/// The installers that the user named. One that is not in the list, or has to stay, is an
/// error, and then none of them goes.
fn named<'a>(
    paths: &[PathBuf],
    report: &'a InstallerReport,
) -> Result<Vec<&'a Installer>, Box<dyn Error>> {
    let mut found: Vec<&Installer> = Vec::new();
    for path in paths {
        // Only the folder: a link is not the file it leads to.
        let whole = std::path::absolute(path)?;
        let real = whole.parent().and_then(|folder| folder.canonicalize().ok());
        let real = real.zip(whole.file_name()).map(|(folder, name)| folder.join(name));
        let installer = report.installers.iter().find(|i| Some(i.path()) == real.as_deref());
        let installer = installer.ok_or_else(|| {
            format!("{} is not in the list of 'undust installers'", printable(&shown(path)))
        })?;
        if let Some(why) = &installer.stays {
            return Err(format!("{} stays: {}", shown(path), printable(&why.to_string())).into());
        }
        if !found.iter().any(|other| other.path() == installer.path()) {
            found.push(installer);
        }
    }
    Ok(found)
}

fn total<'a>(installers: impl Iterator<Item = &'a Installer>) -> (usize, u64) {
    installers.fold((0, 0), |(n, bytes), i| (n + 1, bytes + i.reclaimable_bytes))
}

fn count(n: usize) -> String {
    if n == 1 { "1 installer".into() } else { format!("{n} installers") }
}

fn shown(path: &Path) -> String {
    printable(&path.display().to_string())
}

fn last_used(installer: &Installer) -> String {
    installer.last_used_unix_ms.map_or_else(|| "unknown".into(), ago)
}

/// Whether this Mac has it, in a few words.
fn installed(installer: &Installer) -> String {
    printable(&match &installer.installed {
        Installed::Yes { what, .. } => format!("installed: {what}"),
        Installed::Older { what } => format!("only an older one is installed: {what}"),
        Installed::No { what } => format!("not installed: {what}"),
        Installed::Unknown { reason } => format!("not known to be installed: {reason}"),
    })
}

fn list(report: &InstallerReport) -> String {
    let mut out = String::new();
    let folders: Vec<_> = report.folders.iter().map(|folder| shown(folder)).collect();
    if folders.is_empty() {
        out.push_str("None of the download folders is there.\n\n");
    } else {
        let _ = writeln!(out, "Undust looked for installers in {}\n", folders.join(", "));
        if report.installers.is_empty() {
            out.push_str("No installers.\n\n");
        }
    }
    for tier in Tier::ALL {
        let of_tier = || report.installers.iter().filter(|installer| installer.tier() == tier);
        let (n, bytes) = total(of_tier());
        if n == 0 {
            continue;
        }
        let _ = writeln!(
            out,
            "Tier {}, {}: {} with {}",
            tier.number(),
            tier.label(),
            count(n),
            size(bytes)
        );
        let mut rows = vec![["KIND", "SIZE", "LAST USED", "FILE"].map(String::from).to_vec()];
        for installer in of_tier() {
            rows.push(vec![
                installer.kind.label().into(),
                size(installer.reclaimable_bytes),
                last_used(installer),
                shown(installer.path()),
            ]);
            let mut detail =
                |text: String| rows.push(vec![String::new(), String::new(), String::new(), text]);
            detail(format!("  {}", installed(installer)));
            if let Some(why) = &installer.stays {
                detail(format!("  stays: {}", printable(&why.to_string())));
            }
        }
        columns(&mut out, &rows);
        out.push('\n');
    }
    let gaps = report.unmeasured.iter();
    notes(&mut out, "Not read", gaps.map(|g| format!("{}: {}", shown(&g.path), g.reason.label())));

    let ready = |tier| total(report.ready().filter(move |i| i.tier() == tier));
    let (safe, check) = (ready(Tier::Safest), ready(Tier::CheckFirst));
    if safe.0 + check.0 > 0 {
        let _ = writeln!(
            out,
            "Could go now: {} with {} that you have installed, and {} with {} to check first.",
            count(safe.0),
            size(safe.1),
            check.0,
            size(check.1)
        );
        out.push_str(SPACE_NOTE);
        out.push_str("Choose with --clean. --clean --yes takes tier 1 without asking.\n");
    }
    out.push_str("Nothing was changed.\n");
    out
}

fn staying(report: &InstallerReport) -> String {
    let mut out = String::new();
    let lines: Vec<_> = report
        .installers
        .iter()
        .filter_map(|installer| {
            let why = printable(&installer.stays.as_ref()?.to_string());
            let bytes = size(installer.reclaimable_bytes);
            Some(format!("{} ({bytes}): {why}", shown(installer.path())))
        })
        .collect();
    notes(&mut out, "Staying where it is", lines.into_iter());
    out
}

/// Shows what can go and asks. With `from_list` the user picks by number first. Nothing means
/// that the user does not want any.
fn choose<'a>(
    report: &InstallerReport,
    ready: Vec<&'a Installer>,
    from_list: bool,
) -> Result<Vec<&'a Installer>, Box<dyn Error>> {
    let mut out = staying(report);
    let mut rows = vec![["", "SIZE", "TIER", "LAST USED", "FILE"].map(String::from).to_vec()];
    for (installer, n) in ready.iter().zip(1..) {
        rows.push(vec![
            n.to_string(),
            size(installer.reclaimable_bytes),
            installer.tier().number().to_string(),
            last_used(installer),
            shown(installer.path()),
        ]);
        let mut detail = vec![String::new(); 4];
        detail.push(format!("  {}", installed(installer)));
        rows.push(detail);
    }
    columns(&mut out, &rows);
    out.push('\n');
    let chosen: Vec<_> = if from_list {
        let Some(numbers) = ask::which(&out, ready.len())? else { return Ok(Vec::new()) };
        numbers.iter().map(|n| ready[n - 1]).collect()
    } else {
        crate::print(&out)?;
        ready
    };
    let synced: Vec<_> = report
        .synced_by_icloud
        .iter()
        .filter(|folder| chosen.iter().any(|installer| installer.path().starts_with(folder)))
        .map(|folder| shown(folder))
        .collect();
    let (n, bytes) = total(chosen.iter().copied());
    let mut question = String::new();
    if !synced.is_empty() {
        let _ = writeln!(
            question,
            "iCloud Drive seems to sync {}. What goes to the Trash from there also disappears \
             from your other devices.",
            synced.join(" and ")
        );
    }
    let _ = write!(question, "Move {} with {} to the Trash?", count(n), size(bytes));
    Ok(if ask::yes(&question)? { chosen } else { Vec::new() })
}

fn moved(result: &InstallerResult) -> String {
    let mut out = String::new();
    if result.moved.is_empty() {
        out.push_str("Nothing was moved.\n\n");
    } else {
        let moved = count(result.moved.len());
        let title = format!("Moved {moved} with {} to the Trash", size(result.moved_bytes));
        let lines = result.moved.iter().map(|moved| {
            format!("{} ({})", printable(&moved.original_path), size(moved.reclaimable_bytes))
        });
        notes(&mut out, &title, lines);
    }
    let stayed = result.stayed.iter().map(|stayed| {
        let why = printable(&stayed.why.to_string());
        format!("{} ({}): {why}", shown(&stayed.path), size(stayed.reclaimable_bytes))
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
