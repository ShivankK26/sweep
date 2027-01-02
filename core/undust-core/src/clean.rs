//! Moving scanned items to the Trash. `command.rs` adds the rules whose owner
//! tool does the work instead.
//!
//! [`Cleaner::plan`] decides and changes nothing; it is also the preview.
//! [`Cleaner::run`] carries a plan out and checks every item again right before
//! it moves, because the disk may have changed since the scan:
//!
//! 1. the rule still allows it, and nothing in it is off limits for the rule,
//! 2. nothing in it changed since the scan,
//! 3. nobody is using it (not knowing counts as "in use"),
//! 4. `mover.rs` announces, checks and makes the move.

use std::{collections::HashSet, io, path::Path};

use serde::Serialize;

use crate::{
    ActionKind, Catalog, GuardedPath, InUse, InUseProbe, PathGuard, PlannedAction, Rule,
    ScanReport, Tier, Tools,
    command::{PlannedCommand, Ran},
    disk::ItemId,
    in_use::Activity,
    journal::{Journal, JournalError},
    measure::Meter,
    mover::{Mover, Order, Stop},
    pattern::PathSet,
    progress::{Phase, StepProgress},
    rule::{ActionType, Category},
    scan::{Finding, Item},
    trash::Trash,
    undo,
    walk::{CancelToken, Cancelled},
};

/// For [`CleanReport::stopped`].
const STOPPED: &str = "you stopped it. What is already in the Trash can be undone";

/// What the user asked to clean.
#[derive(Clone, Debug)]
pub struct Selection {
    pub tiers: Vec<Tier>,
    /// Only these rules. `None` means all.
    pub rules: Option<Vec<String>>,
}

impl Selection {
    /// What is selected before the user chooses anything.
    pub fn default_policy() -> Self {
        Self {
            tiers: Tier::ALL.into_iter().filter(|tier| tier.may_preselect()).collect(),
            rules: None,
        }
    }

    pub(crate) fn includes(&self, tier: Tier, rule_id: &str) -> bool {
        self.tiers.contains(&tier)
            && self.rules.as_ref().is_none_or(|rules| rules.iter().any(|id| id == rule_id))
    }
}

/// Whether [`Cleaner::run`] may run the owner commands of a plan. They delete
/// immediately and cannot be undone, so this is a decision of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commands {
    Forbidden,
    Allowed,
}

/// A checked list of moves and commands. Only [`Cleaner::plan`] can make one.
#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    /// Where the items would go.
    pub trash_folder: String,
    moves: Vec<Move>,
    commands: Vec<PlannedCommand>,
    pub skipped: Vec<Skipped>,
}

impl Plan {
    pub fn moves(&self) -> &[Move] {
        &self.moves
    }

    pub fn commands(&self) -> &[PlannedCommand] {
        &self.commands
    }

    /// Leaves out everything except these items. That can only make a plan
    /// smaller, so it needs no new checks.
    pub(crate) fn keep_only(&mut self, paths: &HashSet<&str>) {
        self.moves.retain(|planned| paths.contains(planned.item.path.to_string().as_str()));
        self.commands.clear();
        self.skipped.retain(|s| s.path.as_deref().is_some_and(|path| paths.contains(path)));
    }
}

/// To follow [`Cleaner::run_watched`] from another thread, and to stop it.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    /// Takes effect before the next item. What was moved stays in the Trash.
    pub cancel: CancelToken,
    pub progress: StepProgress,
}

#[derive(Clone, Debug, Serialize)]
pub struct Move {
    pub rule_id: String,
    pub category: Category,
    pub tier: Tier,
    #[serde(flatten)]
    item: Item,
}

impl Move {
    pub fn path(&self) -> &GuardedPath {
        &self.item.path
    }

    pub fn reclaimable_bytes(&self) -> u64 {
        self.item.reclaimable_bytes
    }
}

