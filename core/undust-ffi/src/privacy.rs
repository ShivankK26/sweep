//! The Privacy screen's view of [`undust_core::privacy`].

use std::{path::Path, sync::Arc};

use undust_core::{
    Catalog, Cleaner, InUseProbe, Journal, JournalError, PathGuard, ScanError, SystemProbe, Tools,
    full_disk_access,
    privacy::{
        AppAccess, Client, Decision, PermissionPlaces, Trace, TraceError, TraceKind, TracePlan,
        TraceScan, permissions,
    },
    system_trash,
};

use crate::{
    EngineError,
    audit::AuditGap,
    browsers::profile_access,
    scan_options,
    smart_scan::{CleanupResult, StayedItem},
};

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum PrivacyError {
    /// Another cleanup or undo runs right now. Trying again later helps.
    #[error("{0}")]
    Busy(String),
    /// Undust will not move it now, e.g. because it is in use.
    #[error("{0}")]
    Refused(String),
    /// The home folder, the rules or the journal cannot be used.
    #[error("{0}")]
    Unavailable(String),
}

impl From<TraceError> for PrivacyError {
    fn from(error: TraceError) -> Self {
        let text = error.to_string();
        match error {
            TraceError::Journal(JournalError::Busy) => Self::Busy(text),
            TraceError::NoSuchTrace(_) | TraceError::Kept(_) | TraceError::Skipped(_) => {
                Self::Refused(text)
            }
            TraceError::Scan(_) | TraceError::Journal(_) => Self::Unavailable(text),
        }
    }
}

impl From<ScanError> for PrivacyError {
    fn from(error: ScanError) -> Self {
        TraceError::from(error).into()
    }
}

impl From<JournalError> for PrivacyError {
    fn from(error: JournalError) -> Self {
        TraceError::from(error).into()
    }
}

impl From<EngineError> for PrivacyError {
    fn from(error: EngineError) -> Self {
        Self::Unavailable(error.to_string())
    }
}

/// Mirrors [`Decision`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PermissionDecision {
    Allowed,
    Limited,
    Denied,
    Unknown,
}

