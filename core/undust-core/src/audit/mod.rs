//! What starts by itself on this Mac, and who made it.
//!
//! Strictly read-only, like a scan: it reads settings files, asks macOS about
//! signatures, starts no program and does not use the network. It also changes
//! nothing later. Turning things off will go through the privileged helper.
//!
//! This is an audit and not a virus scanner. It says what is unusual and why,
//! and never calls anything malware.

mod assess;
mod btm;
mod extensions;
pub(crate) mod launchd;
pub(crate) mod plist;
mod signature;

use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use serde::Serialize;

pub(crate) use self::assess::{Assessor, is_foreign, is_mach_o, is_on_network, is_quarantined};
use self::{
    assess::Subject,
    plist::{MAX_CONFIG, ReadError},
};
use crate::{
    access::full_disk_access,
    browsers::{self, BrowserPlaces, Extension, NEEDS_CONSENT, ProfileAccess},
};
pub use signature::{Signature, SignatureProbe, SystemSignatures, Trust};

/// How much attention something deserves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Nothing unusual.
    Info,
    /// Fine on most Macs, but only the user can tell.
    Review,
    /// Honest software rarely looks like this.
    Warning,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Review => "Review",
            Self::Warning => "Warning",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    LoginItem,
    LaunchAgent,
    LaunchDaemon,
    SystemExtension,
    KernelExtension,
    /// Only with the consent of the user, see [`AuditPlaces::with_browsers`].
    BrowserExtension,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::LoginItem,
        Self::LaunchAgent,
        Self::LaunchDaemon,
        Self::SystemExtension,
        Self::KernelExtension,
        Self::BrowserExtension,
    ];

    /// The same name as in the JSON output.
    pub fn id(self) -> &'static str {
        match self {
            Self::LoginItem => "login_item",
            Self::LaunchAgent => "launch_agent",
            Self::LaunchDaemon => "launch_daemon",
            Self::SystemExtension => "system_extension",
            Self::KernelExtension => "kernel_extension",
            Self::BrowserExtension => "browser_extension",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::LoginItem => "Login items",
            Self::LaunchAgent => "Launch agents",
            Self::LaunchDaemon => "Launch daemons",
            Self::SystemExtension => "System extensions",
            Self::KernelExtension => "Kernel extensions",
            Self::BrowserExtension => "Browser extensions",
        }
    }

    pub fn singular(self) -> &'static str {
        match self {
            Self::LoginItem => "login item",
            Self::LaunchAgent => "launch agent",
            Self::LaunchDaemon => "launch daemon",
            Self::SystemExtension => "system extension",
            Self::KernelExtension => "kernel extension",
            Self::BrowserExtension => "browser extension",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Only for this user.
    User,
    /// For everyone who uses this Mac.
    AllUsers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasonCode {
    Apple,
    AppStore,
    DeveloperId,
    OtherCertificate,
    AdHoc,
    Unsigned,
    BrokenSignature,
    Revoked,
    DownloadedUnidentified,
    PretendsToBeApple,
    InjectsLibrary,
    TemporaryPlace,
    Script,
    InlineCommand,
    PassesFile,
    ProgramMissing,
    RelativePath,
    NoProgram,
    BadSettings,
    NotChecked,
    ExtensionFromStore,
    ExtensionByPolicy,
    ExtensionByProgram,
    ExtensionFromFile,
    ExtensionChangesBrowser,
    ExtensionOnAllSites,
}

/// One thing Undust noticed, in plain words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Reason {
    pub code: ReasonCode,
    pub severity: Severity,
    pub text: String,
}

/// What the user could do. Undust does none of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Recommendation {
    Nothing,
    /// Show it in Finder and decide.
    LookAtIt,
    /// Turn it off unless the user knows it.
    TurnOffIfUnknown,
    /// Browsers manage their extensions themselves.
    OpenBrowser,
}

