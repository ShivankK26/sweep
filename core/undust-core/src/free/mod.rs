//! Free Up Memory: which processes could go, and asking them to.
//!
//! Three kinds of processes give back memory without losing work: servers that nobody
//! uses, helpers that their app forgot, and booted simulators. A fourth is restarted:
//! an app whose memory keeps growing, but only if it says that none of its documents
//! has unsaved changes.
//!
//! * [`MemoryCleaner::plan`] decides and changes nothing. It starts from the hints of
//!   [`crate::memory`] and looks for a reason to leave each one alone. Not knowing is
//!   such a reason.
//! * [`MemoryCleaner::run`] looks at the Mac again before each process and repeats
//!   every check. Then it asks the process to end, and waits. It never forces one.
//! * Nothing here can be undone, and nothing is deleted. The journal remembers it.
//!
//! The checks are in `judge.rs`, and only `processes.rs` can end something.

pub mod facts;
mod judge;
pub(crate) mod simulators;
pub mod sockets;
#[cfg(test)]
mod tests;

use std::{collections::HashSet, io, path::PathBuf, thread, time::Duration};

use serde::{Deserialize, Serialize};

pub use self::facts::{Facts, SystemFacts};
use crate::{
    Commands, Tier,
    journal::{Event, Journal, JournalError},
    memory::{Look, SystemMemory},
    processes::{ProcessControl, ProcessKey},
};

/// The `rule_id` in the journal.
pub const RULE_ID: &str = "free_memory";

/// How long something has to do nothing before Undust selects it for the user. The
/// list starts earlier, after 5 minutes.
pub const FORGOTTEN: Duration = Duration::from_secs(15 * 60);

/// Why there is no `purge`.
pub const NO_PURGE: &str = "Emptying the file cache with 'purge' needs administrator rights, so \
     it has to wait for Undust's helper. You are not missing much: macOS gives up cached files by \
     itself as soon as an app needs the space.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreeKind {
    /// Quit a growing app and open it again.
    RestartApp,
    /// End a development server that nobody uses.
    StopServer,
    /// End a helper whose app is not running.
    QuitHelper,
    /// Shut down a booted simulator.
    ShutDownSimulator,
}

impl FreeKind {
    pub const ALL: [Self; 4] =
        [Self::RestartApp, Self::StopServer, Self::QuitHelper, Self::ShutDownSimulator];

    pub fn label(self) -> &'static str {
        match self {
            Self::RestartApp => "Growing apps",
            Self::StopServer => "Idle servers",
            Self::QuitHelper => "Helpers left behind",
            Self::ShutDownSimulator => "Booted simulators",
        }
    }

    /// What Undust would do, for people.
    pub fn effect(self) -> &'static str {
        match self {
            Self::RestartApp => {
                "Quits it and opens it again. Its windows may not come back as they were."
            }
            Self::StopServer => "Ends it like Ctrl-C does. Start it again when you need it.",
            Self::QuitHelper => "Ends it. Its app starts it again when it needs it.",
            Self::ShutDownSimulator => "Shuts it down with simctl. Apps that run in it stop.",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::RestartApp => "app",
            Self::StopServer => "server",
            Self::QuitHelper => "helper",
            Self::ShutDownSimulator => "simulator",
        }
    }
}

/// How thoroughly to look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// Also asks apps about their documents, for which macOS may show a question of its
    /// own, and starts Xcode's `simctl`, but only if there is something to ask.
    Full,
    /// Only what can be selected without the user. Asks no app and starts nothing.
    Quick,
}

/// Something that can go. Only [`MemoryCleaner::plan`] makes one.
#[derive(Clone, Debug, Serialize)]
pub struct Candidate {
    /// Like `server-5531`.
    pub id: String,
    pub kind: FreeKind,
    pub name: String,
    pub app: String,
    /// Together with everything it started. Most of it comes back, but not all: some of
    /// it may be shared.
    pub footprint_bytes: u64,
    /// Why it is listed.
    pub reason: String,
    /// What would happen.
    pub effect: &'static str,
    pub preselected: bool,
    /// Why it is not selected for the user.
    pub not_preselected_because: Option<String>,
    /// Always `false`.
    undoable: bool,
    /// Whether a command of another tool does it, which needs [`Commands::Allowed`].
    pub needs_command: bool,
    #[serde(skip)]
    target: Target,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    process: ProcessKey,
    /// What it started.
    children: Vec<ProcessKey>,
    /// Of the app to open again.
    bundle: Option<PathBuf>,
    /// Of the simulator.
    device: Option<String>,
}

