//! Browser extensions, by browser and profile. Read-only: only a browser can remove its
//! extensions without breaking the profile.
//!
//! Profiles hold the most private data on a Mac. So Undust looks into them only with
//! [`ProfileAccess::Allowed`], which is a decision of its own that the user makes.
//! Without it, the answer is "not checked". Of the settings files in a profile, only the
//! part about extensions is kept.

mod access;
mod chromium;
mod firefox;
mod safari;
pub(crate) mod storage;

use std::path::{Path, PathBuf};

use serde::Serialize;

pub use self::access::describe;
use crate::{
    InUseProbe,
    access::{FullDiskAccess, OffLimits},
    audit::{
        AuditFinding, Coverage, Kind, Reason, ReasonCode, Recommendation, Scope, Severity,
        plist::ReadError,
    },
    measure::Meter,
    pattern::PathSet,
    walk::WalkOptions,
};

/// Whether the user lets Undust read browser profiles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProfileAccess {
    #[default]
    NotAllowed,
    Allowed,
}

/// Said wherever extensions are missing without the consent.
pub const NEEDS_CONSENT: &str =
    "Not checked. They are in your browser profiles, and Undust reads those only if you allow it";

#[derive(Debug)]
struct Browser {
    name: &'static str,
    bundle_id: &'static str,
    /// Exact names of its processes.
    processes: &'static [&'static str],
    kind: Engine,
}

#[derive(Debug)]
enum Engine {
    Safari,
    Firefox,
    /// Where the profiles are in `~/Library/Application Support`, and what the addresses
    /// of the browser's own pages begin with.
    Chromium {
        folder: &'static str,
        scheme: &'static str,
    },
}

const fn chromium(
    name: &'static str,
    bundle_id: &'static str,
    processes: &'static [&'static str],
    folder: &'static str,
    scheme: &'static str,
) -> Browser {
    Browser { name, bundle_id, processes, kind: Engine::Chromium { folder, scheme } }
}

const BROWSERS: [Browser; 17] = [
    Browser {
        name: "Safari",
        bundle_id: "com.apple.Safari",
        processes: &["Safari"],
        kind: Engine::Safari,
    },
    chromium("Chrome", "com.google.Chrome", &["Google Chrome"], "Google/Chrome", "chrome"),
    chromium(
        "Chrome Beta",
        "com.google.Chrome.beta",
        &["Google Chrome Beta"],
        "Google/Chrome Beta",
        "chrome",
    ),
    chromium(
        "Chrome Dev",
        "com.google.Chrome.dev",
        &["Google Chrome Dev"],
        "Google/Chrome Dev",
        "chrome",
    ),
    chromium(
        "Chrome Canary",
        "com.google.Chrome.canary",
        &["Google Chrome Canary"],
        "Google/Chrome Canary",
        "chrome",
    ),
    chromium("Chromium", "org.chromium.Chromium", &["Chromium"], "Chromium", "chrome"),
    chromium(
        "Brave",
        "com.brave.Browser",
        &["Brave Browser"],
        "BraveSoftware/Brave-Browser",
        "brave",
    ),
    chromium("Edge", "com.microsoft.edgemac", &["Microsoft Edge"], "Microsoft Edge", "edge"),
    chromium(
        "Edge Beta",
        "com.microsoft.edgemac.Beta",
        &["Microsoft Edge Beta"],
        "Microsoft Edge Beta",
        "edge",
    ),
    chromium(
        "Edge Dev",
        "com.microsoft.edgemac.Dev",
        &["Microsoft Edge Dev"],
        "Microsoft Edge Dev",
        "edge",
    ),
    chromium(
        "Edge Canary",
        "com.microsoft.edgemac.Canary",
        &["Microsoft Edge Canary"],
        "Microsoft Edge Canary",
        "edge",
    ),
    chromium("Arc", "company.thebrowser.Browser", &["Arc"], "Arc/User Data", "chrome"),
    chromium("Vivaldi", "com.vivaldi.Vivaldi", &["Vivaldi"], "Vivaldi", "vivaldi"),
    chromium("Helium", "net.imput.helium", &["Helium"], "net.imput.helium", "chrome"),
    chromium(
        "Yandex Browser",
        "ru.yandex.desktop.yandex-browser",
        &["Yandex"],
        "Yandex/YandexBrowser",
        "browser",
    ),
    chromium("QQ Browser", "com.tencent.QQBrowser3", &["QQBrowser"], "QQBrowser3", "chrome"),
    Browser {
        name: "Firefox",
        bundle_id: "org.mozilla.firefox",
        processes: &["firefox"],
        kind: Engine::Firefox,
    },
];

