//! `sweep`: the command line version of Sweep.

mod table;

use std::{
    env,
    error::Error,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::{Args, Parser, Subcommand};
use sweep_core::{Catalog, ScanOptions, SystemProbe, scan};

/// See what takes up space on your Mac. Pre-alpha: Sweep only looks, it cannot
/// delete anything yet.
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

fn main() -> ExitCode {
    let output = match Cli::parse().command {
        Command::Scan(args) => run_scan(args),
        Command::Rules(RulesCommand::Validate { dir }) => load(dir).map(|catalog| {
            let waiting = catalog.rules().iter().filter(|r| r.effective_tier() != r.tier).count();
            format!(
                "{} rules are valid. {waiting} tier 1 rule(s) act as tier 2 until measured on a Mac.\n",
                catalog.rules().len()
            )
        }),
        Command::Rules(RulesCommand::List { dir }) => load(dir).map(|c| table::rules(&c)),
    };
    let result = output.and_then(|text| match io::stdout().write_all(text.as_bytes()) {
        // `sweep scan | head` closes the pipe early; that is fine.
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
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

fn run_scan(args: ScanArgs) -> Result<String, Box<dyn Error>> {
    let mut catalog = load(args.rules)?;
    if !args.only.is_empty() {
        if let Some(unknown) = args.only.iter().find(|id| catalog.get(id).is_none()) {
            return Err(format!("no rule named '{unknown}', see 'sweep rules list'").into());
        }
        catalog = catalog.filtered(|rule| args.only.contains(&rule.id));
    }
    let root = args
        .root
        .or_else(|| env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from))
        .ok_or("$HOME is not set, use --root")?;

    let report = scan(&catalog, &ScanOptions::new(root), &SystemProbe)?;
    Ok(if args.json {
        serde_json::to_string_pretty(&report)? + "\n"
    } else {
        table::report(&report, args.items)
    })
}
