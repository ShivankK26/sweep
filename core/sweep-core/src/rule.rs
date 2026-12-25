//! The YAML rule schema. `rules/README.md` documents every field.
//!
//! Unknown fields are errors, so a typo such as `never_tuch` cannot silently
//! remove a protection.

use serde::{Deserialize, Serialize};

use crate::Tier;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub app: App,
    pub tier: Tier,
    #[serde(default)]
    pub targets: Vec<Target>,
    /// Globs. An item that matches, lies inside or contains one is withheld.
    #[serde(default)]
    pub never_touch: Vec<String>,
    #[serde(default)]
    pub size: Size,
    #[serde(default)]
    pub in_use: InUseCheck,
    pub action: Action,
    pub rebuild: Rebuild,
    pub explanation: String,
    pub warning: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    pub verified: Option<Verified>,
}

impl Rule {
    /// The tier Sweep acts on. A rule only counts as "Safest" once someone has
    /// measured it on a real Mac; until then it is "Check first".
    pub fn effective_tier(&self) -> Tier {
        if self.tier == Tier::Safest && self.verified.is_none() {
            Tier::CheckFirst
        } else {
            self.tier
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub name: String,
    #[serde(default)]
    pub bundle_ids: Vec<String>,
    pub team_id: Option<String>,
    #[serde(default)]
    pub detect: Detect,
}

/// How to tell that the owning tool is installed. Needed before an owner
/// command may run, so nothing evaluates it yet.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detect {
    #[serde(default)]
    pub paths_exist: Vec<String>,
    #[serde(default)]
    pub commands: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Starts with `~/` or `/`. May use `*`, `?`, `[..]` and `{a,b}`.
    pub path: String,
    #[serde(default)]
    pub search: Search,
    /// `walk` only: 1 is a direct child of `path`.
    pub min_depth: Option<usize>,
    pub max_depth: Option<usize>,
    /// Regexes on the item's path relative to the folder searched, or on its
    /// name for `file` and `glob`. Empty means everything.
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Only items whose newest content is at least this old.
    pub min_age_days: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Search {
    /// Each direct child of `path` is an item.
    Children,
    /// Each match of the glob in `path` is an item.
    Glob,
    /// Each file below `path` is an item.
    Walk,
    /// `path` itself is the item.
    #[default]
    File,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    #[serde(default)]
    pub method: SizeMethod,
    pub command: Option<Vec<String>>,
    pub parse: Option<String>,
    /// The action may free less than the measured size, e.g. because the owner
    /// tool decides what to remove. Shown as "up to".
    #[serde(default)]
    pub upper_bound: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeMethod {
    /// Allocated blocks, like `du`.
    #[default]
    DuAllocated,
    /// Ask the owner tool. Reported as unmeasured until commands may run.
    Command,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InUseCheck {
    /// Executable names, compared exactly.
    #[serde(default)]
    pub processes: Vec<String>,
    /// Globs. If one exists, the app is running.
    #[serde(default)]
    pub lock_files: Vec<String>,
    pub command: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionType {
    /// Move to the Trash. Undoable until the Trash is emptied.
    Trash,
    /// Run the owner tool. Deletes immediately, not undoable.
    NativeCommand,
    /// Show it, offer nothing.
    ReviewOnly,
    /// Send the user to the owning app.
    OpenUi,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    #[serde(rename = "type")]
    pub kind: ActionType,
    pub command: Option<Vec<String>>,
    pub dry_run_command: Option<Vec<String>>,
    #[serde(default = "yes")]
    pub requires_confirmation: bool,
    #[serde(default)]
    pub requires_admin: bool,
    #[serde(default)]
    pub quit_and_relaunch: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rebuild {
    pub cost: RebuildCost,
    #[serde(default)]
    pub notes: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RebuildCost {
    None,
    Low,
    Medium,
    High,
    Irreplaceable,
}

/// Proof that someone ran the rule on a real Mac.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verified {
    pub macos: String,
    pub app_version: Option<String>,
    pub measured_bytes: u64,
    /// `YYYY-MM-DD`
    pub date: String,
}
