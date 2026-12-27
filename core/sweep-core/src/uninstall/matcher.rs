//! Which files belong to which app.
//!
//! Only looks at names and at the settings of launch agents, never into the data
//! of an app. macOS names such files after the bundle id, so that is the best
//! evidence. A name such as "Notes" proves little.

use std::{
    io,
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::apps::{App, Gap, is_bundle_id};
use crate::{
    access::{OffLimits, skipped},
    audit::{
        is_on_network, launchd,
        plist::{MAX_CONFIG, read},
    },
    measure::list,
};

/// Best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Carries the exact bundle id of the app or of a helper inside it, or starts
    /// a program inside the app.
    Exact,
    /// Carries the developer's Team ID, is a group container, or has a longer id
    /// that begins with the app's.
    Related,
    /// Has the same name, and nothing else says that it belongs to the app.
    NameOnly,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Self::Exact => "Exact",
            Self::Related => "Related",
            Self::NameOnly => "Name only",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    ApplicationSupport,
    Caches,
    Preferences,
    Containers,
    GroupContainers,
    SavedState,
    HttpStorages,
    WebKit,
    Logs,
    Cookies,
    LaunchAgents,
    /// For everyone who uses this Mac. Only listed.
    SystemLaunchAgents,
    /// For everyone who uses this Mac. Only listed.
    SystemLaunchDaemons,
}

impl Location {
    pub const ALL: [Self; 13] = [
        Self::ApplicationSupport,
        Self::Caches,
        Self::Preferences,
        Self::Containers,
        Self::GroupContainers,
        Self::SavedState,
        Self::HttpStorages,
        Self::WebKit,
        Self::Logs,
        Self::Cookies,
        Self::LaunchAgents,
        Self::SystemLaunchAgents,
        Self::SystemLaunchDaemons,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ApplicationSupport => "Application Support",
            Self::Caches => "Caches",
            Self::Preferences => "Preferences",
            Self::Containers => "Containers",
            Self::GroupContainers => "Group Containers",
            Self::SavedState => "Saved Application State",
            Self::HttpStorages => "HTTP Storages",
            Self::WebKit => "WebKit",
            Self::Logs => "Logs",
            Self::Cookies => "Cookies",
            Self::LaunchAgents => "Launch Agents",
            Self::SystemLaunchAgents => "Launch Agents for all users",
            Self::SystemLaunchDaemons => "Launch Daemons",
        }
    }

    /// Outside the home folder, where only an administrator may change anything.
    pub fn is_system_wide(self) -> bool {
        matches!(self, Self::SystemLaunchAgents | Self::SystemLaunchDaemons)
    }

    fn is_launchd(self) -> bool {
        self == Self::LaunchAgents || self.is_system_wide()
    }

    /// Below the user's or the system's Library.
    fn folders(self) -> &'static [&'static str] {
        match self {
            Self::ApplicationSupport => &["Application Support"],
            Self::Caches => &["Caches"],
            Self::Preferences => &["Preferences", "Preferences/ByHost"],
            Self::Containers => &["Containers"],
            Self::GroupContainers => &["Group Containers"],
            Self::SavedState => &["Saved Application State"],
            Self::HttpStorages => &["HTTPStorages"],
            Self::WebKit => &["WebKit"],
            Self::Logs => &["Logs"],
            Self::Cookies => &["Cookies"],
            Self::LaunchAgents | Self::SystemLaunchAgents => &["LaunchAgents"],
            Self::SystemLaunchDaemons => &["LaunchDaemons"],
        }
    }

    /// The part of a file name that names its owner.
    fn owner(self, name: &str) -> &str {
        let without = |ending: &str| {
            let cut = name.len().checked_sub(ending.len()).filter(|&at| at > 0)?;
            let (start, end) = (name.get(..cut)?, name.get(cut..)?);
            end.eq_ignore_ascii_case(ending).then_some(start)
        };
        match self {
            Self::Preferences => {
                let name = without(".plist").or(without(".plist.lockfile")).unwrap_or(name);
                // ByHost: `com.example.app.<UUID of this Mac>.plist`
                match name.rsplit_once('.') {
                    Some((owner, uuid)) if is_uuid(uuid) => owner,
                    _ => name,
                }
            }
            Self::SavedState => without(".savedState").unwrap_or(name),
            Self::HttpStorages | Self::Cookies => without(".binarycookies").unwrap_or(name),
            Self::Logs => without(".log").unwrap_or(name),
            _ if self.is_launchd() => without(".plist").unwrap_or(name),
            _ => name,
        }
    }
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// A file or folder that may belong to an app.
#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub location: Location,
    pub path: PathBuf,
    /// Its name without endings such as `.plist`, and the label of a launch agent.
    owners: Vec<String>,
    launch: Option<Launch>,
}