/// Something that stays where it is, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub rule_id: String,
    pub tier: Tier,
    /// `None` when it is about everything the rule found.
    pub path: Option<String>,
    /// `None` if unknown.
    pub reclaimable_bytes: Option<u64>,
    #[serde(flatten)]
    pub reason: SkipReason,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum SkipReason {
    #[error("not selected")]
    NotSelected,
    #[error("Undust never cleans this tier")]
    TierNeverCleaned,
    #[error("for review only")]
    ReviewOnly,
    #[error("needs '{0}', which deletes immediately and is not undoable. That was not allowed")]
    CommandNotAllowed(String),
    #[error("{0} is not installed")]
    ToolNotFound(String),
    #[error("the installed tool has version {found}, and this rule is for {wanted}")]
    ToolVersion { found: String, wanted: String },
    #[error("{0}")]
    ToolCheck(String),
    #[error("the command could also delete {0}, which has to stay")]
    ToolReach(String),
    #[error("there is nothing to clean")]
    NothingToClean,
    #[error("needs administrator rights")]
    NeedsAdmin,
    #[error("parts of it could not be read, so it cannot be checked")]
    Incomplete,
    #[error("in use: {0}")]
    InUse(String),
    #[error("cannot tell whether it is in use: {0}")]
    InUseUnknown(String),
    #[error("it contains protected {0}")]
    NeverTouch(String),
    #[error("refused by the path guard: {0}")]
    Guard(String),
    #[error("it is a git repository with work that is only on this Mac: {0}")]
    NotSaved(String),
    #[error("cannot tell whether all work in this git repository is saved elsewhere: {0}")]
    SavedUnknown(String),
    /// From the last look before the move, see `preflight.rs`.
    #[error("{0}")]
    Protected(String),
    #[error("it changed since the scan")]
    Changed,
    /// Only for duplicates.
    #[error("no other unchanged copy of it is left")]
    LastCopy,
    #[error("it failed: {0}")]
    Failed(String),
}

