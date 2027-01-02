//! Checks that run by themselves: every day, week or month. They look and report, and
//! never clean anything: see [`Checkup`].
//!
//! [`Planner`] keeps the user's choice and remembers what ran. It starts nothing. The
//! app asks [`Planner::take_due`] every few minutes, and that says yes once, however
//! many runs were missed while the Mac was asleep or the app was closed.

mod check;
#[cfg(test)]
mod tests;
mod when;

use std::{io, os::unix::fs::MetadataExt, path::PathBuf, time::SystemTime};

use jiff::{Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub use self::{
    check::{CheckReport, Checkup, DiskCheck, MalwareCheck, MemoryCheck, Outcome, SpaceCheck},
    when::{Frequency, TimeOfDay, Weekday},
};
use crate::{PathGuard, disk, journal::FOLDER, scan::unix_ms};

/// Goes up on incompatible changes.
const FORMAT: u32 = 1;
/// What the user chose.
const SETTINGS: &str = "schedule.json";
/// What happened. Only the app writes it.
const STATE: &str = "schedule-state.json";

const GB: u64 = 1_000_000_000;
/// The user can choose a limit for low disk space in between.
pub const LOW_DISK_RANGE: std::ops::RangeInclusive<u64> = GB..=1000 * GB;

/// What to check and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    pub frequency: Frequency,
    /// Local time.
    pub time: TimeOfDay,
    /// Only for [`Frequency::Weekly`], but remembered.
    pub weekday: Weekday,
    /// 1 to 31, only for [`Frequency::Monthly`]. A shorter month uses its last day.
    pub day_of_month: u8,
    pub checks: Checks,
    /// Less than this is low.
    pub low_disk_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checks {
    pub smart_scan: bool,
    pub disk_space: bool,
    pub memory_pressure: bool,
    /// Off by default, because it reads into programs and downloads.
    pub malware: bool,
}

impl Checks {
    pub const NONE: Self =
        Self { smart_scan: false, disk_space: false, memory_pressure: false, malware: false };

    pub fn is_empty(self) -> bool {
        self == Self::NONE
    }
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            frequency: Frequency::Off,
            time: TimeOfDay::new(10, 0).expect("a time"),
            weekday: Weekday::Monday,
            day_of_month: 1,
            checks: Checks { smart_scan: true, disk_space: true, ..Checks::NONE },
            low_disk_bytes: 20 * GB,
        }
    }
}

impl Schedule {
    pub fn is_on(&self) -> bool {
        self.frequency != Frequency::Off
    }

    fn check(&self) -> Result<(), ScheduleError> {
        let wrong = |why: &str| Err(ScheduleError::Invalid(why.into()));
        if !(1..=31).contains(&self.day_of_month) {
            return wrong("the day of the month has to be from 1 to 31");
        }
        if !LOW_DISK_RANGE.contains(&self.low_disk_bytes) {
            return wrong("the limit for low disk space has to be from 1 to 1000 GB");
        }
        if self.is_on() && self.checks.is_empty() {
            return wrong("choose at least one check");
        }
        Ok(())
    }

    /// Whether both run at the same times.
    fn same_times(&self, other: &Self) -> bool {
        let times = |s: &Self| Self {
            checks: Checks::NONE,
            low_disk_bytes: 0,
            // What does not count now may change.
            weekday: if s.frequency == Frequency::Weekly { s.weekday } else { Weekday::Monday },
            day_of_month: if s.frequency == Frequency::Monthly { s.day_of_month } else { 1 },
            ..*s
        };
        times(self) == times(other)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ScheduleError {
    #[error("{0}")]
    Invalid(String),
    #[error("{} cannot be used: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{} cannot be read: {problem}. Setting a new schedule replaces it", path.display())]
    Damaged { path: PathBuf, problem: String },
    #[error("the schedule was made by a newer version of Undust (format {0})")]
    NewerVersion(u32),
    #[error("{} belongs to another user. Run Undust as that user, without sudo", .0.display())]
    OtherUser(PathBuf),
}

/// The file with the user's choice.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Settings {
    schedule: Schedule,
    /// When these times were chosen. Earlier ones do not count as missed.
    since_unix_ms: u64,
}

/// The file with what happened.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct State {
    /// When the last scheduled run began, whether or not it ended.
    last_run_unix_ms: Option<u64>,
    /// Of the last scheduled run that ended.
    last_report: Option<CheckReport>,
    /// The user knows that the disk is almost full.
    #[serde(default)]
    warned_about_disk: bool,
}

