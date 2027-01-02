//! The Schedule settings, and the checks that run by themselves. See
//! [`undust_core::schedule`].
//!
//! The app asks [`take_due_check`] every few minutes, runs a [`ScheduledCheck`] when it
//! says so, and tells the user what that found. No function here can clean anything.

use std::{path::PathBuf, time::SystemTime};

use undust_core::{
    CancelToken, Catalog, Checkup, PathGuard, Planner, SystemProbe, SystemSignatures,
    full_disk_access,
    malware::MalwarePlaces,
    schedule::{self as core, TimeOfDay},
};

use crate::memory::MemoryPressure;

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum ScheduleError {
    #[error("the check was cancelled")]
    Cancelled,
    /// The user has to choose something else.
    #[error("{0}")]
    Invalid(String),
    /// The home folder or the file with the schedule cannot be used.
    #[error("{0}")]
    Unavailable(String),
}

impl From<core::ScheduleError> for ScheduleError {
    fn from(error: core::ScheduleError) -> Self {
        match error {
            core::ScheduleError::Invalid(why) => Self::Invalid(why),
            other => Self::Unavailable(other.to_string()),
        }
    }
}

/// Mirrors [`core::Frequency`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ScheduleFrequency {
    Off,
    Daily,
    Weekly,
    Monthly,
}

/// Mirrors [`core::Schedule`].
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CheckSchedule {
    pub frequency: ScheduleFrequency,
    /// Local time, 0 to 23.
    pub hour: u8,
    pub minute: u8,
    /// 0 is Monday, 6 is Sunday. Only counts for a weekly schedule.
    pub weekday: u8,
    /// 1 to 31. A shorter month uses its last day. Only counts for a monthly schedule.
    pub day_of_month: u8,
    pub smart_scan: bool,
    /// Also watched between two runs, see [`take_disk_warning`].
    pub disk_space: bool,
    pub memory_pressure: bool,
    pub malware: bool,
    /// Less than this is low. 1 to 1000 GB.
    pub low_disk_bytes: u64,
}

impl From<core::Schedule> for CheckSchedule {
    fn from(schedule: core::Schedule) -> Self {
        Self {
            frequency: match schedule.frequency {
                core::Frequency::Off => ScheduleFrequency::Off,
                core::Frequency::Daily => ScheduleFrequency::Daily,
                core::Frequency::Weekly => ScheduleFrequency::Weekly,
                core::Frequency::Monthly => ScheduleFrequency::Monthly,
            },
            hour: schedule.time.hour(),
            minute: schedule.time.minute(),
            weekday: schedule.weekday as u8,
            day_of_month: schedule.day_of_month,
            smart_scan: schedule.checks.smart_scan,
            disk_space: schedule.checks.disk_space,
            memory_pressure: schedule.checks.memory_pressure,
            malware: schedule.checks.malware,
            low_disk_bytes: schedule.low_disk_bytes,
        }
    }
}

impl TryFrom<CheckSchedule> for core::Schedule {
    type Error = ScheduleError;

    fn try_from(schedule: CheckSchedule) -> Result<Self, ScheduleError> {
        let wrong = |what: &str| ScheduleError::Invalid(format!("there is no such {what}"));
        Ok(Self {
            frequency: match schedule.frequency {
                ScheduleFrequency::Off => core::Frequency::Off,
                ScheduleFrequency::Daily => core::Frequency::Daily,
                ScheduleFrequency::Weekly => core::Frequency::Weekly,
                ScheduleFrequency::Monthly => core::Frequency::Monthly,
            },
            time: TimeOfDay::new(schedule.hour, schedule.minute).ok_or_else(|| wrong("time"))?,
            weekday: core::Weekday::ALL
                .get(usize::from(schedule.weekday))
                .copied()
                .ok_or_else(|| wrong("day of the week"))?,
            day_of_month: schedule.day_of_month,
            checks: core::Checks {
                smart_scan: schedule.smart_scan,
                disk_space: schedule.disk_space,
                memory_pressure: schedule.memory_pressure,
                malware: schedule.malware,
            },
            low_disk_bytes: schedule.low_disk_bytes,
        })
    }
}

/// Mirrors [`core::SpaceCheck`].
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SpaceFound {
    /// At most, of everything the user could clean. Nothing of it was cleaned.
    pub reclaimable_bytes: u64,
    pub items: u64,
    pub safest_bytes: u64,
    /// Places were skipped because Full Disk Access is missing.
    pub partial: bool,
}

/// Mirrors [`core::DiskCheck`].
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DiskFound {
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub purgeable_bytes: Option<u64>,
    pub limit_bytes: u64,
    pub is_low: bool,
}

