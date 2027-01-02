//! The Memory screen's view of [`undust_core::memory`] and [`undust_core::free`].

use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use undust_core::{
    Choice, Commands, FreePlan, FreeReport, Journal, MemoryCleaner, MemorySnapshot, Sampler,
    SystemControl, SystemFacts, Tools,
    free::{Depth, Ending, FreeKind, NO_PURGE, Patience},
    memory,
};

use crate::EngineError;

/// Mirrors [`memory::Pressure`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MemoryPressure {
    Normal,
    Warning,
    Critical,
}

impl From<memory::Pressure> for MemoryPressure {
    fn from(pressure: memory::Pressure) -> Self {
        match pressure {
            memory::Pressure::Normal => Self::Normal,
            memory::Pressure::Warning => Self::Warning,
            memory::Pressure::Critical => Self::Critical,
        }
    }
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

/// Mirrors [`FreeKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FreeUpKind {
    RestartApp,
    StopServer,
    QuitHelper,
    ShutDownSimulator,
}

impl From<FreeKind> for FreeUpKind {
    fn from(kind: FreeKind) -> Self {
        match kind {
            FreeKind::RestartApp => Self::RestartApp,
            FreeKind::StopServer => Self::StopServer,
            FreeKind::QuitHelper => Self::QuitHelper,
            FreeKind::ShutDownSimulator => Self::ShutDownSimulator,
        }
    }
}

/// Something that Free Up Memory can end. Nothing undoes that; the app has to say so.
#[derive(Clone, Debug, uniffi::Record)]
pub struct FreeUpCandidate {
    /// For [`MemoryMonitor::free_up`].
    pub id: String,
    pub kind: FreeUpKind,
    pub name: String,
    pub app: String,
    /// Together with what it started.
    pub footprint_bytes: u64,
    /// Why it is listed.
    pub reason: String,
    pub preselected: bool,
    /// Why it is not selected for the user.
    pub not_preselected_because: Option<String>,
    /// Whether a command of Xcode does it. The user has to agree to that.
    pub needs_command: bool,
}

