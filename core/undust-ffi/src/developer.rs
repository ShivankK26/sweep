//! The Developer screen's view of a [`SmartScanResults`].
//!
//! [`crate::smart_scan::SmartCleanup`] moves the caches the user picked, and
//! [`crate::run_owner_command`] runs a command, both as for Smart Scan.

use undust_core::developer::{DeveloperEntry, DeveloperGroup, DeveloperPreview, DeveloperTool};

use crate::{
    SafetyTier,
    smart_scan::{CleanupEntry, SmartScanResults},
};

#[derive(Clone, Debug, uniffi::Record)]
pub struct DeveloperOverview {
    /// The largest first.
    pub groups: Vec<DeveloperCaches>,
    /// Every tool that Undust knows a command for. Installed ones first.
    pub tools: Vec<DeveloperCommand>,
    /// What the scan skipped because Full Disk Access is missing. Show this; never
    /// treat it as empty.
    pub skipped_areas: Vec<String>,
    /// Places Undust could not look into for other reasons. Show this too.
    pub unmeasured_places: u64,
}

/// Everything found for one app, e.g. Xcode.
#[derive(Clone, Debug, uniffi::Record)]
pub struct DeveloperCaches {
    pub app: String,
    pub items: u64,
    pub reclaimable_bytes: u64,
    /// By tier, then the largest first.
    pub entries: Vec<DeveloperCache>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DeveloperCache {
    pub tier: SafetyTier,
    /// Whether Undust cleans anything in this tier.
    pub actionable: bool,
    pub entry: CleanupEntry,
}

/// A cleanup by an owner tool. It deletes immediately and nothing can undo it.
#[derive(Clone, Debug, uniffi::Record)]
pub struct DeveloperCommand {
    /// E.g. `brew`.
    pub tool: String,
    pub installed: bool,
    pub tier: SafetyTier,
    /// Whether there may be something to do. If so, ask with
    /// [`SmartScanResults::check_command`].
    pub worth_asking: bool,
    pub entry: CleanupEntry,
}

#[uniffi::export]
impl SmartScanResults {
    /// The developer part of [`SmartScanResults::preview`], by app. Can be repeated.
    /// Reads only and starts no programs.
    pub fn developer(&self) -> DeveloperOverview {
        self.with_cleaner(|cleaner| self.scan.developer(cleaner)).into()
    }
}

impl From<DeveloperPreview> for DeveloperOverview {
    fn from(preview: DeveloperPreview) -> Self {
        Self {
            groups: preview.groups.into_iter().map(Into::into).collect(),
            tools: preview.tools.into_iter().map(Into::into).collect(),
            skipped_areas: preview.skipped_areas.into_iter().map(|area| area.name).collect(),
            unmeasured_places: preview.unmeasured_places as u64,
        }
    }
}

impl From<DeveloperGroup> for DeveloperCaches {
    fn from(group: DeveloperGroup) -> Self {
        Self {
            app: group.app,
            items: group.items as u64,
            reclaimable_bytes: group.reclaimable_bytes,
            entries: group.entries.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<DeveloperEntry> for DeveloperCache {
    fn from(entry: DeveloperEntry) -> Self {
        Self { tier: entry.tier.into(), actionable: entry.actionable, entry: entry.rule.into() }
    }
}

impl From<DeveloperTool> for DeveloperCommand {
    fn from(tool: DeveloperTool) -> Self {
        Self {
            tool: tool.tool,
            installed: tool.program.is_some(),
            tier: tool.tier.into(),
            worth_asking: tool.worth_asking,
            entry: tool.rule.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::{
        smart_scan::{
            SmartCleanup, SmartScanError,
            tests::{add, scan},
        },
        tests::home_with_go,
    };

    #[test]
    fn caches_and_tools_are_listed_and_only_offered_items_move() {
        let home = home_with_go();
        let app = add(home.path(), "Library/Developer/Xcode/DerivedData/App");
        let archive = add(home.path(), "Library/Developer/Xcode/Archives/2026/App.xcarchive");
        let model = add(home.path(), ".lmstudio/models/org/Tiny");
        let results = scan(home.path());

        let overview = results.developer();
        // On a Mac there are also things from outside of the home folder.
        let xcode = overview.groups.iter().find(|group| group.app == "Xcode").unwrap();
        let entry = |rule: &str| xcode.entries.iter().find(|c| c.entry.rule_id == rule).unwrap();
        let (caches, archives) = (entry("xcode.derived_data"), entry("xcode.archives"));
        assert_eq!((caches.tier, caches.actionable), (SafetyTier::CheckFirst, true));
        assert_eq!((archives.tier, archives.actionable), (SafetyTier::Personal, false));
        let item = &caches.entry.items[0];
        assert!(item.path == app && item.selectable && item.changed_unix_ms.is_some());

        let go = &overview.tools[0];
        assert!(go.tool == "go" && go.installed && go.worth_asking);
        assert_eq!(go.entry.command.as_deref(), Some("go clean -cache"));
        assert_eq!(go.entry.undoable, Some(false));
        let others = &overview.tools[1..];
        assert!(others.iter().all(|t| t.installed == (t.tool == "go") && !t.worth_asking));

        for wrong in [archive, model, "/etc/hosts".into()] {
            let cleanup = SmartCleanup::new(results.clone(), vec![app.clone(), wrong]);
            assert!(matches!(cleanup.run(), Err(SmartScanError::Refused(_))));
            assert!(Path::new(&app).exists());
        }
        let moved = SmartCleanup::new(results, vec![app.clone()]).run().unwrap();
        assert!(moved.moved_items == 1 && !Path::new(&app).exists());
    }
}
