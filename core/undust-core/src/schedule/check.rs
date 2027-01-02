//! What a scheduled run does: look, count, and nothing else.
//!
//! Nothing here cleans. There is no [`crate::Cleaner`], no Trash, no journal and no way
//! to end a process in this file, and a test keeps it that way. On top of that the whole
//! run is inside of [`read_only`], where every such attempt fails.

use std::{io, time::SystemTime};

use serde::{Deserialize, Serialize};

use super::{Checks, Schedule};
use crate::{
    CancelToken, Catalog, FullDiskAccess, InUseProbe, MalwareError, MalwareScanner, PathGuard,
    RuleSet, ScanError, ScanOptions, ScanReport,
    audit::SignatureProbe,
    malware::{Level, MalwarePlaces, MalwareReport},
    memory::{Pressure, SystemMemory, system_memory},
    read_only::read_only,
    rule::ActionType,
    scan,
    scan::{Finding, unix_ms},
    stats::{DiskSpace, disk_space},
    walk::Cancelled,
};

/// A check that was asked for either has a result or says what went wrong.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome<T> {
    Done(T),
    Failed(String),
}

impl<T> Outcome<T> {
    pub fn done(&self) -> Option<&T> {
        match self {
            Self::Done(result) => Some(result),
            Self::Failed(_) => None,
        }
    }

    pub fn problem(&self) -> Option<&str> {
        match self {
            Self::Done(_) => None,
            Self::Failed(problem) => Some(problem),
        }
    }
}

impl<T, E: ToString> From<Result<T, E>> for Outcome<T> {
    fn from(result: Result<T, E>) -> Self {
        match result {
            Ok(result) => Self::Done(result),
            Err(error) => Self::Failed(error.to_string()),
        }
    }
}

/// What a run found. A part that is `None` was not asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    pub started_unix_ms: u64,
    pub finished_unix_ms: u64,
    pub smart_scan: Option<Outcome<SpaceCheck>>,
    pub disk_space: Option<Outcome<DiskCheck>>,
    pub memory_pressure: Option<Outcome<MemoryCheck>>,
    pub malware: Option<Outcome<MalwareCheck>>,
}

impl CheckReport {
    /// Whether every check worked. What they found does not matter.
    pub fn is_ok(&self) -> bool {
        fn worked<T>(outcome: &Option<Outcome<T>>) -> bool {
            outcome.as_ref().is_none_or(|outcome| outcome.done().is_some())
        }
        worked(&self.smart_scan)
            && worked(&self.disk_space)
            && worked(&self.memory_pressure)
            && worked(&self.malware)
    }
}

/// What Smart Scan would offer. Only totals: the user looks at the rest there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceCheck {
    /// Of everything that Undust could clean if the user wants it.
    pub reclaimable_bytes: u64,
    pub items: u64,
    /// The part of it that is the safest.
    pub safest_bytes: u64,
    /// Places were skipped because Full Disk Access is missing.
    pub partial: bool,
}

