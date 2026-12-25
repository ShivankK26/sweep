//! The Memory screen's view of [`sweep_core::memory`].

use std::sync::{Mutex, PoisonError};

use sweep_core::{MemorySnapshot, Sampler, memory};

use crate::EngineError;

/// Mirrors [`memory::Pressure`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MemoryPressure {
    Normal,
    Warning,
    Critical,
}

/// Mirrors [`memory::SystemMemory`]. `app`, `wired`, `compressed`, `cached`,
/// `free` and `other` add up to `total`.
#[derive(Clone, Debug, uniffi::Record)]
pub struct MemoryTotals {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub app_bytes: u64,
    pub wired_bytes: u64,
    pub compressed_bytes: u64,
    pub cached_bytes: u64,
    pub free_bytes: u64,
    pub other_bytes: u64,
    pub active_bytes: u64,
    pub inactive_bytes: u64,
    /// `None` when macOS does not tell.
    pub pressure: Option<MemoryPressure>,
    /// 0 to 100. `None` when macOS does not tell.
    pub available_percent: Option<u8>,
    /// `None` when macOS does not tell.
    pub swap_used_bytes: Option<u64>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AppMemoryUse {
    pub name: String,
    /// `None` for programs that are not part of an app.
    pub bundle_path: Option<String>,
    pub processes: u64,
    pub footprint_bytes: u64,
    /// Percent of one core. `None` in the first sample.
    pub cpu_percent: Option<f64>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ProcessMemoryUse {
    pub pid: i32,
    pub name: String,
    pub app: String,
    pub footprint_bytes: u64,
    /// Percent of one core. `None` in the first sample.
    pub cpu_percent: Option<f64>,
}

/// Mirrors [`memory::SuspectKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MemorySuspectKind {
    Growing,
    OrphanedHelper,
    IdleDevServer,
    BootedSimulator,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MemorySuspect {
    pub kind: MemorySuspectKind,
    pub pid: i32,
    pub name: String,
    pub app: String,
    pub footprint_bytes: u64,
    pub reason: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MemoryReport {
    pub totals: MemoryTotals,
    /// Largest first.
    pub apps: Vec<AppMemoryUse>,
    /// Largest first.
    pub processes: Vec<ProcessMemoryUse>,
    /// Processes of other users. Show this; their memory is not in the lists.
    pub unreadable_processes: u64,
    pub watched_seconds: u64,
    pub suspects: Vec<MemorySuspect>,
}

/// Watches the memory of this Mac. Read-only.
///
/// The first [`sample`](Self::sample) is a snapshot. Keep the object and call it
/// every few seconds to also get processor use, and after some minutes growing
/// processes and idle servers.
#[derive(Debug, Default, uniffi::Object)]
pub struct MemoryMonitor {
    sampler: Mutex<Sampler>,
}

#[uniffi::export]
impl MemoryMonitor {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sample(&self) -> Result<MemoryReport, EngineError> {
        // After a panic the history may miss a sample, which does no harm.
        let mut sampler = self.sampler.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(sampler.sample()?.into())
    }
}

impl From<memory::SystemMemory> for MemoryTotals {
    fn from(system: memory::SystemMemory) -> Self {
        Self {
            total_bytes: system.total_bytes,
            used_bytes: system.used_bytes,
            app_bytes: system.app_bytes,
            wired_bytes: system.wired_bytes,
            compressed_bytes: system.compressed_bytes,
            cached_bytes: system.cached_bytes,
            free_bytes: system.free_bytes,
            other_bytes: system.other_bytes,
            active_bytes: system.active_bytes,
            inactive_bytes: system.inactive_bytes,
            pressure: system.pressure.map(|pressure| match pressure {
                memory::Pressure::Normal => MemoryPressure::Normal,
                memory::Pressure::Warning => MemoryPressure::Warning,
                memory::Pressure::Critical => MemoryPressure::Critical,
            }),
            available_percent: system.available_percent,
            swap_used_bytes: system.swap.map(|swap| swap.used_bytes),
        }
    }
}

impl From<MemorySnapshot> for MemoryReport {
    fn from(snapshot: MemorySnapshot) -> Self {
        Self {
            totals: snapshot.system.into(),
            apps: snapshot
                .apps
                .into_iter()
                .map(|app| AppMemoryUse {
                    name: app.name,
                    bundle_path: app.bundle_path.map(|p| p.to_string_lossy().into_owned()),
                    processes: app.processes as u64,
                    footprint_bytes: app.footprint_bytes,
                    cpu_percent: app.cpu_percent,
                })
                .collect(),
            processes: snapshot
                .processes
                .into_iter()
                .map(|process| ProcessMemoryUse {
                    pid: process.pid,
                    name: process.name,
                    app: process.app,
                    footprint_bytes: process.footprint_bytes,
                    cpu_percent: process.cpu_percent,
                })
                .collect(),
            unreadable_processes: snapshot.unreadable_processes as u64,
            watched_seconds: snapshot.watched_secs,
            suspects: snapshot
                .suspects
                .into_iter()
                .map(|suspect| MemorySuspect {
                    kind: match suspect.kind {
                        memory::SuspectKind::Growing => MemorySuspectKind::Growing,
                        memory::SuspectKind::OrphanedHelper => MemorySuspectKind::OrphanedHelper,
                        memory::SuspectKind::IdleDevServer => MemorySuspectKind::IdleDevServer,
                        memory::SuspectKind::BootedSimulator => MemorySuspectKind::BootedSimulator,
                    },
                    pid: suspect.pid,
                    name: suspect.name,
                    app: suspect.app,
                    footprint_bytes: suspect.footprint_bytes,
                    reason: suspect.reason,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_the_memory() {
        let monitor = MemoryMonitor::new();
        let first = monitor.sample().unwrap();
        assert!(first.totals.total_bytes > 0 && first.totals.pressure.is_some());
        assert!(first.processes.iter().all(|p| p.cpu_percent.is_none()));
        let second = monitor.sample().unwrap();
        assert!(second.apps.iter().any(|app| app.cpu_percent.is_some()));
    }
}
