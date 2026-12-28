//! What the screens ask of sweep-core. Every list and every move is the same call as in the
//! command of the same name, so the path guard, the tiers, the check for files in use and the
//! journal apply as they do there. Nothing here decides on its own what may go.

use std::{error::Error, path::PathBuf};

use clap::{Args, Command, FromArgMatches};
use sweep_core::{
    Catalog, Cleaner, Journal, PathGuard, SmartScan, StepProgress, SystemProbe, SystemSignatures,
    Tools, Trash, Uninstaller, WalkOptions, Watch,
    access::OffLimits,
    full_disk_access,
    installers::{InstalledPlaces, InstallerFinder, InstallerReport, SystemInstallerProbe},
    optimize,
    purge::{PurgeReport, Purger, Roots},
    system_trash,
    uninstall::{AppList, Blocked, Places, Selection, SystemRegistry},
};

use super::pick::{Mode, PickList, Row};
use crate::{home_guard, scan_options, table::printable};

/// The lists that can lead to a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Clean,
    Purge,
    Installers,
    Uninstall,
    Optimize,
}

/// Something that takes a while, for another thread.
pub enum Job {
    List(Kind, StepProgress),
    /// The leftovers of the app at this place in the list.
    Leftovers(AppList, usize),
    Apply(Held, Vec<String>, Watch),
    Report,
    Lens,
    Memory,
}

/// What a list was made from, needed again to move what the user chose from it.
pub enum Held {
    Clean(Box<SmartScan>),
    Purge(Box<PurgeReport>),
    Installers(Box<InstallerReport>),
    Apps(AppList),
    Leftovers(AppList, usize),
    Optimize,
}

impl Held {
    pub fn kind(&self) -> Kind {
        match self {
            Held::Clean(_) => Kind::Clean,
            Held::Purge(_) => Kind::Purge,
            Held::Installers(_) => Kind::Installers,
            Held::Apps(_) | Held::Leftovers(..) => Kind::Uninstall,
            Held::Optimize => Kind::Optimize,
        }
    }
}

pub enum Msg {
    Listed(PickList, Held),
    Done(Done),
    Text(String, String),
    Failed(String),
}

/// What happened, for the last screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub title: String,
    pub moved: usize,
    pub moved_bytes: u64,
    /// Whether things went to the Trash, so that the space comes back when it is emptied.
    pub to_trash: bool,
    pub lines: Vec<String>,
    /// Things that stayed, with the reason.
    pub stayed: Vec<String>,
}

impl Job {
    pub fn run(self) -> Msg {
        let result = match self {
            Job::List(kind, progress) => list(kind, progress),
            Job::Leftovers(all, index) => leftovers(all, index),
            Job::Apply(held, keys, watch) => apply(held, &keys, &watch).map(Msg::Done),
            Job::Report => text("Report", crate::report::run(defaults(), crate::home())),
            Job::Lens => {
                let lens = home_guard().and_then(|guard| crate::lens::run(defaults(), &guard));
                text("Lens", lens)
            }
            Job::Memory => text("Memory", crate::run_mem(&defaults())),
        };
        result.unwrap_or_else(|e| Msg::Failed(e.to_string()))
    }
}

fn text(title: &str, text: Result<String, Box<dyn Error>>) -> Result<Msg, Box<dyn Error>> {
    Ok(Msg::Text(title.into(), text?))
}

/// The options of a command as if it had none, so that a screen shows what the command shows.
fn defaults<T: Args + FromArgMatches>() -> T {
    let matches = T::augment_args(Command::new("sweep")).get_matches_from(["sweep"]);
    T::from_arg_matches(&matches).expect("every option has a default")
}

fn shown(path: &std::path::Path) -> String {
    tilde(&path.display().to_string())
}

/// Shorter, for a narrow screen. Only for showing: the path that moves is the full one.
fn tilde(path: &str) -> String {
    let home = crate::home().map(|home| home.display().to_string());
    let short = match home.as_deref().and_then(|home| path.strip_prefix(home)) {
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_string(),
    };
    printable(&short)
}

