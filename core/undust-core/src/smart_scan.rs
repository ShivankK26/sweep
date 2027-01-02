//! One scan from start to finish: look, preview by tier and category, and move
//! what the user chose to the Trash. The app and the command line share it, so both
//! show the same groups and the same default selection.
//!
//! This adds no walker, no checks and no moves of its own. [`scan()`] looks,
//! [`Cleaner::plan`] says what may move, and [`Cleaner::run_watched`] moves it.
//!
//! Rules with an owner command are listed, but nothing here starts one.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::{
    Catalog, CleanReport, Cleaner, Commands, FullDiskAccess, InUseProbe, Journal, JournalError,
    Plan, ProtectedArea, Rule, ScanError, ScanOptions, ScanReport, Selection, SkipReason, Tier,
    UnmeasuredReason, Watch,
    action::SpaceReturns,
    rule::{ActionType, Category, RebuildCost},
    scan,
    scan::Finding,
};

/// A finished scan.
#[derive(Clone, Debug)]
pub struct SmartScan {
    report: ScanReport,
}

#[derive(Debug, thiserror::Error)]
pub enum SmartScanError {
    #[error("nothing is selected")]
    NothingSelected,
    /// Nothing was moved then, not even the other items.
    #[error("{0} is not something this scan offers to clean")]
    NotOffered(String),
    #[error(transparent)]
    Journal(#[from] JournalError),
}

/// What a scan found, and what of it can be cleaned.
#[derive(Clone, Debug, Serialize)]
pub struct Preview {
    /// Where selected items would go.
    pub trash_folder: String,
    /// Space from items in the Trash returns only when it is emptied.
    pub space_returns: SpaceReturns,
    pub selected: Selected,
    /// Always all four, in order.
    pub tiers: Vec<TierGroup>,
    pub full_disk_access: FullDiskAccess,
    /// Not looked at because Full Disk Access is missing. Never cleaned.
    pub skipped_areas: Vec<ProtectedArea>,
    /// How many places could not be measured for other reasons.
    pub unmeasured_places: usize,
}

/// Only items for the Trash. Commands are never part of a selection by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Selected {
    pub items: usize,
    pub reclaimable_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct TierGroup {
    pub tier: Tier,
    pub label: &'static str,
    /// Whether Undust cleans anything in this tier.
    pub actionable: bool,
    pub items: usize,
    pub reclaimable_bytes: u64,
    /// Without empty ones. The largest first.
    pub categories: Vec<CategoryGroup>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CategoryGroup {
    pub category: Category,
    pub label: &'static str,
    pub items: usize,
    pub reclaimable_bytes: u64,
    pub rules: Vec<RuleGroup>,
}

/// Everything one rule found.
#[derive(Clone, Debug, Serialize)]
pub struct RuleGroup {
    pub rule_id: String,
    pub app: String,
    pub explanation: String,
    pub warning: Option<String>,
    pub rebuild_cost: RebuildCost,
    pub rebuild_notes: String,
    pub action: ActionType,
    /// `None` when there is no action to undo. `false` for commands.
    pub undoable: Option<bool>,
    /// The owner command that would do the cleaning. It deletes immediately.
    pub command: Option<Vec<String>>,
    /// Whether the command was asked for. Never by default.
    pub command_selected: bool,
    /// `None` if only the owner tool knows. Never show that as zero.
    pub reclaimable_bytes: Option<u64>,
    /// The action may free less than `reclaimable_bytes`.
    pub upper_bound: bool,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// Why nothing in here can be cleaned.
    pub kept_because: Option<SkipReason>,
    pub items: Vec<PreviewItem>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PreviewItem {
    pub path: String,
    pub reclaimable_bytes: u64,
    pub files: u64,
    /// When anything in it was last written to. `None` if unknown.
    pub changed_unix_ms: Option<u64>,
    pub complete: bool,
    /// Whether the user may choose it.
    pub selectable: bool,
    /// Never without `selectable`.
    pub selected: bool,
    /// Why it is not selectable, if that is about this item and not its rule.
    pub kept_because: Option<SkipReason>,
}

impl SmartScan {
    /// Scans with the whole `catalog`. Follow and stop it with `options.progress`
    /// and `options.walk.cancel`.
    pub fn run(
        catalog: &Catalog,
        options: &ScanOptions,
        probe: &dyn InUseProbe,
    ) -> Result<Self, ScanError> {
        Ok(Self { report: scan(catalog, options, probe)? })
    }

    pub fn report(&self) -> &ScanReport {
        &self.report
    }

    /// Groups the findings and checks what could be cleaned right now. Reads only,
    /// starts no programs, and can be repeated, e.g. after the user quit an app.
    pub fn preview(&self, cleaner: &Cleaner) -> Preview {
        let plan = self.plan(cleaner);
        let movable: HashSet<String> = plan.moves().iter().map(|m| m.path().to_string()).collect();
        let mut kept_rules = HashMap::new();
        let mut kept_items = HashMap::new();
        for skipped in &plan.skipped {
            match &skipped.path {
                Some(path) => kept_items.insert(path.as_str(), &skipped.reason),
                None => kept_rules.insert(skipped.rule_id.as_str(), &skipped.reason),
            };
        }

        let policy = Selection::default_policy();
        let mut tiers = Tier::ALL.map(TierGroup::new).to_vec();
        for finding in &self.report.findings {
            let preselect = policy.includes(finding.tier, &finding.rule_id);
            let items = finding.items.iter().map(|item| {
                let path = item.path.to_string();
                let selectable = movable.contains(&path);
                PreviewItem {
                    reclaimable_bytes: item.reclaimable_bytes,
                    files: item.files,
                    changed_unix_ms: item.changed_unix_ms,
                    complete: item.complete,
                    selectable,
                    selected: selectable && preselect,
                    kept_because: kept_items.get(path.as_str()).map(|&reason| reason.clone()),
                    path,
                }
            });
            // A command is not in the plan, but may be run by itself.
            let kept_because = kept_rules
                .get(finding.rule_id.as_str())
                .filter(|_| finding.action != ActionType::NativeCommand);
            let rule = RuleGroup {
                kept_because: kept_because.map(|&reason| reason.clone()),
                items: items.collect(),
                ..RuleGroup::from(finding)
            };
            tier_group(&mut tiers, finding.tier).add(finding.category, rule);
        }
        // Rules whose tool is installed, but only the tool knows if there is
        // something to do.
        for unmeasured in &self.report.unmeasured {
            let rule = cleaner.catalog.get(&unmeasured.rule_id);
            if let (UnmeasuredReason::NeedsCommand, Some(rule)) = (unmeasured.reason, rule) {
                tier_group(&mut tiers, rule.effective_tier()).add(rule.category, rule.into());
            }
        }

        let elsewhere = [UnmeasuredReason::NeedsFullDiskAccess, UnmeasuredReason::NeedsCommand];
        let mut preview = Preview {
            trash_folder: plan.trash_folder,
            space_returns: SpaceReturns::WhenTrashIsEmptied,
            selected: Selected::default(),
            tiers,
            full_disk_access: self.report.full_disk_access,
            skipped_areas: self.report.skipped_areas.clone(),
            unmeasured_places: self
                .report
                .unmeasured
                .iter()
                .filter(|gap| !elsewhere.contains(&gap.reason))
                .count(),
        };
        preview.count_selected();
        preview
    }

    /// Moves exactly these items to the Trash. Every one has to be offered by
    /// [`SmartScan::preview`], otherwise nothing moves at all. Items that cannot be
    /// cleaned any more stay, and the report says why.
    pub fn clean(
        &self,
        cleaner: &Cleaner,
        paths: &[String],
        journal: &mut Journal,
        watch: &Watch,
    ) -> Result<CleanReport, SmartScanError> {
        let chosen: HashSet<&str> = paths.iter().map(String::as_str).collect();
        if chosen.is_empty() {
            return Err(SmartScanError::NothingSelected);
        }
        let mut plan = self.plan(cleaner);
        plan.keep_only(&chosen);
        let moves = plan.moves().iter().map(|planned| planned.path().to_string());
        let known: HashSet<String> =
            moves.chain(plan.skipped.iter().filter_map(|s| s.path.clone())).collect();
        if let Some(stranger) = paths.iter().find(|path| !known.contains(*path)) {
            return Err(SmartScanError::NotOffered(stranger.clone()));
        }
        Ok(cleaner.run_watched(&plan, journal, Commands::Forbidden, watch)?)
    }

    /// Everything that could move to the Trash, whatever its tier. Naming the rules
    /// keeps the plan from asking owner tools.
    fn plan(&self, cleaner: &Cleaner) -> Plan {
        let rules = cleaner.catalog.rules().iter();
        let rules = rules.filter(|rule| rule.action.kind == ActionType::Trash);
        let selection = Selection {
            tiers: Tier::ALL.into_iter().filter(|tier| tier.is_actionable()).collect(),
            rules: Some(rules.map(|rule| rule.id.clone()).collect()),
        };
        cleaner.plan(&self.report, &selection)
    }
}

impl Preview {
    /// Selects what `plan` contains instead of the default.
    pub fn select(&mut self, plan: &Plan) {
        let moves: HashSet<String> = plan.moves().iter().map(|m| m.path().to_string()).collect();
        for rule in self.rules_mut() {
            rule.command_selected = plan.commands().iter().any(|c| c.rule_id == rule.rule_id);
            for item in &mut rule.items {
                item.selected = item.selectable && moves.contains(&item.path);
            }
        }
        self.count_selected();
    }

    /// Leaves out everything else.
    pub fn retain(&mut self, category: Category) {
        for tier in &mut self.tiers {
            tier.categories.retain(|group| group.category == category);
            tier.items = tier.categories.iter().map(|group| group.items).sum();
            tier.reclaimable_bytes =
                tier.categories.iter().map(|group| group.reclaimable_bytes).sum();
        }
        self.count_selected();
    }

    pub fn rules(&self) -> impl Iterator<Item = &RuleGroup> {
        self.tiers.iter().flat_map(|tier| &tier.categories).flat_map(|category| &category.rules)
    }

    fn rules_mut(&mut self) -> impl Iterator<Item = &mut RuleGroup> {
        self.tiers
            .iter_mut()
            .flat_map(|tier| &mut tier.categories)
            .flat_map(|category| &mut category.rules)
    }

    fn count_selected(&mut self) {
        let mut selected = Selected::default();
        for item in self.rules().flat_map(|rule| &rule.items).filter(|item| item.selected) {
            selected.items += 1;
            selected.reclaimable_bytes += item.reclaimable_bytes;
        }
        self.selected = selected;
    }
}

fn tier_group(tiers: &mut [TierGroup], tier: Tier) -> &mut TierGroup {
    &mut tiers[usize::from(tier.number()) - 1]
}

impl TierGroup {
    fn new(tier: Tier) -> Self {
        Self {
            tier,
            label: tier.label(),
            actionable: tier.is_actionable(),
            items: 0,
            reclaimable_bytes: 0,
            categories: Vec::new(),
        }
    }

    fn add(&mut self, category: Category, rule: RuleGroup) {
        let (items, bytes) = (rule.items.len(), rule.reclaimable_bytes.unwrap_or(0));
        self.items += items;
        self.reclaimable_bytes += bytes;
        let index = self.categories.iter().position(|group| group.category == category);
        let index = index.unwrap_or_else(|| {
            self.categories.push(CategoryGroup {
                category,
                label: category.label(),
                items: 0,
                reclaimable_bytes: 0,
                rules: Vec::new(),
            });
            self.categories.len() - 1
        });
        let group = &mut self.categories[index];
        group.items += items;
        group.reclaimable_bytes += bytes;
        group.rules.push(rule);
    }
}

/// Without items.
impl From<&Finding> for RuleGroup {
    fn from(finding: &Finding) -> Self {
        Self {
            rule_id: finding.rule_id.clone(),
            app: finding.app.clone(),
            explanation: finding.explanation.clone(),
            warning: finding.warning.clone(),
            rebuild_cost: finding.rebuild_cost,
            rebuild_notes: finding.rebuild_notes.clone(),
            action: finding.action,
            undoable: finding.undoable,
            command: finding.command.as_ref().map(|(command, _)| command.clone()),
            command_selected: false,
            reclaimable_bytes: Some(finding.reclaimable_bytes),
            upper_bound: finding.upper_bound,
            complete: finding.items.iter().all(|item| item.complete),
            kept_because: None,
            items: Vec::new(),
        }
    }
}

/// For a command rule that has no folder of its own.
impl From<&Rule> for RuleGroup {
    fn from(rule: &Rule) -> Self {
        Self {
            rule_id: rule.id.clone(),
            app: rule.app.name.clone(),
            explanation: rule.explanation.clone(),
            warning: rule.warning.clone(),
            rebuild_cost: rule.rebuild.cost,
            rebuild_notes: rule.rebuild.notes.clone(),
            action: rule.action.kind,
            undoable: Some(false),
            command: rule.action.command.clone(),
            command_selected: false,
            reclaimable_bytes: None,
            upper_bound: rule.size.upper_bound,
            complete: true,
            kept_because: None,
            items: Vec::new(),
        }
    }
}
