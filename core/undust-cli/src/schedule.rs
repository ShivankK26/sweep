//! `undust schedule`: when the app looks by itself, and the same look right now. Never
//! cleans anything.

use std::{error::Error, fmt::Write, time::SystemTime};

use clap::{Args, Subcommand, ValueEnum};
use undust_core::{
    CancelToken, Catalog, CheckReport, Checkup, PathGuard, Planner, Schedule, SystemProbe,
    SystemSignatures, full_disk_access,
    malware::MalwarePlaces,
    memory::{Pressure, format_memory},
    schedule::{Checks, Frequency, Outcome, Status, TimeOfDay, Weekday, local_time},
};

use crate::{
    Output,
    table::{columns, printable, size},
};

const GB: u64 = 1_000_000_000;

#[derive(Subcommand)]
pub enum ScheduleCommand {
    /// Show when the next check is and what the last one found. Read-only
    Show(JsonArgs),
    /// Turn scheduled checks on or change them. The Undust app runs them while it is open.
    /// They only look: nothing is ever cleaned by itself
    Set(SetArgs),
    /// Turn scheduled checks off
    Off(JsonArgs),
    /// Do the scheduled checks now and print a summary. Read-only
    RunNow(JsonArgs),
}

#[derive(Args)]
pub struct JsonArgs {
    /// Print everything as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
pub struct SetArgs {
    /// How often
    #[arg(value_name = "HOW-OFTEN")]
    every: Every,
    /// Time of day, on a 24-hour clock [default: as before, or 10:00]
    #[arg(long, value_name = "HH:MM")]
    at: Option<TimeOfDay>,
    /// Day of the week such as 'monday', or of the month from 1 to 31. A shorter month
    /// uses its last day [default: as before, or the first one]
    #[arg(long, value_name = "DAY")]
    on: Option<String>,
    /// What to check (can be repeated) [default: as before, or scan and disk]
    #[arg(long = "check", value_name = "CHECK")]
    checks: Vec<Check>,
    /// Free disk space below this many GB counts as low [default: as before, or 20]
    #[arg(long, value_name = "GB", value_parser = clap::value_parser!(u64).range(1..=1000))]
    low_disk: Option<u64>,
    /// Print the new schedule as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Every {
    Daily,
    Weekly,
    Monthly,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Check {
    /// How much Smart Scan could clean
    Scan,
    /// Whether the disk is almost full
    Disk,
    /// Whether the memory runs out
    Memory,
    /// Malware and adware
    Malware,
}

pub fn run(command: ScheduleCommand, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    let planner = Planner::new(guard);
    let now = SystemTime::now();
    let json = match command {
        ScheduleCommand::RunNow(args) => return run_now(&planner.schedule()?, guard, args.json),
        ScheduleCommand::Show(args) => args.json,
        ScheduleCommand::Off(args) => {
            // Also gets rid of a file that cannot be read.
            let schedule = planner.schedule().unwrap_or_default();
            planner.set(Schedule { frequency: Frequency::Off, ..schedule }, now)?;
            args.json
        }
        ScheduleCommand::Set(args) => {
            let json = args.json;
            planner.set(changed(planner.schedule().unwrap_or_default(), args)?, now)?;
            json
        }
    };
    let status = planner.status(now)?;
    Ok(if json { crate::json(&status)? } else { show(&status) }.into())
}

/// `schedule` with what the user wants to be different.
fn changed(mut schedule: Schedule, args: SetArgs) -> Result<Schedule, String> {
    schedule.frequency = match args.every {
        Every::Daily => Frequency::Daily,
        Every::Weekly => Frequency::Weekly,
        Every::Monthly => Frequency::Monthly,
    };
    schedule.time = args.at.unwrap_or(schedule.time);
    if let Some(day) = args.on {
        match args.every {
            Every::Daily => return Err("--on needs 'weekly' or 'monthly'".into()),
            Every::Weekly => {
                let wanted = day.to_lowercase();
                // "mon" is enough.
                let found = Weekday::ALL.into_iter().find(|weekday| {
                    wanted.len() >= 3 && weekday.label().to_lowercase().starts_with(&wanted)
                });
                schedule.weekday =
                    found.ok_or_else(|| format!("'{day}' is not a day of the week"))?;
            }
            Every::Monthly => {
                schedule.day_of_month = day
                    .parse()
                    .ok()
                    .filter(|day| (1..=31).contains(day))
                    .ok_or_else(|| format!("'{day}' is not a day of the month from 1 to 31"))?;
            }
        }
    }
    if !args.checks.is_empty() {
        schedule.checks = Checks {
            smart_scan: args.checks.contains(&Check::Scan),
            disk_space: args.checks.contains(&Check::Disk),
            memory_pressure: args.checks.contains(&Check::Memory),
            malware: args.checks.contains(&Check::Malware),
        };
    }
    schedule.low_disk_bytes = args.low_disk.map_or(schedule.low_disk_bytes, |gb| gb * GB);
    Ok(schedule)
}

fn run_now(schedule: &Schedule, guard: &PathGuard, json: bool) -> Result<Output, Box<dyn Error>> {
    let checkup = Checkup {
        guard,
        catalog: &Catalog::embedded()?,
        probe: &SystemProbe,
        places: &MalwarePlaces::new(guard.home()),
        signatures: &SystemSignatures,
        full_disk_access: full_disk_access(guard.home()),
        cancel: CancelToken::default(),
    };
    let report = checkup.run(schedule)?;
    let text = if json {
        crate::json(&report)?
    } else {
        format!("Scheduled checks, done now\n\n{}\nNothing was changed.\n", results(&report))
    };
    Ok(Output { text, ok: report.is_ok() })
}

fn show(status: &Status) -> String {
    let schedule = &status.schedule;
    let mut out = String::from("Scheduled checks: ");
    match schedule.frequency {
        Frequency::Off => out.push_str("off\n"),
        Frequency::Daily => {
            let _ = writeln!(out, "every day at {}", schedule.time);
        }
        Frequency::Weekly => {
            let _ = writeln!(out, "every {} at {}", schedule.weekday.label(), schedule.time);
        }
        Frequency::Monthly => {
            let day = schedule.day_of_month;
            let short = if day > 28 { ", or the last day of a shorter month" } else { "" };
            let _ = writeln!(out, "every month on day {day} at {}{short}", schedule.time);
        }
    }
    if schedule.is_on() {
        let next = match status.next_run_unix_ms {
            _ if status.overdue => "as soon as the Undust app is open".into(),
            Some(time) => local_time(time),
            None => "unknown".into(),
        };
        let _ = writeln!(out, "Next: {next}");
    }
    let checks = schedule.checks;
    let names = [
        (checks.smart_scan, "Smart Scan summary".to_string()),
        (checks.disk_space, format!("disk space below {}", size(schedule.low_disk_bytes))),
        (checks.memory_pressure, "memory pressure".into()),
        (checks.malware, "malware".into()),
    ];
    let names: Vec<_> = names.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect();
    let _ = writeln!(out, "Checks: {}", names.join(", "));
    match (&status.last_report, status.last_run_unix_ms) {
        (Some(report), _) => {
            let _ = writeln!(out, "\nLast finished: {}", local_time(report.finished_unix_ms));
            out.push_str(&results(report));
        }
        (None, Some(time)) => {
            let _ = writeln!(out, "\nLast started: {}, not finished", local_time(time));
        }
        (None, None) => {}
    }
    out.push_str(
        "\nThe Undust app does this while it is open, also with only its icon in the menu bar.\n\
         A check only looks. It never cleans anything.\n",
    );
    out
}

fn results(report: &CheckReport) -> String {
    /// A row for the table, if this was asked for.
    fn row<T>(
        rows: &mut Vec<Vec<String>>,
        name: &str,
        outcome: &Option<Outcome<T>>,
        text: impl Fn(&T) -> String,
    ) {
        if let Some(outcome) = outcome {
            let text = match outcome {
                Outcome::Done(result) => text(result),
                Outcome::Failed(problem) => format!("failed: {}", printable(problem)),
            };
            // An empty column, because the second one is aligned to the right.
            rows.push(vec![name.into(), String::new(), text]);
        }
    }

    let mut rows = Vec::new();
    row(&mut rows, "Smart Scan", &report.smart_scan, |space| {
        if space.items == 0 {
            return "nothing to clean".into();
        }
        let partial =
            if space.partial { ", without places that need Full Disk Access" } else { "" };
        format!(
            "up to {} could be cleaned, {} of it the safest{partial}. See 'undust clean'",
            size(space.reclaimable_bytes),
            size(space.safest_bytes)
        )
    });
    row(&mut rows, "Disk space", &report.disk_space, |disk| {
        let purgeable = disk.purgeable_bytes.filter(|&bytes| bytes > 0);
        let more = purgeable.map(|bytes| format!(", and macOS can make {} more", size(bytes)));
        format!(
            "{}{} free{}",
            if disk.is_low { "LOW: only " } else { "" },
            size(disk.free_bytes),
            more.unwrap_or_default()
        )
    });
    row(&mut rows, "Memory pressure", &report.memory_pressure, |memory| {
        let pressure = match memory.pressure {
            Some(Pressure::Normal) => "normal",
            Some(Pressure::Warning) => "high",
            Some(Pressure::Critical) => "CRITICAL",
            None => "unknown",
        };
        let (used, total) = (format_memory(memory.used_bytes), format_memory(memory.total_bytes));
        format!("{pressure}, {used} of {total} used")
    });
    row(&mut rows, "Malware", &report.malware, |malware| {
        let gaps = match malware.gaps {
            0 => String::new(),
            n => format!(". Not checked completely: {n}"),
        };
        let found = malware.known_threats + malware.suspicious;
        if found == 0 {
            let review = match malware.to_review {
                0 => String::new(),
                n => format!(", {n} to look at"),
            };
            return format!("nothing suspicious found{review}{gaps}");
        }
        format!(
            "{} known, {} suspicious: {}. See 'undust malware scan'{gaps}",
            malware.known_threats,
            malware.suspicious,
            printable(&malware.names.join(", "))
        )
    });
    let mut out = String::new();
    columns(&mut out, &rows);
    out
}
