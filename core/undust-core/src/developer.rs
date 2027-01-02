//! What a scan found for developers: caches by app, and the tools that clean up by
//! themselves.
//!
//! This only sorts what [`SmartScan`] found. [`SmartScan::clean`] moves the caches,
//! and [`Cleaner`] runs the commands.

use std::{cmp::Reverse, path::PathBuf};

use serde::Serialize;

use crate::{
    Cleaner, ProtectedArea, SmartScan, Tier, Unmeasured, UnmeasuredReason,
    access::skipped_areas,
    rule::{ActionType, Category, SizeMethod},
    smart_scan::RuleGroup,
};

#[derive(Clone, Debug, Serialize)]
pub struct DeveloperPreview {
    /// Of `groups` only: what a command frees is known afterwards.
    pub items: usize,
    pub reclaimable_bytes: u64,
    /// The largest first.
    pub groups: Vec<DeveloperGroup>,
    /// Every tool that Undust knows a command for, also those that are not installed.
    pub tools: Vec<DeveloperTool>,
    /// Not looked at because Full Disk Access is missing. Never cleaned.
    pub skipped_areas: Vec<ProtectedArea>,
    /// How many places could not be measured for other reasons.
    pub unmeasured_places: usize,
}

/// Everything found for one app, e.g. Xcode.
#[derive(Clone, Debug, Serialize)]
pub struct DeveloperGroup {
    pub app: String,
    pub items: usize,
    pub reclaimable_bytes: u64,
    /// By tier, then the largest first.
    pub entries: Vec<DeveloperEntry>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DeveloperEntry {
    pub tier: Tier,
    /// Whether Undust cleans anything in this tier.
    pub actionable: bool,
    #[serde(flatten)]
    pub rule: RuleGroup,
}

/// An owner command. It deletes immediately and cannot be undone.
#[derive(Clone, Debug, Serialize)]
pub struct DeveloperTool {
    /// E.g. `brew`.
    pub tool: String,
    /// The copy that would be asked first. `None` if it is not installed.
    pub program: Option<PathBuf>,
    pub tier: Tier,
    /// Whether there may be something to do. If not, it does not need to be asked.
    pub worth_asking: bool,
    #[serde(flatten)]
    pub rule: RuleGroup,
}

impl SmartScan {
    /// Reads only and starts no programs, like [`SmartScan::preview`].
    pub fn developer(&self, cleaner: &Cleaner) -> DeveloperPreview {
        let mut groups: Vec<DeveloperGroup> = Vec::new();
        let mut commands: Vec<RuleGroup> = Vec::new();
        for tier in self.preview(cleaner).tiers {
            let of_developers =
                tier.categories.into_iter().filter(|c| c.category == Category::Developer);
            for rule in of_developers.flat_map(|category| category.rules) {
                if rule.action == ActionType::NativeCommand {
                    commands.push(rule);
                } else {
                    let entry =
                        DeveloperEntry { tier: tier.tier, actionable: tier.actionable, rule };
                    add(&mut groups, entry);
                }
            }
        }
        groups.sort_by_cached_key(|group| (Reverse(group.reclaimable_bytes), group.app.clone()));

        let gaps: Vec<Unmeasured> = self
            .report()
            .unmeasured
            .iter()
            .filter(|gap| {
                let rule = cleaner.catalog.get(&gap.rule_id);
                rule.is_some_and(|rule| rule.category == Category::Developer)
            })
            .cloned()
            .collect();
        let tools = cleaner.catalog.rules().iter().filter_map(|rule| {
            if rule.category != Category::Developer || rule.action.kind != ActionType::NativeCommand
            {
                return None;
            }
            let tool = rule.tool.as_ref()?.name.clone();
            let program = cleaner.tools.find(&tool).into_iter().next();
            let found = commands.iter().find(|found| found.rule_id == rule.id);
            // Without a finding, its folder is not there or could not be offered.
            let is_empty = found.is_none()
                && rule.size.method == SizeMethod::DuAllocated
                && !gaps.iter().any(|gap| gap.rule_id == rule.id)
                && !self.report().withheld.iter().any(|withheld| withheld.rule_id == rule.id);
            Some(DeveloperTool {
                worth_asking: program.is_some() && !is_empty,
                tool,
                program,
                tier: rule.effective_tier(),
                rule: RuleGroup {
                    reclaimable_bytes: match found {
                        Some(found) => found.reclaimable_bytes,
                        None => is_empty.then_some(0),
                    },
                    ..found.cloned().unwrap_or_else(|| rule.into())
                },
            })
        });
        let mut tools: Vec<DeveloperTool> = tools.collect();
        tools.sort_by_key(|tool| {
            (tool.program.is_none(), !tool.worth_asking, Reverse(tool.rule.reclaimable_bytes))
        });

        let elsewhere = [UnmeasuredReason::NeedsFullDiskAccess, UnmeasuredReason::NeedsCommand];
        DeveloperPreview {
            items: groups.iter().map(|group| group.items).sum(),
            reclaimable_bytes: groups.iter().map(|group| group.reclaimable_bytes).sum(),
            groups,
            tools,
            skipped_areas: skipped_areas(cleaner.guard.home(), &gaps),
            unmeasured_places: gaps.iter().filter(|gap| !elsewhere.contains(&gap.reason)).count(),
        }
    }
}

/// Entries come by tier, so they stay sorted.
fn add(groups: &mut Vec<DeveloperGroup>, entry: DeveloperEntry) {
    let index = groups.iter().position(|group| group.app == entry.rule.app).unwrap_or_else(|| {
        let app = entry.rule.app.clone();
        groups.push(DeveloperGroup { app, items: 0, reclaimable_bytes: 0, entries: Vec::new() });
        groups.len() - 1
    });
    let group = &mut groups[index];
    group.items += entry.rule.items.len();
    group.reclaimable_bytes += entry.rule.reclaimable_bytes.unwrap_or(0);
    group.entries.push(entry);
}
