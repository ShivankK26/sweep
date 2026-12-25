//! Sweep's engine.
//!
//! The safety model comes first and everything else is built on it:
//!
//! * [`Tier`]: how risky it is to remove something.
//! * [`PathGuard`]: the one place that decides whether a path may ever be
//!   offered for cleanup. Only the guard can create a [`GuardedPath`], and both
//!   scan items and planned actions require one.
//! * [`scan`]: strictly read-only. What it cannot measure is reported as
//!   [`Unmeasured`], never guessed.
//! * [`Cleaner`]: moves scanned items to the [`Trash`] after checking each one
//!   again, and records it in the [`Journal`] so that [`undo()`] can put it back.
//! * [`audit()`]: lists what starts by itself and who signed it. Read-only too.
//!
//! **Nothing here deletes user data.** All changes to the disk are in `disk.rs`
//! and `trash.rs`; `clippy.toml` bans the calls that could make one elsewhere.

pub mod action;
pub mod audit;
pub mod catalog;
pub mod clean;
mod disk;
pub mod guard;
pub mod in_use;
pub mod journal;
mod measure;
mod pattern;
pub mod rule;
pub mod scan;
mod tier;
pub mod trash;
pub mod undo;
pub mod validate;
pub mod walk;

pub use action::{ActionKind, PlannedAction};
pub use audit::{AuditError, AuditPlaces, AuditReport, SystemSignatures, audit};
pub use catalog::{Catalog, CatalogError};
pub use clean::{CleanReport, Cleaner, Plan, Selection, SkipReason};
pub use disk::ItemId;
pub use guard::{DenyReason, GuardedPath, PathGuard};
pub use in_use::{InUse, InUseProbe, OpenPath, SystemProbe};
pub use journal::{History, Journal, JournalError};
pub use rule::Rule;
pub use scan::{ScanError, ScanOptions, ScanReport, Unmeasured, UnmeasuredReason, scan};
pub use tier::Tier;
pub use trash::{FolderTrash, Trash, system_trash};
pub use undo::{UndoError, UndoOutcome, UndoTarget, undo};
pub use walk::{CancelToken, WalkOptions, Walker};
