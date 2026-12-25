//! Moving scanned items to the Trash.
//!
//! [`Cleaner::plan`] decides and changes nothing; it is also the preview.
//! [`Cleaner::run`] carries a plan out and checks every item again right before
//! it moves, because the disk may have changed since the scan:
//!
//! 1. the rule still allows it, and nothing in it is off limits for the rule,
//! 2. nothing in it changed since the scan,
//! 3. nobody is using it (not knowing counts as "in use"),
//! 4. the move is announced in the journal,
//! 5. the path guard accepts it again, and it is still the same item,
//! 6. after the move, what arrived in the Trash is that item. Otherwise it goes
//!    back.

use std::{io, path::PathBuf};

use serde::Serialize;

use crate::{
    ActionKind, Catalog, GuardedPath, InUse, InUseProbe, PathGuard, PlannedAction, Rule,
    ScanReport, Tier,
    disk::{self, ItemId},
    in_use::Activity,
    journal::{Event, Journal, JournalError},
    measure::Meter,
    pattern::PathSet,
    rule::ActionType,
    scan::{Finding, Item},
    trash::Trash,
    undo,
    walk::Cancelled,
};

/// What the user asked to clean.
#[derive(Clone, Debug)]
pub struct Selection {
    pub tiers: Vec<Tier>,
    /// Only these rules. `None` means all.
    pub rules: Option<Vec<String>>,
}

impl Selection {
    fn includes(&self, finding: &Finding) -> bool {
        self.tiers.contains(&finding.tier)
            && self.rules.as_ref().is_none_or(|rules| rules.contains(&finding.rule_id))
    }
}

/// A checked list of moves. Only [`Cleaner::plan`] can make one.
#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    /// Where the items would go.
    pub trash_folder: String,
    moves: Vec<Move>,
    pub skipped: Vec<Skipped>,
}

