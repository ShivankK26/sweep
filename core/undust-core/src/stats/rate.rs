//! Turns two readings of counters that only go up into use per time. No system
//! calls, so all of it is tested everywhere.

use std::time::Duration;

use super::{CpuUse, DiskIo, NetworkUse};

/// Clock ticks one core spent busy and idle since the Mac started. The kernel
/// counts in 32 bits, so each value starts again at 0 after some months.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoreTicks {
    /// In programs, in the kernel, and in programs with a low priority.
    pub busy: [u32; 3],
    pub idle: u32,
}

/// Bytes since the adapter was started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub name: String,
    pub received: u64,
    pub sent: u64,
}

/// `None` for what could not be read.
#[derive(Clone, Debug, Default)]
pub struct Counters {
    pub cpu: Option<Vec<CoreTicks>>,
    pub network: Option<Vec<Adapter>>,
    /// Bytes read and written since the Mac started.
    pub disk: Option<(u64, u64)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rates {
    pub interval: Option<Duration>,
    pub cpu: Option<CpuUse>,
    pub network: Option<NetworkUse>,
    pub disk: Option<DiskIo>,
}

impl Rates {
    pub fn between(old: &Counters, new: &Counters, interval: Duration) -> Self {
        Self {
            interval: Some(interval),
            cpu: old.cpu.as_ref().zip(new.cpu.as_ref()).and_then(|(old, new)| cpu(old, new)),
            network: old
                .network
                .as_ref()
                .zip(new.network.as_ref())
                .and_then(|(old, new)| network(old, new, interval)),
            disk: old.disk.zip(new.disk).and_then(|(old, new)| disk(old, new, interval)),
        }
    }
}

/// How far a 32-bit counter went, also across its end. A jump of more than half
/// its range is a step back instead: kernels correct idle time a little now and
/// then, and an adapter that was restarted counts from 0.
fn steps(old: u32, new: u32) -> u32 {
    let steps = new.wrapping_sub(old);
    if steps <= u32::MAX / 2 { steps } else { 0 }
}

/// macOS has 64-bit counters for the network, but has been seen to hand out only
/// the lower half. Too low rather than too high if that cannot be told apart.
fn bytes(old: u64, new: u64) -> u64 {
    match (u32::try_from(old), u32::try_from(new)) {
        _ if new >= old => new - old,
        (Ok(old), Ok(new)) => steps(old, new).into(),
        _ => 0,
    }
}

fn cpu(old: &[CoreTicks], new: &[CoreTicks]) -> Option<CpuUse> {
    if old.len() != new.len() {
        return None;
    }
    let cores: Vec<(u64, u64)> = old
        .iter()
        .zip(new)
        .map(|(old, new)| {
            let busy: u64 =
                old.busy.iter().zip(new.busy).map(|(&old, new)| u64::from(steps(old, new))).sum();
            (busy, busy + u64::from(steps(old.idle, new.idle)))
        })
        .collect();
    let percent = |(busy, all): (u64, u64)| busy as f64 / all.max(1) as f64 * 100.0;
    let total = cores.iter().fold((0, 0), |sum, core| (sum.0 + core.0, sum.1 + core.1));
    // No tick at all is no measurement. A single core without one was switched off.
    (total.1 > 0).then(|| CpuUse {
        percent: percent(total),
        cores_percent: cores.into_iter().map(percent).collect(),
    })
}

fn network(old: &[Adapter], new: &[Adapter], interval: Duration) -> Option<NetworkUse> {
    if interval.is_zero() {
        return None;
    }
    let mut sums = (0u64, 0u64);
    for new in new {
        // What a new adapter counted before we saw it did not happen just now.
        if let Some(old) = old.iter().find(|old| old.name == new.name) {
            sums.0 += bytes(old.received, new.received);
            sums.1 += bytes(old.sent, new.sent);
        }
    }
    let per_second = |bytes: u64| (bytes as f64 / interval.as_secs_f64()).round() as u64;
    Some(NetworkUse {
        received_per_second: per_second(sums.0),
        sent_per_second: per_second(sums.1),
    })
}

/// A disk that went away takes its counts with it, so a sum that went down is no
/// measurement.
fn disk(old: (u64, u64), new: (u64, u64), interval: Duration) -> Option<DiskIo> {
    if interval.is_zero() || new.0 < old.0 || new.1 < old.1 {
        return None;
    }
    let per_second = |bytes: u64| (bytes as f64 / interval.as_secs_f64()).round() as u64;
    Some(DiskIo {
        read_per_second: per_second(new.0 - old.0),
        written_per_second: per_second(new.1 - old.1),
    })
}