#[derive(Serialize, Deserialize)]
struct Versioned<T> {
    format: u32,
    #[serde(flatten)]
    content: T,
}

/// A schedule with what is known about its runs.
#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub schedule: Schedule,
    /// `None` if it is off.
    pub next_run_unix_ms: Option<u64>,
    /// The next run is one that was missed, and starts as soon as the app looks.
    pub overdue: bool,
    pub last_run_unix_ms: Option<u64>,
    pub last_report: Option<CheckReport>,
}

/// Keeps the schedule of a home folder, in Undust's own folder next to the journal.
#[derive(Clone, Debug)]
pub struct Planner {
    home: PathBuf,
    zone: TimeZone,
}

impl Planner {
    pub fn new(guard: &PathGuard) -> Self {
        Self { home: guard.home().into(), zone: TimeZone::system() }
    }

    pub fn schedule(&self) -> Result<Schedule, ScheduleError> {
        Ok(self.settings()?.schedule)
    }

    pub fn status(&self, now: SystemTime) -> Result<Status, ScheduleError> {
        let (settings, state) = (self.settings()?, self.state());
        let overdue = self.is_due(&settings, &state, now);
        let next = settings.schedule.next(timestamp(now), &self.zone);
        Ok(Status {
            schedule: settings.schedule,
            next_run_unix_ms: if overdue {
                unix_ms(now)
            } else {
                next.and_then(|time| u64::try_from(time.as_millisecond()).ok())
            },
            overdue,
            last_run_unix_ms: state.last_run_unix_ms,
            last_report: state.last_report,
        })
    }

    /// Saves the user's choice. The first run is the next one from `now`.
    pub fn set(&self, schedule: Schedule, now: SystemTime) -> Result<(), ScheduleError> {
        schedule.check()?;
        let old = match self.settings() {
            Ok(old) => Some(old),
            Err(ScheduleError::Damaged { .. }) => None,
            Err(error) => return Err(error),
        };
        // A run that is due right now must not get lost because of another setting.
        let since = old.filter(|old| old.schedule.same_times(&schedule)).map(|s| s.since_unix_ms);
        let since_unix_ms = since.unwrap_or_else(|| unix_ms(now).unwrap_or(0));
        self.write(SETTINGS, Settings { schedule, since_unix_ms })
    }

    /// Whether a scheduled run has to start now. Says yes only once: it is on record
    /// before the run begins, so a crash does not start it over and over.
    pub fn take_due(&self, now: SystemTime) -> Result<bool, ScheduleError> {
        let settings = self.settings()?;
        let mut state = self.state();
        let now_ms = unix_ms(now);
        // The clock was wrong before. Without this, nothing would run until then.
        let ahead = state.last_run_unix_ms > now_ms || Some(settings.since_unix_ms) > now_ms;
        if ahead {
            let since_unix_ms = settings.since_unix_ms.min(now_ms.unwrap_or(0));
            self.write(SETTINGS, Settings { since_unix_ms, ..settings })?;
        }
        let due = !ahead && self.is_due(&settings, &state, now);
        if ahead || due {
            state.last_run_unix_ms = if due { now_ms } else { state.last_run_unix_ms.min(now_ms) };
            self.write(STATE, state)?;
        }
        Ok(due)
    }

    /// Remembers the result of a scheduled run.
    pub fn finish(&self, report: &CheckReport) -> Result<(), ScheduleError> {
        let mut state = self.state();
        if let Some(Outcome::Done(disk)) = &report.disk_space {
            state.warned_about_disk = disk.is_low;
        }
        state.last_report = Some(report.clone());
        self.write(STATE, state)
    }

