//! The security audit for the app.

use std::path::PathBuf;

use undust_core::{
    AuditPlaces, SystemSignatures,
    audit::{AuditFinding, Kind, Severity, audit},
};

use crate::{EngineError, browsers::profile_access};

/// Mirrors [`undust_core::audit::Severity`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum AuditSeverity {
    Info,
    Review,
    Warning,
}

/// Mirrors [`undust_core::audit::Kind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum AuditKind {
    LoginItem,
    LaunchAgent,
    LaunchDaemon,
    SystemExtension,
    KernelExtension,
    BrowserExtension,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AuditReason {
    pub severity: AuditSeverity,
    pub text: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AuditSignature {
    /// Who signed it, in a few words, like "Developer ID".
    pub trust: String,
    /// Apple knows who made it.
    pub identified: bool,
    pub signer: Option<String>,
    pub team_id: Option<String>,
    pub identifier: Option<String>,
    /// Never `false`: without proof on this Mac it is `None`.
    pub notarized: Option<bool>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AuditItem {
    pub id: String,
    pub kind: AuditKind,
    pub name: String,
    /// For everyone who uses this Mac, not only this user.
    pub all_users: bool,
    pub severity: AuditSeverity,
    /// Never empty; the most serious one comes first.
    pub reasons: Vec<AuditReason>,
    pub recommendation: String,
    pub config: Option<String>,
    pub program: Option<String>,
    /// `None` when Undust could not look.
    pub program_exists: Option<bool>,
    /// May contain passwords, because some software puts them here.
    pub arguments: Vec<String>,
    pub script: Option<String>,
    pub quarantined: Option<bool>,
    pub signature: Option<AuditSignature>,
    /// `None` when Undust cannot tell.
    pub enabled: Option<bool>,
    /// What to show in Finder.
    pub reveal: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AuditGap {
    pub what: String,
    pub problem: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AuditSummary {
    /// The most serious first.
    pub items: Vec<AuditItem>,
    /// What could not be checked. Show this; never treat it as "nothing there".
    pub gaps: Vec<AuditGap>,
}

/// Lists what starts by itself and who signed it. Read-only. Browser extensions are only
/// included if the user allowed Undust to read browser profiles.
#[uniffi::export]
pub fn security_audit(
    home: String,
    may_read_browser_profiles: bool,
) -> Result<AuditSummary, EngineError> {
    let places = AuditPlaces::new(PathBuf::from(home))
        .with_browsers(profile_access(may_read_browser_profiles));
    let report = audit(&places, &SystemSignatures)?;
    Ok(AuditSummary {
        items: report.findings.into_iter().map(AuditItem::from).collect(),
        gaps: report
            .coverage
            .into_iter()
            .filter_map(|c| Some(AuditGap { what: c.what, problem: c.problem? }))
            .collect(),
    })
}

impl From<Severity> for AuditSeverity {
    fn from(severity: Severity) -> Self {
        match severity {
            Severity::Info => Self::Info,
            Severity::Review => Self::Review,
            Severity::Warning => Self::Warning,
        }
    }
}

impl From<Kind> for AuditKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::LoginItem => Self::LoginItem,
            Kind::LaunchAgent => Self::LaunchAgent,
            Kind::LaunchDaemon => Self::LaunchDaemon,
            Kind::SystemExtension => Self::SystemExtension,
            Kind::KernelExtension => Self::KernelExtension,
            Kind::BrowserExtension => Self::BrowserExtension,
        }
    }
}

impl From<AuditFinding> for AuditItem {
    fn from(finding: AuditFinding) -> Self {
        let program = finding.program.as_ref();
        Self {
            id: finding.id,
            kind: finding.kind.into(),
            name: finding.name,
            all_users: finding.scope == undust_core::audit::Scope::AllUsers,
            severity: finding.severity.into(),
            reasons: finding
                .reasons
                .into_iter()
                .map(|r| AuditReason { severity: r.severity.into(), text: r.text })
                .collect(),
            recommendation: finding.recommendation.text().to_string(),
            config: finding.config,
            program: program.map(|p| p.path.clone()),
            program_exists: program.and_then(|p| p.exists),
            arguments: program.map(|p| p.arguments.clone()).unwrap_or_default(),
            script: program.and_then(|p| p.script.clone()),
            quarantined: program.and_then(|p| p.quarantined),
            signature: finding.signature.map(|s| AuditSignature {
                trust: s.trust.label().to_string(),
                identified: s.trust.is_identified(),
                signer: s.signer,
                team_id: s.team_id,
                identifier: s.identifier,
                notarized: s.notarized,
                error: s.error,
            }),
            enabled: finding.enabled,
            reveal: finding.reveal,
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    #[test]
    fn lists_a_launch_agent_whose_program_is_gone() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("Library/LaunchAgents");
        std::fs::create_dir_all(&folder).unwrap();
        let agent = "<plist version=\"1.0\"><dict><key>Label</key><string>t.gone</string>\
             <key>ProgramArguments</key><array><string>/undust-gone</string><string>-x</string>\
             </array></dict></plist>";
        std::fs::write(folder.join("t.gone.plist"), agent).unwrap();

        let summary = security_audit(home.path().display().to_string(), false).unwrap();
        let item = summary.items.iter().find(|i| i.name == "t.gone").unwrap();
        assert_eq!((item.kind, item.severity), (AuditKind::LaunchAgent, AuditSeverity::Review));
        assert_eq!(
            (item.arguments.as_slice(), item.program_exists),
            (&["-x".into()][..], Some(false))
        );
        assert!(!item.all_users && item.reveal.is_some());
        assert!(!summary.gaps.is_empty());
        assert!(security_audit("/nonexistent".into(), false).is_err());
    }
}