/// Mirrors [`core::MemoryCheck`].
#[derive(Clone, Debug, uniffi::Record)]
pub struct MemoryFound {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub pressure: Option<MemoryPressure>,
}

/// Mirrors [`core::MalwareCheck`].
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MalwareFound {
    pub known_threats: u64,
    pub suspicious: u64,
    pub to_review: u64,
    /// The most serious ones, not those to review.
    pub names: Vec<String>,
    pub checked_items: u64,
    /// What could not be checked completely. Never treat it as "nothing there".
    pub gaps: u64,
}

/// What a run found. A part that is `None` was not asked for, or failed: then it is in
/// `problems`.
#[derive(Clone, Debug, uniffi::Record)]
pub struct CheckSummary {
    pub finished_unix_ms: u64,
    pub smart_scan: Option<SpaceFound>,
    pub disk_space: Option<DiskFound>,
    pub memory_pressure: Option<MemoryFound>,
    pub malware: Option<MalwareFound>,
    /// Why checks failed.
    pub problems: Vec<String>,
}

impl From<core::DiskCheck> for DiskFound {
    fn from(disk: core::DiskCheck) -> Self {
        Self {
            total_bytes: disk.total_bytes,
            free_bytes: disk.free_bytes,
            purgeable_bytes: disk.purgeable_bytes,
            limit_bytes: disk.limit_bytes,
            is_low: disk.is_low,
        }
    }
}

impl From<core::CheckReport> for CheckSummary {
    fn from(report: core::CheckReport) -> Self {
        fn take<T>(outcome: Option<core::Outcome<T>>, problems: &mut Vec<String>) -> Option<T> {
            match outcome? {
                core::Outcome::Done(result) => Some(result),
                core::Outcome::Failed(problem) => {
                    problems.push(problem);
                    None
                }
            }
        }
        let mut problems = Vec::new();
        Self {
            finished_unix_ms: report.finished_unix_ms,
            smart_scan: take(report.smart_scan, &mut problems).map(|space| SpaceFound {
                reclaimable_bytes: space.reclaimable_bytes,
                items: space.items,
                safest_bytes: space.safest_bytes,
                partial: space.partial,
            }),
            disk_space: take(report.disk_space, &mut problems).map(Into::into),
            memory_pressure: take(report.memory_pressure, &mut problems).map(|memory| {
                MemoryFound {
                    total_bytes: memory.total_bytes,
                    used_bytes: memory.used_bytes,
                    pressure: memory.pressure.map(Into::into),
                }
            }),
            malware: take(report.malware, &mut problems).map(|malware| MalwareFound {
                known_threats: malware.known_threats,
                suspicious: malware.suspicious,
                to_review: malware.to_review,
                names: malware.names,
                checked_items: malware.checked_items,
                gaps: malware.gaps,
            }),
            problems,
        }
    }
}

/// Mirrors [`core::Status`].
#[derive(Clone, Debug, uniffi::Record)]
pub struct ScheduleStatus {
    pub schedule: CheckSchedule,
    /// `None` if the schedule is off.
    pub next_run_unix_ms: Option<u64>,
    /// Of the last scheduled run that ended, not of one that the user started.
    pub last_summary: Option<CheckSummary>,
}

fn guard(home: &str) -> Result<PathGuard, ScheduleError> {
    crate::guard(home.as_ref()).map_err(|e| ScheduleError::Unavailable(e.to_string()))
}

fn status(planner: &Planner) -> Result<ScheduleStatus, ScheduleError> {
    let status = planner.status(SystemTime::now())?;
    Ok(ScheduleStatus {
        schedule: status.schedule.into(),
        next_run_unix_ms: status.next_run_unix_ms,
        last_summary: status.last_report.map(Into::into),
    })
}

/// The schedule, its next run and what the last one found. Changes nothing.
#[uniffi::export]
pub fn schedule_status(home: String) -> Result<ScheduleStatus, ScheduleError> {
    status(&Planner::new(&guard(&home)?))
}

/// What a user starts with: off, and the choices that suit most people.
#[uniffi::export]
pub fn default_schedule() -> CheckSchedule {
    core::Schedule::default().into()
}

/// Saves the schedule. Ask the user for permission to notify when they turn it on.
#[uniffi::export]
pub fn set_schedule(
    home: String,
    schedule: CheckSchedule,
) -> Result<ScheduleStatus, ScheduleError> {
    let planner = Planner::new(&guard(&home)?);
    planner.set(schedule.try_into()?, SystemTime::now())?;
    status(&planner)
}