/// An app or program that asked for a permission.
#[derive(Clone, Debug, uniffi::Record)]
pub struct PermissionClient {
    /// Its bundle id or path.
    pub id: String,
    /// The name of the app, or the id if it was not found.
    pub name: String,
    /// For its icon.
    pub path: Option<String>,
    pub decision: PermissionDecision,
    pub made_by_apple: bool,
    /// The program is not there any more.
    pub is_gone: bool,
    pub changed_unix_ms: Option<u64>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AppPermission {
    /// E.g. "Camera".
    pub name: String,
    /// What an app can do with it.
    pub meaning: String,
    /// The page of System Settings where the user can change it.
    pub settings_url: String,
    /// Those that are allowed come first.
    pub clients: Vec<PermissionClient>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct PermissionList {
    /// Always all that Undust knows, in order.
    pub permissions: Vec<AppPermission>,
    /// What could not be read. Not empty means that apps may be missing.
    pub gaps: Vec<AuditGap>,
}

/// Lists which apps may use the camera, the screen and so on. Reads only.
#[uniffi::export]
pub fn app_permissions(home: String) -> Result<PermissionList, EngineError> {
    let guard = crate::guard(Path::new(&home))?;
    let access = full_disk_access(guard.home());
    let report = permissions(&PermissionPlaces::new(guard.home()), access);
    Ok(PermissionList {
        permissions: AppAccess::ALL
            .into_iter()
            .map(|access| AppPermission {
                name: access.label().into(),
                meaning: access.meaning().into(),
                settings_url: access.settings_url(),
                clients: report
                    .clients
                    .iter()
                    .filter(|client| client.access == access)
                    .map(PermissionClient::from)
                    .collect(),
            })
            .collect(),
        gaps: report
            .coverage
            .into_iter()
            .filter_map(|c| Some(AuditGap { what: c.what, problem: c.problem? }))
            .collect(),
    })
}

impl From<&Client> for PermissionClient {
    fn from(client: &Client) -> Self {
        Self {
            id: client.id.clone(),
            name: client.name.clone().unwrap_or_else(|| client.id.clone()),
            path: client.path.as_ref().map(|path| path.display().to_string()),
            decision: match client.decision {
                Decision::Allowed => PermissionDecision::Allowed,
                Decision::Limited => PermissionDecision::Limited,
                Decision::Denied => PermissionDecision::Denied,
                Decision::Unknown => PermissionDecision::Unknown,
            },
            made_by_apple: client.made_by_apple,
            is_gone: client.exists == Some(false),
            changed_unix_ms: client.changed_unix_ms,
        }
    }
}

/// Mirrors [`TraceKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PrivacyTraceKind {
    Downloads,
    ShellHistory,
    Thumbnails,
    BrowserHistory,
    BrowserCookies,
}

/// Something that using the Mac left behind. Personal: never select it for the user.
#[derive(Clone, Debug, uniffi::Record)]
pub struct PrivacyTrace {
    /// For [`plan_trace_removal`].
    pub id: String,
    pub kind: PrivacyTraceKind,
    /// E.g. "Shell history".
    pub title: String,
    /// What it belongs to, such as "zsh".
    pub name: String,
    pub path: String,
    pub explanation: String,
    pub warning: Option<String>,
    /// E.g. "1204 downloads".
    pub contents: Option<String>,
    /// `None` when Undust did not look. `problem` says why.
    pub allocated_bytes: Option<u64>,
    pub problem: Option<String>,
    /// Why Undust does not move it. `None` if it can.
    pub kept_because: Option<String>,
    /// How the user can remove it without Undust.
    pub instead: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct PrivacyTraceList {
    pub traces: Vec<PrivacyTrace>,
    /// `false` if the traces of browsers are missing for lack of consent.
    pub browsers_checked: bool,
}

impl From<Trace> for PrivacyTrace {
    fn from(trace: Trace) -> Self {
        Self {
            kind: match trace.kind {
                TraceKind::Downloads => PrivacyTraceKind::Downloads,
                TraceKind::ShellHistory => PrivacyTraceKind::ShellHistory,
                TraceKind::Thumbnails => PrivacyTraceKind::Thumbnails,
                TraceKind::BrowserHistory => PrivacyTraceKind::BrowserHistory,
                TraceKind::BrowserCookies => PrivacyTraceKind::BrowserCookies,
            },
            title: trace.kind.label().into(),
            id: trace.id,
            name: trace.name,
            path: trace.path.display().to_string(),
            explanation: trace.explanation,
            warning: trace.warning,
            contents: trace.contents,
            allocated_bytes: trace.bytes,
            problem: trace.problem,
            kept_because: trace.kept_because,
            instead: trace.instead,
        }
    }
}

/// Lists the download history, shell histories and so on. Reads only.
#[uniffi::export]
pub fn privacy_traces(
    home: String,
    may_read_browser_profiles: bool,
) -> Result<PrivacyTraceList, PrivacyError> {
    Privacy::new(&home, &SystemProbe)?.traces(may_read_browser_profiles)
}

/// One checked move to the Trash. Show it to the user, then pass it to
/// [`remove_trace`].
#[derive(Debug, uniffi::Object)]
pub struct TraceRemovalPlan(TracePlan);

#[uniffi::export]
impl TraceRemovalPlan {
    pub fn trace(&self) -> PrivacyTrace {
        self.0.trace.clone().into()
    }

    /// Comes back once the Trash is emptied.
    pub fn reclaimable_bytes(&self) -> u64 {
        self.0.reclaimable_bytes()
    }
}

/// Checks the one trace that the user picked. Changes nothing.
#[uniffi::export]
pub fn plan_trace_removal(home: String, id: String) -> Result<Arc<TraceRemovalPlan>, PrivacyError> {
    Privacy::new(&home, &SystemProbe)?.plan(&id)
}

/// Moves what the user agreed to. Checks everything again before. History & Undo can put
/// it back.
#[uniffi::export]
pub fn remove_trace(home: String, plan: &TraceRemovalPlan) -> Result<CleanupResult, PrivacyError> {
    Privacy::new(&home, &SystemProbe)?.remove(plan)
}

/// What the functions above need. Tests bring their own probe.
struct Privacy<'a> {
    guard: PathGuard,
    catalog: Catalog,
    probe: &'a dyn InUseProbe,
}

impl<'a> Privacy<'a> {
    fn new(home: &str, probe: &'a dyn InUseProbe) -> Result<Self, PrivacyError> {
        let guard = crate::guard(Path::new(home))?;
        let catalog = Catalog::embedded().map_err(EngineError::from)?;
        Ok(Self { guard, catalog, probe })
    }

