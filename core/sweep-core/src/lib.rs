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
//!
//! Phase 0 contains **no code that deletes, moves or purges anything**.
//! `clippy.toml` bans the standard library calls that could.

pub mod action;
pub mod catalog;
pub mod guard;
pub mod in_use;
pub mod journal;
mod measure;
mod pattern;
pub mod rule;
pub mod scan;
mod tier;
pub mod validate;

pub use action::{ActionKind, PlannedAction};
pub use catalog::{Catalog, CatalogError};
pub use guard::{DenyReason, GuardedPath, PathGuard};
pub use in_use::{InUse, InUseProbe, SystemProbe};
pub use rule::Rule;
pub use scan::{ScanError, ScanOptions, ScanReport, Unmeasured, UnmeasuredReason, scan};
pub use tier::Tier;
