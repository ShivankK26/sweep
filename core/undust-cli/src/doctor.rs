//! `undust doctor`: what macOS lets Undust look at, and how to change that.

use std::{error::Error, fmt::Write, path::Path};

use clap::Args;
use serde::Serialize;
use undust_core::{
    ContainerAccess, FullDiskAccess, ProtectedArea, container_access, full_disk_access,
    locked_app_data, protected_areas,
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
    /// Without `~/Library/Containers` if `containers` says what of it is skipped.
    skipped_areas: Vec<ProtectedArea>,
    /// Of `~/Library/Containers`, only Apple's own containers and those that macOS marks for
    /// their app are skipped. `None` unless in partial mode, or if the folder cannot be
    /// listed: then all of it is skipped, and it is in `skipped_areas`.
    containers: Option<ContainerAccess>,
    /// The area that `containers` belongs to.
    #[serde(skip)]
    containers_area: Option<String>,
    /// Folders of apps that are not sandboxed, which macOS 27 and later lock without Full
    /// Disk Access. Undust tries them, so they are not in `skipped_areas`. `None` unless
    /// in partial mode.
    locked_app_data: Option<ProtectedArea>,
}

impl Checkup {
    fn new(full_disk_access: FullDiskAccess, home: &Path) -> Self {
        let partial_mode = full_disk_access == FullDiskAccess::NotGranted;
        let mut skipped_areas = if partial_mode { protected_areas(home) } else { Vec::new() };
        let containers = partial_mode.then(|| container_access(home)).flatten();
        let mut containers_area = None;
        if containers.is_some() {
            let folder = home.join("Library/Containers").display().to_string();
            for area in &mut skipped_areas {
                if area.paths.contains(&folder) {
                    area.paths.retain(|path| *path != folder);
                    containers_area = Some(area.name.clone());
                }
            }
        }
        let locked_app_data = partial_mode.then(|| locked_app_data(home));
        Self {
            full_disk_access,
            partial_mode,
            skipped_areas,
            containers,
            containers_area,
            locked_app_data,
        }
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
            out.push_str("granted\n\nUndust can look everywhere it needs to.\n");
        }
        FullDiskAccess::Unknown if !cfg!(target_os = "macos") => {
            out.push_str("unknown\n\nOnly macOS has this permission, and this is not a Mac.\n");
        }
        FullDiskAccess::Unknown => out.push_str(
            "unknown\n\nmacOS gave no clear answer. Undust tries to look everywhere and reports \
             what it could not read.\n",
        ),
        FullDiskAccess::NotGranted => {
            out.push_str("not granted\n\nUndust works in partial mode. It skips these places:\n");
            for area in &checkup.skipped_areas {
                let _ = writeln!(out, "  {}", area.name);
                if let Some(containers) = checkup.containers
                    && checkup.containers_area.as_ref() == Some(&area.name)
                {
                    let ContainerAccess { skipped, read } = containers;
                    let _ = writeln!(
                        out,
                        "      ~/Library/Containers: only Apple's own containers and those macOS \
                         marks for their app\n        ({skipped} of {}). Undust reads the other {read}.",
                        skipped + read
                    );
                }
                paths(&mut out, area, home);
            }
            if let Some(locked) = &checkup.locked_app_data {
                out.push_str(
                    "\nSince macOS 27, macOS also locks the folders of a few apps that are not \
                     sandboxed,\nfor every program without Full Disk Access, even with sudo. \
                     Undust still tries them,\nand on an older macOS it can read them:\n",
                );
                paths(&mut out, locked, home);
            }
            out.push_str(
                "\nTo allow it, open System Settings > Privacy & Security > Full Disk Access and \
                 turn on\nthe app you run 'undust' in, such as Terminal. Then quit and reopen that \
                 app.\nEverything you run in it gets the same access.\n",
            );
        }
    }
    out.push_str(
        "\nThis permission is only about looking. Undust never cleans protected places, with or \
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
    #[allow(clippy::disallowed_methods)] // Makes the folders of the test.
    fn only_some_containers_are_skipped() {
        let home = tempfile::tempdir().unwrap();
        for name in ["com.apple.mail", "com.example.app", "com.example.helper"] {
            std::fs::create_dir_all(home.path().join("Library/Containers").join(name)).unwrap();
        }
        let checkup = Checkup::new(FullDiskAccess::NotGranted, home.path());
        let text = text(&checkup, home.path());
        assert_eq!(checkup.containers, Some(ContainerAccess { skipped: 1, read: 2 }));
        assert!(text.contains("(1 of 3). Undust reads the other 2."), "{text}");
        assert!(!text.contains("      ~/Library/Containers\n"), "{text}");
        assert!(text.contains("      ~/Library/Group Containers\n"), "{text}");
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