fn list(kind: Kind, progress: StepProgress) -> Result<Msg, Box<dyn Error>> {
    let guard = home_guard()?;
    let catalog = Catalog::embedded()?;
    let trash = system_trash(guard.home());
    match kind {
        Kind::Clean => {
            let mut options = scan_options(guard.home());
            options.progress = progress;
            let scan = SmartScan::run(&catalog, &options, &SystemProbe)?;
            let cleaner = Cleaner {
                catalog: &catalog,
                guard: &guard,
                probe: &SystemProbe,
                trash: &*trash,
                tools: &options.tools,
            };
            let preview = scan.preview(&cleaner);
            let mut rows = Vec::new();
            for tier in &preview.tiers {
                for rule in tier.categories.iter().flat_map(|category| &category.rules) {
                    for item in &rule.items {
                        let why = item.kept_because.as_ref().or(rule.kept_because.as_ref());
                        let detail = why.map_or_else(String::new, |why| format!("stays: {why}"));
                        let row = Row::new(
                            item.path.clone(),
                            tilde(&item.path),
                            Some(tier.tier),
                            item.selectable,
                        )
                        .detail(printable(&detail))
                        .group(printable(&format!("{} ({})", rule.app, rule.rule_id)))
                        .bytes(Some(item.reclaimable_bytes))
                        .checked(item.selected);
                        rows.push(row);
                    }
                }
            }
            let note = "Tier 1 is checked for you. → shows the paths of a rule. Commands of \
                        other tools never run from here, see 'sweep clean'.";
            let pick = PickList::new("Clean", Mode::Many, rows).note(note);
            Ok(Msg::Listed(pick, Held::Clean(Box::new(scan))))
        }
        Kind::Purge => {
            let roots = Roots::new(&guard).resolve()?;
            let tools = Tools::system(guard.home());
            let purger = purger(&catalog, &guard, &*trash, &tools);
            let report =
                purger.find(&roots.used, std::time::Duration::from_secs(7 * 86_400), now())?;
            let rows = report
                .artifacts()
                .map(|artifact| {
                    let path = artifact.path();
                    let detail = match &artifact.stays {
                        Some(why) => format!("{} · stays: {why}", artifact.kind().name),
                        None => artifact.kind().name.to_string(),
                    };
                    Row::new(
                        path.display().to_string(),
                        shown(path),
                        Some(artifact.tier()),
                        artifact.stays.is_none(),
                    )
                    .detail(printable(&detail))
                    .bytes(Some(artifact.reclaimable_bytes))
                    .checked(artifact.tier().may_preselect())
                })
                .collect();
            let note = if roots.used.is_empty() {
                "No folder with projects is known. Add one with 'sweep purge --root <folder>'."
                    .to_string()
            } else {
                let used: Vec<_> = roots.used.iter().map(|root| shown(&root.path)).collect();
                format!("Projects not used for 7 days, in {}", used.join(", "))
            };
            let pick = PickList::new("Purge", Mode::Many, rows).note(note);
            Ok(Msg::Listed(pick, Held::Purge(Box::new(report))))
        }
        Kind::Installers => {
            let tools = Tools::system(guard.home());
            let images = SystemInstallerProbe(&tools);
            let finder = finder(&catalog, &guard, &*trash, &images);
            let report = finder.find()?;
            let rows = report
                .installers
                .iter()
                .map(|installer| {
                    let detail = match &installer.stays {
                        Some(why) => format!("{} · stays: {why}", installer.kind.label()),
                        None => installer.kind.label().to_string(),
                    };
                    Row::new(
                        installer.path().display().to_string(),
                        shown(installer.path()),
                        Some(installer.tier()),
                        installer.stays.is_none(),
                    )
                    .detail(printable(&detail))
                    .bytes(Some(installer.reclaimable_bytes))
                    .checked(installer.tier().may_preselect())
                })
                .collect();
            let note = "Installers in your download folders. Tier 1 is installed already.";
            let pick = PickList::new("Installers", Mode::Many, rows).note(note);
            Ok(Msg::Listed(pick, Held::Installers(Box::new(report))))
        }
        Kind::Uninstall => {
            let places = Places::new(guard.home());
            let all = with_uninstaller(&catalog, &guard, &*trash, &places, |u| u.apps());
            let rows = all
                .apps
                .iter()
                .enumerate()
                .map(|(i, app)| {
                    let detail = match app.blocked {
                        None => app.version.clone().unwrap_or_default(),
                        Some(Blocked::Apple) => "made by Apple, stays".into(),
                        Some(Blocked::Guard(_)) => "protected, stays".into(),
                        Some(Blocked::NeedsAdmin) => "needs an administrator".into(),
                    };
                    Row::new(i.to_string(), printable(&app.name), None, app.blocked.is_none())
                        .detail(printable(&detail))
                })
                .collect();
            let pick = PickList::new("Uninstall", Mode::One, rows)
                .note("Choose an app. The next screen shows what it leaves behind.");
            Ok(Msg::Listed(pick, Held::Apps(all)))
        }
        Kind::Optimize => {
            let tools = Tools::system(guard.home());
            let rows = optimize::plan(&tools, &[])?
                .iter()
                .map(|task| {
                    let detail = match &task.unavailable {
                        Some(why) => format!("cannot run here: {why}"),
                        None if task.needs_sudo => {
                            format!("{} · asks for your password", task.helps)
                        }
                        None => task.helps.to_string(),
                    };
                    Row::new(task.id.into(), task.title.into(), None, task.unavailable.is_none())
                        .detail(printable(&detail))
                        .checked(task.selected)
                })
                .collect();
            let pick = PickList::new("Optimize", Mode::Many, rows)
                .note("Repairs that macOS has commands for. They free next to nothing, and cannot be undone.");
            Ok(Msg::Listed(pick, Held::Optimize))
        }
    }
}

