//! `sweep`: the command line version of Sweep.

mod audit;
mod table;

use std::{
    env,
    error::Error,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::{Args, Parser, Subcommand};
use sweep_core::{
    Catalog, Cleaner, Commands, History, Journal, PathGuard, ScanOptions, Selection, SystemProbe,
    Tier, UndoTarget,
    rule::ActionType,
    scan, system_trash, undo,
    undo::{past_commands, undoable_items},
};

/// See what takes up space on your Mac, and clean it up. Pre-alpha.
#[derive(Parser)]
#[command(name = "sweep", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Measure known caches and junk. Read-only.
    Scan(ScanArgs),
    /// Move caches and junk to the Trash. Only shows a preview unless you add --yes
    Clean(CleanArgs),
    /// Put things back that 'clean' moved to the Trash
    Undo(UndoArgs),
    /// List what starts by itself and who signed it. Read-only.
    Audit(audit::AuditArgs),
    /// Work with the cleanup rules.
    #[command(subcommand)]
    Rules(RulesCommand),
}

#[derive(Args)]
struct ScanArgs {
    /// Home folder to scan [default: $HOME]
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Print the full report as JSON
    #[arg(long)]
    json: bool,
    /// List every item, not only totals per rule
    #[arg(long, conflicts_with = "json")]
    items: bool,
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
struct UndoArgs {
    /// Id of a cleanup or of a single item, or 'last' for the latest cleanup
    #[arg(required_unless_present = "list")]
    id: Option<String>,
    /// List what can be put back
    #[arg(long, conflicts_with = "id")]
    list: bool,
    /// Print the result as JSON
    #[arg(long)]
    json: bool,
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
    let output = match Cli::parse().command {
        Command::Scan(args) => run_scan(args).map(Output::from),
        Command::Clean(args) => run_clean(args),
        Command::Undo(args) => run_undo(args),
        Command::Audit(args) => home()
            .ok_or_else(|| "$HOME is not set".into())
            .and_then(|home| audit::run(&args, home))
            .map(Output::from),
        Command::Rules(RulesCommand::Validate { dir }) => load(dir).map(|catalog| {
            let waiting = catalog.rules().iter().filter(|r| r.effective_tier() != r.tier).count();
            format!(
                "{} rules are valid. {waiting} tier 1 rule(s) act as tier 2 until measured on a Mac.\n",
                catalog.rules().len()
            )
            .into()
        }),
        Command::Rules(RulesCommand::List { dir }) => load(dir).map(|c| table::rules(&c).into()),
    };
    let result = output.and_then(|output| match io::stdout().write_all(output.text.as_bytes()) {
        // `sweep scan | head` closes the pipe early; that is fine.
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(output.ok),
    });
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("sweep: {e}");
            ExitCode::FAILURE
        }
    }
}

fn load(dir: Option<PathBuf>) -> Result<Catalog, Box<dyn Error>> {
    Ok(match dir {
        Some(dir) => Catalog::from_dir(&dir)?,
        None => Catalog::embedded()?,
    })
}

fn check_rule_ids(catalog: &Catalog, ids: &[String]) -> Result<(), Box<dyn Error>> {
    match ids.iter().find(|id| catalog.get(id).is_none()) {
        Some(unknown) => Err(format!("no rule named '{unknown}', see 'sweep rules list'").into()),
        None => Ok(()),
    }
}

fn home() -> Option<PathBuf> {
    env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// The guard for `$HOME`, for commands that may change something.
fn home_guard() -> Result<PathGuard, Box<dyn Error>> {
    let home = home().ok_or("$HOME is not set")?;
    Ok(PathGuard::for_home(&home).map_err(|e| format!("cannot use {}: {e}", home.display()))?)
}

fn json(value: &impl serde::Serialize) -> Result<String, Box<dyn Error>> {
    Ok(serde_json::to_string_pretty(value)? + "\n")
}

fn run_clean(args: CleanArgs) -> Result<Output, Box<dyn Error>> {
    let catalog = Catalog::embedded()?;
    check_rule_ids(&catalog, &args.rules)?;
    for rule in args.rules.iter().filter_map(|id| catalog.get(id)) {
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
    let selection = Selection {
        tiers: match (args.tiers.is_empty(), args.rules.is_empty()) {
            (false, _) => args.tiers,
            (true, true) => vec![Tier::Safest],
            (true, false) => vec![Tier::Safest, Tier::CheckFirst],
        },
        rules: (!args.rules.is_empty()).then_some(args.rules),
    };

    let guard = home_guard()?;
    let trash = system_trash(guard.home());
    // Always with every rule: the protective ones limit the selected ones.
    let options = ScanOptions::new(guard.home());
    let report = scan(&catalog, &options, &SystemProbe)?;
    let cleaner = Cleaner {
        catalog: &catalog,
        guard: &guard,
        probe: &SystemProbe,
        trash: &*trash,
        tools: &options.tools,
    };
    let plan = cleaner.plan(&report, &selection);
    if !args.yes {
        return Ok(if args.json { json(&plan)? } else { table::plan(&plan) }.into());
    }

    let mut journal = Journal::open(guard.home())?;
    let commands = if args.allow_commands { Commands::Allowed } else { Commands::Forbidden };
    let result = cleaner.run(&plan, &mut journal, commands)?;
    let text = if args.json {
        json(&result)?
    } else {
        table::cleaned(&result) + &table::journal_notes(&journal)
    };
    Ok(Output { text, ok: result.is_ok() })
}

fn run_undo(args: UndoArgs) -> Result<Output, Box<dyn Error>> {
    let guard = home_guard()?;
    let Some(id) = args.id else {
        let history = History::read(guard.home())?;
        let items = undoable_items(&history);
        return Ok(if args.json {
            json(&items)?
        } else {
            table::undoable(&items)
                + &table::past_commands(&past_commands(&history))
                + &table::journal_notes(&history)
        }
        .into());
    };
    let target = if id == "last" { UndoTarget::Last } else { UndoTarget::Id(id) };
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
        table::undone(&done) + &table::past_commands(&commands) + &table::journal_notes(&journal)
    };
    Ok(Output { text, ok })
}

fn run_scan(args: ScanArgs) -> Result<String, Box<dyn Error>> {
    let mut catalog = load(args.rules)?;
    if !args.only.is_empty() {
        check_rule_ids(&catalog, &args.only)?;
        catalog = catalog.filtered(|rule| args.only.contains(&rule.id));
    }
    let root = args.root.or_else(home).ok_or("$HOME is not set, use --root")?;

    let report = scan(&catalog, &ScanOptions::new(root), &SystemProbe)?;
    Ok(if args.json { json(&report)? } else { table::report(&report, args.items) })
}
