//! `undust`: the command line version of Undust.

mod ask;
mod audit;
mod coverage;
mod dev;
mod doctor;
mod extensions;
mod free;
mod history;
mod installers;
mod kept;
mod lens;
mod malware;
mod models;
mod optimize;
mod overview;
mod picked;
mod privacy;
mod purge;
mod quarantine;
mod report;
mod schedule;
mod stats;
mod style;
mod table;
mod tui;
mod uninstall;
mod update;
mod updates;

use std::{
    env,
    error::Error,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
    time::Duration,
};

use clap::{Args, CommandFactory, Parser, Subcommand};
use serde::Serialize;
use undust_core::{
    Catalog, CleanReport, Cleaner, Commands, History, Journal, PathGuard, Plan, Preview, Rule,
    Sampler, ScanOptions, ScanReport, Selection, SmartScan, SystemProbe, Tier, UndoOutcome,
    UndoTarget,
    action::SpaceReturns,
    browsers::ProfileAccess,
    full_disk_access, preview_undo,
    renamed::{self, Renamed},
    rule::{ActionType, Category},
    scan::{Unmatched, unknown},
    system_trash, undo,
    undo::{past_commands, undoable_items},
};

/// Builds of a release carry the version of their tag, see `.github/workflows/release.yml`.
const VERSION: &str = match option_env!("UNDUST_BUILD_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// See what takes up space on your Mac, and clean it up. Pre-alpha. Without a command, and
/// in a terminal, it opens a menu.
#[derive(Parser)]
#[command(name = "undust", version = VERSION)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Find what exists of all known caches and junk, with sizes, and large folders that
    /// Undust does not know. Read-only
    Scan(ScanArgs),
    /// Look at the whole Mac and rank what takes up space by how safe it is to remove:
    /// caches, snapshots, browsers, Docker, simulators, updates, leftovers and more. Read-only
    Report(report::ReportArgs),
    /// Move caches and junk to the Trash. Only shows a preview unless you add --yes
    Clean(CleanCommand),
    /// List caches of developer tools and the commands that clean them. Read-only
    /// unless you add --yes
    Dev(dev::DevArgs),
    /// List AI models with their size and when they were last opened, or remove some
    Models(models::ModelsArgs),
    /// Put things back that 'clean' moved to the Trash
    Undo(UndoArgs),
    /// List what waits in Undust's quarantine before it goes on to the Trash, or send it on
    /// now with --release
    Quarantine(quarantine::QuarantineArgs),
    /// List past cleanups and what can still be put back. Read-only
    History(history::HistoryArgs),
    /// Show what takes up space in a folder, as a tree. Read-only
    Lens(lens::LensArgs),
    /// Show how large the things are that Undust never cleans, such as attachments in Messages
    /// and temporary files of macOS, and what you can do instead. Read-only
    Kept(kept::KeptArgs),
    /// Find files with the same content, and move the copies you select to the Trash. Only
    /// shows them unless you add --yes
    Dupes(picked::DupesArgs),
    /// List large files, or those you have not used for long, and move the ones you pick
    /// to the Trash. Only shows them unless you add --yes
    Large(picked::LargeArgs),
    /// List what build tools left in your projects, such as node_modules, and move it to the
    /// Trash. Only shows it unless you add --pick or --yes
    Purge(purge::PurgeArgs),
    /// List installers in your download folders, such as .dmg and .pkg files, and whether this
    /// Mac already has what is in them. Moves them to the Trash only with --clean
    Installers(installers::InstallersArgs),
    /// Move an app and the files it leaves behind to the Trash. Only shows a preview
    /// unless you add --yes
    Uninstall(uninstall::UninstallArgs),
    /// Repair caches and lists that macOS makes again, such as the DNS cache. Only shows what
    /// would run unless you add --run. Nothing can undo it
    Optimize(optimize::OptimizeArgs),
    /// List installed apps and which have a newer version. Goes online only with --online,
    /// and never downloads or installs an app
    Updates(updates::UpdatesArgs),
    /// List what starts by itself and who signed it. Read-only.
    Audit(audit::AuditArgs),
    /// Look for malware and adware with YARA rules
    #[command(subcommand)]
    Malware(malware::MalwareCommand),
    /// List browser extensions and what they may do. Read-only
    Extensions(extensions::ExtensionsArgs),
    /// List which apps may use the camera, the screen and so on, and traces such as the
    /// download history. Read-only, except for 'privacy remove'
    Privacy(privacy::PrivacyArgs),
    /// Check whether macOS lets Undust look everywhere (Full Disk Access). Read-only
    Doctor(doctor::DoctorArgs),
    /// Show what uses the memory and what may be wasting it. Growing apps and idle
    /// servers show up after 5 to 10 minutes of --watch. Read-only, except for 'mem free'
    Mem(MemArgs),
    /// Show how busy the processor, memory, disk and network are. Read-only
    Stats(WatchArgs),
    /// A live dashboard: processor, memory, disk, network, battery and the busiest
    /// processes. Read-only
    Status(tui::StatusArgs),
    /// Let the app look at this Mac by itself every day, week or month. A scheduled check
    /// never cleans anything
    #[command(subcommand)]
    Schedule(schedule::ScheduleCommand),
    /// Work with the cleanup rules.
    #[command(subcommand)]
    Rules(RulesCommand),
    /// Show how much of what Undust should find it does find, and what is missing. Read-only
    Coverage(coverage::CoverageArgs),
    /// Install the newest release of Undust from GitHub, after checking its SHA-256. Asks
    /// Homebrew to do it if Homebrew installed Undust. --check only looks
    Update(update::UpdateArgs),
}

