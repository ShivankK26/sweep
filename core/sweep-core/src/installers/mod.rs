//! Installers that are left in the download folders: disk images, packages, archives with
//! apps in them, and firmware.
//!
//! 1. [`InstallerFinder::find`] looks into the few folders in [`ROOTS`] and lists every
//!    installer with its size, when it was last used, whether this Mac already has what is
//!    in it, and why it has to stay if it does. It changes nothing.
//! 2. [`InstallerFinder::run`] moves those that the user chose to the Trash, through
//!    `mover.rs` and the journal like every other cleanup. Right before each move everything
//!    is checked again.
//!
//! **What is installed is tier 1, everything else tier 2.** "Installed" needs proof, see
//! `installed.rs`. A download that is not complete is tier 4, and so is what the path guard
//! refuses, such as the folder of Mail. A disk image that can be written to is tier 3: people
//! keep their own files in those.
//!
//! These are files in `~/Downloads`, `~/Desktop` and `~/Documents`, so single files go through
//! the guard for files that the user picked (`guard/picked.rs`). A package that is a folder
//! goes through the general one, which refuses the last two. What is in `~/Public` and
//! `/Users/Shared` is tier 3, because others may need it, and the guards refuse the rest of
//! [`ROOTS`] anyway.

mod archive;
mod clean;
mod find;
mod inspect;
mod installed;
mod mounted;

use std::path::{Path, PathBuf};

use serde::Serialize;

pub use self::{
    clean::{InstallerError, InstallerResult, MovedInstaller, StayingInstaller},
    find::{Base, ROOTS, Root},
    installed::{Basis, Installed, InstalledPlaces},
    mounted::{InstallerProbe, MountedImage, SystemInstallerProbe},
};
use crate::{
    Catalog, InUseProbe, PathGuard, SkipReason, Tier, Trash, UnmeasuredReason, WalkOptions,
    lens::Kept,
};

/// What the journal says instead of a rule. The undo then uses the guard for picks.
pub const RULE_ID: &str = "picked:installers";

/// Finds installers and moves them.
pub struct InstallerFinder<'a> {
    /// The whole one. What its tier 3 and 4 rules are about stays here too.
    pub catalog: &'a Catalog,
    pub guard: &'a PathGuard,
    pub probe: &'a dyn InUseProbe,
    pub images: &'a dyn InstallerProbe,
    pub trash: &'a dyn Trash,
    pub installed: InstalledPlaces,
    pub walk: WalkOptions,
    /// `/Users/Shared`, or a stand-in for it.
    pub users_shared: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
pub struct InstallerReport {
    /// Folders that were looked into.
    pub folders: Vec<PathBuf>,
    /// The safest first, then the largest.
    pub installers: Vec<Installer>,
    /// What could not be looked into.
    pub unmeasured: Vec<Gap>,
    /// Folders that iCloud Drive probably keeps in sync. What goes to the Trash from there
    /// also disappears from the user's other devices.
    pub synced_by_icloud: Vec<PathBuf>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Gap {
    pub path: PathBuf,
    pub reason: UnmeasuredReason,
}

#[derive(Clone, Debug, Serialize)]
pub struct Installer {
    path: PathBuf,
    pub kind: InstallerKind,
    tier: Tier,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    /// What comes back once the Trash is emptied. Less than `allocated_bytes` if something
    /// else uses the same data, such as a copy of the file.
    pub reclaimable_bytes: u64,
    /// The latest time it was opened, read or written.
    pub last_used_unix_ms: Option<u64>,
    /// Whether this Mac has what is in it.
    pub installed: Installed,
    /// `None` if it can go.
    pub stays: Option<Stays>,
    #[serde(skip)]
    fingerprint: u64,
}

impl Installer {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn tier(&self) -> Tier {
        self.tier
    }
}

impl InstallerReport {
    /// Everything that can go.
    pub fn ready(&self) -> impl Iterator<Item = &Installer> {
        self.installers.iter().filter(|installer| installer.stays.is_none())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallerKind {
    /// `.dmg`
    DiskImage,
    /// `.pkg` and `.mpkg`
    Package,
    /// `.zip` with an app or installer in it.
    Archive,
    /// `.xip`, which only Apple can make. Xcode comes in one.
    SignedArchive,
    /// `.iso`
    DiscImage,
    /// `.ipsw`
    Firmware,
    /// Of anything.
    PartialDownload,
}

impl InstallerKind {
    /// By the name alone.
    pub(crate) fn of(name: &str) -> Option<Self> {
        let (_, extension) = name.rsplit_once('.')?;
        Some(match extension.to_ascii_lowercase().as_str() {
            "dmg" => Self::DiskImage,
            "pkg" | "mpkg" => Self::Package,
            "zip" => Self::Archive,
            "xip" => Self::SignedArchive,
            "iso" => Self::DiscImage,
            "ipsw" => Self::Firmware,
            extension if PARTIAL.contains(&extension) => Self::PartialDownload,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::DiskImage => "disk image",
            Self::Package => "package",
            Self::Archive => "archive",
            Self::SignedArchive => "archive by Apple",
            Self::DiscImage => "disc image",
            Self::Firmware => "firmware",
            Self::PartialDownload => "partial download",
        }
    }
}

/// How browsers and download tools call a file until it is complete. Some of them write into
/// the final file instead, and keep a note with such a name next to it.
const PARTIAL: &[&str] = &["aria2", "crdownload", "download", "opdownload", "part", "partial"];

/// Why an installer stays where it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum Stays {
    #[error("the download is not complete")]
    Downloading,
    #[error("for review only. It may hold your own files")]
    ReviewOnly,
    #[error("the disk image is open{0}")]
    Mounted(String),
    #[error("cannot tell whether the disk image is open: {0}")]
    MountUnknown(String),
    #[error("it is in use: {0}")]
    InUse(String),
    #[error("cannot tell whether it is in use: {0}")]
    InUseUnknown(String),
    #[error("others on this Mac or in the network may need it, so it is only shown")]
    Shared,
    #[error("it is only in iCloud, so it takes up no space here")]
    OnlyInCloud,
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
