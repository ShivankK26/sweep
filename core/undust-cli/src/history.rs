//! `undust history`: past cleanups and what can still be put back.

use std::{error::Error, fmt::Write};

use clap::Args;
use serde::Serialize;
use undust_core::{
    History, ItemStatus, PathGuard, Session, memory::format_memory, session, sessions, system_trash,
};

use crate::table::{SPACE_NOTE, ago, columns, count, journal_notes, outcome, printable, size};

#[derive(Args)]
pub struct HistoryArgs {
    /// Show every item of this cleanup, with the ids that 'undo' takes
    id: Option<String>,
    /// Print everything as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct Report {
    report_version: u32,
    sessions: Vec<Session>,
    damaged_lines: usize,
}

pub fn run(args: &HistoryArgs, guard: &PathGuard) -> Result<String, Box<dyn Error>> {
    let history = History::read(guard.home())?;
    let trash = system_trash(guard.home());
    let sessions = match &args.id {
        None => sessions(guard, &*trash, &history),
        Some(id) => match session(guard, &*trash, &history, id) {
            Some(session) => vec![session],
            None => return Err(format!("no cleanup named '{id}', see 'undust history'").into()),
        },
    };
    if args.json {
        let damaged_lines = history.damaged_lines();
        return crate::json(&Report { report_version: 1, sessions, damaged_lines });
    }
    let text = match (&args.id, sessions.as_slice()) {
        (_, []) => "Undust has not cleaned anything yet.\n".into(),
        (Some(_), [session, ..]) => detail(session),
        (None, sessions) => overview(sessions),
    };
    Ok(text + &journal_notes(&history))
}

fn overview(sessions: &[Session]) -> String {
    let mut out = String::new();
    let mut rows = vec![
        ["CLEANUP", "SIZE", "WHEN", "WHAT", "CAN BE PUT BACK", "RULES"].map(String::from).to_vec(),
    ];
    for session in sessions {
        let commands = session.commands.len();
        let mut what = Vec::new();
        if !session.items.is_empty() {
            what.push(count(session.items.len()));
        }
        if commands > 0 {
            what.push(crate::table::commands(commands));
        }
        if !session.processes.is_empty() {
            what.push(processes(session.processes.len()));
        }
        let put_back = match (session.restorable_items, session.items.len()) {
            (_, 0) => "not undoable".into(),
            (0, _) => "nothing".into(),
            (some, all) if some == all => "all".into(),
            (some, all) => format!("{some} of {all}"),
        };
        rows.push(vec![
            printable(&session.id),
            match (session.items.len(), session.freed_bytes()) {
                // Those took no space on the disk.
                (0, None) if session.commands.is_empty() => "-".into(),
                (0, Some(freed)) => size(freed),
                (0, None) => "unknown".into(),
                _ => size(session.allocated_bytes),
            },
            ago(session.at_unix_ms),
            what.join(", "),
            put_back,
            printable(&session.rule_ids.join(", ")),
        ]);
    }
    columns(&mut out, &rows);
    out.push_str("\nShow the items of a cleanup with: undust history <id>\n");
    if sessions.iter().any(|session| session.restorable_items > 0) {
        out.push_str("Put a cleanup back with: undust undo <id>\n");
        out.push_str(SPACE_NOTE);
    }
    out
}

pub fn processes(n: usize) -> String {
    if n == 1 { "1 process".into() } else { format!("{n} processes") }
}

fn detail(session: &Session) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Cleanup {}, {}", printable(&session.id), ago(session.at_unix_ms));
    for rule in &session.rule_ids {
        let _ = writeln!(out, "\n  {}", printable(rule));
        for item in session.items.iter().filter(|item| item.rule_id == *rule) {
            let _ = writeln!(
                out,
                "    {}  {:>10}  {}\n      {}",
                printable(&item.id),
                size(item.allocated_bytes),
                printable(&item.original_path),
                printable(&item.status.to_string())
            );
        }
        for command in session.commands.iter().filter(|command| command.rule_id == *rule) {
            let _ = writeln!(
                out,
                "    {}  {}, {}\n      not undoable",
                printable(&command.id),
                printable(&command.command.join(" ")),
                outcome(command.freed_bytes, command.error.as_deref())
            );
        }
    }
    for process in &session.processes {
        let used = process.footprint_bytes.map_or_else(|| "unknown".into(), format_memory);
        let _ = writeln!(
            out,
            "    {}  {} (pid {}), used {used} of memory\n      {}, not undoable",
            printable(&process.id),
            printable(&process.name),
            process.pid,
            process.error.as_deref().map_or_else(|| "ended".into(), printable)
        );
    }
    out.push('\n');
    if session.restorable_items > 0 {
        let id = printable(&session.id);
        let _ = writeln!(out, "Put everything back with: undust undo {id}");
        let _ = writeln!(out, "Or only some items with:  undust undo {id} <item id>…");
        out.push_str(SPACE_NOTE);
    }
    if session.items.iter().any(|item| matches!(item.status, ItemStatus::Unknown(_))) {
        out.push_str(crate::table::TRASH_ACCESS_NOTE);
    }
    out
}