#[derive(Args)]
struct ScanArgs {
    /// Home folder to scan [default: $HOME]
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Print the full report as JSON
    #[arg(long)]
    json: bool,
    /// List every rule and every item, not only the largest items of each tier
    #[arg(long, conflicts_with = "json")]
    items: bool,
    /// List every rule with its largest items, the notes, and the rules that found nothing
    /// and where they looked
    #[arg(long)]
    all: bool,
    /// List unknown folders from this size on, e.g. 50MB or 1GB [default: 200MB]
    #[arg(long, value_name = "SIZE", value_parser = picked::parse_size,
          conflicts_with_all = ["only", "rules"])]
    unknown_min: Option<u64>,
    /// Only run this rule (can be repeated)
    #[arg(long = "rule", value_name = "ID")]
    only: Vec<String>,
    /// Use the rules in this folder instead of the built-in ones
    #[arg(long, value_name = "DIR")]
    rules: Option<PathBuf>,
}

#[derive(Args)]
struct CleanArgs {
    /// Really move the items to the Trash
    #[arg(long)]
    yes: bool,
    /// Together with --yes: also run cleanup commands of tools such as Homebrew.
    /// They delete immediately and cannot be undone
    #[arg(long)]
    allow_commands: bool,
    /// Only show what would happen. This is the default
    #[arg(long, conflicts_with = "yes")]
    dry_run: bool,
    /// Clean this tier, 1 or 2 (can be repeated) [default: 1, or both with --rule]
    #[arg(long = "tier", value_name = "N", value_parser = cleanable_tier)]
    tiers: Vec<Tier>,
    /// Only clean what this rule finds (can be repeated)
    #[arg(long = "rule", value_name = "ID")]
    rules: Vec<String>,
    /// Print the preview or the result as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct CleanCommand {
    #[command(flatten)]
    clean: CleanArgs,
    /// List the id of every item, where it goes in the Trash, and every rule that stays
    #[arg(long, conflicts_with = "json")]
    items: bool,
}

#[derive(Args)]
struct UndoArgs {
    /// Id of a cleanup or of a single item, or 'last' for the latest cleanup
    #[arg(required_unless_present = "list")]
    id: Option<String>,
    /// Only put back these items of the cleanup, see 'undust history <id>'
    #[arg(value_name = "ITEM")]
    items: Vec<String>,
    /// Only show what would happen
    #[arg(long, conflicts_with = "list")]
    dry_run: bool,
    /// List what can be put back
    #[arg(long, conflicts_with = "id")]
    list: bool,
    /// Print the result as JSON
    #[arg(long)]
    json: bool,
    /// Also show the id of every item in a preview
    #[arg(long = "items", conflicts_with = "json")]
    show_ids: bool,
}

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
struct MemArgs {
    #[command(flatten)]
    watch: WatchArgs,
    #[command(subcommand)]
    command: Option<MemCommand>,
}