impl SkipReason {
    /// Whether something went wrong, as opposed to Undust being careful.
    pub fn is_failure(&self) -> bool {
        matches!(self, SkipReason::Failed(_))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CleanReport {
    /// For undoing everything in this report.
    pub run_id: String,
    pub moved: Vec<Moved>,
    /// Commands that were started, whether they succeeded or not.
    pub ran: Vec<Ran>,
    /// Includes what the plan skipped already.
    pub skipped: Vec<Skipped>,
    /// Why Undust stopped before the end of the plan.
    pub stopped: Option<String>,
}

impl CleanReport {
    /// What comes back once the Trash is emptied.
    pub fn moved_bytes(&self) -> u64 {
        self.moved.iter().map(|moved| moved.reclaimable_bytes).sum()
    }

    /// Whether nothing went wrong. Being careful is not a failure.
    pub fn is_ok(&self) -> bool {
        self.stopped.is_none()
            && self.ran.iter().all(|ran| ran.error.is_none())
            && !self.skipped.iter().any(|skipped| skipped.reason.is_failure())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Moved {
    /// For undoing only this.
    pub id: String,
    pub rule_id: String,
    pub tier: Tier,
    pub original_path: String,
    pub trashed_path: String,
    /// Comes back once the Trash is emptied, not now.
    pub reclaimable_bytes: u64,
}

pub struct Cleaner<'a> {
    pub catalog: &'a Catalog,
    pub guard: &'a PathGuard,
    pub probe: &'a dyn InUseProbe,
    pub trash: &'a dyn Trash,
    pub tools: &'a Tools,
}

impl Cleaner<'_> {
    /// Decides what would move and which commands would run. Reads only, but asks
    /// the tools of selected command rules about their version, folders and size.
    ///
    /// `report` must come from a scan with the whole catalog. A scan with fewer
    /// rules misses those that protect a place from the others.
    pub fn plan(&self, report: &ScanReport, selection: &Selection) -> Plan {
        let mut plan = Plan {
            trash_folder: self.trash.folder().display().to_string(),
            moves: Vec::new(),
            commands: Vec::new(),
            skipped: Vec::new(),
        };
        let mut activity = Activity::new(self.probe);
        for finding in &report.findings {
            if finding.action == ActionType::NativeCommand {
                continue;
            }
            if let Err(reason) = self.check_finding(finding, selection) {
                plan.skipped.push(Skipped {
                    rule_id: finding.rule_id.clone(),
                    tier: finding.tier,
                    path: None,
                    reclaimable_bytes: Some(finding.reclaimable_bytes),
                    reason,
                });
                continue;
            }
            for item in &finding.items {
                let candidate = Move {
                    rule_id: finding.rule_id.clone(),
                    category: finding.category,
                    tier: finding.tier,
                    item: item.clone(),
                };
                let check = if item.complete {
                    self.rule(&candidate.rule_id, ActionType::Trash)
                        .and_then(|rule| self.check_idle(rule, &[&item.path], &mut activity))
                } else {
                    Err(SkipReason::Incomplete)
                };
                match check {
                    Ok(()) => plan.moves.push(candidate),
                    Err(reason) => plan.skipped.push(skipped(&candidate, reason)),
                }
            }
        }
        for rule in self.catalog.rules() {
            match self.plan_command(rule, report, selection, &mut activity) {
                None => {}
                Some(Ok(command)) => plan.commands.push(command),
                Some(Err(skipped)) => plan.skipped.push(skipped),
            }
        }
        plan
    }

    fn check_finding(&self, finding: &Finding, selection: &Selection) -> Result<(), SkipReason> {
        if !finding.tier.is_actionable() {
            return Err(SkipReason::TierNeverCleaned);
        }
        if !matches!(
            PlannedAction::for_finding(finding).as_ref().map(PlannedAction::kind),
            Some(ActionKind::MoveToTrash { .. })
        ) {
            return Err(SkipReason::ReviewOnly);
        }
        self.rule(&finding.rule_id, ActionType::Trash)?;
        if selection.includes(finding.tier, &finding.rule_id) {
            Ok(())
        } else {
            Err(SkipReason::NotSelected)
        }
    }

    /// The rule, if it may do `kind` at all.
    pub(crate) fn rule(&self, id: &str, kind: ActionType) -> Result<&Rule, SkipReason> {
        let rule = self.catalog.get(id).ok_or(SkipReason::ReviewOnly)?;
        if !rule.effective_tier().is_actionable() {
            Err(SkipReason::TierNeverCleaned)
        } else if rule.action.kind != kind {
            Err(SkipReason::ReviewOnly)
        } else if rule.action.requires_admin {
            Err(SkipReason::NeedsAdmin)
        } else {
            Ok(rule)
        }
    }

    pub(crate) fn check_idle(
        &self,
        rule: &Rule,
        paths: &[&GuardedPath],
        activity: &mut Activity,
    ) -> Result<(), SkipReason> {
        let paths: Vec<&Path> = paths.iter().map(|path| path.as_path()).collect();
        match activity.check(rule, self.guard, &paths) {
            Ok(InUse::No | InUse::NotApplicable) => Ok(()),
            Ok(InUse::Yes { evidence }) => Err(SkipReason::InUse(evidence)),
            Ok(InUse::Unknown { reason }) => Err(SkipReason::InUseUnknown(reason)),
            Err(e) => Err(SkipReason::InUseUnknown(e.to_string())),
        }
    }

    /// Moves the planned items to the Trash, then runs the planned commands if
    /// that is allowed. What no longer passes every check stays as it is.
    ///
    /// Finishes the records of an interrupted cleanup first.
    pub fn run(
        &self,
        plan: &Plan,
        journal: &mut Journal,
        commands: Commands,
    ) -> Result<CleanReport, JournalError> {
        self.run_watched(plan, journal, commands, &Watch::default())
    }

    /// Like [`Cleaner::run`].
    pub fn run_watched(
        &self,
        plan: &Plan,
        journal: &mut Journal,
        commands: Commands,
        watch: &Watch,
    ) -> Result<CleanReport, JournalError> {
        undo::recover(self.trash, journal)?;
        let mut report = CleanReport {
            run_id: journal.new_run(),
            moved: Vec::new(),
            ran: Vec::new(),
            skipped: plan.skipped.clone(),
            stopped: None,
        };
        let mut activity = Activity::new(self.probe);
        watch.progress.begin(Phase::Moving, plan.moves.len());
        for planned in &plan.moves {
            if watch.cancel.is_cancelled() {
                report.stopped = Some(STOPPED.into());
                return Ok(report);
            }
            watch.progress.next(planned.item.path.to_string());
            match self.move_one(planned, &report.run_id, journal, &mut activity) {
                Ok(moved) => {
                    watch.progress.add(moved.reclaimable_bytes);
                    report.moved.push(moved);
                }
                Err(Stop::Item(reason)) => report.skipped.push(skipped(planned, reason)),
                // Without a journal there is no undo, so nothing else may move.
                Err(Stop::Everything(e)) => {
                    report.stopped = Some(format!(
                        "{e}. If an item was being moved, the next cleanup or undo finds it again"
                    ));
                    return Ok(report);
                }
            }
        }
        for planned in &plan.commands {
            if watch.cancel.is_cancelled() {
                report.stopped = Some(STOPPED.into());
                return Ok(report);
            }
            let result = match commands {
                Commands::Allowed => {
                    self.run_command(planned, &report.run_id, journal, &mut activity)
                }
                Commands::Forbidden => {
                    Err(SkipReason::CommandNotAllowed(planned.command.join(" ")).into())
                }
            };
            match result {
                Ok(ran) => report.ran.push(ran),
                Err(Stop::Item(reason)) => report.skipped.push(planned.skipped(reason)),
                Err(Stop::Everything(e)) => {
                    report.stopped =
                        Some(format!("{e}. '{}' may have run", planned.command.join(" ")));
                    return Ok(report);
                }
            }
        }
        Ok(report)
    }

    fn move_one(
        &self,
        planned: &Move,
        run_id: &str,
        journal: &mut Journal,
        activity: &mut Activity,
    ) -> Result<Moved, Stop> {
        let rule = self.rule(&planned.rule_id, ActionType::Trash)?;
        self.move_item(rule, planned.tier, &planned.item, run_id, journal, activity)
    }

    /// A work tree, or any other repository, goes only if all work in it is also somewhere
    /// else. Anything else answers for itself.
    fn check_saved(&self, path: &Path) -> Result<(), SkipReason> {
        // A file or a link is no repository.
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return Ok(());
        }
        match path.join(".git").symlink_metadata() {
            // Where agents keep their work trees, something else is a surprise.
            Err(e) if e.kind() == io::ErrorKind::NotFound && is_in_work_trees(path) => {
                return Err(SkipReason::NotSaved(
                    "it is in a folder of work trees but is no git work tree".into(),
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            // If it cannot be read, git has to say what is there.
            _ => {}
        }
        let program = self.tools.find("git").into_iter().next();
        let program =
            program.ok_or_else(|| SkipReason::SavedUnknown("git is not installed".into()))?;
        match self.tools.ask_git_saved(&program, path) {
            Ok(None) => Ok(()),
            Ok(Some(why)) => Err(SkipReason::NotSaved(why)),
            Err(why) => Err(SkipReason::SavedUnknown(why)),
        }
    }

    /// Checks an item again and moves it. The caller knows that it may move at all.
    pub(crate) fn move_item(
        &self,
        rule: &Rule,
        tier: Tier,
        item: &Item,
        run_id: &str,
        journal: &mut Journal,
        activity: &mut Activity,
    ) -> Result<Moved, Stop> {
        let path = item.path.as_path();
        self.guard.admit_change(path).map_err(|why| SkipReason::Guard(why.to_string()))?;
        // Taken before looking inside, so a swap during the look is noticed.
        let id = ItemId::at(path).map_err(|_| SkipReason::Changed)?;
        self.check_unchanged(rule, item)?;
        self.check_idle(rule, &[&item.path], activity)?;
        self.check_saved(path)?;

        let mut mover = Mover { guard: self.guard, trash: self.trash, journal, run_id };
        let done = mover.run(&Order {
            path,
            pick: None,
            id,
            allocated_bytes: item.allocated_bytes,
            rule_id: &rule.id,
            tier,
        })?;
        Ok(Moved {
            id: done.id,
            rule_id: rule.id.clone(),
            tier,
            original_path: done.original_path,
            trashed_path: done.trashed_path,
            reclaimable_bytes: item.reclaimable_bytes,
        })
    }

    /// Whether the item is still exactly what the scan saw.
    fn check_unchanged(&self, rule: &Rule, item: &Item) -> Result<(), SkipReason> {
        let path = item.path.as_path();
        let never_touch = PathSet::new(&rule.never_touch, self.guard.home())
            .map_err(|e| SkipReason::NeverTouch(e.to_string()))?;
        if never_touch.covers(path) {
            return Err(SkipReason::NeverTouch(item.path.to_string()));
        }
        let now = Meter::default()
            .measure(path, &never_touch)
            .map_err(|Cancelled| SkipReason::Incomplete)?;
        if let Some(inner) = now.forbidden {
            Err(SkipReason::NeverTouch(inner.display().to_string()))
        } else if !item.complete || !now.gaps.is_empty() {
            Err(SkipReason::Incomplete)
        } else if now.fingerprint != item.fingerprint {
            Err(SkipReason::Changed)
        } else {
            Ok(())
        }
    }
}

fn skipped(planned: &Move, reason: SkipReason) -> Skipped {
    Skipped {
        rule_id: planned.rule_id.clone(),
        tier: planned.tier,
        path: Some(planned.item.path.to_string()),
        reclaimable_bytes: Some(planned.item.reclaimable_bytes),
        reason,
    }
}

fn is_in_work_trees(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str().eq_ignore_ascii_case("worktrees"))
}