fn now() -> std::time::SystemTime {
    std::time::SystemTime::now()
}

fn purger<'a>(
    catalog: &'a Catalog,
    guard: &'a PathGuard,
    trash: &'a dyn Trash,
    tools: &'a Tools,
) -> Purger<'a> {
    let off_limits = OffLimits::new(full_disk_access(guard.home()), guard.home());
    Purger {
        catalog,
        guard,
        probe: &SystemProbe,
        trash,
        tools,
        walk: WalkOptions { off_limits, ..Default::default() },
    }
}

fn finder<'a>(
    catalog: &'a Catalog,
    guard: &'a PathGuard,
    trash: &'a dyn Trash,
    images: &'a SystemInstallerProbe<'a>,
) -> InstallerFinder<'a> {
    let off_limits = OffLimits::new(full_disk_access(guard.home()), guard.home());
    InstallerFinder {
        catalog,
        guard,
        probe: &SystemProbe,
        images,
        trash,
        installed: InstalledPlaces::system(guard.home()),
        users_shared: guard.home().parent().map(|users| users.join("Shared")).unwrap_or_default(),
        walk: WalkOptions { off_limits, ..Default::default() },
    }
}

fn with_uninstaller<T>(
    catalog: &Catalog,
    guard: &PathGuard,
    trash: &dyn Trash,
    places: &Places,
    body: impl FnOnce(&Uninstaller) -> T,
) -> T {
    let uninstaller = Uninstaller {
        places,
        catalog,
        guard,
        probe: &SystemProbe,
        trash,
        signatures: &SystemSignatures,
        registry: &SystemRegistry,
        full_disk_access: full_disk_access(guard.home()),
    };
    body(&uninstaller)
}

fn leftovers(all: AppList, index: usize) -> Result<Msg, Box<dyn Error>> {
    let guard = home_guard()?;
    let catalog = Catalog::embedded()?;
    let trash = system_trash(guard.home());
    let places = Places::new(guard.home());
    let app = all.apps.get(index).ok_or("that app is gone from the list")?;
    let found = with_uninstaller(&catalog, &guard, &*trash, &places, |u| u.leftovers(&all, app))?;
    let mut rows = vec![
        Row::new(app.path.display().to_string(), shown(&app.path), None, app.blocked.is_none())
            .detail("the app itself, always goes")
            .bytes(Some(found.app_size.reclaimable_bytes))
            .fixed(),
    ];
    for item in &found.items {
        let detail = match &item.blocked {
            Some(why) => format!("stays: {why}"),
            None => item.reason.clone(),
        };
        rows.push(
            Row::new(
                item.path.display().to_string(),
                shown(&item.path),
                None,
                item.blocked.is_none(),
            )
            .detail(printable(&detail))
            .bytes(Some(item.size.reclaimable_bytes))
            .checked(item.preselected),
        );
    }
    let title = format!("Uninstall {}", printable(&app.name));
    let pick = PickList::new(title, Mode::Many, rows)
        .note("Leftovers that only this app uses are checked. Check the others yourself.");
    Ok(Msg::Listed(pick, Held::Leftovers(all, index)))
}