/// Something that wastes memory and stays anyway.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LeftAlone {
    pub kind: FreeKind,
    pub pid: i32,
    pub name: String,
    pub app: String,
    pub footprint_bytes: u64,
    /// Why.
    pub reason: String,
}

/// What Free Up Memory could do right now.
#[derive(Clone, Debug, Serialize)]
pub struct FreePlan {
    pub report_version: u32,
    pub system: SystemMemory,
    /// How long Undust has watched. Growing apps and idle servers need minutes.
    pub watched_secs: u64,
    /// Largest first.
    candidates: Vec<Candidate>,
    pub left_alone: Vec<LeftAlone>,
    pub purge: Purge,
}

/// The step that needs the privileged helper.
#[derive(Clone, Debug, Serialize)]
pub struct Purge {
    pub available: bool,
    pub reason: &'static str,
}

impl FreePlan {
    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }
}

/// What the user wants to go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// What Undust selected, and only as long as it still would.
    Preselected,
    /// These candidates of the plan. If one of them is not in it, nothing happens.
    Ids(Vec<String>),
}

#[derive(Debug, thiserror::Error)]
pub enum FreeError {
    #[error("nothing is selected")]
    NothingSelected,
    #[error("there is no '{0}' in the preview")]
    NoSuchCandidate(String),
    #[error("Undust does not end processes as root. Run it without sudo")]
    Root,
    #[error(transparent)]
    Journal(#[from] JournalError),
    #[error("cannot read the memory use: {0}")]
    Memory(#[from] io::Error),
}

/// What became of one candidate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Freed {
    pub id: String,
    pub kind: FreeKind,
    pub name: String,
    pub app: String,
    /// What it used before.
    pub footprint_bytes: u64,
    #[serde(flatten)]
    pub ending: Ending,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "result", content = "detail", rename_all = "snake_case")]
pub enum Ending {
    /// It ended, and if it is an app, it was opened again.
    #[error("done")]
    Done,
    /// It was asked and did not end, for example because it shows a question. Undust
    /// leaves it at that.
    #[error("it was asked to end and still runs. It may be waiting for you, or still busy")]
    StillRunning,
    /// It ended, but could not be opened again.
    #[error("it quit, but could not be opened again: {0}")]
    NotReopened(String),
    /// Something changed since the preview. Nobody asked it to end.
    #[error("left alone: {0}")]
    LeftAlone(String),
    #[error("failed: {0}")]
    Failed(String),
}

#[derive(Clone, Debug, Serialize)]
pub struct FreeReport {
    pub report_version: u32,
    /// In the journal. Nothing of it can be undone.
    pub run_id: String,
    pub before: SystemMemory,
    /// `None` if it could not be read.
    pub after: Option<SystemMemory>,
    pub results: Vec<Freed>,
    /// Why Undust did not get to the rest.
    pub stopped: Option<String>,
}

impl FreeReport {
    pub fn is_ok(&self) -> bool {
        self.stopped.is_none() && self.results.iter().all(|freed| freed.ending == Ending::Done)
    }

    /// How many ended.
    pub fn ended(&self) -> usize {
        let gone = |ending: &Ending| matches!(ending, Ending::Done | Ending::NotReopened(_));
        self.results.iter().filter(|freed| gone(&freed.ending)).count()
    }
}

/// How long to wait for what.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// For a process to end.
    pub process: Duration,
    /// For an app to quit.
    pub app: Duration,
    /// For macOS to count the memory again.
    pub settle: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            process: Duration::from_secs(10),
            app: Duration::from_secs(20),
            settle: Duration::from_secs(2),
        }
    }
}

const POLL: Duration = Duration::from_millis(100);

/// Plans and runs. Get the looks from one [`crate::Sampler`] that has watched for a
/// while: growth and idleness only show over time.
pub struct MemoryCleaner<'a> {
    pub facts: &'a dyn Facts,
    pub control: &'a dyn ProcessControl,
    pub patience: Patience,
}