/// Where an extension came from, as far as the browser knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// The browser's own store. For Safari, an installed app.
    Store,
    /// Somebody manages this browser, such as an employer. Adware does that too.
    Policy,
    /// Another program on this Mac added it.
    OtherProgram,
    /// The user, or somebody at this Mac, loaded it from a folder or a file.
    File,
    Unknown,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Store => "From the store",
            Self::Policy => "Installed by a policy",
            Self::OtherProgram => "Added by another program",
            Self::File => "Loaded from a file or folder",
            Self::Unknown => "Origin unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Extension {
    /// Unique in a report.
    pub key: String,
    pub browser: String,
    /// The bundle id of the browser.
    pub browser_id: String,
    /// As the browser shows it. `None` for Safari, whose profiles share extensions.
    pub profile: Option<String>,
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    /// `None` if the browser does not say.
    pub enabled: Option<bool>,
    pub origin: Origin,
    /// As the extension declares them.
    pub permissions: Vec<String>,
    /// What the permissions mean, the most powerful first.
    pub access: Vec<String>,
    /// It sees and can change every page.
    pub all_sites: bool,
    /// Otherwise the sites it may work on, as patterns.
    pub sites: Vec<String>,
    /// It sets the search engine, the start page or the page for new tabs.
    pub changes_browser: bool,
    /// The program itself.
    pub program_bytes: u64,
    /// What it stored in the profile.
    pub stored_bytes: u64,
    /// `false` if parts could not be measured, so the real sizes are larger.
    pub complete: bool,
    /// What to show in Finder.
    pub path: Option<PathBuf>,
    /// The page of the browser about it. Only the browser can open that.
    pub page: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExtensionReport {
    /// `false` without the consent. Then the list says nothing.
    pub checked: bool,
    /// By browser and profile, then by name.
    pub extensions: Vec<Extension>,
    /// One entry for each browser that is on this Mac.
    pub coverage: Vec<Coverage>,
}

/// Where to look.
#[derive(Clone, Debug)]
pub struct BrowserPlaces {
    home: PathBuf,
    /// Apps bring the extensions of Safari.
    applications: Vec<PathBuf>,
    off_limits: OffLimits,
}

impl BrowserPlaces {
    /// `home` must be free of symbolic links, like [`crate::PathGuard::home`].
    pub fn new(home: &Path, applications: Vec<PathBuf>, access: FullDiskAccess) -> Self {
        Self { home: home.into(), applications, off_limits: OffLimits::new(access, home) }
    }

    fn support(&self) -> PathBuf {
        self.home.join("Library/Application Support")
    }

    fn is_off_limits(&self, path: &Path) -> bool {
        self.off_limits.covering(path).is_some()
    }

    /// Whether something about Safari is missing for lack of Full Disk Access.
    pub(crate) fn needs_access(&self) -> bool {
        self.is_off_limits(&self.home.join("Library/Safari"))
    }

    fn sizer(&self) -> Sizer {
        let off_limits = self.off_limits.clone();
        Sizer(Meter::new(WalkOptions { off_limits, ..WalkOptions::default() }))
    }
}

/// Adds up a few places that may not exist.
struct Sizer(Meter);

impl Sizer {
    fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> (u64, bool) {
        let (mut bytes, mut complete) = (0, true);
        for path in paths.into_iter().filter(|path| path.symlink_metadata().is_ok()) {
            match self.0.measure(&path, &PathSet::default()) {
                Ok(size) => {
                    bytes += size.allocated;
                    complete &= size.gaps.is_empty();
                }
                Err(_) => complete = false,
            }
        }
        (bytes, complete)
    }
}