    /// For the time between two runs: whether to warn now that the disk is almost full.
    /// Says so once, and again only after there was clearly more space. Costs next to
    /// nothing, and does nothing without a schedule that includes this.
    pub fn take_disk_warning(&self) -> Result<Option<DiskCheck>, ScheduleError> {
        let schedule = self.schedule()?;
        if !schedule.is_on() || !schedule.checks.disk_space {
            return Ok(None);
        }
        let disk = DiskCheck::look(schedule.low_disk_bytes)
            .map_err(|source| ScheduleError::Io { path: "/".into(), source })?;
        self.warn_once(disk)
    }

    fn warn_once(&self, disk: DiskCheck) -> Result<Option<DiskCheck>, ScheduleError> {
        let mut state = self.state();
        let is_news = disk.is_low && !state.warned_about_disk;
        let is_over = disk.is_clearly_fine() && state.warned_about_disk;
        if is_news || is_over {
            state.warned_about_disk = is_news;
            self.write(STATE, state)?;
        }
        Ok(is_news.then_some(disk))
    }

    fn is_due(&self, settings: &Settings, state: &State, now: SystemTime) -> bool {
        let done = settings.since_unix_ms.max(state.last_run_unix_ms.unwrap_or(0));
        settings
            .schedule
            .latest(timestamp(now), &self.zone)
            .and_then(|time| u64::try_from(time.as_millisecond()).ok())
            .is_some_and(|time| time > done)
    }

    fn settings(&self) -> Result<Settings, ScheduleError> {
        let settings: Settings = self.read(SETTINGS)?.unwrap_or_default();
        settings.schedule.check().map_err(|error| ScheduleError::Damaged {
            path: self.path(SETTINGS),
            problem: error.to_string(),
        })?;
        Ok(settings)
    }

    /// Nothing the user chose is in there, so a damaged one is simply replaced.
    fn state(&self) -> State {
        self.read(STATE).ok().flatten().unwrap_or_default()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.home.join(FOLDER).join(name)
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, ScheduleError> {
        #[derive(Deserialize)]
        struct Version {
            format: u32,
        }
        let path = self.path(name);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(ScheduleError::Io { path, source }),
        };
        if let Ok(Version { format }) = serde_json::from_slice(&bytes)
            && format > FORMAT
        {
            return Err(ScheduleError::NewerVersion(format));
        }
        match serde_json::from_slice::<Versioned<T>>(&bytes) {
            Ok(file) => Ok(Some(file.content)),
            Err(e) => Err(ScheduleError::Damaged { path, problem: e.to_string() }),
        }
    }

    fn write<T: Serialize>(&self, name: &'static str, content: T) -> Result<(), ScheduleError> {
        // With sudo the files would belong to root, and the app could not change them.
        let failed = |source| ScheduleError::Io { path: self.path(name), source };
        let owner = std::fs::metadata(&self.home).map_err(failed)?.uid();
        if owner != rustix::process::geteuid().as_raw() {
            return Err(ScheduleError::OtherUser(self.home.clone()));
        }
        let mut text = serde_json::to_vec_pretty(&Versioned { format: FORMAT, content })
            .map_err(|e| failed(e.into()))?;
        text.push(b'\n');
        disk::save_note(&self.home.join(FOLDER), name, &text).map_err(failed)
    }
}

/// "2027-01-04 10:00", for people.
pub fn local_time(unix_ms: u64) -> String {
    format_local(unix_ms, &TimeZone::system())
}

fn format_local(unix_ms: u64, zone: &TimeZone) -> String {
    let time = i64::try_from(unix_ms).ok().and_then(|ms| Timestamp::from_millisecond(ms).ok());
    time.map_or_else(
        || "unknown".into(),
        |time| time.to_zoned_datetime(zone.clone()).strftime("%Y-%m-%d %H:%M").to_string(),
    )
}

fn timestamp(time: SystemTime) -> Timestamp {
    Timestamp::try_from(time).unwrap_or(Timestamp::UNIX_EPOCH)
}

/// For tests: a planner in a time zone that does not depend on the machine.
#[cfg(test)]
impl Planner {
    fn in_zone(home: &std::path::Path, zone: TimeZone) -> Self {
        Self { home: home.into(), zone }
    }
}
