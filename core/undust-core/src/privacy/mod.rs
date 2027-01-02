//! What apps may do, and the traces that using a Mac leaves behind.
//!
//! * [`permissions`]: which apps may use the camera, the microphone, the screen and so
//!   on. Only a list: macOS changes these in System Settings.
//! * [`traces`]: the history of downloads, shells and browsers, and thumbnails. Removing
//!   them is **tidying, not protection**, and Undust says so.
//!
//! All traces are personal data. None is ever selected for the user or in bulk. The user
//! names a single one, and only an item that Undust lists itself.
//! [`Cleaner::plan_trace`](crate::Cleaner::plan_trace) checks it, and the move goes
//! through the same path guard, Trash and journal as every cleanup.

mod permissions;
mod traces;

pub use self::{
    permissions::{AppAccess, Client, Decision, PermissionPlaces, PermissionReport, permissions},
    traces::{Trace, TraceError, TraceKind, TracePlan, TraceReport, TraceScan},
};