#[derive(Clone, Debug)]
struct Launch {
    program: Option<String>,
    arguments: Vec<String>,
}

/// Everything in the places where apps leave files, except what is Apple's.
/// Nothing in `off_limits` is looked at.
pub(super) fn entries(
    user_library: &Path,
    system_library: &Path,
    off_limits: &OffLimits,
) -> (Vec<Entry>, Vec<Gap>) {
    let mut entries = Vec::new();
    let mut gaps = Vec::new();
    for location in Location::ALL {
        let library = if location.is_system_wide() { system_library } else { user_library };
        for folder in location.folders() {
            let folder = library.join(folder);
            if let Some(place) = off_limits.covering(&folder) {
                gaps.extend(skipped(place).map(|(path, reason)| Gap::because(&path, reason)));
                continue;
            }
            match list(&folder) {
                Ok(paths) => {
                    entries.extend(paths.into_iter().filter_map(|p| Entry::new(location, p)));
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => gaps.push(Gap::new(&folder, &e)),
            }
        }
    }
    (entries, gaps)
}

impl Entry {
    fn new(location: Location, path: PathBuf) -> Option<Self> {
        let name = path.file_name()?.to_str().filter(|name| !name.starts_with('.'))?;
        let mut owners = vec![location.owner(name).to_string()];
        let mut launch = None;
        if location.is_launchd()
            && let Ok(value) = read(&path, MAX_CONFIG)
            && let Some(config) = launchd::parse(&value)
        {
            owners.extend(config.label.filter(|label| *label != owners[0]));
            launch = Some(Launch { program: config.program, arguments: config.arguments });
        }
        (!owners.iter().any(|owner| is_apple(owner))).then_some(Self {
            location,
            path,
            owners,
            launch,
        })
    }

    /// Whether this starts something inside `app`.
    fn starts(&self, app: &Path) -> bool {
        self.launch.as_ref().is_some_and(|launch| {
            launch.program.iter().chain(&launch.arguments).any(|path| {
                let path = Path::new(path);
                path.is_absolute() && path.starts_with(app)
            })
        })
    }

    /// Whether this is for launchd and its program may still be there.
    fn may_still_work(&self) -> bool {
        self.location.is_launchd()
            && self.launch.as_ref().and_then(|launch| launch.program.as_ref()).is_none_or(
                |program| {
                    let program = Path::new(program);
                    !program.is_absolute() || is_on_network(program) || program.exists()
                },
            )
    }

    /// The bundle id this is named after, if it looks like one.
    pub fn bundle_id(&self) -> Option<(&str, Confidence)> {
        if self.may_still_work() {
            return None;
        }
        let owner = &self.owners[0];
        let (id, confidence) = match without_group(owner) {
            Some(id) => (id, Confidence::Related),
            None if self.location == Location::GroupContainers => (&**owner, Confidence::Related),
            None => (&**owner, Confidence::Exact),
        };
        is_real_bundle_id(id).then_some((id, confidence))
    }
}

/// Whether this is more likely the bundle id of an app than a name with dots in it.
pub(crate) fn is_real_bundle_id(id: &str) -> bool {
    is_bundle_id(id)
        && id.split('.').count() >= 3
        && id.split('.').next().is_some_and(|first| {
            (2..=6).contains(&first.len()) && first.bytes().all(|b| b.is_ascii_lowercase())
        })
}

/// How well an entry fits an app.
#[derive(Clone, Debug)]
pub(super) struct Claim {
    pub confidence: Confidence,
    /// How much of the name fits. Tells `com.example.app` from
    /// `com.example.app.beta` when a file belongs to the latter.
    fit: usize,
    pub reason: String,
}

impl Claim {
    pub fn new(confidence: Confidence, reason: String) -> Self {
        Self { confidence, fit: 0, reason }
    }

    pub fn beats(&self, other: &Claim) -> bool {
        self.confidence < other.confidence
            || (self.confidence == other.confidence && self.fit > other.fit)
    }

    pub fn equals(&self, other: &Claim) -> bool {
        !self.beats(other) && !other.beats(self)
    }
}

/// The best reason why `entry` belongs to `app`.
pub(super) fn claim(app: &App, entry: &Entry) -> Option<Claim> {
    if entry.starts(&app.path) {
        return Some(Claim {
            confidence: Confidence::Exact,
            fit: usize::MAX,
            reason: format!("It starts a program inside {}.", app.name),
        });
    }
    let mut best: Option<Claim> = None;
    for owner in &entry.owners {
        let claim = claim_by_id(app, entry.location, owner).or_else(|| claim_by_name(app, owner));
        if let Some(claim) = claim
            && best.as_ref().is_none_or(|best| claim.beats(best))
        {
            best = Some(claim);
        }
    }
    best
}

fn claim_by_id(app: &App, location: Location, owner: &str) -> Option<Claim> {
    let related = |fit: usize, reason| Claim { confidence: Confidence::Related, fit, reason };
    let id = app.bundle_id.as_deref();
    // The most specific one first.
    let helper = app.helper_ids.iter().find(|helper| owner.eq_ignore_ascii_case(helper));
    if let Some(id) = helper.map(String::as_str).or(id.filter(|id| owner.eq_ignore_ascii_case(id)))
    {
        return Some(if location == Location::GroupContainers {
            related(id.len(), format!("Its name is {id}. Apps can share a group container."))
        } else if helper.is_some() {
            Claim {
                confidence: Confidence::Exact,
                fit: id.len(),
                reason: format!("Its name is the bundle id of a helper in {}, {id}.", app.name),
            }
        } else {
            Claim {
                confidence: Confidence::Exact,
                fit: id.len(),
                reason: format!("Its name is the bundle id, {id}."),
            }
        });
    }
    if let Some(id) = id
        && let Some(inner) = without_group(owner)
        && (inner.eq_ignore_ascii_case(id) || is_below(inner, id))
    {
        return Some(related(
            id.len(),
            format!("Its name contains the bundle id {id}. Apps can share a group container."),
        ));
    }
    if let Some(id) = id
        && is_below(owner, id)
    {
        return Some(related(id.len(), format!("Its name begins with the bundle id {id}.")));
    }
    if let Some(team) = &app.team_id
        && is_below(owner, team)
    {
        return Some(related(
            0,
            format!(
                "Its name begins with the developer's Team ID, {team}. Their other apps use the same one."
            ),
        ));
    }
    None
}

/// Whether `id` is a longer id below `parent`, like `com.example.app.helper`
/// below `com.example.app`. Too short a parent, like `com.example`, is a company
/// and not an app.
pub(super) fn is_below(id: &str, parent: &str) -> bool {
    (parent.split('.').count() >= 3 || is_team_id(parent))
        && id.len() > parent.len() + 1
        && id.as_bytes()[parent.len()] == b'.'
        && id.as_bytes()[..parent.len()].eq_ignore_ascii_case(parent.as_bytes())
}

fn is_team_id(text: &str) -> bool {
    text.len() == 10 && text.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Removes `group.` or a Team ID from the front.
pub(crate) fn without_group(owner: &str) -> Option<&str> {
    let (first, rest) = owner.split_once('.')?;
    (first == "group" || is_team_id(first)).then(|| rest.strip_prefix("group.").unwrap_or(rest))
}

/// Shorter names match too much.
const MIN_NAME: usize = 3;

/// What may follow the name of an app in the name of its files.
const SUFFIXES: &[&str] = &["helper", "updater", "crashreporter"];

/// Names that say nothing about the owner. Compared like [`plain`] does.
const COMMON_NAMES: &[&str] = &[
    "adobe",
    "agent",
    "app",
    "application",
    "backup",
    "cache",
    "caches",
    "common",
    "crashreporter",
    "crashreports",
    "data",
    "default",
    "desktop",
    "electron",
    "google",
    "helper",
    "installer",
    "java",
    "launcher",
    "library",
    "logs",
    "microsoft",
    "mozilla",
    "node",
    "plugins",
    "preferences",
    "python",
    "settings",
    "setup",
    "shared",
    "support",
    "sync",
    "temp",
    "uninstaller",
    "update",
    "updater",
    "user",
];

/// Whether a name, as [`plain`] writes it, says nothing about the owner of a folder.
pub(crate) fn is_common_name(name: &str) -> bool {
    name.chars().count() < MIN_NAME || COMMON_NAMES.contains(&name)
}

/// What macOS keeps in the same folders without `com.apple.` in the name.
/// Compared like [`plain`] does.
const APPLE_NAMES: &[&str] = &[
    "accounts",
    "accountsd",
    "addressbook",
    "animoji",
    "appstore",
    "automator",
    "calendar",
    "calendars",
    "callhistorydb",
    "callhistorytransactions",
    "clouddocs",
    "cloudkit",
    "contacts",
    "contextstoreagent",
    "coreparsec",
    "diagnosticreports",
    "differentialprivacy",
    "diskimages",
    "discrecording",
    "dock",
    "facetime",
    "familycircle",
    "fileprovider",
    "finder",
    "geoservices",
    "homeenergyd",
    "homekit",
    "icloud",
    "icdd",
    "identityservicesd",
    "keychain",
    "keychains",
    "knowledge",
    "locationaccessstored",
    "loginwindow",
    "mail",
    "messages",
    "metadata",
    "mobiledevice",
    "mobilemeaccounts",
    "mobilesync",
    "music",
    "networkserviceproxy",
    "notes",
    "passkit",
    "photos",
    "photosupload",
    "podcasts",
    "privatecloudcomputed",
    "quicklook",
    "reminders",
    "safari",
    "shortcuts",
    "siri",
    "stickersd",
    "stocks",
    "syncservices",
    "tipsd",
    "trialservices",
    "videosubscriptionsd",
    "wallpaper",
    "weather",
];

fn claim_by_name(app: &App, owner: &str) -> Option<Claim> {
    let owner = plain(owner);
    if [COMMON_NAMES, APPLE_NAMES].iter().any(|list| list.contains(&&*owner)) {
        return None;
    }
    let name = app.names.iter().find(|name| {
        let name = plain(name);
        name.len() >= MIN_NAME
            && ![COMMON_NAMES, APPLE_NAMES].iter().any(|list| list.contains(&&*name))
            && owner.strip_prefix(&*name).is_some_and(|rest| {
                SUFFIXES.contains(&rest) || rest.bytes().all(|b| b.is_ascii_digit())
            })
    })?;
    Some(Claim {
        confidence: Confidence::NameOnly,
        fit: plain(name).len(),
        reason: format!("Only its name is like \"{name}\". Check that it is not something else."),
    })
}

/// Lower case letters and digits only: "Sublime Text" is also "sublime-text".
pub(crate) fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Ids that belong to macOS, also inside of a group's name.
pub(crate) fn is_apple(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let parts: Vec<&str> = id.split('.').collect();
    parts.windows(2).any(|pair| {
        matches!(pair, ["com", "apple"] | ["is", "workflow"] | ["org", "cups"] | ["org", "swift"])
    }) || parts[0] == "systemgroup"
}

/// The part of a bundle id that names the maker. `None` for places where many
/// makers share one, like `com.github.someone`.
pub(super) fn maker(id: &str) -> Option<String> {
    let mut parts = id.split('.');
    let (first, second) = (parts.next()?, parts.next()?);
    let maker = format!("{first}.{second}").to_ascii_lowercase();
    let shared = ["com.electron", "com.github", "com.gitlab", "com.googlecode", "io.github"];
    (!shared.contains(&&*maker)).then_some(maker)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, id: &str, team: Option<&str>) -> App {
        App {
            path: format!("/Applications/{name}.app").into(),
            name: name.into(),
            bundle_id: Some(id.into()),
            version: None,
            team_id: team.map(String::from),
            blocked: None,
            names: vec![name.into()],
            helper_ids: vec![format!("{id}.Share")],
        }
    }

    fn matched(app: &App, location: Location, name: &str) -> Option<Confidence> {
        let entry = Entry::new(location, format!("/x/{name}").into())?;
        claim(app, &entry).map(|claim| claim.confidence)
    }

    #[test]
    fn evidence_is_ranked() {
        use {Confidence::*, Location::*};
        let app = app("Sublime Text", "com.example.App", Some("AB12CD34EF"));
        for (location, name, expected) in [
            (Containers, "com.example.App", Some(Exact)),
            (Containers, "com.example.app", Some(Exact)),
            (Containers, "com.example.App.Share", Some(Exact)),
            (Preferences, "com.example.App.plist", Some(Exact)),
            (
                Preferences,
                "com.example.App.01234567-89AB-CDEF-0123-456789ABCDEF.plist",
                Some(Exact),
            ),
            (SavedState, "com.example.App.savedState", Some(Exact)),
            (HttpStorages, "com.example.App.binarycookies", Some(Exact)),
            (Caches, "com.example.App.ShipIt", Some(Related)),
            (GroupContainers, "AB12CD34EF.shared", Some(Related)),
            (GroupContainers, "AB12CD34EF.com.example.App", Some(Related)),
            (GroupContainers, "group.com.example.App", Some(Related)),
            (GroupContainers, "group.com.example.App.sync", Some(Related)),
            (Preferences, "AB12CD34EF.licence.plist", Some(Related)),
            (ApplicationSupport, "Sublime Text", Some(NameOnly)),
            (ApplicationSupport, "sublime-text-3", Some(NameOnly)),
            (Caches, "Sublime Text Helper", Some(NameOnly)),
            // Not this app.
            (Containers, "com.example.Apple", None),
            (Containers, "com.example", None),
            (Containers, "org.com.example.App", None),
            (GroupContainers, "group.com.example", None),
            (GroupContainers, "ZZ12CD34EF.shared", None),
            (ApplicationSupport, "Sublime Texture", None),
            (ApplicationSupport, "Sublime", None),
            (ApplicationSupport, "Text", None),
            (Preferences, ".plist", None),
        ] {
            assert_eq!(matched(&app, location, name), expected, "{location:?} {name}");
        }
    }

    #[test]
    fn nothing_of_apple_ever_matches() {
        // Even if an app takes such names.
        let ours = ["Dock", "Notes", "MobileSync", "Mail"]
            .map(|name| app(name, "com.apple.dock", Some("AB12CD34EF")));
        for ours in &ours {
            for name in [
                "com.apple.dock",
                "com.apple.dock.extra",
                "COM.APPLE.dock",
                "group.com.apple.notes",
                "AB12CD34EF.com.apple.dock",
                "AB12CD34EF.groups.com.apple.podcasts",
                "systemgroup.com.example",
                "Dock",
                "Notes",
                "MobileSync",
                "Mail",
            ] {
                for location in Location::ALL {
                    assert_eq!(matched(ours, location, name), None, "{name}");
                }
            }
        }
    }

    #[test]
    fn short_and_common_names_prove_nothing() {
        for name in ["R", "Go", "Google", "Updater", "Data"] {
            let app = app(name, "com.example.thing", None);
            assert_eq!(matched(&app, Location::ApplicationSupport, name), None, "{name}");
        }
        assert!(COMMON_NAMES.iter().chain(APPLE_NAMES).all(|name| plain(name) == *name));
    }

    #[test]
    fn a_company_is_not_an_app() {
        let app = app("Suite", "com.example", None);
        assert_eq!(matched(&app, Location::Caches, "com.example"), Some(Confidence::Exact));
        assert_eq!(matched(&app, Location::Caches, "com.example.other"), None);
    }

    #[test]
    fn only_plausible_ids_count_as_orphans() {
        let id = |location, name: &str| {
            let entry = Entry::new(location, format!("/x/{name}").into())?;
            entry.bundle_id().map(|(id, _)| id.to_string())
        };
        use Location::*;
        for (location, name, expected) in [
            (Caches, "com.old.app", Some("com.old.app")),
            (Preferences, "com.old.app.plist", Some("com.old.app")),
            (GroupContainers, "group.com.old.app", Some("com.old.app")),
            (GroupContainers, "AB12CD34EF.com.old.app", Some("com.old.app")),
            (Caches, "com.old", None),
            (Caches, "Old App", None),
            (Caches, "v1.2.3", None),
            (Caches, "1.2.3", None),
            (Caches, "com.apple.old.app", None),
            (GroupContainers, "group.is.workflow.shortcuts", None),
            // Without readable settings nobody knows what it starts.
            (LaunchAgents, "com.old.app.plist", None),
        ] {
            assert_eq!(id(location, name).as_deref(), expected, "{name}");
        }
    }

    #[test]
    fn makers_are_told_apart_unless_they_share_a_host() {
        assert_eq!(maker("com.Example.app").as_deref(), Some("com.example"));
        assert_eq!(maker("com.github.someone.app"), None);
    }
}
