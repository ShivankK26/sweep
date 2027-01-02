//! Which folders are large. One look at each part of the disk, and further down only where
//! it pays off.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{Draft, Part, Reporter, Section};
use crate::{SizeTree, UnmeasuredReason, WalkOptions, walk::Excluded};

/// A folder and the largest ones in it. Those are a part of it, so do not add them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Folder {
    pub path: String,
    pub bytes: u64,
    /// `false` if parts could not be read, so it is larger.
    pub complete: bool,
    pub folders: Vec<Folder>,
}

/// What is known about the block that macOS calls "System Data".
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SystemData {
    pub explanation: &'static str,
    /// The largest known parts. Nothing in one of them is in another.
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Overview {
    /// None of these is inside of another.
    pub folders: Vec<Folder>,
    pub system_data: SystemData,
}

const SYSTEM_DATA: &str = "\"System Data\" is a label and no folder: macOS puts there what it \
     cannot sort anywhere else. That is mostly what is in the Library folders and in \
     /private/var, and snapshots.";

/// Below the root of the disk.
const PLACES: &[&str] = &["Applications", "Library", "opt/homebrew", "private/var", "usr/local"];

/// Where developer tools keep what they need, in the home folder. Always looked into.
const LOOKED_INTO: &[&str] = &["Library", "Library/Developer", "Library/Caches"];

/// The user's own. Names of folders in there are nobody's business.
const PRIVATE: &[&str] =
    &["Desktop", "Documents", "Downloads", "Movies", "Music", "Pictures", "Public"];

/// Parts of "System Data" in the home folder.
const SYSTEM_DATA_AT_HOME: &[&str] = &[
    "Library/Application Support",
    "Library/Caches",
    "Library/Containers",
    "Library/Developer",
    "Library/Group Containers",
    "Library/Logs",
];

const MOST_FOLDERS: usize = 12;
const DEEPEST: usize = 3;
/// A smaller part of what was measured is not worth a line.
const SMALLEST_SHARE: f64 = 0.01;
/// And a smaller one is not worth a look inside.
const SHARE_TO_LOOK_INTO: f64 = 0.1;

pub fn look(reporter: &Reporter, draft: &mut Draft) -> Overview {
    let home = reporter.guard.home();
    let system = &reporter.places.system;
    let roots: Vec<PathBuf> = std::iter::once(home.to_path_buf())
        .chain(PLACES.iter().map(|place| system.join(place)))
        // Homebrew is in `/usr/local` on older Macs, and somebody may link one to the other.
        .filter(|path| path.symlink_metadata().is_ok_and(|meta| meta.is_dir()))
        .collect();
    let mut trees = Vec::new();
    for root in &roots {
        // A home folder may be in `/private/var`, as in tests.
        let others = roots.iter().filter(|other| *other != root && other.starts_with(root));
        let excluded = Excluded::new(others.map(PathBuf::as_path));
        let walk = WalkOptions { excluded, ..draft.ledger.walk().clone() };
        match SizeTree::scan(root, &walk) {
            Ok(tree) => trees.push((root, tree)),
            Err(_) => draft.ledger.note_gaps([(root.clone(), UnmeasuredReason::ReadError)]),
        }
    }
    let whole = trees.iter().map(|(_, tree)| tree.whole().0).sum();
    let mut folders = Vec::new();
    let mut system_data = Vec::new();
    for (root, tree) in &trees {
        if *root == home {
            // Elsewhere, gaps are normal: that is for macOS and for other users.
            let gaps = tree.gaps().iter().filter(|gap| {
                use UnmeasuredReason::{CloudPlaceholder, OtherVolume};
                !matches!(gap.reason, OtherVolume | CloudPlaceholder)
            });
            draft.ledger.note_gaps(gaps.map(|gap| (gap.path.clone(), gap.reason)));
        }
        let (bytes, complete) = tree.whole();
        let folder = Folder {
            path: root.display().to_string(),
            bytes,
            complete,
            folders: Drill { tree, home, whole }.below(0, root, 1),
        };
        if *root == home {
            let parts = SYSTEM_DATA_AT_HOME.iter().filter_map(|place| {
                let bytes = size_of(tree, place)?;
                Some(Part { name: format!("~/{place}"), bytes: Some(bytes) })
            });
            system_data.extend(parts);
        } else if root.ends_with("Library") || root.ends_with("var") {
            system_data.push(Part { name: folder.path.clone(), bytes: Some(bytes) });
        }
        folders.push(folder);
    }
    system_data.sort_by_key(|part| std::cmp::Reverse(part.bytes));
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.bytes));
    if folders.iter().any(|folder| !folder.complete) {
        draft.partly(
            Section::Measure,
            "Some folders belong to macOS or to other users, or need Full Disk Access. What is \
             in them is missing in the sizes marked with \"≥\"",
        );
    }
    Overview { folders, system_data: SystemData { explanation: SYSTEM_DATA, parts: system_data } }
}

fn size_of(tree: &SizeTree, place: &str) -> Option<u64> {
    let mut at = (0, 0);
    for name in place.split('/') {
        let (id, _, bytes, _) =
            tree.largest(at.0).into_iter().find(|(_, other, ..)| other == name)?;
        at = (id, bytes);
    }
    Some(at.1)
}

struct Drill<'a> {
    tree: &'a SizeTree,
    home: &'a Path,
    /// Everything that was measured, in all trees.
    whole: u64,
}

impl Drill<'_> {
    fn below(&self, id: u32, path: &Path, depth: usize) -> Vec<Folder> {
        let share = |share: f64| (self.whole as f64 * share) as u64;
        let largest = self.tree.largest(id).into_iter();
        largest
            .take(MOST_FOLDERS)
            .filter(|(_, _, bytes, _)| *bytes > 0 && *bytes >= share(SMALLEST_SHARE))
            .map(|(id, name, bytes, complete)| {
                let path = path.join(name);
                let inside = path.strip_prefix(self.home).ok();
                let is_one_of = |list: &[&str]| {
                    inside.is_some_and(|b| list.iter().any(|name| b == Path::new(name)))
                };
                let is_large = bytes >= share(SHARE_TO_LOOK_INTO) && !is_one_of(PRIVATE);
                let go_on = depth < DEEPEST && (is_large || is_one_of(LOOKED_INTO));
                Folder {
                    path: path.display().to_string(),
                    bytes,
                    complete,
                    folders: if go_on { self.below(id, &path, depth + 1) } else { Vec::new() },
                }
            })
            .collect()
    }
}
