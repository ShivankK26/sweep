//! Undust's engine.
//!
//! The safety model comes first and everything else is built on it:
//!
//! * [`Tier`]: how risky it is to remove something.
//! * [`PathGuard`]: the one place that decides whether a path may ever be
//!   offered for cleanup. Only the guard can create a [`GuardedPath`], and both
//!   scan items and planned actions require one.
//! * [`scan`]: strictly read-only. Finds out what of the catalog exists, how large it is,
//!   whose it is and who uses it. What it cannot measure is reported as [`Unmeasured`],
//!   never guessed. An [`UnknownFolder`] is only to look at.
//! * [`full_disk_access()`]: whether macOS lets a scan see everything. If not, the
//!   scan skips what needs it and says so.
//! * [`Cleaner`]: moves scanned items to the [`Trash`] after checking each one
//!   again, and records it in the [`Journal`] so that [`undo()`] can put it back.
//! * [`SmartScan`]: a scan, its preview by tier, and cleaning what the user chose
//!   from it.
//! * [`sessions`]: past cleanups and what can still be put back. Read-only.
//! * [`SizeTree`]: what takes up space in any folder. [`LensTrash`] moves a part of it
//!   to the Trash, through the same guard and journal.
//! * [`Uninstaller`]: finds what belongs to an app and moves it to the Trash in
//!   the same way.
//! * [`picked`]: finds duplicates and large files, and moves single ones that the user
//!   picked, also in their documents.
//! * [`purge`]: finds what build tools leave in the user's projects, such as `node_modules`,
//!   and moves what the user chose.
//! * [`installers`]: finds installers in the download folders, says whether this Mac already
//!   has what is in them, and moves what the user chose.
//! * [`optimize`]: repairs that macOS has commands for, such as flushing the DNS cache. Each
//!   one runs only if the user wants it, and nothing can undo it.
//! * [`ModelLibrary`]: the AI models on this Mac, one by one. [`Cleaner::plan_models`]
//!   checks those that the user wants to remove.
//! * [`Tools`]: runs owner tools such as `brew cleanup`. Those delete for good,
//!   so a cleanup only starts them with [`Commands::Allowed`].
//! * [`Reporter`]: the whole Mac at a glance, by tier. Brings together what the others find,
//!   and only looks: of other programs it asks questions and nothing else.
//! * [`audit()`]: lists what starts by itself and who signed it. Read-only too.
//! * [`MalwareScanner`]: looks for malware with YARA rules. Read-only. [`MalwareTrash`]
//!   moves what the user picks from the result to the Trash, in the same way.
//! * [`browsers`]: browser extensions and what they may do. Read-only, and only if the
//!   user lets Undust read browser profiles.
//! * [`privacy`]: what apps may do, and traces such as the download history. The user can
//!   move single ones to the Trash.
//! * [`updates`]: which apps have a newer version. It can go online only if asked to, and it
//!   installs nothing.
//! * [`self_update`]: `undust update`. Downloads the newest release of Undust, checks it, and
//!   puts it in the place of the program that runs. Only when the user asks.
//! * [`Checkup`]: a scheduled check. Read-only as well, and enforced: it cannot change
//!   anything even if it tried. [`Planner`] knows when the next one is due.
//! * [`Sampler`]: reads memory use. It has no way to change anything.
//! * [`MemoryCleaner`]: Free Up Memory. Asks processes to end that nobody needs, and
//!   leaves alone everything it does not know enough about.
//! * [`SystemSampler`]: how busy the Mac is, for the menu bar. Nor has this one.
//!
//! **Undust itself never deletes user data.** All its changes to the disk are in
//! `disk.rs` and `trash.rs`, and only `tool.rs` starts programs. Only
//! `processes.rs` ends processes, and only `network.rs` uses the network. `clippy.toml`
//! bans the calls that could do any of that elsewhere.

pub mod access;
pub mod action;
pub mod audit;
pub mod browsers;
pub mod catalog;
pub mod clean;
pub mod command;
mod database;
pub mod developer;
mod disk;
pub mod free;
pub mod guard;
pub mod history;
pub mod in_use;
pub mod installers;
pub mod journal;
pub mod kept;
pub mod lens;
pub mod malware;
mod measure;
pub mod memory;
pub mod models;
mod mover;
pub mod network;
pub mod optimize;
mod pattern;
pub mod picked;
mod pool;
mod preflight;
pub mod privacy;
pub mod processes;
pub mod progress;
pub mod purge;
pub mod quarantine;
mod read_only;
pub mod renamed;
pub mod report;
pub mod rule;
pub mod scan;
pub mod schedule;
pub mod self_update;
pub mod smart_scan;
pub mod stats;
mod tier;
pub mod tool;
pub mod trash;
pub mod undo;
pub mod uninstall;
pub mod updates;
pub mod validate;
pub mod walk;

pub use access::{
    ContainerAccess, FullDiskAccess, ProtectedArea, container_access, full_disk_access,
    locked_app_data, protected_areas,
};
pub use action::{ActionKind, PlannedAction};
pub use audit::{AuditError, AuditPlaces, AuditReport, SystemSignatures, audit};
pub use catalog::{Catalog, CatalogError};
pub use clean::{CleanReport, Cleaner, Commands, Plan, Selection, SkipReason, Watch};
pub use command::{PlannedCommand, Ran};
pub use developer::DeveloperPreview;
pub use disk::ItemId;
pub use free::{Choice, FreeError, FreePlan, FreeReport, MemoryCleaner, SystemFacts};
pub use guard::{DenyReason, GuardedPath, PathGuard, rules_off};
pub use history::{ItemStatus, Session, session, sessions};
pub use in_use::{InUse, InUseProbe, OpenPath, Program, SystemProbe};
pub use journal::{History, Journal, JournalError};
pub use lens::{LensError, LensTrash, SizeTree};
pub use malware::{MalwareError, MalwareScanner, MalwareTrash, RuleSet};
pub use memory::{MemorySnapshot, Sampler};
pub use models::{ModelError, ModelLibrary, RemovalPlan};
pub use processes::SystemControl;
pub use progress::StepProgress;
pub use report::{Report, Reporter};
pub use rule::Rule;
pub use scan::{
    ScanError, ScanOptions, ScanReport, UnknownFolder, Unmeasured, UnmeasuredReason, scan,
};
pub use schedule::{CheckReport, Checkup, Planner, Schedule, ScheduleError};
pub use smart_scan::{Preview, SmartScan, SmartScanError};
pub use stats::{StatsSnapshot, SystemSampler};
pub use tier::Tier;
pub use tool::Tools;
pub use trash::{FolderTrash, Trash, platform_trash, system_trash};
pub use undo::{UndoError, UndoOutcome, UndoTarget, preview_undo, undo};
pub use uninstall::{UninstallError, Uninstaller};
pub use walk::{CancelToken, Progress, WalkOptions, Walker};
