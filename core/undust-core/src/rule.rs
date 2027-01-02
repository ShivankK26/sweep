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
    pub category: Category,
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
    /// Only for `native_command`: the program that does the work.
    pub tool: Option<Tool>,
    pub action: Action,
    pub rebuild: Rebuild,
    pub explanation: String,
    pub warning: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    pub verified: Option<Verified>,
    /// Why the rule is turned off in this release, the kill switch for a rule that turned
    /// out to be wrong. It then only shows what it finds, like a tier 3 rule. On one Mac
    /// alone, `undust rules disable` does the same, see `guard/rules_off.rs`.
    pub disabled: Option<String>,
}

impl Rule {
    /// The tier Undust acts on. A rule only counts as "Safest" once someone has
    /// measured it on a real Mac; until then it is "Check first". A disabled rule acts
    /// as "Personal" at most, so it never moves or runs anything.
    pub fn effective_tier(&self) -> Tier {
        if self.disabled.is_some() {
            self.tier.max(Tier::Personal)
        } else if self.tier == Tier::Safest && self.verified.is_none() {
            Tier::CheckFirst
        } else {
            self.tier
        }
    }
}

/// The part of the app a rule belongs to. Says nothing about safety.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Browsers,
    Developer,
    /// Models that run on this Mac. Large, and slow or impossible to get back.
    AiModels,
    /// Everything else: logs, and caches of ordinary apps.
    System,
}

impl Category {
    pub const ALL: [Category; 4] =
        [Category::Browsers, Category::Developer, Category::AiModels, Category::System];

    pub fn label(self) -> &'static str {
        match self {
            Category::Browsers => "Browsers",
            Category::Developer => "Developer",
            Category::AiModels => "AI Models",
            Category::System => "System",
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
}

/// The owner tool of a `native_command`. All commands here only ask it
/// something; `crate::tool` lists the ones that are allowed.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// The program to look for, e.g. `brew`.
    pub name: String,
    /// Prints the version. This is also how Undust knows that the tool works.
    pub version_command: Vec<String>,
    /// Versions the rule was written for, e.g. `>=4, <8`.
    pub versions: String,
    /// Where the tool says it will delete. Has to be inside the rule's items.
    #[serde(default)]
    pub locations: Vec<Location>,
    /// What else has to be true.
    #[serde(default)]
    pub checks: Vec<ToolCheck>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Location {
    /// Prints one folder.
    pub command: Vec<String>,
    /// The part of that folder which the tool deletes.
    pub subfolder: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolCheck {
    pub command: Vec<String>,
    /// Regex that the answer, without spaces around it, has to match.
    pub pattern: String,
    /// What it means if it does not.
    pub otherwise: String,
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
    /// `glob` and `children` only: of the items in one folder, the newest version
    /// stays, and so does any that a link next to them or in `keep_linked_from` leads
    /// to. If a name is no version, all of that folder stays.
    #[serde(default)]
    pub keep_newest: bool,
    /// Links, such as `~/.local/bin/claude`, that lead to the version in use.
    #[serde(default)]
    pub keep_linked_from: Vec<String>,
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
    /// How to read what `command` prints.
    pub parse: Option<SizeParser>,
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
    /// Ask the owner tool. A scan starts no programs, so there it is unmeasured.
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeParser {
    /// The reclaimable build cache in the JSON lines of `docker system df`.
    DockerBuildCache,
    /// The unavailable devices in the JSON of `simctl list`. Undust measures
    /// their folders itself.
    SimctlUnavailable,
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
    /// Prints what `command` would do. Not every tool can.
    pub dry_run_command: Option<Vec<String>>,
    /// Finds the paths in the output of `dry_run_command`: a regex for a line,
    /// with the path as its only group. The path guard checks each of them.
    pub dry_run_paths: Option<String>,
    /// `native_command` has to say `false`, so that nobody misses it.
    pub undoable: Option<bool>,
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