#[derive(Subcommand)]
enum MemCommand {
    /// Free up memory: end idle servers, helpers left behind and simulators, and restart
    /// growing apps without unsaved work. Only shows a preview unless you add --yes
    Free(free::FreeArgs),
}

#[derive(Args)]
struct WatchArgs {
    /// Print everything as JSON; with --watch, one line per sample
    #[arg(long)]
    json: bool,
    /// Keep looking until you press Ctrl-C
    #[arg(long)]
    watch: bool,
    /// Seconds between two looks
    #[arg(long, value_name = "SECONDS", default_value_t = 5, requires = "watch",
          value_parser = clap::value_parser!(u64).range(1..=60))]
    interval: u64,
    /// Stop after this many looks
    #[arg(long, value_name = "N", requires = "watch",
          value_parser = clap::value_parser!(u64).range(1..))]
    count: Option<u64>,
}

fn cleanable_tier(text: &str) -> Result<Tier, String> {
    let tier = text.parse::<u8>().map_err(|e| e.to_string()).and_then(Tier::try_from)?;
    if tier.is_actionable() {
        Ok(tier)
    } else {
        Err(format!("tier {} ({tier}) is never cleaned", tier.number()))
    }
}

#[derive(Subcommand)]
enum RulesCommand {
    /// Check rule files and report every problem
    Validate {
        /// Folder with .yaml rules [default: the built-in rules]
        dir: Option<PathBuf>,
    },
    /// List the rules and their tiers
    List {
        /// Folder with .yaml rules [default: the built-in rules]
        dir: Option<PathBuf>,
    },
    /// Turn a rule off on this Mac, so that it never moves or runs anything again, for
    /// example while a fix for it is on the way. Works without a network
    Disable {
        /// The id of the rule, see 'undust rules list'
        id: String,
    },
    /// Turn a rule on again that 'undust rules disable' turned off
    Enable {
        /// The id of the rule
        id: String,
    },
}

/// What a command prints, and whether everything it tried worked.
struct Output {
    text: String,
    ok: bool,
}