impl Plan {
    pub fn moves(&self) -> &[Move] {
        &self.moves
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Move {
    pub rule_id: String,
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
    pub reclaimable_bytes: u64,
    #[serde(flatten)]
    pub reason: SkipReason,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum SkipReason {
    #[error("not selected")]
    NotSelected,
    #[error("Sweep never cleans this tier")]
    TierNeverCleaned,
    #[error("for review only")]
    ReviewOnly,
    #[error("needs '{0}', which deletes immediately and is not undoable. Sweep cannot run it yet")]
    NeedsCommand(String),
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
    #[error("it changed since the scan")]
    Changed,
    #[error("the move failed: {0}")]
    Failed(String),
}

impl SkipReason {
    /// Whether something went wrong, as opposed to Sweep being careful.
    pub fn is_failure(&self) -> bool {
        matches!(self, SkipReason::Failed(_))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CleanReport {
    /// For undoing everything in this report.
    pub run_id: String,
    pub moved: Vec<Moved>,
    /// Includes what the plan skipped already.
    pub skipped: Vec<Skipped>,
    /// Why Sweep stopped before the end of the plan.
    pub stopped: Option<String>,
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
}

/// Why an item was not moved, or that the journal failed and nothing may go on.
enum Stop {
    Item(SkipReason),
    Everything(JournalError),
}

impl From<SkipReason> for Stop {
    fn from(reason: SkipReason) -> Self {
        Stop::Item(reason)
    }
}

impl From<JournalError> for Stop {
    fn from(error: JournalError) -> Self {
        Stop::Everything(error)
    }
}

impl Cleaner<'_> {
    /// Decides what would move. Reads only.
    ///
    /// `report` must come from a scan with the whole catalog. A scan with fewer
    /// rules misses those that protect a place from the others.
    pub fn plan(&self, report: &ScanReport, selection: &Selection) -> Plan {
        let mut plan = Plan {
            trash_folder: self.trash.folder().display().to_string(),
            moves: Vec::new(),
            skipped: Vec::new(),
        };
        let mut activity = Activity::new(self.probe);
        for finding in &report.findings {
            if let Err(reason) = self.check_finding(finding, selection) {
                plan.skipped.push(Skipped {
                    rule_id: finding.rule_id.clone(),
                    tier: finding.tier,
                    path: None,
                    reclaimable_bytes: finding.reclaimable_bytes,
                    reason,
                });
                continue;
            }
            for item in &finding.items {
                let candidate = Move {
                    rule_id: finding.rule_id.clone(),
                    tier: finding.tier,
                    item: item.clone(),
                };
                let check = if item.complete {
                    self.rule(&candidate.rule_id)
                        .and_then(|rule| self.check_idle(rule, item, &mut activity))
                } else {
                    Err(SkipReason::Incomplete)
                };
                match check {
                    Ok(()) => plan.moves.push(candidate),
                    Err(reason) => plan.skipped.push(skipped(&candidate, reason)),
                }
            }
        }
        plan
    }

    fn check_finding(&self, finding: &Finding, selection: &Selection) -> Result<(), SkipReason> {
        if !finding.tier.is_actionable() {
            return Err(SkipReason::TierNeverCleaned);
        }
        match PlannedAction::for_finding(finding).as_ref().map(PlannedAction::kind) {
            Some(ActionKind::MoveToTrash { .. }) => {}
            Some(ActionKind::RunCommand { command, .. }) => {
                return Err(SkipReason::NeedsCommand(command.join(" ")));
            }
            None => return Err(SkipReason::ReviewOnly),
        }
        self.rule(&finding.rule_id)?;
        if selection.includes(finding) { Ok(()) } else { Err(SkipReason::NotSelected) }
    }

    /// The rule, if it may move files to the Trash at all.
    fn rule(&self, id: &str) -> Result<&Rule, SkipReason> {
        let rule = self.catalog.get(id).ok_or(SkipReason::ReviewOnly)?;
        if !rule.effective_tier().is_actionable() {
            Err(SkipReason::TierNeverCleaned)
        } else if rule.action.kind != ActionType::Trash {
            Err(SkipReason::ReviewOnly)
        } else if rule.action.requires_admin {
            Err(SkipReason::NeedsAdmin)
        } else {
            Ok(rule)
        }
    }

    fn check_idle(
        &self,
        rule: &Rule,
        item: &Item,
        activity: &mut Activity,
    ) -> Result<(), SkipReason> {
        match activity.check(rule, self.guard, item.path.as_path()) {
            Ok(InUse::No | InUse::NotApplicable) => Ok(()),
            Ok(InUse::Yes { evidence }) => Err(SkipReason::InUse(evidence)),
            Ok(InUse::Unknown { reason }) => Err(SkipReason::InUseUnknown(reason)),
            Err(e) => Err(SkipReason::InUseUnknown(e.to_string())),
        }
    }

    /// Moves the planned items to the Trash. Items that no longer pass every
    /// check stay where they are.
    ///
    /// Finishes the records of an interrupted cleanup first.
    pub fn run(&self, plan: &Plan, journal: &mut Journal) -> Result<CleanReport, JournalError> {
        undo::recover(self.trash, journal)?;
        let mut report = CleanReport {
            run_id: journal.new_run(),
            moved: Vec::new(),
            skipped: plan.skipped.clone(),
            stopped: None,
        };
        let mut activity = Activity::new(self.probe);
        for planned in &plan.moves {
            match self.move_one(planned, &report.run_id, journal, &mut activity) {
                Ok(moved) => report.moved.push(moved),
                Err(Stop::Item(reason)) => report.skipped.push(skipped(planned, reason)),
                // Without a journal there is no undo, so nothing else may move.
                Err(Stop::Everything(e)) => {
                    report.stopped = Some(format!(
                        "{e}. If an item was being moved, the next cleanup or undo finds it again"
                    ));
                    break;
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
        let item = &planned.item;
        let path = item.path.as_path();
        let rule = self.rule(&planned.rule_id)?;
        self.guard.admit(path).map_err(|why| SkipReason::Guard(why.to_string()))?;
        // Taken before looking inside, so a swap during the look is noticed.
        let id = ItemId::at(path).map_err(|_| SkipReason::Changed)?;
        self.check_unchanged(rule, item)?;
        self.check_idle(rule, item, activity)?;

        let original_path = path.display().to_string();
        let mut record = |event| journal.append(run_id, &planned.rule_id, planned.tier, event);
        let intent_id = record(Event::TrashIntent {
            original_path: original_path.clone(),
            allocated_bytes: item.allocated_bytes,
            item: id,
        })?;
        match self.put(item, &id) {
            Ok((trashed, id)) => {
                let trashed_path = trashed.display().to_string();
                let id = record(Event::Trashed {
                    intent_id,
                    original_path: original_path.clone(),
                    trashed_path: trashed_path.clone(),
                    allocated_bytes: item.allocated_bytes,
                    item: id,
                })?;
                Ok(Moved {
                    id,
                    rule_id: planned.rule_id.clone(),
                    tier: planned.tier,
                    original_path,
                    trashed_path,
                    reclaimable_bytes: item.reclaimable_bytes,
                })
            }
            Err(reason) => {
                // If the item is gone despite an error, the intent stays open and
                // recovery looks for it.
                if !reason.is_failure() || ItemId::at(path).is_ok_and(|now| now.matches(&id)) {
                    record(Event::TrashFailed { intent_id, error: reason.to_string() })?;
                }
                Err(reason.into())
            }
        }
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

    /// The move itself, between a last check and a check of the result. Returns
    /// what is in the Trash now.
    fn put(&self, item: &Item, id: &ItemId) -> Result<(PathBuf, ItemId), SkipReason> {
        let path = item.path.as_path();
        let failed = |e: io::Error| SkipReason::Failed(e.to_string());

        let guarded = self.guard.admit(path).map_err(|why| SkipReason::Guard(why.to_string()))?;
        if !ItemId::at(path).is_ok_and(|now| now.matches(id)) {
            return Err(SkipReason::Changed);
        }
        let trashed = self.trash.put(&guarded).map_err(failed)?;
        match ItemId::at(&trashed) {
            Ok(arrived) if !arrived.matches(id) => {
                // Someone swapped the item in the last moment. This one was
                // never checked, so it goes back.
                if disk::move_back(&trashed, path).is_ok() {
                    self.trash.forget(&trashed);
                    Err(SkipReason::Changed)
                } else {
                    // Then it has at least to be on record, so undo can do it.
                    Ok((trashed, arrived))
                }
            }
            // macOS may forbid looking into the Trash; the move itself worked.
            _ => Ok((trashed, *id)),
        }
    }
}

fn skipped(planned: &Move, reason: SkipReason) -> Skipped {
    Skipped {
        rule_id: planned.rule_id.clone(),
        tier: planned.tier,
        path: Some(planned.item.path.to_string()),
        reclaimable_bytes: planned.item.reclaimable_bytes,
        reason,
    }
}
