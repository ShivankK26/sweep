//! The menu bar's view of [`undust_core::stats`].

use std::sync::{Mutex, PoisonError};

use undust_core::{StatsSnapshot, SystemSampler};

use crate::memory::MemoryTotals;

/// Mirrors [`undust_core::stats::DiskSpace`].
#[derive(Clone, Debug, uniffi::Record)]
pub struct DiskTotals {
    pub total_bytes: u64,
    pub free_bytes: u64,
    /// Not part of `free_bytes`. `None` when macOS does not tell.
    pub purgeable_bytes: Option<u64>,
}

/// Mirrors [`undust_core::stats::NetworkUse`].
#[derive(Clone, Debug, uniffi::Record)]
pub struct NetworkRate {
    pub received_per_second: u64,
    pub sent_per_second: u64,
}

/// Mirrors [`StatsSnapshot`]. What is `None` is not known, or not known yet. Never
/// show it as 0.
#[derive(Clone, Debug, uniffi::Record)]
pub struct StatsReport {
    /// 0 to 100, over all cores. `None` in the first sample.
    pub cpu_percent: Option<f64>,
    /// 0 to 100 for each core. Empty when `cpu_percent` is `None`.
    pub cores_percent: Vec<f64>,
    pub memory: Option<MemoryTotals>,
    pub disk: Option<DiskTotals>,
    /// `None` in the first sample.
    pub network: Option<NetworkRate>,
}

/// Watches how busy this Mac is. Read-only.
///
/// Keep the object: processor and network use are measured since the last
/// [`sample`](Self::sample).
#[derive(Debug, Default, uniffi::Object)]
pub struct StatsMonitor {
    sampler: Mutex<SystemSampler>,
}

#[uniffi::export]
impl StatsMonitor {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sample(&self) -> StatsReport {
        // After a panic the next sample covers a longer time, which does no harm.
        self.sampler.lock().unwrap_or_else(PoisonError::into_inner).sample().into()
    }
}

impl From<StatsSnapshot> for StatsReport {
    fn from(snapshot: StatsSnapshot) -> Self {
        let (cpu_percent, cores_percent) =
            snapshot.cpu.map(|cpu| (cpu.percent, cpu.cores_percent)).unzip();
        Self {
            cpu_percent,
            cores_percent: cores_percent.unwrap_or_default(),
            memory: snapshot.memory.map(MemoryTotals::from),
            disk: snapshot.disk.map(|disk| DiskTotals {
                total_bytes: disk.total_bytes,
                free_bytes: disk.free_bytes,
                purgeable_bytes: disk.purgeable_bytes,
            }),
            network: snapshot.network.map(|network| NetworkRate {
                received_per_second: network.received_per_second,
                sent_per_second: network.sent_per_second,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Duration};

    use super::*;

    #[test]
    fn samples_the_system() {
        let monitor = StatsMonitor::new();
        let first = monitor.sample();
        assert!(first.cpu_percent.is_none() && first.network.is_none());
        assert!(first.cores_percent.is_empty());
        assert!(first.memory.unwrap().total_bytes > 0 && first.disk.unwrap().total_bytes > 0);
        thread::sleep(Duration::from_millis(400));
        let second = monitor.sample();
        assert!(second.cpu_percent.is_some() && second.network.is_some());
        assert!(!second.cores_percent.is_empty());
    }
}