impl From<String> for Output {
    fn from(text: String) -> Self {
        Self { text, ok: true }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    move_sweep_folder();
    let Some(command) = cli.command else {
        return menu();
    };
    let output = match command {
        Command::Scan(args) => run_scan(args).map(Output::from),
        Command::Report(args) => report::run(args, home()).map(Output::from),
        Command::Clean(args) => run_clean(args.clean, None, args.items),
        Command::Dev(args) => home_guard().and_then(|guard| dev::run(args, &guard)),
        Command::Models(args) => home_guard().and_then(|guard| models::run(args, &guard)),
        Command::Undo(args) => run_undo(args),
        Command::Quarantine(args) => {
            home_guard().and_then(|guard| quarantine::run(&args, &guard)).map(Output::from)
        }
        Command::History(args) => {
            home_guard().and_then(|guard| history::run(&args, &guard)).map(Output::from)
        }
        Command::Lens(args) => {
            home_guard().and_then(|guard| lens::run(args, &guard)).map(Output::from)
        }
        Command::Kept(args) => {
            home_guard().and_then(|guard| kept::run(&args, &guard)).map(Output::from)
        }
        Command::Dupes(args) => home_guard().and_then(|guard| picked::dupes(args, &guard)),
        Command::Large(args) => home_guard().and_then(|guard| picked::large(args, &guard)),
        Command::Purge(args) => home_guard().and_then(|guard| purge::run(&args, &guard)),
        Command::Installers(args) => home_guard().and_then(|guard| installers::run(&args, &guard)),
        Command::Optimize(args) => home_guard().and_then(|guard| optimize::run(&args, &guard)),
        Command::Uninstall(args) => home_guard().and_then(|guard| uninstall::run(&args, &guard)),
        Command::Updates(args) => {
            home_guard().and_then(|guard| updates::run(&args, &guard)).map(Output::from)
        }
        Command::Update(args) => home_guard()
            .and_then(|guard| {
                update::run(&args, &guard, VERSION, option_env!("UNDUST_BUILD_VERSION").is_none())
            })
            .map(Output::from),
        Command::Extensions(args) => {
            home_guard().and_then(|guard| extensions::run(&args, &guard)).map(Output::from)
        }
        Command::Privacy(args) => home_guard().and_then(|guard| privacy::run(&args, &guard)),
        Command::Audit(args) => home()
            .ok_or_else(|| "$HOME is not set".into())
            .and_then(|home| audit::run(&args, home))
            .map(Output::from),
        Command::Malware(command) => home_guard().and_then(|guard| malware::run(command, &guard)),
        Command::Doctor(args) => home()
            .ok_or_else(|| "$HOME is not set".into())
            .and_then(|home| doctor::run(&args, &home))
            .map(Output::from),
        Command::Mem(MemArgs { command: Some(MemCommand::Free(args)), .. }) => {
            home_guard().and_then(|guard| free::run(args, &guard))
        }
        Command::Mem(args) => run_mem(&args.watch).map(Output::from),
        Command::Stats(args) => stats::run(&args).map(Output::from),
        Command::Status(args) => tui::status(&args).map(Output::from),
        Command::Schedule(command) => home_guard().and_then(|guard| schedule::run(command, &guard)),
        Command::Rules(RulesCommand::Validate { dir }) => load(dir).map(|catalog| {
            let waiting = catalog
                .rules()
                .iter()
                .filter(|r| r.disabled.is_none() && r.effective_tier() != r.tier)
                .count();
            format!(
                "{} rules are valid. {waiting} tier 1 rule(s) act as tier 2 until measured on a Mac.\n",
                catalog.rules().len()
            )
            .into()
        }),
        Command::Coverage(args) => coverage::run(&args).map(Output::from),
        Command::Rules(RulesCommand::List { dir }) => load(dir).and_then(|catalog| {
            let off = match home() {
                Some(home) => undust_core::rules_off::read(&home)?,
                None => Default::default(),
            };
            Ok(table::rules(&catalog, &off).into())
        }),
        Command::Rules(RulesCommand::Disable { id }) => turn_rule(&id, true).map(Output::from),
        Command::Rules(RulesCommand::Enable { id }) => turn_rule(&id, false).map(Output::from),
    };
    let result = output.and_then(|output| {
        print(&output.text)?;
        Ok(output.ok)
    });
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("undust: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `undust` alone: the menu for a person at a terminal, and the help as before for everyone
/// else, so that scripts see no change.
fn menu() -> ExitCode {
    if !tui::can_draw() {
        let help = Cli::command().render_help();
        eprint!("{help}");
        return ExitCode::from(2);
    }
    match tui::menu() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("undust: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Returns `false` if nobody reads the output any more: `undust scan | head` closes
/// the pipe early, and that is fine.
fn print(text: &str) -> io::Result<bool> {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(false),
        result => result.map(|()| true),
    }
}

fn load(dir: Option<PathBuf>) -> Result<Catalog, Box<dyn Error>> {
    Ok(match dir {
        Some(dir) => Catalog::from_dir(&dir)?,
        None => Catalog::embedded()?,
    })
}

/// For `undust rules disable` and `enable`.
fn turn_rule(id: &str, off: bool) -> Result<String, Box<dyn Error>> {
    let catalog = Catalog::embedded()?;
    let guard = home_guard()?;
    if off {
        check_rule_ids(&catalog, &[id.to_string()])?;
    }
    let changed = undust_core::rules_off::set(guard.home(), id, off)?;
    Ok(match (off, changed) {
        (true, true) => format!(
            "Turned off {id} on this Mac. It no longer moves or runs anything; its finds show as \
             withheld. Turn it on again with: undust rules enable {id}\n"
        ),
        (true, false) => format!("{id} was already turned off on this Mac.\n"),
        (false, true) => format!("Turned {id} on again.\n"),
        (false, false) => format!("{id} was not turned off on this Mac.\n"),
    })
}

fn check_rule_ids(catalog: &Catalog, ids: &[String]) -> Result<(), Box<dyn Error>> {
    match ids.iter().find(|id| catalog.get(id).is_none()) {
        Some(unknown) => Err(format!("no rule named '{unknown}', see 'undust rules list'").into()),
        None => Ok(()),
    }
}

/// Sweep was renamed Undust in 0.2.0. Its undo journal and quarantine move along, once,
/// before any command can read or write them.
fn move_sweep_folder() {
    let Some(home) = home().and_then(|home| std::fs::canonicalize(home).ok()) else { return };
    match renamed::move_old_folder(&home) {
        Renamed::Nothing => {}
        Renamed::Moved { from, to } => eprintln!(
            "Sweep is now Undust. Moved {} to {}, with the undo journal and the quarantine: \
             'undust undo' still puts back what Sweep moved.",
            from.display(),
            to.display()
        ),
        Renamed::BothExist { old, new } => eprintln!(
            "undust: {} is still there from Sweep and was left alone, because {} exists too. \
             What Sweep moved is safe there, but 'undust undo' cannot put it back. See {SWITCH}",
            old.display(),
            new.display()
        ),
        Renamed::NotMoved { old, why } => eprintln!(
            "undust: {} is still there from Sweep and could not be moved: {why}. Nothing \
             changed, and 'undust undo' cannot put back what Sweep moved until it is. See {SWITCH}",
            old.display()
        ),
    }
}

const SWITCH: &str =
    "https://github.com/ShivankK26/undust/blob/main/docs/UNDO-JOURNAL.md#sweep-is-now-undust";

fn home() -> Option<PathBuf> {
    env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// The consent to read browser profiles, for every command that can use it.
#[derive(Args)]
struct BrowserArgs {
    /// Let Undust read your browser profiles, which it needs to see extensions. It keeps
    /// nothing from them and sends nothing anywhere
    #[arg(long)]
    read_profiles: bool,
}

impl BrowserArgs {
    fn access(&self) -> ProfileAccess {
        if self.read_profiles { ProfileAccess::Allowed } else { ProfileAccess::NotAllowed }
    }
}

/// Skips what macOS would not let this program read.
fn scan_options(root: &Path) -> ScanOptions {
    let mut options = ScanOptions::new(root);
    options.full_disk_access = full_disk_access(root);
    options
}

/// The guard for `$HOME`, for commands that may change something.
fn home_guard() -> Result<PathGuard, Box<dyn Error>> {
    let home = home().ok_or("$HOME is not set")?;
    Ok(PathGuard::for_home(&home).map_err(|e| format!("cannot use {}: {e}", home.display()))?)
}

fn json(value: &impl Serialize) -> Result<String, Box<dyn Error>> {
    Ok(serde_json::to_string_pretty(value)? + "\n")
}

/// Cleans everything, or only one category.
fn run_clean(
    args: CleanArgs,
    category: Option<Category>,
    items: bool,
) -> Result<Output, Box<dyn Error>> {
    let catalog = Catalog::embedded()?;
    check_rule_ids(&catalog, &args.rules)?;
    let is_included = |rule: &Rule| category.is_none_or(|category| rule.category == category);
    for rule in args.rules.iter().filter_map(|id| catalog.get(id)) {
        if !is_included(rule) {
            return Err(
                format!("{} is not about developer tools, see 'undust clean'", rule.id).into()
            );
        }
        let tier = rule.effective_tier();
        if !tier.is_actionable() {
            return Err(
                format!("{} is tier {} ({tier}), never cleaned", rule.id, tier.number()).into()
            );
        }
        if rule.action.kind == ActionType::NativeCommand && args.yes && !args.allow_commands {
            let command = rule.action.command.as_deref().unwrap_or_default().join(" ");
            return Err(format!(
                "{} runs '{command}', which deletes immediately and is not undoable. \
                 Add --allow-commands if you want that",
                rule.id
            )
            .into());
        }
    }
    let rules_chosen = !args.rules.is_empty();
    let selection = Selection {
        tiers: match (args.tiers.is_empty(), args.rules.is_empty()) {
            (false, _) => args.tiers,
            (true, true) => Selection::default_policy().tiers,
            (true, false) => vec![Tier::Safest, Tier::CheckFirst],
        },
        rules: match category {
            Some(_) if args.rules.is_empty() => {
                let rules = catalog.rules().iter().filter(|rule| is_included(rule));
                Some(rules.map(|rule| rule.id.clone()).collect())
            }
            _ => (!args.rules.is_empty()).then_some(args.rules),
        },
    };

    let guard = home_guard()?;
    let trash = system_trash(guard.home());
    // Always with every rule: the protective ones limit the selected ones.
    let options = scan_options(guard.home());
    let scan = SmartScan::run(&catalog, &options, &SystemProbe)?;
    let cleaner = Cleaner {
        catalog: &catalog,
        guard: &guard,
        probe: &SystemProbe,
        trash: &*trash,
        tools: &options.tools,
    };
    let mut plan = cleaner.plan(scan.report(), &selection);
    let home = guard.home().to_string_lossy().into_owned();
    let detail = table::Detail {
        items,
        rules_chosen: rules_chosen || category.is_some(),
        home: &home,
        style: style::Style::from_env(),
    };
    plan.skipped.retain(|skipped| catalog.get(&skipped.rule_id).is_some_and(is_included));
    if !args.yes {
        let mut preview = scan.preview(&cleaner);
        if let Some(category) = category {
            preview.retain(category);
        }
        preview.select(&plan);
        return Ok(if args.json {
            json(&PlanOutput { plan: &plan, preview })?
        } else {
            table::plan(&plan, &preview, detail)
                + &table::skipped_areas(&scan.report().skipped_areas)
        }
        .into());
    }

    let mut journal = Journal::open(guard.home())?;
    let commands = if args.allow_commands { Commands::Allowed } else { Commands::Forbidden };
    let result = cleaner.run(&plan, &mut journal, commands)?;
    let text = if args.json {
        json(&CleanOutput::new(&result))?
    } else {
        table::cleaned(&result, detail) + &table::journal_notes(&journal)
    };
    Ok(Output { text, ok: result.is_ok() })
}

/// `scan --json`. The preview is the same as in `clean --json` and in the app.
#[derive(Serialize)]
struct ScanOutput<'a> {
    #[serde(flatten)]
    report: &'a ScanReport,
    /// Rules that found nothing. Only with `--all`.
    #[serde(skip_serializing_if = "Option::is_none")]
    unmatched: Option<&'a [Unmatched]>,
    /// `None` if only some rules ran: the others may protect what these found.
    preview: Option<Preview>,
}

/// `clean --json` without `--yes`.
#[derive(Serialize)]
struct PlanOutput<'a> {
    #[serde(flatten)]
    plan: &'a Plan,
    preview: Preview,
}

/// `clean --json --yes`.
#[derive(Serialize)]
struct CleanOutput<'a> {
    #[serde(flatten)]
    report: &'a CleanReport,
    moved_items: usize,
    moved_bytes: u64,
    /// When `moved_bytes` are free again.
    space_returns: SpaceReturns,
}

impl<'a> CleanOutput<'a> {
    fn new(report: &'a CleanReport) -> Self {
        Self {
            report,
            moved_items: report.moved.len(),
            moved_bytes: report.moved_bytes(),
            space_returns: SpaceReturns::WhenTrashIsEmptied,
        }
    }
}

fn run_undo(args: UndoArgs) -> Result<Output, Box<dyn Error>> {
    let guard = home_guard()?;
    let home = guard.home().to_string_lossy().into_owned();
    let style = style::Style::from_env();
    let Some(id) = args.id else {
        let history = History::read(guard.home())?;
        let items = undoable_items(&history);
        return Ok(if args.json {
            json(&items)?
        } else {
            table::undoable(&items, &home, style)
                + &table::past_commands(&past_commands(&history))
                + &table::journal_notes(&history)
        }
        .into());
    };
    let target = match (id.as_str(), args.items) {
        ("last", items) if items.is_empty() => UndoTarget::Last,
        ("last", ids) => UndoTarget::Items { session: None, ids },
        (_, items) if items.is_empty() => UndoTarget::Id(id),
        (_, ids) => UndoTarget::Items { session: Some(id), ids },
    };
    if args.dry_run {
        let history = History::read(guard.home())?;
        let planned = preview_undo(&guard, &*system_trash(guard.home()), &history, &target)?;
        let ok = planned.iter().all(|i| i.outcome == UndoOutcome::Ready || i.outcome.is_back());
        let text = if args.json {
            json(&planned)?
        } else {
            table::undo_preview(&planned, args.show_ids, &home, style)
                + &table::journal_notes(&history)
        };
        return Ok(Output { text, ok });
    }
    let mut journal = Journal::open(guard.home())?;
    let done = undo(&guard, &*system_trash(guard.home()), &mut journal, &target)?;
    // Not everything may be back: commands of that cleanup, or a later one.
    let first = journal.entries().iter().find(|e| done.iter().any(|undone| undone.id == e.id));
    let since = first.map_or(u64::MAX, |entry| entry.at_unix_ms);
    let commands: Vec<_> =
        past_commands(&journal).into_iter().filter(|c| c.at_unix_ms >= since).collect();
    let ok = done.iter().all(|item| item.outcome.is_back());
    let text = if args.json {
        json(&done)?
    } else {
        table::undone(&done, &home, style)
            + &table::past_commands(&commands)
            + &table::journal_notes(&journal)
    };
    Ok(Output { text, ok })
}

fn run_scan(args: ScanArgs) -> Result<String, Box<dyn Error>> {
    let all_rules = args.rules.is_none() && args.only.is_empty();
    let mut catalog = load(args.rules)?;
    if !args.only.is_empty() {
        check_rule_ids(&catalog, &args.only)?;
        catalog = catalog.filtered(|rule| args.only.contains(&rule.id));
    }
    let root = args.root.or_else(home).ok_or("$HOME is not set, use --root")?;

    let mut options = scan_options(&root);
    // What the other rules know would be listed as unknown.
    options.unknown_min_bytes =
        all_rules.then_some(args.unknown_min.unwrap_or(unknown::DEFAULT_MIN_BYTES));
    let scan = SmartScan::run(&catalog, &options, &SystemProbe)?;
    let report = scan.report();
    let preview = if all_rules {
        let guard = PathGuard::for_home(&root)?;
        let cleaner = Cleaner {
            catalog: &catalog,
            guard: &guard,
            probe: &SystemProbe,
            trash: &*system_trash(guard.home()),
            tools: &options.tools,
        };
        Some(scan.preview(&cleaner))
    } else {
        None
    };
    Ok(if args.json {
        json(&ScanOutput { report, unmatched: args.all.then_some(&report.unmatched), preview })?
    } else {
        if args.items || args.all {
            table::report(report, preview.as_ref(), args.items, args.all)
        } else {
            let disk = undust_core::stats::disk_space().ok();
            overview::Overview::new(report, preview.as_ref(), disk).render(style::Style::from_env())
        }
    })
}

/// Processor use is measured between two looks, so even a single report needs two.
const FIRST_LOOK: Duration = Duration::from_millis(500);

fn run_mem(args: &WatchArgs) -> Result<String, Box<dyn Error>> {
    let mut sampler = Sampler::new();
    sampler.sample()?;
    thread::sleep(FIRST_LOOK);
    if !args.watch {
        let snapshot = sampler.sample()?;
        return Ok(if args.json { json(&snapshot)? } else { table::memory(&snapshot, false) });
    }

    watch(args, || {
        let snapshot = sampler.sample()?;
        Ok(if args.json {
            serde_json::to_string(&snapshot)? + "\n"
        } else {
            table::memory(&snapshot, true)
        })
    })
}

/// Prints one look after the other, until there were enough or nobody reads them.
fn watch(
    args: &WatchArgs,
    mut look: impl FnMut() -> Result<String, Box<dyn Error>>,
) -> Result<String, Box<dyn Error>> {
    let clear = io::stdout().is_terminal() && !args.json;
    let mut left = args.count;
    loop {
        let text = look()?;
        // Clears the screen, but not what one can scroll back to.
        let start = if clear { "\x1b[H\x1b[2J" } else { "" };
        left = left.map(|n| n - 1);
        if !print(&format!("{start}{text}"))? || left == Some(0) {
            return Ok(String::new());
        }
        thread::sleep(Duration::from_secs(args.interval));
    }
}
