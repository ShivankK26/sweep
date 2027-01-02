//! `undust quarantine`: what waits in Undust's own folder before it goes on to the Trash.

use std::{error::Error, fmt::Write, time::SystemTime};

use clap::Args;
use undust_core::{
    History, Journal, PathGuard, Trash, platform_trash,
    quarantine::{self, KEEP_BYTES, KEEP_DAYS, Quarantine},
};

use crate::table::{ago, columns, count, printable, size};

#[derive(Args)]
pub struct QuarantineArgs {
    /// Move everything in the quarantine on to the Trash now, so that emptying the Trash
    /// returns the space. Only shows what would move unless you add --yes
    #[arg(long)]
    release: bool,
    /// Really move it
    #[arg(long, requires = "release")]
    yes: bool,
    /// Print everything as JSON
    #[arg(long)]
    json: bool,
}

pub fn run(args: &QuarantineArgs, guard: &PathGuard) -> Result<String, Box<dyn Error>> {
    let home = guard.home();
    let place = Quarantine::new(home, platform_trash(home));
    if args.release && args.yes {
        let mut journal = Journal::open(home)?;
        place.tidy(&mut journal)?;
        let released = quarantine::release(&place, &mut journal, SystemTime::now(), true)?;
        if args.json {
            return crate::json(&released);
        }
        let mut out = format!(
            "Moved {} ({}) on to the Trash. The space returns once you empty the Trash.\n",
            count(released.moved.len()),
            size(released.moved_bytes)
        );
        for (id, why) in &released.stayed {
            let _ = writeln!(out, "  stays: {id}, {why}");
        }
        return Ok(out + "Undo still finds them in the Trash: undust undo <id>\n");
    }
    let history = History::read(home)?;
    let status = quarantine::status(&place, &history);
    if args.json {
        return crate::json(&status);
    }
    Ok(overview(&status, &home.display().to_string(), args.release))
}

fn overview(status: &quarantine::Status, home: &str, release: bool) -> String {
    let mut out = format!(
        "Everything Undust cleans waits here for {KEEP_DAYS} days first, where undo finds it even if \
         the Trash is emptied. Then it goes on to the Trash, earlier once this holds more \
         than {}. Nothing here is ever deleted.\n\n",
        size(KEEP_BYTES)
    );
    let short = |path: &str| printable(&path.replacen(home, "~", 1));
    if status.items.is_empty() {
        let _ = writeln!(out, "The quarantine is empty: {}", short(&status.folder));
        return out + "Nothing was changed.\n";
    }
    let _ = writeln!(
        out,
        "{} ({}) in {}:\n",
        count(status.items.len()),
        size(status.total_bytes),
        short(&status.folder)
    );
    let mut rows = vec![["ID", "SIZE", "MOVED", "FROM"].map(String::from).to_vec()];
    for held in &status.items {
        rows.push(vec![
            held.id.clone(),
            size(held.allocated_bytes),
            ago(held.moved_unix_ms),
            short(&held.original_path),
        ]);
    }
    columns(&mut out, &rows);
    out.push('\n');
    if release {
        out.push_str("Move it all on to the Trash with: undust quarantine --release --yes\n");
    } else {
        out.push_str("Put one back with: undust undo <id>\n");
        out.push_str("Move it all on to the Trash now with: undust quarantine --release --yes\n");
    }
    out + "Nothing was changed.\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_name_the_real_number_of_days() {
        let days = format!("{KEEP_DAYS} days");
        assert!(crate::table::SPACE_NOTE.contains(&days));
        assert!(overview(&quarantine::Status::default(), "/Users/a", false).contains(&days));
    }
}
