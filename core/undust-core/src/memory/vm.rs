//! Turns the raw counters of each system into [`SystemMemory`]. No system calls,
//! so all of it is tested everywhere.

#[cfg(any(not(target_os = "macos"), test))]
use super::Swap;
use super::{Pressure, SystemMemory};

/// The counters of `host_statistics64` that matter here, in pages.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, Default)]
pub struct VmPages {
    pub free: u64,
    pub active: u64,
    pub inactive: u64,
    pub wired: u64,
    pub speculative: u64,
    pub purgeable: u64,
    pub compressor: u64,
    pub external: u64,
    pub internal: u64,
}

#[cfg(any(target_os = "macos", test))]
impl SystemMemory {
    pub(super) fn from_vm_pages(pages: &VmPages, page_size: u64, total_bytes: u64) -> Self {
        let bytes = |pages: u64| pages.saturating_mul(page_size);
        SystemMemory {
            total_bytes,
            app_bytes: bytes(pages.internal.saturating_sub(pages.purgeable)),
            wired_bytes: bytes(pages.wired),
            compressed_bytes: bytes(pages.compressor),
            cached_bytes: bytes(pages.external + pages.purgeable),
            // Speculative pages hold files read ahead of time. The kernel counts
            // them both as free and as external.
            free_bytes: bytes(pages.free.saturating_sub(pages.speculative)),
            active_bytes: bytes(pages.active),
            inactive_bytes: bytes(pages.inactive),
            ..Default::default()
        }
        .with_totals()
    }
}

impl SystemMemory {
    fn with_totals(mut self) -> Self {
        self.used_bytes = self.app_bytes + self.wired_bytes + self.compressed_bytes;
        self.available_bytes = self.total_bytes.saturating_sub(self.used_bytes);
        self.other_bytes =
            self.total_bytes.saturating_sub(self.used_bytes + self.cached_bytes + self.free_bytes);
        self
    }

    /// The closest match to the macOS terms in `/proc/meminfo`. `None` if it has
    /// no total.
    #[cfg(any(not(target_os = "macos"), test))]
    pub(super) fn from_meminfo(text: &str) -> Option<Self> {
        let field = |name: &str| meminfo_field(text, name);
        let bytes = |name: &str| field(name).unwrap_or(0);
        let total_bytes = field("MemTotal").filter(|&total| total > 0)?;
        let available_percent = field("MemAvailable").map(|available| {
            (available.min(total_bytes) as u128 * 100 / total_bytes as u128) as u8
        });
        let memory = SystemMemory {
            total_bytes,
            app_bytes: bytes("AnonPages") + bytes("Shmem"),
            wired_bytes: bytes("SUnreclaim") + bytes("KernelStack") + bytes("PageTables"),
            compressed_bytes: bytes("Zswap"),
            // Linux counts shared memory as cached.
            cached_bytes: (bytes("Cached") + bytes("Buffers") + bytes("SReclaimable"))
                .saturating_sub(bytes("Shmem")),
            free_bytes: bytes("MemFree"),
            active_bytes: bytes("Active"),
            inactive_bytes: bytes("Inactive"),
            // Linux has no levels of its own.
            pressure: available_percent.map(|percent| match percent {
                0..5 => Pressure::Critical,
                5..15 => Pressure::Warning,
                _ => Pressure::Normal,
            }),
            available_percent,
            swap: field("SwapTotal").map(|total| Swap {
                total_bytes: total,
                used_bytes: total.saturating_sub(bytes("SwapFree") + bytes("SwapCached")),
            }),
            ..Default::default()
        };
        Some(memory.with_totals())
    }
}

/// A field of `/proc/meminfo` or `/proc/<pid>/status` in bytes.
#[cfg(any(not(target_os = "macos"), test))]
pub fn meminfo_field(text: &str, name: &str) -> Option<u64> {
    let value =
        text.lines().find_map(|line| line.strip_prefix(name)?.trim_start().strip_prefix(':'))?;
    value.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()?.checked_mul(1024)
}

/// `kern.memorystatus_vm_pressure_level`, with the values of
/// `DISPATCH_MEMORYPRESSURE_*`.
#[cfg(any(target_os = "macos", test))]
pub fn pressure_level(level: i32) -> Option<Pressure> {
    match level {
        1 => Some(Pressure::Normal),
        2 => Some(Pressure::Warning),
        4 => Some(Pressure::Critical),
        _ => None,
    }
}