/// Lists all extensions. Reads nothing at all without the consent.
pub fn extensions(places: &BrowserPlaces, access: ProfileAccess) -> ExtensionReport {
    let mut report =
        ExtensionReport { checked: false, extensions: Vec::new(), coverage: Vec::new() };
    if access == ProfileAccess::NotAllowed {
        return report;
    }
    report.checked = true;
    for browser in &BROWSERS {
        let result = match browser.kind {
            Engine::Safari => safari::extensions(places, browser),
            Engine::Firefox => firefox::extensions(places, browser),
            Engine::Chromium { folder, scheme } => {
                chromium::extensions(places, browser, folder, scheme)
            }
        };
        let (mut found, problem) = match result {
            Ok(Some(found)) => found,
            Ok(None) => continue,
            Err(e) => (Vec::new(), Some(e.to_string())),
        };
        found.sort_by_cached_key(|e| (e.profile.clone(), e.name.to_lowercase(), e.id.clone()));
        report.extensions.extend(found);
        report.coverage.push(Coverage { what: browser.name.into(), problem });
    }
    report
}

/// The extensions of one browser, and what is missing. `None` if the browser was never
/// used here.
type Found = Result<Option<(Vec<Extension>, Option<String>)>, ReadError>;

/// Puts the profiles of one browser together. One broken profile does not hide the rest.
fn collect(
    profiles: impl IntoIterator<Item = (String, Result<Vec<Extension>, ReadError>)>,
) -> (Vec<Extension>, Option<String>) {
    let (mut found, mut problems) = (Vec::new(), Vec::new());
    for (name, result) in profiles {
        match result {
            Ok(extensions) => found.extend(extensions),
            Err(e) => problems.push(format!("profile \"{name}\": {e}")),
        }
    }
    (found, (!problems.is_empty()).then(|| problems.join(", ")))
}

impl Extension {
    fn new(browser: &Browser, profile: Option<&str>, id: &str) -> Self {
        Self {
            key: format!("{}/{}/{id}", browser.bundle_id, profile.unwrap_or_default()),
            browser: browser.name.into(),
            browser_id: browser.bundle_id.into(),
            profile: profile.map(Into::into),
            id: id.into(),
            name: id.into(),
            version: None,
            enabled: None,
            origin: Origin::Unknown,
            permissions: Vec::new(),
            access: Vec::new(),
            all_sites: false,
            sites: Vec::new(),
            changes_browser: false,
            program_bytes: 0,
            stored_bytes: 0,
            complete: true,
            path: None,
            page: None,
        }
    }

    /// Sorts what the extension may do into permissions and sites.
    fn grant(&mut self, granted: impl IntoIterator<Item = String>) {
        for item in granted {
            if access::is_every_site(&item) {
                self.all_sites = true;
            } else if access::is_site(&item) {
                self.sites.push(item);
            } else {
                self.permissions.push(item);
            }
        }
        for list in [&mut self.permissions, &mut self.sites] {
            list.sort();
            list.dedup();
        }
        if self.all_sites {
            self.sites.clear();
        }
        self.access = describe(&self.permissions, self.all_sites, &self.sites);
    }

