//! What build tools leave in the user's projects, such as `node_modules` or `target`.
//!
//! 1. [`Roots`] knows the folders to look into.
//! 2. [`Purger::find`] walks through them and lists every [`Artifact`] by project, with its
//!    size and, if it has to stay, why. It changes nothing. The only program it starts is
//!    git, to ask which files are tracked.
//! 3. [`Purger::run`] moves those that the user chose to the Trash, through `mover.rs` and
//!    the journal like every other cleanup. Right before each move everything is checked
//!    again.
//!
//! **A name is not enough.** A `build` folder is an artifact only next to a file that says
//! which tool made it, see [`KINDS`]. Without one it is an ordinary folder.
//!
//! **When unsure, it stays:** what git tracks, or cannot say anything about; a new folder
//! that git does not ignore, if it has a name that people use too; a project that was used
//! lately, or in which a program works right now; and whatever the path guard refuses.
//!
//! Links are never followed. Hidden folders, apps and other packages are not entered,
//! because the `node_modules` of an installed program looks just like that of a project.

mod clean;
mod find;
mod git;
mod kinds;
mod roots;

use std::{path::Path, path::PathBuf, time::Duration};

use serde::Serialize;

pub use self::{
    clean::{PurgeError, PurgeResult, PurgedArtifact, StayingArtifact},
    kinds::{KINDS, Kind, TAGGED},
    roots::{DEFAULT_ROOTS, ResolvedRoots, Root, RootProblem, Roots, RootsError, UnusedRoot},
};
use crate::{
    Catalog, InUseProbe, PathGuard, SkipReason, Tier, Tools, Trash, UnmeasuredReason, WalkOptions,
    lens::Kept,
};

/// What the journal says instead of a rule. The name of the artifact follows.
pub const RULE_PREFIX: &str = "purge:";

/// A project has to be unused for this long unless the user says something else.
pub const DEFAULT_MIN_AGE: Duration = Duration::from_secs(7 * 86_400);

/// Finds artifacts and moves them.
pub struct Purger<'a> {
    /// The whole one. What its tier 3 and 4 rules are about stays here too.
    pub catalog: &'a Catalog,
    pub guard: &'a PathGuard,
    pub probe: &'a dyn InUseProbe,
    pub trash: &'a dyn Trash,
    /// Only used to ask git.
    pub tools: &'a Tools,
    pub walk: WalkOptions,
}

#[derive(Clone, Debug, Serialize)]
pub struct PurgeReport {
    pub min_age_days: u64,
    /// The one that was used last comes last.
    pub projects: Vec<Project>,
    /// What could not be looked into.
    pub unmeasured: Vec<Gap>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Gap {
    pub path: PathBuf,
    pub reason: UnmeasuredReason,
}

/// Everything that belongs together, such as a repository or a monorepo.
#[derive(Clone, Debug, Serialize)]
pub struct Project {
    pub path: PathBuf,
    /// When a file of the project, or something in an artifact, last changed. Hidden
    /// folders do not count. `None` if unknown, and then nothing in it can go.
    pub last_used_unix_ms: Option<u64>,
    /// What comes back if everything that can go does.
    pub reclaimable_bytes: u64,
    /// By path.
    pub artifacts: Vec<Artifact>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Artifact {
    path: PathBuf,
    #[serde(serialize_with = "name_of")]
    kind: &'static Kind,
    tier: Tier,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    /// What comes back once the Trash is emptied. Less than `allocated_bytes` if something
    /// else uses the same data, such as the store of pnpm.
    pub reclaimable_bytes: u64,
    pub files: u64,
    pub changed_unix_ms: Option<u64>,
    /// `None` if it can go.
    pub stays: Option<Stays>,
    /// The project it is in.
    #[serde(skip)]
    project: PathBuf,
    #[serde(skip)]
    fingerprint: u64,
}

fn name_of<S: serde::Serializer>(kind: &&'static Kind, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(kind.name)
}

impl Artifact {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn kind(&self) -> &'static Kind {
        self.kind
    }

    pub fn tier(&self) -> Tier {
        self.tier
    }
}

impl PurgeReport {
    pub fn artifacts(&self) -> impl Iterator<Item = &Artifact> {
        self.projects.iter().flat_map(|project| &project.artifacts)
    }

    /// Everything that can go.
    pub fn ready(&self) -> impl Iterator<Item = &Artifact> {
        self.artifacts().filter(|artifact| artifact.stays.is_none())
    }
}

/// Why an artifact stays where it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum Stays {
    #[error("for review only. It says that it is a cache, but not of what")]
    ReviewOnly,
    #[error("there is no {0} next to it, so nothing says how to get it back")]
    NoMarker(String),
    #[error("git tracks files in it")]
    GitTracks,
    #[error("git neither tracks nor ignores it, so it may be your work")]
    GitDoesNotIgnore,
    #[error("the project has work that is only on this Mac: {0}")]
    NotSaved(String),
    #[error("cannot tell whether all work in the project is saved elsewhere: {0}")]
    SavedUnknown(String),
    #[error("cannot tell whether git tracks it: {0}")]
    GitUnknown(String),
    #[error("it contains a git repository of its own, {0}")]
    HasRepository(String),
    #[error("the project was used in the last {0} days")]
    UsedLately(u64),
    #[error("cannot tell when the project was last used")]
    AgeUnknown,
    #[error("the project is in use: {0}")]
    InUse(String),
    #[error("cannot tell whether the project is in use: {0}")]
    InUseUnknown(String),
    #[error("{0}")]
    Protected(String),
    #[error("parts of it could not be read, so it cannot be checked")]
    Incomplete,
    #[error("it changed since the scan")]
    Changed,
    #[error("it failed: {0}")]
    Failed(String),
}

impl From<Kept> for Stays {
    fn from(kept: Kept) -> Self {
        Stays::Protected(kept.to_string())
    }
}

impl From<SkipReason> for Stays {
    fn from(reason: SkipReason) -> Self {
        match reason {
            SkipReason::Failed(why) => Stays::Failed(why),
            SkipReason::Changed => Stays::Changed,
            SkipReason::Incomplete => Stays::Incomplete,
            other => Stays::Protected(other.to_string()),
        }
    }
}