/// Something that wastes memory and stays anyway.
#[derive(Clone, Debug, uniffi::Record)]
pub struct FreeUpLeftAlone {
    pub kind: FreeUpKind,
    pub name: String,
    pub app: String,
    pub footprint_bytes: u64,
    /// Why it stays.
    pub reason: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct FreeUpPlan {
    /// Largest first.
    pub candidates: Vec<FreeUpCandidate>,
    pub left_alone: Vec<FreeUpLeftAlone>,
    /// Growing apps show up after 10 minutes, idle servers after 5.
    pub watched_seconds: u64,
    /// Why Undust cannot empty the file cache. Show this.
    pub no_purge: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct FreedProcess {
    pub id: String,
    pub kind: FreeUpKind,
    pub name: String,
    pub footprint_bytes: u64,
    /// Whether it ended.
    pub ended: bool,
    /// What went wrong, or why it was left alone. `None` if all went well.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct FreeUpResult {
    pub before: MemoryTotals,
    /// `None` when it could not be read.
    pub after: Option<MemoryTotals>,
    pub processes: Vec<FreedProcess>,
    /// Why Undust did not get to the rest.
    pub stopped: Option<String>,
}

/// Watches the memory of this Mac, and frees some of it when told to.
///
/// The first [`sample`](Self::sample) is a snapshot. Keep the object and call it
/// every few seconds to also get processor use, and after some minutes growing
/// processes and idle servers.
#[derive(Debug, Default, uniffi::Object)]
pub struct MemoryMonitor {
    sampler: Mutex<Sampler>,
    /// What the user saw last.
    plan: Mutex<Option<FreePlan>>,
}

#[uniffi::export]
impl MemoryMonitor {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads only.
    pub fn sample(&self) -> Result<MemoryReport, EngineError> {
        Ok(self.sampler().sample()?.into())
    }

    /// What Free Up Memory could end right now, and what stays and why. Changes nothing.
    ///
    /// May ask apps about their documents, for which macOS shows a question of its own the
    /// first time, and Xcode about simulators. So call this only when the user wants it.
    pub fn plan_free_up(&self, home: String) -> Result<FreeUpPlan, EngineError> {
        let look = self.sampler().look()?;
        let plan = with_cleaner(&home, |cleaner, _| Ok(cleaner.plan(&look, Depth::Full)))?;
        let shown = (&plan).into();
        *self.plan.lock().unwrap_or_else(PoisonError::into_inner) = Some(plan);
        Ok(shown)
    }

    /// Ends these candidates of the latest [`plan_free_up`](Self::plan_free_up), after
    /// checking each of them again. If one of them was not in it, nothing happens.
    pub fn free_up(
        &self,
        home: String,
        ids: Vec<String>,
        user_agreed_to_commands: bool,
    ) -> Result<FreeUpResult, EngineError> {
        let plan = self.plan.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let plan = plan.ok_or_else(|| EngineError::Command("there is no preview yet".into()))?;
        let commands =
            if user_agreed_to_commands { Commands::Allowed } else { Commands::Forbidden };
        self.run(&home, &plan, &Choice::Ids(ids), commands)
    }

    /// Ends what Undust selects by itself, without a preview: servers and helpers that it
    /// has seen idle for a while and that pass every check. Asks no app and starts no
    /// program.
    pub fn free_up_quickly(&self, home: String) -> Result<FreeUpResult, EngineError> {
        let look = self.sampler().look()?;
        let plan = with_cleaner(&home, |cleaner, _| Ok(cleaner.plan(&look, Depth::Quick)))?;
        self.run(&home, &plan, &Choice::Preselected, Commands::Forbidden)
    }
}

impl MemoryMonitor {
    /// Only for short moments: the app takes samples all the time.
    fn sampler(&self) -> MutexGuard<'_, Sampler> {
        // After a panic the history may miss a sample, which does no harm.
        self.sampler.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(
        &self,
        home: &str,
        plan: &FreePlan,
        choice: &Choice,
        commands: Commands,
    ) -> Result<FreeUpResult, EngineError> {
        with_cleaner(home, |cleaner, home| {
            let mut journal = Journal::open(home)?;
            let mut look = || self.sampler().look();
            let report = cleaner.run(plan, choice, commands, &mut journal, &mut look);
            report.map(FreeUpResult::from).map_err(|e| EngineError::Command(e.to_string()))
        })
    }
}

fn with_cleaner<T>(
    home: &str,
    act: impl FnOnce(&MemoryCleaner, &Path) -> Result<T, EngineError>,
) -> Result<T, EngineError> {
    let guard = crate::guard(Path::new(home))?;
    let tools = Tools::system(guard.home());
    let facts = SystemFacts::new(guard.home(), tools.clone());
    let control = SystemControl::new(tools);
    let cleaner = MemoryCleaner { facts: &facts, control: &control, patience: Patience::default() };
    act(&cleaner, guard.home())
}

impl From<&FreePlan> for FreeUpPlan {
    fn from(plan: &FreePlan) -> Self {
        Self {
            candidates: plan
                .candidates()
                .iter()
                .map(|candidate| FreeUpCandidate {
                    id: candidate.id.clone(),
                    kind: candidate.kind.into(),
                    name: candidate.name.clone(),
                    app: candidate.app.clone(),
                    footprint_bytes: candidate.footprint_bytes,
                    reason: candidate.reason.clone(),
                    preselected: candidate.preselected,
                    not_preselected_because: candidate.not_preselected_because.clone(),
                    needs_command: candidate.needs_command,
                })
                .collect(),
            left_alone: plan
                .left_alone
                .iter()
                .map(|left| FreeUpLeftAlone {
                    kind: left.kind.into(),
                    name: left.name.clone(),
                    app: left.app.clone(),
                    footprint_bytes: left.footprint_bytes,
                    reason: left.reason.clone(),
                })
                .collect(),
            watched_seconds: plan.watched_secs,
            no_purge: NO_PURGE.into(),
        }
    }
}

impl From<FreeReport> for FreeUpResult {
    fn from(report: FreeReport) -> Self {
        Self {
            before: report.before.into(),
            after: report.after.map(Into::into),
            processes: report
                .results
                .into_iter()
                .map(|freed| FreedProcess {
                    ended: matches!(freed.ending, Ending::Done | Ending::NotReopened(_)),
                    problem: (freed.ending != Ending::Done).then(|| freed.ending.to_string()),
                    id: freed.id,
                    kind: freed.kind.into(),
                    name: freed.name,
                    footprint_bytes: freed.footprint_bytes,
                })
                .collect(),
            stopped: report.stopped,
        }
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
            pressure: system.pressure.map(MemoryPressure::from),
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

    /// On the machine that runs the tests, so it must not find anything to end: nothing
    /// is selected before Undust has watched for a while.
    #[test]
    fn freeing_up_right_after_the_start_ends_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().display().to_string();
        let monitor = MemoryMonitor::new();
        let error = monitor.free_up(home.clone(), vec!["server-1".into()], true).unwrap_err();
        assert!(error.to_string().contains("no preview"), "{error}");

        let result = monitor.free_up_quickly(home.clone()).unwrap();
        assert!(result.processes.is_empty() && result.stopped.is_none(), "{result:?}");
        assert!(result.before.total_bytes > 0 && result.after.is_some());

        let plan = with_cleaner(&home, |cleaner, _| {
            Ok(cleaner.plan(&monitor.sampler().look()?, Depth::Quick))
        });
        *monitor.plan.lock().unwrap() = Some(plan.unwrap());
        for ids in [vec![], vec!["server-1".to_string()]] {
            assert!(monitor.free_up(home.clone(), ids, true).is_err());
        }
        assert!(crate::history::history_sessions(home).unwrap().sessions.is_empty());
    }
}