    /// What the audit says about it. Never a warning: Undust does not know what the
    /// extension does with its permissions.
    pub(crate) fn finding(self) -> AuditFinding {
        let mut reasons = Vec::new();
        let mut add = |severity, code, text: &str| {
            reasons.push(Reason { code, severity, text: text.into() });
        };
        if self.origin == Origin::Store && !self.changes_browser && !self.all_sites {
            add(Severity::Info, ReasonCode::ExtensionFromStore, "It is from the store.");
        }
        match self.origin {
            Origin::Policy => add(
                Severity::Review,
                ReasonCode::ExtensionByPolicy,
                "A policy installed it, and you cannot remove it in the browser. That is normal \
                 if somebody manages this Mac. If nobody does, look at the profiles in System \
                 Settings > General > Device Management.",
            ),
            Origin::OtherProgram => add(
                Severity::Review,
                ReasonCode::ExtensionByProgram,
                "Another program on this Mac added it, not you in the browser.",
            ),
            Origin::File => add(
                Severity::Review,
                ReasonCode::ExtensionFromFile,
                "It was loaded from a file or folder, so no store has checked it.",
            ),
            Origin::Unknown => {
                add(
                    Severity::Info,
                    ReasonCode::NotChecked,
                    "The browser does not say who added it.",
                );
            }
            Origin::Store => {}
        }
        if self.changes_browser {
            add(
                Severity::Review,
                ReasonCode::ExtensionChangesBrowser,
                "It changes the search engine, the start page or new tabs.",
            );
        }
        if self.all_sites {
            add(
                Severity::Info,
                ReasonCode::ExtensionOnAllSites,
                "It can read and change every page you open. Ad blockers and password managers \
                 need that.",
            );
        }
        // The most serious one first.
        reasons.sort_by_key(|reason| std::cmp::Reverse(reason.severity));
        let severity = reasons[0].severity;
        let place = match &self.profile {
            Some(profile) => format!("{}, {profile}", self.browser),
            None => self.browser.clone(),
        };
        AuditFinding {
            id: format!("{}:{}", Kind::BrowserExtension.id(), self.key),
            kind: Kind::BrowserExtension,
            scope: Scope::User,
            name: format!("{} ({place})", self.name),
            severity,
            reasons,
            recommendation: match severity {
                Severity::Info => Recommendation::Nothing,
                _ => Recommendation::OpenBrowser,
            },
            config: None,
            program: None,
            signature: None,
            enabled: self.enabled,
            reveal: self.path.map(|path| path.display().to_string()),
        }
    }
}

/// What a browser remembers about the user's surfing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceKind {
    History,
    Cookies,
}

/// Where a browser keeps history or cookies. Undust looks at the size and nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    pub browser: &'static str,
    pub profile: Option<String>,
    pub kind: TraceKind,
    pub path: PathBuf,
    /// `None` while the browser runs, or if nobody can tell whether it does.
    pub bytes: Option<u64>,
    /// Why there is no size.
    pub problem: Option<String>,
    /// Where the browser itself deletes it.
    pub instead: String,
}

/// History and cookies of each profile. They change all the time while the browser runs,
/// so it has to be closed.
pub fn traces(places: &BrowserPlaces, access: ProfileAccess, probe: &dyn InUseProbe) -> Vec<Trace> {
    if access == ProfileAccess::NotAllowed {
        return Vec::new();
    }
    let running = probe.running_processes();
    let mut found = Vec::new();
    for browser in &BROWSERS {
        let problem = match &running {
            Err(e) => Some(format!("cannot tell whether {} is closed: {e}", browser.name)),
            Ok(running) if running.iter().any(|p| browser.processes.contains(&p.as_str())) => {
                Some(format!("{} is open. Quit it to see the size", browser.name))
            }
            Ok(_) => None,
        };
        let (files, instead) = match browser.kind {
            Engine::Safari => {
                (safari::traces(places), "In Safari, choose History > Clear History".into())
            }
            Engine::Firefox => (
                firefox::traces(places),
                "In Firefox, choose History > Clear Recent History".into(),
            ),
            Engine::Chromium { folder, scheme } => (
                chromium::traces(places, folder),
                format!("In {}, open {scheme}://settings/clearBrowserData", browser.name),
            ),
        };
        let mut sizer = places.sizer();
        for (profile, kind, path) in files {
            let private = places.is_off_limits(&path);
            if !private && path.symlink_metadata().is_err() {
                continue;
            }
            let problem =
                if private { Some("needs Full Disk Access".to_string()) } else { problem.clone() };
            let bytes = problem.is_none().then(|| sizer.add([path.clone()]).0);
            found.push(Trace {
                browser: browser.name,
                profile,
                kind,
                path,
                bytes,
                problem,
                instead: instead.clone(),
            });
        }
    }
    found
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests;
