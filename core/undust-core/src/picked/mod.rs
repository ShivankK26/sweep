//! Duplicates and large files, and moving the ones that the user picked.
//!
//! Here Undust acts on the user's own files, also in `~/Documents` and the other folders
//! that [`PathGuard`] closes for everything else. So the way in is narrow:
//!
//! 1. [`find_duplicates`] and [`find_large`] only read. They return a list to show.
//! 2. [`PickedTrash::plan_duplicates`] and [`PickedTrash::plan_large`] take the paths
//!    that the user picked from such a list, and refuse any other. The result holds one
//!    [`Pick`] per file: the permission for this file as it is now, and nothing else.
//!    There is no pick for a folder, and no rule can make one.
//! 3. [`PickedTrash::run`] uses the plan up. Right before each move it checks again that
//!    the guard in `guard/picked.rs` accepts the file, that it did not change since the
//!    user saw it, and that nobody uses it.
//!
//! **Of duplicates, one copy always stays.** A plan that would take the last one is
//! refused as a whole, and before every move Undust looks for a copy that stays and is
//! unchanged since its content was compared.
//!
//! Everything goes to the Trash through `mover.rs`, with the journal and the undo of
//! every other cleanup.

use crate::installers;

pub mod duplicates;
pub(crate) mod find;
pub mod large;
mod trash;

pub use self::{
    duplicates::{
        CompareProgress, Duplicate, DuplicateGroup, DuplicateOptions, DuplicateReport, Keep,
        find_duplicates,
    },
    find::{FindError, FoundFile, Gap, Places},
    large::{LargeFile, LargeOptions, LargeReport, UsedBasis, find_large},
    trash::{PickError, PickPlan, PickReport, PickedMove, PickedTrash, Planned, RunError},
};
pub(crate) use trash::Pick;

/// What the journal says instead of a rule.
pub const DUPLICATES: &str = "picked:duplicates";
pub const LARGE_FILES: &str = "picked:large_files";

/// Whether an entry of the journal is about a file that the user picked here, or from the
/// list of installers.
pub(crate) fn is_pick(rule_id: &str) -> bool {
    [DUPLICATES, LARGE_FILES, installers::RULE_ID].contains(&rule_id)
}