impl From<&ScanReport> for SpaceCheck {
    fn from(report: &ScanReport) -> Self {
        let mut space = Self { partial: !report.skipped_areas.is_empty(), ..Self::default() };
        // Some rules of tier 2 only show something, such as the runtimes of simulators.
        let cleans = |finding: &&Finding| {
            finding.tier.is_actionable()
                && !matches!(finding.action, ActionType::ReviewOnly | ActionType::OpenUi)
        };
        for finding in report.findings.iter().filter(cleans) {
            space.reclaimable_bytes += finding.reclaimable_bytes;
            space.items += finding.items.len() as u64;
            if finding.tier.may_preselect() {
                space.safest_bytes += finding.reclaimable_bytes;
            }
        }
        space
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskCheck {
    pub total_bytes: u64,
    pub free_bytes: u64,
    /// What macOS would delete by itself to make room. `None` if it does not say.
    pub purgeable_bytes: Option<u64>,
    /// The user's limit.
    pub limit_bytes: u64,
    /// Less than the limit is free, even with what macOS would delete.
    pub is_low: bool,
}

impl DiskCheck {
    pub(super) fn new(space: DiskSpace, limit_bytes: u64) -> Self {
        let mut disk = Self {
            total_bytes: space.total_bytes,
            free_bytes: space.free_bytes,
            purgeable_bytes: space.purgeable_bytes,
            limit_bytes,
            is_low: false,
        };
        disk.is_low = disk.available() < limit_bytes;
        disk
    }

    pub(super) fn look(limit_bytes: u64) -> io::Result<Self> {
        Ok(Self::new(disk_space()?, limit_bytes))
    }

    fn available(&self) -> u64 {
        self.free_bytes.saturating_add(self.purgeable_bytes.unwrap_or(0))
    }

    /// So that a disk right at the limit does not cause one warning after the other.
    pub(super) fn is_clearly_fine(&self) -> bool {
        self.available() >= self.limit_bytes.saturating_add(self.limit_bytes / 10)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCheck {
    pub total_bytes: u64,
    pub used_bytes: u64,
    /// `None` if macOS does not say.
    pub pressure: Option<Pressure>,
    pub swap_used_bytes: Option<u64>,
}

impl From<SystemMemory> for MemoryCheck {
    fn from(memory: SystemMemory) -> Self {
        Self {
            total_bytes: memory.total_bytes,
            used_bytes: memory.used_bytes,
            pressure: memory.pressure,
            swap_used_bytes: memory.swap.map(|swap| swap.used_bytes),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MalwareCheck {
    pub known_threats: u64,
    pub suspicious: u64,
    /// Only the user can judge these. No reason to disturb anyone.
    pub to_review: u64,
    /// The most serious ones, without those to review.
    pub names: Vec<String>,
    pub checked_items: u64,
    /// Places and files that could not be checked, or only in part.
    pub gaps: u64,
}

impl From<&MalwareReport> for MalwareCheck {
    fn from(report: &MalwareReport) -> Self {
        let serious = report.findings.iter().filter(|finding| finding.level >= Level::Suspicious);
        let gaps = report.coverage.iter().filter(|c| c.problem.is_some()).count();
        Self {
            known_threats: report.count(Level::KnownBad) as u64,
            suspicious: report.count(Level::Suspicious) as u64,
            to_review: report.count(Level::Review) as u64,
            names: serious.take(5).map(|finding| finding.name.clone()).collect(),
            checked_items: report.checked_items as u64,
            gaps: (gaps + report.unread.len()) as u64,
        }
    }
}

/// One run of the checks. Has no use for a Trash or a journal, so it asks for none.
pub struct Checkup<'a> {
    pub guard: &'a PathGuard,
    pub catalog: &'a Catalog,
    pub probe: &'a dyn InUseProbe,
    pub places: &'a MalwarePlaces,
    pub signatures: &'a (dyn SignatureProbe + Sync),
    pub full_disk_access: FullDiskAccess,
    pub cancel: CancelToken,
}

impl Checkup<'_> {
    /// Changes nothing, starts no programs and uses no network. A check that fails does
    /// not keep the others from running.
    pub fn run(&self, schedule: &Schedule) -> Result<CheckReport, Cancelled> {
        read_only(|| self.look(schedule.checks, schedule.low_disk_bytes))
    }

    fn look(&self, checks: Checks, low_disk_bytes: u64) -> Result<CheckReport, Cancelled> {
        let mut report = CheckReport { started_unix_ms: now(), ..CheckReport::default() };
        // The quick ones first, before the scans make the Mac busy.
        if checks.memory_pressure {
            report.memory_pressure = Some(system_memory().map(MemoryCheck::from).into());
        }
        if checks.disk_space {
            report.disk_space = Some(DiskCheck::look(low_disk_bytes).into());
        }
        if checks.smart_scan {
            report.smart_scan = Some(match self.space() {
                Err(ScanError::Cancelled) => return Err(Cancelled),
                result => result.into(),
            });
        }
        if checks.malware {
            report.malware = Some(self.malware()?);
        }
        if self.cancel.is_cancelled() {
            return Err(Cancelled);
        }
        report.finished_unix_ms = now();
        Ok(report)
    }

    fn space(&self) -> Result<SpaceCheck, ScanError> {
        let mut options = ScanOptions::new(self.guard.home());
        options.full_disk_access = self.full_disk_access;
        options.walk.cancel = self.cancel.clone();
        Ok((&scan(self.catalog, &options, self.probe)?).into())
    }

    fn malware(&self) -> Result<Outcome<MalwareCheck>, Cancelled> {
        let rules = match RuleSet::load(None, &self.places.xprotect()) {
            Ok(rules) => rules,
            Err(error) => return Ok(Outcome::Failed(error.to_string())),
        };
        let mut scanner = MalwareScanner::new(
            self.places,
            self.guard,
            self.catalog,
            self.signatures,
            self.full_disk_access,
        );
        scanner.cancel = self.cancel.clone();
        match scanner.scan(&rules, &[]) {
            Err(MalwareError::Cancelled) => Err(Cancelled),
            result => Ok(result.map(|report| MalwareCheck::from(&report)).into()),
        }
    }
}

fn now() -> u64 {
    unix_ms(SystemTime::now()).unwrap_or(0)
}