impl Recommendation {
    fn for_severity(severity: Severity) -> Self {
        match severity {
            Severity::Info => Self::Nothing,
            Severity::Review => Self::LookAtIt,
            Severity::Warning => Self::TurnOffIfUnknown,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Nothing => "Nothing to do.",
            Self::LookAtIt => "Show it in Finder and check that you know what it belongs to.",
            Self::TurnOffIfUnknown => {
                "If you do not know what this is, turn it off in System Settings > General > \
                 Login Items & Extensions. Undust cannot turn things off yet."
            }
            Self::OpenBrowser => {
                "Check that you know it. If not, remove it on the extensions page of the browser."
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Program {
    pub path: String,
    /// `None` when Undust could not look.
    pub exists: Option<bool>,
    /// May contain passwords, because some software puts them here.
    pub arguments: Vec<String>,
    /// The script, if the program is only the shell that runs it.
    pub script: Option<String>,
    /// Marked by macOS as downloaded. `None` when Undust could not look.
    pub quarantined: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AuditFinding {
    /// Unique in a report, and the same in the next one.
    pub id: String,
    pub kind: Kind,
    pub scope: Scope,
    pub name: String,
    /// That of the most serious reason.
    pub severity: Severity,
    /// Never empty; the most serious one comes first.
    pub reasons: Vec<Reason>,
    pub recommendation: Recommendation,
    /// The settings file that makes it start.
    pub config: Option<String>,
    pub program: Option<Program>,
    pub signature: Option<Signature>,
    /// `None` when Undust cannot tell.
    pub enabled: Option<bool>,
    /// What to show in Finder.
    pub reveal: Option<String>,
}

/// Whether Undust saw everything of one kind. Missing is never "nothing there".
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Coverage {
    pub what: String,
    /// `None` if it was checked completely.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AuditReport {
    /// The most serious first.
    pub findings: Vec<AuditFinding>,
    pub coverage: Vec<Coverage>,
}

impl AuditReport {
    pub fn count(&self, severity: Severity) -> usize {
        self.findings.iter().filter(|f| f.severity == severity).count()
    }
}

/// Where macOS keeps the lists. Tests use folders of their own.
#[derive(Clone, Debug)]
pub struct AuditPlaces {
    home: PathBuf,
    /// Holds `Library` and `private/var/db`.
    system: PathBuf,
    browsers: ProfileAccess,
}

impl AuditPlaces {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into(), system: PathBuf::from("/"), browsers: ProfileAccess::NotAllowed }
    }

    /// Whether to list browser extensions too. They are in the profiles, so the user has
    /// to agree.
    pub fn with_browsers(mut self, access: ProfileAccess) -> Self {
        self.browsers = access;
        self
    }

    /// Looks below `system` instead of `/`. The paths of programs are not changed.
    pub fn with_system(mut self, system: impl Into<PathBuf>) -> Self {
        self.system = system.into();
        self
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("cannot use the home folder {path}: {source}")]
    Home { path: String, source: io::Error },
}

/// Lists what starts by itself or is loaded into macOS, and checks who signed it.
pub fn audit(
    places: &AuditPlaces,
    signatures: &dyn SignatureProbe,
) -> Result<AuditReport, AuditError> {
    let home_error = |source| AuditError::Home { path: places.home.display().to_string(), source };
    let home = fs::metadata(&places.home).map_err(home_error)?;
    if !home.is_dir() {
        return Err(home_error(io::ErrorKind::NotADirectory.into()));
    }
    // Not the user who runs this, which is root with sudo.
    let uid = home.uid();
    // So that its files are recognised in macOS's own list.
    let home = fs::canonicalize(&places.home).map_err(home_error)?;

    let library = places.system.join("Library");
    let mut run = Audit {
        launchd: LaunchdState::load(&places.system.join("private/var/db"), uid),
        seen: HashSet::new(),
        subjects: Vec::new(),
        coverage: Vec::new(),
    };
    run.launch_folder(
        "Launch agents of this user",
        &home.join("Library/LaunchAgents"),
        Kind::LaunchAgent,
        Scope::User,
    );
    run.launch_folder(
        "Launch agents of all users",
        &library.join("LaunchAgents"),
        Kind::LaunchAgent,
        Scope::AllUsers,
    );
    run.launch_folder(
        "Launch daemons",
        &library.join("LaunchDaemons"),
        Kind::LaunchDaemon,
        Scope::AllUsers,
    );
    run.background_items(
        &places.system.join("private/var/db/com.apple.backgroundtaskmanagement"),
        uid,
    );
    let (subjects, result) = extensions::system(&library.join("SystemExtensions/db.plist"));
    run.subjects.extend(subjects);
    run.cover("System extensions", result);
    let (subjects, result) = extensions::kernel(&library.join("Extensions"));
    run.subjects.extend(subjects);
    run.cover("Kernel extensions", result);
    let applications = vec![places.system.join("Applications"), home.join("Applications")];
    let browsers = BrowserPlaces::new(&home, applications, full_disk_access(&home));
    let browsers = browsers::extensions(&browsers, places.browsers);
    if browsers.checked {
        run.coverage.extend(browsers.coverage.into_iter().map(|browser| Coverage {
            what: format!("Extensions of {}", browser.what),
            problem: browser.problem,
        }));
    } else {
        run.coverage.push(Coverage {
            what: "Browser extensions".into(),
            problem: Some(NEEDS_CONSENT.into()),
        });
    }

    let assessor = Assessor::new(signatures);
    let mut findings: Vec<_> = run.subjects.into_iter().map(|s| assessor.assess(s)).collect();
    findings.extend(browsers.extensions.into_iter().map(Extension::finding));
    findings.sort_by(|a, b| {
        (b.severity, a.kind, &a.name, &a.id).cmp(&(a.severity, b.kind, &b.name, &b.id))
    });
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    for finding in &mut findings {
        let count = ids.entry(finding.id.clone()).or_default();
        *count += 1;
        if *count > 1 {
            finding.id = format!("{}#{count}", finding.id);
        }
    }
    Ok(AuditReport { findings, coverage: run.coverage })
}

struct Audit {
    launchd: LaunchdState,
    /// Settings files that were already read.
    seen: HashSet<PathBuf>,
    subjects: Vec<Subject>,
    coverage: Vec<Coverage>,
}

impl Audit {
    fn cover(&mut self, what: &str, result: Result<(), ReadError>) {
        let problem = result.err().map(|e| e.to_string());
        self.coverage.push(Coverage { what: what.into(), problem });
    }

    fn launch_folder(&mut self, what: &str, folder: &Path, kind: Kind, scope: Scope) {
        let result = list(folder).map(|paths| {
            for path in paths {
                if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("plist")) {
                    self.launch_file(path, kind, scope, None, None);
                }
            }
        });
        // The folder is created with the first agent.
        self.cover(what, result.or_else(|e| if e == ReadError::Missing { Ok(()) } else { Err(e) }));
    }

    /// `app` is the bundle the settings file is part of, if any.
    fn launch_file(
        &mut self,
        path: PathBuf,
        kind: Kind,
        scope: Scope,
        app: Option<&Path>,
        fallback_program: Option<&Path>,
    ) {
        let file_stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let mut subject = Subject::new(kind, scope, file_stem);
        match plist::read(&path, MAX_CONFIG) {
            Ok(value) => match launchd::parse(&value) {
                Some(config) => {
                    if !config.invalid.is_empty() {
                        subject.reasons.review(
                            ReasonCode::BadSettings,
                            format!(
                                "Parts of its settings make no sense ({}).",
                                config.invalid.join(", ")
                            ),
                        );
                    }
                    let state =
                        config.label.as_deref().and_then(|label| self.launchd.get(kind, label));
                    subject.enabled = state.or(config.disabled.then_some(false));
                    subject.name = config.label.unwrap_or(subject.name);
                    let in_app = config
                        .bundle_program
                        .and_then(|program| Some(app?.join(program).display().to_string()));
                    subject.program = config.program.or(in_app);
                    subject.arguments = config.arguments;
                    subject.injected = config.injected;
                }
                None => subject.reasons.review(
                    ReasonCode::BadSettings,
                    "Its settings file does not contain settings for launchd.",
                ),
            },
            Err(ReadError::Missing) => subject.reasons.review(
                ReasonCode::BadSettings,
                "Its settings file is a link to a file that is gone.",
            ),
            Err(e) => subject.reasons.review(
                ReasonCode::BadSettings,
                format!("Undust could not read its settings file: {e}."),
            ),
        }
        if subject.program.is_none() {
            subject.program = fallback_program.map(|p| p.display().to_string());
        }
        subject.config = Some(path.clone());
        self.seen.insert(path);
        self.subjects.push(subject);
    }

    /// Adds what only macOS's own list knows: login items, and agents and daemons
    /// that live inside apps. Also learns what is turned off.
    fn background_items(&mut self, folder: &Path, uid: u32) {
        let what = "Login items and background items";
        let (entries, skipped) = match btm::load(folder) {
            Ok(loaded) => loaded,
            Err(ReadError::NoAccess) => {
                self.coverage.push(Coverage {
                    what: what.into(),
                    problem: Some(
                        "macOS shows this list only to apps with Full Disk Access. Allow it in \
                         System Settings > Privacy & Security"
                            .into(),
                    ),
                });
                return;
            }
            Err(e) => return self.cover(what, Err(e)),
        };
        let me = btm::user_uuid(uid);
        for entry in &entries {
            let system = btm::is_system_user(&entry.user);
            if !system && me.as_ref().is_some_and(|me| !me.eq_ignore_ascii_case(&entry.user)) {
                continue;
            }
            self.background_item(entry, &entries, system);
        }
        let result = match skipped {
            0 => Ok(()),
            n => Err(ReadError::Partly(n)),
        };
        self.cover(what, result);
    }

    fn background_item(&mut self, entry: &btm::Entry, all: &[btm::Entry], system: bool) {
        let scope = if system { Scope::AllUsers } else { Scope::User };
        let path = entry.path(all);
        if entry.is_agent() || entry.is_daemon() {
            let kind = if entry.is_daemon() { Kind::LaunchDaemon } else { Kind::LaunchAgent };
            let Some(path) = path else {
                // Its app is gone from the list. Show what is left to see.
                let name = entry.name.as_ref().unwrap_or(&entry.identifier);
                let mut subject = Subject::new(kind, scope, name);
                subject.program = entry.executable.clone();
                subject.enabled = Some(entry.is_on());
                self.subjects.push(subject);
                return;
            };
            if self.seen.contains(&path) {
                return self.note_state(&path, entry.is_on());
            }
            let app = entry.app(all);
            // macOS keeps entries for a while after their file is gone.
            if app.is_none() && !is_on_network(&path) && !path.exists() {
                return;
            }
            let program = entry.executable.as_deref().map(|program| match &app {
                Some(app) => app.join(program),
                None => PathBuf::from(program),
            });
            self.launch_file(path.clone(), kind, scope, app.as_deref(), program.as_deref());
            self.note_state(&path, entry.is_on());
        } else if entry.is_login_item() || (entry.is_app() && entry.is_on()) {
            // An app that is "off" is only listed because it contains other items.
            let name = entry.name.clone().unwrap_or_else(|| entry.identifier.clone());
            let mut subject = Subject::new(Kind::LoginItem, scope, name);
            subject.program =
                path.map(|path| path.display().to_string()).or_else(|| entry.executable.clone());
            subject.enabled = Some(entry.is_on());
            self.subjects.push(subject);
        }
    }

    /// It starts only if both System Settings and launchd let it.
    fn note_state(&mut self, config: &Path, on: bool) {
        for subject in &mut self.subjects {
            if subject.config.as_deref() == Some(config) {
                subject.enabled = Some(on && subject.enabled != Some(false));
            }
        }
    }
}

/// What `launchctl enable` and `disable` were used on. Wins over `Disabled` in
/// the settings file.
#[derive(Default)]
struct LaunchdState {
    agents: Option<BTreeMap<String, bool>>,
    daemons: Option<BTreeMap<String, bool>>,
}

impl LaunchdState {
    fn load(var_db: &Path, uid: u32) -> Self {
        let folder = var_db.join("com.apple.xpc.launchd");
        let load = |name: String| {
            let value = plist::read(&folder.join(name), MAX_CONFIG).ok()?;
            let disabled = value.as_dictionary()?.iter();
            Some(disabled.filter_map(|(l, v)| Some((l.clone(), v.as_boolean()?))).collect())
        };
        Self {
            agents: load(format!("disabled.{uid}.plist")),
            daemons: load("disabled.plist".into()),
        }
    }

    /// Whether it is on, or `None` if nobody ever changed it.
    fn get(&self, kind: Kind, label: &str) -> Option<bool> {
        let map = if kind == Kind::LaunchDaemon { &self.daemons } else { &self.agents };
        map.as_ref()?.get(label).map(|disabled| !disabled)
    }
}

/// The full paths in a folder, sorted.
fn list(folder: &Path) -> Result<Vec<PathBuf>, ReadError> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(folder)? {
        paths.push(entry?.path());
    }
    paths.sort();
    Ok(paths)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests;
