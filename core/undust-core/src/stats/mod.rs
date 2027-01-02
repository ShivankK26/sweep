//! How busy the Mac is right now: processor, memory, disk and network, for the
//! menu bar and `undust stats`.
//!
//! Strictly read-only, and cheap enough to ask every second: a handful of system
//! calls, no list of processes, no other program and no extra permissions.

mod battery;
#[cfg(target_os = "macos")]
mod iokit;
#[cfg(not(target_os = "macos"))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod rate;
#[cfg(test)]
mod tests;

use std::{
    io,
    time::{Duration, Instant},
};

use serde::Serialize;

#[cfg(not(target_os = "macos"))]
use linux as os;
#[cfg(target_os = "macos")]
use macos as os;

pub use self::battery::{Battery, BatteryState, battery};
use self::rate::{Counters, Rates};
use crate::memory::{SystemMemory, system_memory};

/// One look at the whole system. A part that is `None` is not known, or not known
/// yet; it is never made up.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StatsSnapshot {
    pub report_version: u32,
    /// The time that `cpu` and `network` are an average of. `None` in the first
    /// sample, because both need two.
    pub interval_ms: Option<u64>,
    pub cpu: Option<CpuUse>,
    pub memory: Option<SystemMemory>,
    /// The volume macOS runs from.
    pub disk: Option<DiskSpace>,
    pub network: Option<NetworkUse>,
    /// Programs waiting for a core, on average over 1, 5 and 15 minutes, as `uptime`
    /// and `top` show it.
    pub load: Option<LoadAverage>,
    /// Bytes per second read from and written to the disks. `None` in the first sample.
    pub disk_io: Option<DiskIo>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LoadAverage {
    pub one: f64,
    pub five: f64,
    pub fifteen: f64,
}

/// Over all disks, as `iostat` counts it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DiskIo {
    pub read_per_second: u64,
    pub written_per_second: u64,
}

/// What does not change while the Mac runs. Each part is `None` if it is not known.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Machine {
    /// As in "About This Mac", such as "MacBook Pro".
    pub model: Option<String>,
    /// Apple silicon has fast and efficient cores. Both are `None` elsewhere.
    pub performance_cores: Option<u32>,
    pub efficiency_cores: Option<u32>,
    /// Of the volume macOS runs from, such as "APFS".
    pub filesystem: Option<String>,
}

/// Asks a few slower questions, so ask once.
pub fn machine() -> Machine {
    os::machine()
}

/// In percent of what the processor could do, so never above 100.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CpuUse {
    pub percent: f64,
    /// Each core by itself.
    pub cores_percent: Vec<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct DiskSpace {
    pub total_bytes: u64,
    pub free_bytes: u64,
    /// What macOS says it would delete by itself to make room, such as local
    /// snapshots. Not part of `free_bytes`. `None` if it does not say.
    pub purgeable_bytes: Option<u64>,
}

/// Bytes per second over all network adapters. What stays on this Mac is left out,
/// and so are VPN tunnels, because their traffic also goes through an adapter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NetworkUse {
    pub received_per_second: u64,
    pub sent_per_second: u64,
}

/// How full the disk is, without looking at anything else.
pub fn disk_space() -> io::Result<DiskSpace> {
    let (total_bytes, free_bytes) = os::disk()?;
    Ok(DiskSpace { total_bytes, free_bytes, purgeable_bytes: os::purgeable() })
}

/// Over a shorter time the numbers say little, so an earlier answer is repeated.
const SHORTEST: Duration = Duration::from_millis(250);
/// macOS asks another process for this one, and it changes slowly.
const PURGEABLE_EVERY: Duration = Duration::from_secs(5 * 60);

/// Keep one and call [`SystemSampler::sample`] every second or two.
#[derive(Debug, Default)]
pub struct SystemSampler {
    previous: Option<(Instant, Counters)>,
    rates: Rates,
    purgeable: Option<(Instant, Option<u64>)>,
}

impl SystemSampler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Changes nothing outside this sampler.
    pub fn sample(&mut self) -> StatsSnapshot {
        let now = Instant::now();
        let since = |then: Instant| now.saturating_duration_since(then);
        if self.previous.as_ref().is_none_or(|(at, _)| since(*at) >= SHORTEST) {
            let counters = Counters {
                cpu: os::cpu().ok(),
                network: os::network().ok(),
                disk: os::disk_io().ok(),
            };
            if let Some((at, previous)) = &self.previous {
                self.rates = Rates::between(previous, &counters, since(*at));
            }
            self.previous = Some((now, counters));
        }
        if self.purgeable.is_none_or(|(at, _)| since(at) >= PURGEABLE_EVERY) {
            self.purgeable = Some((now, os::purgeable()));
        }
        StatsSnapshot {
            report_version: 1,
            interval_ms: self.rates.interval.map(|interval| interval.as_millis() as u64),
            cpu: self.rates.cpu.clone(),
            memory: system_memory().ok(),
            disk: os::disk().ok().map(|(total_bytes, free_bytes)| DiskSpace {
                total_bytes,
                free_bytes,
                purgeable_bytes: self.purgeable.and_then(|(_, bytes)| bytes),
            }),
            network: self.rates.network,
            load: os::load(),
            disk_io: self.rates.disk,
        }
    }
}
