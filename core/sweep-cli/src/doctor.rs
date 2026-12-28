//! `sweep doctor`: what macOS lets Sweep look at, and how to change that.

use std::{error::Error, fmt::Write, path::Path};

use clap::Args;
use serde::Serialize;
use sweep_core::{
    FullDiskAccess, ProtectedArea, full_disk_access, locked_app_data, protected_areas,
};

use crate::table::printable;

#[derive(Args)]
pub struct DoctorArgs {
    /// Print the answer as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct Checkup {
    full_disk_access: FullDiskAccess,
    /// Whether scans skip `skipped_areas`.
    partial_mode: bool,
    skipped_areas: Vec<ProtectedArea>,
    /// Folders of apps that are not sandboxed, which macOS 27 and later lock without Full
    /// Disk Access. Sweep tries them, so they are not in `skipped_areas`. `None` unless
    /// in partial mode.
    locked_app_data: Option<ProtectedArea>,
}

impl Checkup {
    fn new(full_disk_access: FullDiskAccess, home: &Path) -> Self {
        let partial_mode = full_disk_access == FullDiskAccess::NotGranted;
        let skipped_areas = if partial_mode { protected_areas(home) } else { Vec::new() };
        let locked_app_data = partial_mode.then(|| locked_app_data(home));
        Self { full_disk_access, partial_mode, skipped_areas, locked_app_data }
    }
}

pub fn run(args: &DoctorArgs, home: &Path) -> Result<String, Box<dyn Error>> {
    let checkup = Checkup::new(full_disk_access(home), home);
    if args.json { crate::json(&checkup) } else { Ok(text(&checkup, home)) }
}

fn text(checkup: &Checkup, home: &Path) -> String {
    let mut out = String::from("Full Disk Access: ");
    match checkup.full_disk_access {
        FullDiskAccess::Granted => {
            out.push_str("granted\n\nSweep can look everywhere it needs to.\n");
        }
        FullDiskAccess::Unknown if !cfg!(target_os = "macos") => {
            out.push_str("unknown\n\nOnly macOS has this permission, and this is not a Mac.\n");
        }
        FullDiskAccess::Unknown => out.push_str(
            "unknown\n\nmacOS gave no clear answer. Sweep tries to look everywhere and reports \
             what it could not read.\n",
        ),
        FullDiskAccess::NotGranted => {
            out.push_str("not granted\n\nSweep works in partial mode. It skips these places:\n");
            for area in &checkup.skipped_areas {
                let _ = writeln!(out, "  {}", area.name);
                paths(&mut out, area, home);
            }
            if let Some(locked) = &checkup.locked_app_data {
                out.push_str(
                    "\nSince macOS 27, macOS also locks the folders of a few apps that are not \
                     sandboxed,\nfor every program without Full Disk Access, even with sudo. \
                     Sweep still tries them,\nand on an older macOS it can read them:\n",
                );
                paths(&mut out, locked, home);
            }
            out.push_str(
                "\nTo allow it, open System Settings > Privacy & Security > Full Disk Access and \
                 turn on\nthe app you run 'sweep' in, such as Terminal. Then quit and reopen that \
                 app.\nEverything you run in it gets the same access.\n",
            );
        }
    }
    out.push_str(
        "\nThis permission is only about looking. Sweep never cleans protected places, with or \
         without it.\nNothing was changed.\n",
    );
    out
}

fn paths(out: &mut String, area: &ProtectedArea, home: &Path) {
    for path in &area.paths {
        let short = Path::new(path).strip_prefix(home);
        let path = short.map_or_else(|_| path.clone(), |p| format!("~/{}", p.display()));
        let _ = writeln!(out, "      {}", printable(&path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/Users/alex";

    fn doctor(access: FullDiskAccess) -> (Checkup, String) {
        let checkup = Checkup::new(access, Path::new(HOME));
        let text = text(&checkup, Path::new(HOME));
        (checkup, text)
    }

    #[test]
    fn partial_mode_lists_what_is_skipped_and_how_to_change_it() {
        let (checkup, text) = doctor(FullDiskAccess::NotGranted);
        assert!(checkup.partial_mode);
        for expected in [
            "Full Disk Access: not granted\n",
            "partial mode",
            "  Safari\n      ~/Library/Safari\n",
            "      /private/var/db/com.apple.backgroundtaskmanagement\n",
            "Since macOS 27, macOS also locks the folders of a few apps that are not sandboxed",
            "      ~/Library/Application Support/discord\n",
            "System Settings > Privacy & Security > Full Disk Access",
            "Nothing was changed.",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
    }

    #[test]
    fn nothing_is_skipped_otherwise() {
        for (access, expected) in
            [(FullDiskAccess::Granted, "granted\n"), (FullDiskAccess::Unknown, "unknown\n")]
        {
            let (checkup, text) = doctor(access);
            assert!(!checkup.partial_mode && checkup.skipped_areas.is_empty());
            assert!(checkup.locked_app_data.is_none());
            assert!(text.starts_with(&format!("Full Disk Access: {expected}")), "{text}");
            assert!(!text.contains("partial mode"), "{text}");
        }
    }
}
