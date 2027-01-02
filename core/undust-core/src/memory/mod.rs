//! Where the memory goes: system totals, memory per app and process, and
//! processes that look like they waste it.
//!
//! Strictly read-only. Nothing here can stop a process or free memory; for that, see
//! [`crate::free`].

#[cfg(not(target_os = "macos"))]
mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
pub(crate) mod process;
pub(crate) mod sampler;
mod suspects;
#[cfg(test)]
mod tests;
mod vm;

use std::{path::PathBuf, time::Duration};

use serde::{Deserialize, Serialize};

#[cfg(not(target_os = "macos"))]
use linux as os;
#[cfg(target_os = "macos")]
use macos as os;

pub use sampler::{Look, Sampler};

/// Only the totals, without looking at any process.
pub fn system_memory() -> std::io::Result<SystemMemory> {
    os::system()
}

/// One process as it is now, or `None` if there is none with this number.
pub(crate) fn process(pid: i32) -> Option<process::Reading> {
    os::process(pid)
}

/// Everything one look at the memory found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MemorySnapshot {
    pub report_version: u32,
    pub system: SystemMemory,
    /// Processes grouped by the app they belong to, largest first.
    pub apps: Vec<AppMemory>,
    /// Largest first.
    pub processes: Vec<ProcessMemory>,
    /// Processes of other users, whose memory macOS does not show. They are
    /// part of `system`, but not of `apps` and `processes`.
    pub unreadable_processes: usize,
    /// How long this sampler has been watching. Growth and idleness are only
    /// visible over time.
    pub watched_secs: u64,
    /// Largest first. Hints, not verdicts.
    pub suspects: Vec<Suspect>,
}

/// The same terms as Activity Monitor. `app`, `wired`, `compressed`,
/// `cached`, `free` and `other` add up to `total`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SystemMemory {
    pub total_bytes: u64,
    /// `app + wired + compressed`: "Memory Used" in Activity Monitor.
    pub used_bytes: u64,
    /// `total - used`: what programs can still get, because macOS gives up cached
    /// files as soon as something needs the room. `used + available = total`.
    pub available_bytes: u64,
    /// What programs asked for and macOS cannot simply drop.
    pub app_bytes: u64,
    /// Must stay in memory, mostly the system's own.
    pub wired_bytes: u64,
    /// What the compressed memory takes up, not what it holds.
    pub compressed_bytes: u64,
    /// Copies of files, and memory apps marked as droppable. Given up as soon
    /// as something else needs it.
    pub cached_bytes: u64,
    pub free_bytes: u64,
    /// Reserved by the hardware or not accounted for.
    pub other_bytes: u64,
    /// `active` and `inactive` cut across the values above: how recently the
    /// memory was used, not what it is for.
    pub active_bytes: u64,
    pub inactive_bytes: u64,
    /// `None` if the system does not tell.
    pub pressure: Option<Pressure>,
    /// How much memory the system could still hand out, 0 to 100.
    pub available_percent: Option<u8>,
    pub swap: Option<Swap>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pressure {
    Normal,
    Warning,
    Critical,
}

/// macOS adds swap files when it needs them, so a total of 0 is normal there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Swap {
    pub total_bytes: u64,
    pub used_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AppMemory {
    pub name: String,
    /// `None` for programs that are not part of an app.
    pub bundle_path: Option<PathBuf>,
    pub processes: usize,
    pub footprint_bytes: u64,
    pub cpu_percent: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProcessMemory {
    pub pid: i32,
    pub parent_pid: i32,
    pub name: String,
    pub app: String,
    /// What Activity Monitor shows as "Memory". Includes compressed and swapped
    /// memory, and not what is shared with other processes.
    pub footprint_bytes: u64,
    /// Share of one processor core since the previous sample; `None` in the first.
    pub cpu_percent: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SuspectKind {
    /// Its memory only ever goes up.
    Growing,
    /// Belongs to an app that is not running.
    OrphanedHelper,
    IdleDevServer,
    BootedSimulator,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Suspect {
    pub kind: SuspectKind,
    pub pid: i32,
    pub name: String,
    pub app: String,
    /// Including the processes it started, except for `Growing`.
    pub footprint_bytes: u64,
    /// What Undust saw, for people.
    pub reason: String,
    /// Together with `pid` this names the process for good.
    #[serde(skip)]
    pub(crate) started: u64,
    /// How long it and everything it started have done nothing, as far as Undust
    /// watched.
    #[serde(skip)]
    pub(crate) idle: Duration,
}

/// Binary units with the names Activity Monitor uses, so that a Mac with 16 GB
/// has "16 GB". File sizes are decimal, like in Finder.
pub fn format_memory(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1023.95 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{bytes} bytes"),
        1 | 2 => format!("{value:.0} {}", UNITS[unit]),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}