impl MemoryCleaner<'_> {
    /// What could go, and what stays and why. Changes nothing.
    pub fn plan(&self, look: &Look, depth: Depth) -> FreePlan {
        let judge = judge::Judge::new(self.facts, look);
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut left_alone = Vec::new();
        for suspect in &look.snapshot.suspects {
            let kind = judge::kind(suspect.kind);
            if depth == Depth::Quick && !judge::can_be_preselected(kind) {
                continue;
            }
            match judge.judge(suspect) {
                Ok(candidate) => candidates.push(candidate),
                Err(reason) => left_alone.push(LeftAlone {
                    kind,
                    pid: suspect.pid,
                    name: suspect.name.clone(),
                    app: suspect.app.clone(),
                    footprint_bytes: suspect.footprint_bytes,
                    reason,
                }),
            }
        }
        FreePlan {
            report_version: 1,
            system: look.snapshot.system.clone(),
            watched_secs: look.snapshot.watched_secs,
            candidates,
            left_alone,
            purge: Purge { available: false, reason: NO_PURGE },
        }
    }

    /// Asks the chosen ones to end, one after the other. `look` takes a new look at the
    /// Mac, and is called before each of them.
    pub fn run(
        &self,
        plan: &FreePlan,
        choice: &Choice,
        commands: Commands,
        journal: &mut Journal,
        look: &mut dyn FnMut() -> io::Result<Look>,
    ) -> Result<FreeReport, FreeError> {
        if self.facts.user() == 0 {
            return Err(FreeError::Root);
        }
        let chosen = choose(plan, choice)?;
        let before = look()?.snapshot.system;
        let run_id = journal.new_run();
        let mut results: Vec<Freed> = Vec::new();
        let mut stopped = None;
        for planned in chosen {
            let ending = match self.check_again(planned, choice, commands, look) {
                Err(why) => Ending::LeftAlone(why),
                Ok(candidate) => match self.end(&candidate, &run_id, journal) {
                    Ok(ending) => ending,
                    Err(e) => {
                        stopped = Some(e.to_string());
                        break;
                    }
                },
            };
            results.push(Freed {
                id: planned.id.clone(),
                kind: planned.kind,
                name: planned.name.clone(),
                app: planned.app.clone(),
                footprint_bytes: planned.footprint_bytes,
                ending,
            });
        }
        if results.iter().any(|freed| !matches!(freed.ending, Ending::LeftAlone(_))) {
            thread::sleep(self.patience.settle);
        }
        let after = look().ok().map(|look| look.snapshot.system);
        Ok(FreeReport { report_version: 1, run_id, before, after, results, stopped })
    }

    /// The whole check, with a new look. The preview may be minutes old.
    fn check_again(
        &self,
        planned: &Candidate,
        choice: &Choice,
        commands: Commands,
        look: &mut dyn FnMut() -> io::Result<Look>,
    ) -> Result<Candidate, String> {
        if planned.needs_command && commands == Commands::Forbidden {
            return Err("it needs a command of Xcode, and that was not allowed".into());
        }
        let look = look().map_err(|e| e.to_string())?;
        let process = planned.target.process;
        let suspect = look
            .snapshot
            .suspects
            .iter()
            .find(|suspect| {
                (suspect.pid, suspect.started) == (process.pid, process.started)
                    && judge::kind(suspect.kind) == planned.kind
            })
            .ok_or("it ended, or is in use again")?;
        let candidate = judge::Judge::new(self.facts, &look).judge(suspect)?;
        if *choice == Choice::Preselected && !candidate.preselected {
            return Err(candidate
                .not_preselected_because
                .unwrap_or_else(|| "Undust would no longer select it".into()));
        }
        if (&candidate.target.bundle, &candidate.target.device)
            != (&planned.target.bundle, &planned.target.device)
        {
            return Err("it changed since the preview".into());
        }
        Ok(candidate)
    }

    /// Announces it, asks, waits, and writes down what happened. An error means that
    /// the journal does not work, so nothing more may happen.
    fn end(
        &self,
        candidate: &Candidate,
        run_id: &str,
        journal: &mut Journal,
    ) -> Result<Ending, JournalError> {
        let mut record = |event| journal.append(run_id, RULE_ID, Tier::CheckFirst, event);
        let name = if candidate.name == candidate.app {
            candidate.name.clone()
        } else {
            format!("{} ({})", candidate.name, candidate.app)
        };
        let intent_id = record(Event::ProcessIntent {
            kind: candidate.kind,
            name: name.clone(),
            pid: candidate.target.process.pid,
        })?;
        let ending = self.ask(candidate);
        record(Event::ProcessEnded {
            intent_id,
            kind: candidate.kind,
            name,
            pid: candidate.target.process.pid,
            footprint_bytes: candidate.footprint_bytes,
            error: (ending != Ending::Done).then(|| ending.to_string()),
        })?;
        Ok(ending)
    }

    fn ask(&self, candidate: &Candidate) -> Ending {
        let target = &candidate.target;
        let process = target.process;
        let asked = match (candidate.kind, &target.device) {
            (FreeKind::RestartApp, _) => self.control.ask_app_to_quit(process),
            (FreeKind::StopServer | FreeKind::QuitHelper, _) => self.control.ask_to_end(process),
            (FreeKind::ShutDownSimulator, Some(device)) => self.control.shut_down_simulator(device),
            (FreeKind::ShutDownSimulator, None) => Err(io::ErrorKind::InvalidInput.into()),
        };
        if let Err(e) = asked {
            return Ending::Failed(e.to_string());
        }
        let patience = match candidate.kind {
            FreeKind::RestartApp => self.patience.app,
            _ => self.patience.process,
        };
        if !self.wait(&[process], patience) {
            return Ending::StillRunning;
        }
        match candidate.kind {
            FreeKind::StopServer | FreeKind::QuitHelper => self.end_children(&target.children),
            FreeKind::RestartApp => {
                let Some(bundle) = &target.bundle else {
                    return Ending::NotReopened("Undust lost track of where it is".into());
                };
                match self.reopen(bundle) {
                    Ok(()) => Ending::Done,
                    Err(e) => Ending::NotReopened(e.to_string()),
                }
            }
            FreeKind::ShutDownSimulator => Ending::Done,
        }
    }

    /// Most programs take what they started with them. The rest is asked as well. These
    /// passed the same checks.
    fn end_children(&self, children: &[ProcessKey]) -> Ending {
        // They need a moment to notice.
        self.wait(children, Duration::from_secs(1).min(self.patience.process));
        for child in children {
            if self.control.is_running(*child) {
                // It may have ended just now. What counts is whether it still runs.
                let _ = self.control.ask_to_end(*child);
            }
        }
        if self.wait(children, self.patience.process) { Ending::Done } else { Ending::StillRunning }
    }

    /// Right after an app quit, macOS may still think that it runs.
    fn reopen(&self, bundle: &std::path::Path) -> io::Result<()> {
        let mut result = Ok(());
        for attempt in 0..4 {
            if attempt > 0 {
                thread::sleep(self.patience.settle / 2);
            }
            result = self.control.open_app(bundle);
            if result.is_ok() {
                break;
            }
        }
        result
    }

    /// Whether all of them ended in time.
    fn wait(&self, processes: &[ProcessKey], patience: Duration) -> bool {
        let started = std::time::Instant::now();
        loop {
            if !processes.iter().any(|process| self.control.is_running(*process)) {
                return true;
            }
            if started.elapsed() >= patience {
                return false;
            }
            thread::sleep(POLL.min(patience));
        }
    }
}

fn choose<'a>(plan: &'a FreePlan, choice: &Choice) -> Result<Vec<&'a Candidate>, FreeError> {
    let candidates = plan.candidates.iter();
    match choice {
        Choice::Preselected => Ok(candidates.filter(|c| c.preselected).collect()),
        // No ids must never mean "all".
        Choice::Ids(ids) if ids.is_empty() => Err(FreeError::NothingSelected),
        Choice::Ids(ids) => {
            let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
            let known = |id: &&str| plan.candidates.iter().any(|c| c.id == **id);
            if let Some(unknown) = ids.iter().find(|id| !known(id)) {
                return Err(FreeError::NoSuchCandidate(unknown.to_string()));
            }
            Ok(candidates.filter(|c| ids.contains(c.id.as_str())).collect())
        }
    }
}