    fn traces(&self, browsers: bool) -> Result<PrivacyTraceList, PrivacyError> {
        let scan = TraceScan {
            catalog: &self.catalog,
            options: &scan_options(self.guard.home()),
            probe: self.probe,
            browsers: profile_access(browsers),
        };
        let report = scan.run()?;
        Ok(PrivacyTraceList {
            traces: report.traces.into_iter().map(Into::into).collect(),
            browsers_checked: report.browsers_checked,
        })
    }

    fn with<T>(&self, work: impl FnOnce(&Cleaner) -> T) -> T {
        work(&Cleaner {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: self.probe,
            trash: &*system_trash(self.guard.home()),
            tools: &Tools::system(self.guard.home()),
        })
    }

    fn plan(&self, id: &str) -> Result<Arc<TraceRemovalPlan>, PrivacyError> {
        let options = scan_options(self.guard.home());
        let plan = self.with(|cleaner| cleaner.plan_trace(id, &options))?;
        Ok(Arc::new(TraceRemovalPlan(plan)))
    }

    fn remove(&self, plan: &TraceRemovalPlan) -> Result<CleanupResult, PrivacyError> {
        let mut journal = Journal::open(self.guard.home())?;
        let report = self.with(|cleaner| cleaner.trash_trace(&plan.0, &mut journal))?;
        Ok(CleanupResult {
            moved_items: report.moved.len() as u64,
            moved_bytes: report.moved_bytes(),
            not_reached: 0,
            stayed: report.skipped.iter().map(StayedItem::from).collect(),
            stopped: report.stopped,
            session_id: (!report.moved.is_empty()).then_some(report.run_id),
        })
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;
    #[cfg(not(target_os = "macos"))]
    use crate::{
        history::{history_session, restore_session},
        tests::Idle,
    };

    fn home() -> (tempfile::TempDir, String) {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(".zsh_history"), "ls\n").unwrap();
        let home = tmp.path().canonicalize().unwrap().display().to_string();
        (tmp, home)
    }

    #[cfg(not(target_os = "macos"))]
    const ID: &str = "privacy.zsh_history:.zsh_history";

    #[test]
    fn every_permission_is_listed_even_if_nothing_is_known() {
        let (_tmp, home) = home();
        let list = app_permissions(home).unwrap();
        let names: Vec<_> = list.permissions.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names.len(), 6);
        assert_eq!((names[0], names[5]), ("Camera", "Full Disk Access"));
        assert!(!list.gaps.is_empty(), "this home folder has no such database");
    }

    /// Not on macOS, where this would fill the Trash of the person who runs the test.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_trace_moves_only_after_a_plan_and_comes_back() {
        let (tmp, home) = home();
        let privacy = Privacy::new(&home, &Idle).unwrap();
        let list = privacy.traces(false).unwrap();
        assert!(list.traces.iter().any(|trace| trace.id == ID) && !list.browsers_checked);
        let refused = privacy.plan(".zshrc").unwrap_err();
        assert!(matches!(refused, PrivacyError::Refused(_)));

        let plan = privacy.plan(ID).unwrap();
        assert_eq!(plan.trace().name, "zsh");
        let other = Journal::open(home.as_ref()).unwrap();
        assert!(matches!(privacy.remove(&plan), Err(PrivacyError::Busy(_))));
        drop(other);
        let result = privacy.remove(&plan).unwrap();
        assert_eq!((result.moved_items, result.stayed.len()), (1, 0));
        assert!(!tmp.path().join(".zsh_history").exists());

        let id = result.session_id.unwrap();
        let session = history_session(home.clone(), id.clone()).unwrap();
        assert_eq!(session.session.apps, ["History of zsh"]);
        assert!(restore_session(home, id).unwrap()[0].is_back);
        assert!(tmp.path().join(".zsh_history").exists());
    }

    /// Linux cannot tell what is in use, and then nothing may move.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn not_knowing_what_is_in_use_means_no() {
        let (_tmp, home) = home();
        assert!(matches!(plan_trace_removal(home, ID.into()), Err(PrivacyError::Refused(_))));
    }
}
