//! Large folders that no rule knows.
//!
//! These are for people to look at, and to find out which rule is missing. Nothing here
//! can be cleaned: an [`UnknownFolder`] has only the text of a path, never a
//! [`crate::GuardedPath`], and it is in no finding, so no [`crate::Cleaner`] sees it.

use std::{
    cmp::Reverse,
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::{
    UnmeasuredReason,
    expand::Expander,
    owner::{Apps, Owner},
    unix_ms,
};
use crate::{
    Catalog, InUse, PathGuard, ScanError, Tier,
    access::{OffLimits, skipped},
    in_use::OpenFiles,
    lens::{Kept, trash::Limits},
    measure::{Meter, reason_for},
    pattern::PathSet,
    walk::{Excluded, WalkOptions},
};

/// What `undust scan` calls large if nobody says otherwise.
pub const DEFAULT_MIN_BYTES: u64 = 200_000_000;

/// The user has to look at them, and so has a rule that covers them later.
const TIER: Tier = Tier::CheckFirst;

/// Folders in which every app or tool has its own.
const PLACES: &[&str] = &[
    "Library/Caches",
    "Library/Application Support",
    "Library/Containers",
    "Library/Group Containers",
    "Library/Logs",
    ".cache",
    ".local/share",
];

/// Hidden folders in the home folder that are not a tool's own: those above, the one
/// around `share`, and the Trash.
const NOT_ONE_TOOL: &[&str] = &[".cache", ".local", ".trash"];

#[derive(Clone, Debug, Serialize)]
pub struct UnknownFolders {
    /// Smaller ones are left out.
    pub min_bytes: u64,
    /// How many folders were measured.
    pub folders_checked: usize,
    /// The largest first.
    pub folders: Vec<UnknownFolder>,
    /// What could not be measured, so it may be large as well.
    pub unmeasured: Vec<Gap>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Gap {
    pub path: String,
    pub reason: UnmeasuredReason,
}

/// Sizes are without what rules know and what the path guard protects in there.
#[derive(Clone, Debug, Serialize)]
pub struct UnknownFolder {
    pub path: String,
    /// Always 2. Never selected and never cleaned all the same.
    pub tier: Tier,
    pub owner: Option<Owner>,
    /// See [`super::Item`] for the sizes and times.
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    pub reclaimable_bytes: u64,
    pub files: u64,
    pub changed_unix_ms: Option<u64>,
    pub last_used_unix_ms: Option<u64>,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    pub in_use: InUse,
    /// Rules know another part of it, which is not in the sizes.
    pub partly_known: bool,
    /// Why Undust would not move it to the Trash even if the user picks it in Space Lens.
    pub kept_because: Option<Kept>,
}

pub(super) struct Search<'a> {
    pub guard: &'a PathGuard,
    pub catalog: &'a Catalog,
    pub off_limits: &'a OffLimits,
    pub expander: &'a Expander<'a>,
    /// Everything that a rule matched, whether it is offered or not.
    pub known: &'a [PathBuf],
    pub open: &'a OpenFiles,
    pub applications: &'a [PathBuf],
    pub min_bytes: u64,
}

impl Search<'_> {
    /// `meter` has measured what the rules found, so shared data does not count again.
    pub fn run(&self, walk: &WalkOptions, meter: &mut Meter) -> Result<UnknownFolders, ScanError> {
        // Not even looking at what needs an access that is missing.
        let is_open = |path: &PathBuf| self.off_limits.covering(path).is_none();
        let protected: Vec<PathBuf> = self.guard.protected_places().filter(is_open).collect();
        let excluded = Excluded::new(self.known.iter().chain(&protected).map(PathBuf::as_path));
        let mut gaps = Vec::new();
        let folders = self.candidates(&excluded, &mut gaps);

        let nothing = PathSet::default();
        let mut found = Vec::new();
        meter.set_options(WalkOptions { excluded, ..walk.clone() });
        meter.measure_all(
            &folders,
            |folder| (folder.as_path(), &nothing),
            |folder, m| {
                let complete = m.gaps.is_empty();
                gaps.extend(m.gaps.iter().cloned());
                if m.allocated >= self.min_bytes && m.files + m.folders > 0 {
                    found.push((folder.clone(), m, complete));
                }
            },
        )?;
        found.sort_by(|a, b| (Reverse(a.1.allocated), &a.0).cmp(&(Reverse(b.1.allocated), &b.0)));

        let folders_checked = folders.len();
        let mut folders = Vec::new();
        if !found.is_empty() {
            let limits = Limits::new(self.guard, self.catalog, self.off_limits)?;
            let apps = Apps::read(self.applications, walk).with_launch_agents(self.guard.home());
            folders.extend(found.into_iter().map(|(path, m, complete)| UnknownFolder {
                tier: TIER,
                owner: apps.owner(&path, self.guard.home()),
                logical_bytes: m.logical,
                allocated_bytes: m.allocated,
                reclaimable_bytes: m.reclaimable,
                files: m.files,
                changed_unix_ms: m.newest.and_then(unix_ms),
                last_used_unix_ms: m.last_used.and_then(unix_ms),
                complete,
                in_use: self.open.check(&path),
                partly_known: self.known.iter().any(|known| known.starts_with(&path)),
                kept_because:
                    limits.check(&path).err().or_else(|| (!complete).then_some(Kept::Incomplete)),
                path: path.display().to_string(),
            }));
        }
        let mut seen = HashSet::new();
        gaps.retain(|gap| seen.insert(gap.0.clone()));
        Ok(UnknownFolders {
            min_bytes: self.min_bytes,
            folders_checked,
            folders,
            unmeasured: gaps
                .into_iter()
                .map(|(path, reason)| Gap { path: path.display().to_string(), reason })
                .collect(),
        })
    }

    /// Every folder that belongs to one app or tool and is not known as a whole.
    fn candidates(
        &self,
        excluded: &Excluded,
        gaps: &mut Vec<(PathBuf, UnmeasuredReason)>,
    ) -> Vec<PathBuf> {
        let home = self.guard.home();
        let mut out = Vec::new();
        for place in PLACES {
            // Plain names, so there is nothing that could be wrong with the pattern.
            let Ok(expanded) = self.expander.expand(&home.join(place)) else { continue };
            gaps.extend(expanded.gaps.iter().cloned());
            for found in &expanded.found {
                match found.closed {
                    Some(why) => gaps.push((found.path.clone(), why)),
                    None => self.folders_in(&found.path, |_| true, excluded, &mut out, gaps),
                }
            }
        }
        let is_tool = |name: &str| {
            let name = name.to_lowercase();
            name.starts_with('.') && !NOT_ONE_TOOL.contains(&name.as_str())
        };
        self.folders_in(home, is_tool, excluded, &mut out, gaps);
        out
    }

    fn folders_in(
        &self,
        place: &Path,
        wanted: impl Fn(&str) -> bool,
        excluded: &Excluded,
        out: &mut Vec<PathBuf>,
        gaps: &mut Vec<(PathBuf, UnmeasuredReason)>,
    ) {
        use std::os::unix::fs::MetadataExt;

        let children = match self.expander.list(place) {
            Ok(children) => children,
            Err(why) => return gaps.extend(why.map(|why| (place.to_path_buf(), why))),
        };
        for child in children.iter() {
            let name = child.file_name().unwrap_or_default().to_string_lossy();
            if !wanted(&name) {
                continue;
            }
            if let Some(place) = self.off_limits.covering(child) {
                gaps.extend(skipped(place));
                continue;
            }
            match fs::symlink_metadata(child) {
                // A link is no folder, so nothing outside of the place is ever entered.
                Ok(meta) if !meta.is_dir() || excluded.contains((meta.dev(), meta.ino())) => {}
                Ok(_) => out.push(child.clone()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => gaps.push((child.clone(), reason_for(&e))),
            }
        }
    }
}
