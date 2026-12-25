//! The part of `sweep-core` the Swift app can call.
//!
//! Kept small on purpose: it converts engine results into plain records and
//! adds no logic. Calls block, so the app must not make them on the main thread.

mod audit;

use std::path::PathBuf;

use sweep_core::{Catalog, InUse, ScanOptions, SystemProbe, Tier, scan};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum EngineError {
    #[error(transparent)]
    Catalog(#[from] sweep_core::CatalogError),
    #[error(transparent)]
    Scan(#[from] sweep_core::ScanError),
    #[error(transparent)]
    Audit(#[from] sweep_core::AuditError),
}

/// Mirrors [`sweep_core::Tier`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SafetyTier {
    Safest,
    CheckFirst,
    Personal,
    Keep,
}

impl From<Tier> for SafetyTier {
    fn from(tier: Tier) -> Self {
        match tier {
            Tier::Safest => Self::Safest,
            Tier::CheckFirst => Self::CheckFirst,
            Tier::Personal => Self::Personal,
            Tier::Keep => Self::Keep,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct TierSummary {
    pub tier: SafetyTier,
    pub items: u64,
    pub reclaimable_bytes: u64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct FindingSummary {
    pub rule_id: String,
    pub app: String,
    pub tier: SafetyTier,
    pub explanation: String,
    pub warning: Option<String>,
    pub items: u64,
    pub reclaimable_bytes: u64,
    /// The action may free less than `reclaimable_bytes`.
    pub upper_bound: bool,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// `None` when there is nothing to do except look.
    pub undoable: Option<bool>,
    /// `None` when Sweep cannot tell.
    pub in_use: Option<bool>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ScanSummary {
    pub root: String,
    /// Always all four tiers, in order.
    pub tiers: Vec<TierSummary>,
    pub findings: Vec<FindingSummary>,
    /// Places Sweep could not look into. Show this; never treat it as empty.
    pub unmeasured_places: u64,
}

#[uniffi::export]
pub fn engine_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Runs a read-only scan of a home folder with the built-in rules.
#[uniffi::export]
pub fn scan_summary(home: String) -> Result<ScanSummary, EngineError> {
    let report = scan(&Catalog::embedded()?, &ScanOptions::new(PathBuf::from(home)), &SystemProbe)?;
    Ok(ScanSummary {
        tiers: report
            .tiers
            .iter()
            .map(|t| TierSummary {
                tier: t.tier.into(),
                items: t.items as u64,
                reclaimable_bytes: t.reclaimable_bytes,
            })
            .collect(),
        findings: report
            .findings
            .iter()
            .map(|f| FindingSummary {
                rule_id: f.rule_id.clone(),
                app: f.app.clone(),
                tier: f.tier.into(),
                explanation: f.explanation.clone(),
                warning: f.warning.clone(),
                items: f.items.len() as u64,
                reclaimable_bytes: f.reclaimable_bytes,
                upper_bound: f.upper_bound,
                complete: f.items.iter().all(|item| item.complete),
                undoable: f.undoable,
                in_use: match f.in_use {
                    InUse::NotApplicable | InUse::No => Some(false),
                    InUse::Yes { .. } => Some(true),
                    InUse::Unknown { .. } => None,
                },
            })
            .collect(),
        unmeasured_places: report.unmeasured.len() as u64,
        root: report.root,
    })
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    #[test]
    fn summarises_a_scan() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().join("Library/Developer/Xcode/DerivedData/App");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("x"), [0; 5000]).unwrap();

        let summary = scan_summary(home.path().display().to_string()).unwrap();
        assert_eq!(summary.tiers.len(), 4);
        assert_eq!(summary.findings.len(), 1);
        assert_eq!(summary.findings[0].undoable, Some(true));
        assert_eq!(summary.tiers[1].reclaimable_bytes, summary.findings[0].reclaimable_bytes);
        assert!(scan_summary("/nonexistent".into()).is_err());
    }
}