fn apply(held: Held, keys: &[String], watch: &Watch) -> Result<Done, Box<dyn Error>> {
    if keys.is_empty() {
        return Err("nothing was checked, so nothing was changed".into());
    }
    let guard = home_guard()?;
    let catalog = Catalog::embedded()?;
    let trash = system_trash(guard.home());
    let paths: Vec<PathBuf> = keys.iter().map(PathBuf::from).collect();
    match held {
        Held::Clean(scan) => {
            let options = scan_options(guard.home());
            let cleaner = Cleaner {
                catalog: &catalog,
                guard: &guard,
                probe: &SystemProbe,
                trash: &*trash,
                tools: &options.tools,
            };
            let mut journal = Journal::open(guard.home())?;
            let report = scan.clean(&cleaner, keys, &mut journal, watch)?;
            Ok(Done {
                title: "Clean".into(),
                moved: report.moved.len(),
                moved_bytes: report.moved_bytes(),
                to_trash: true,
                lines: report.stopped.iter().map(|why| format!("Stopped: {why}")).collect(),
                stayed: report
                    .skipped
                    .iter()
                    .filter_map(|s| Some(format!("{}: {}", s.path.as_deref()?, s.reason)))
                    .map(|line| printable(&line))
                    .collect(),
            })
        }
        Held::Purge(report) => {
            let tools = Tools::system(guard.home());
            let mut journal = Journal::open(guard.home())?;
            let result = purger(&catalog, &guard, &*trash, &tools).run(
                &report,
                &paths,
                &mut journal,
                watch,
            )?;
            Ok(Done {
                title: "Purge".into(),
                moved: result.moved.len(),
                moved_bytes: result.moved_bytes,
                to_trash: true,
                lines: result.stopped.iter().map(|why| format!("Stopped: {why}")).collect(),
                stayed: result
                    .stayed
                    .iter()
                    .map(|s| printable(&format!("{}: {}", s.path.display(), s.why)))
                    .collect(),
            })
        }
        Held::Installers(report) => {
            let tools = Tools::system(guard.home());
            let mut journal = Journal::open(guard.home())?;
            let images = SystemInstallerProbe(&tools);
            let result = finder(&catalog, &guard, &*trash, &images).run(
                &report,
                &paths,
                &mut journal,
                watch,
            )?;
            Ok(Done {
                title: "Installers".into(),
                moved: result.moved.len(),
                moved_bytes: result.moved_bytes,
                to_trash: true,
                lines: result.stopped.iter().map(|why| format!("Stopped: {why}")).collect(),
                stayed: result
                    .stayed
                    .iter()
                    .map(|s| printable(&format!("{}: {}", s.path.display(), s.why)))
                    .collect(),
            })
        }
        Held::Leftovers(all, index) => {
            let app = all.apps.get(index).ok_or("that app is gone from the list")?;
            let places = Places::new(guard.home());
            // The app is always part of the plan. Everything else only if it was checked.
            let others: Vec<PathBuf> = paths.into_iter().filter(|path| *path != app.path).collect();
            let selection = Selection { preselected: false, paths: others };
            let mut journal = Journal::open(guard.home())?;
            let report = with_uninstaller(&catalog, &guard, &*trash, &places, |u| {
                let plan = u.plan(&all, app, &selection)?;
                u.run(&plan, &mut journal)
            })?;
            Ok(Done {
                title: format!("Uninstall {}", printable(&app.name)),
                moved: report.moved.len(),
                moved_bytes: report.moved.iter().map(|m| m.reclaimable_bytes).sum(),
                to_trash: true,
                lines: report.stopped.iter().map(|why| format!("Stopped: {why}")).collect(),
                stayed: report
                    .skipped
                    .iter()
                    .map(|s| printable(&format!("{}: {}", s.path, s.reason)))
                    .collect(),
            })
        }
        Held::Apps(_) => Err("choose an app first".into()),
        Held::Optimize => {
            let tools = Tools::system(guard.home());
            let planned = optimize::plan(&tools, keys)?;
            let mut journal = Journal::open(guard.home())?;
            let run_id = journal.new_run();
            let mut done = Done { title: "Optimize".into(), ..Done::default() };
            for task in planned.iter().filter(|task| task.selected) {
                println!("{}: {}", task.id, task.title);
                let result = optimize::run(&tools, task, &run_id, &mut journal)?;
                let line = match result.error() {
                    None => format!("{}: done", task.title),
                    Some(why) => format!("{}: FAILED, {}", task.title, printable(why)),
                };
                done.moved += usize::from(result.error().is_none());
                done.lines.push(line);
            }
            done.lines
                .push(format!("This cannot be undone. See what ran with: sweep history {run_id}"));
            Ok(done)
        }
    }
}