/// Whether a [`ScheduledCheck`] has to run now. Says yes once per run, and once for all
/// runs that were missed. Cheap, so ask every few minutes and when the Mac wakes up.
#[uniffi::export]
pub fn take_due_check(home: String) -> Result<bool, ScheduleError> {
    Ok(Planner::new(&guard(&home)?).take_due(SystemTime::now())?)
}

/// For the time between two runs: the disk, if the user has to know now that it is
/// almost full. Says so once until there was more space again.
#[uniffi::export]
pub fn take_disk_warning(home: String) -> Result<Option<DiskFound>, ScheduleError> {
    Ok(Planner::new(&guard(&home)?).take_disk_warning()?.map(Into::into))
}

/// Looks at everything that the schedule contains. Changes nothing on the Mac, starts
/// no programs and uses no network.
#[derive(Debug, uniffi::Object)]
pub struct ScheduledCheck {
    home: PathBuf,
    cancel: CancelToken,
}

#[uniffi::export]
impl ScheduledCheck {
    #[uniffi::constructor]
    pub fn new(home: String) -> Self {
        Self { home: home.into(), cancel: CancelToken::default() }
    }

    /// Takes from seconds to minutes. `remember` keeps the summary for
    /// [`schedule_status`]: for scheduled runs, not for one that the user started.
    pub fn run(&self, remember: bool) -> Result<CheckSummary, ScheduleError> {
        let guard = guard(&self.home.to_string_lossy())?;
        let planner = Planner::new(&guard);
        let checkup = Checkup {
            guard: &guard,
            catalog: &Catalog::embedded().map_err(|e| ScheduleError::Unavailable(e.to_string()))?,
            probe: &SystemProbe,
            places: &MalwarePlaces::new(guard.home()),
            signatures: &SystemSignatures,
            full_disk_access: full_disk_access(guard.home()),
            cancel: self.cancel.clone(),
        };
        let report = checkup.run(&planner.schedule()?).map_err(|_| ScheduleError::Cancelled)?;
        if remember {
            planner.finish(&report)?;
        }
        Ok(report.into())
    }

    /// Makes [`run`](Self::run) fail soon with [`ScheduleError::Cancelled`].
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_schedule_is_set_and_checked_without_touching_a_file() {
        let home = tempfile::tempdir().unwrap();
        let cache = home.path().join("Library/Developer/Xcode/DerivedData/App-1/x");
        fs::create_dir_all(cache.parent().unwrap()).unwrap();
        fs::write(&cache, [1; 9000]).unwrap();
        let name = home.path().display().to_string();

        let status = schedule_status(name.clone()).unwrap();
        assert_eq!(status.schedule.frequency, ScheduleFrequency::Off);
        assert!(status.next_run_unix_ms.is_none() && status.last_summary.is_none());
        assert!(!take_due_check(name.clone()).unwrap());
        assert!(take_disk_warning(name.clone()).unwrap().is_none());

        assert_eq!(status.schedule, default_schedule());

        let weekly = CheckSchedule {
            frequency: ScheduleFrequency::Weekly,
            weekday: 6,
            hour: 23,
            minute: 5,
            memory_pressure: true,
            ..status.schedule
        };
        let status = set_schedule(name.clone(), weekly.clone()).unwrap();
        assert_eq!(status.schedule, weekly);
        assert!(status.next_run_unix_ms.is_some());
        for wrong in [
            CheckSchedule { hour: 24, ..weekly.clone() },
            CheckSchedule { weekday: 7, ..weekly.clone() },
            CheckSchedule { day_of_month: 0, ..weekly.clone() },
        ] {
            let refused = set_schedule(name.clone(), wrong);
            assert!(matches!(refused, Err(ScheduleError::Invalid(_))));
        }

        let check = ScheduledCheck::new(name.clone());
        let summary = check.run(false).unwrap();
        assert!(summary.smart_scan.unwrap().reclaimable_bytes >= 9000);
        assert!(summary.disk_space.is_some() && summary.memory_pressure.is_some());
        assert!(summary.malware.is_none() && summary.problems.is_empty());
        assert!(schedule_status(name.clone()).unwrap().last_summary.is_none());
        check.run(true).unwrap();
        assert!(schedule_status(name.clone()).unwrap().last_summary.is_some());
        assert_eq!(fs::read(&cache).unwrap(), [1; 9000]);
        assert!(!home.path().join("Library/Application Support/Undust/journal.jsonl").exists());

        check.cancel();
        assert!(matches!(check.run(true), Err(ScheduleError::Cancelled)));
    }
}
