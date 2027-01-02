//! What apps have downloaded to update themselves, compared with what is installed.
//!
//! A download that is newer than the app is about to be installed, so it stays. So does
//! one whose version nobody knows. Only what is installed by now can go.

use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;

use super::{
    Draft, Finding, Reporter, Section, Suggestion,
    rules::{Installed, NEEDS_ACCESS, Programs},
};
use crate::{
    Tier,
    measure::list,
    updates::version::{compare, is_version},
};

/// How deep an app is in a download: `<random>/<name>/App.app`.
const MAX_DEPTH: usize = 3;

/// `AppName-1.2.3-arm64-mac.zip`. A single number says nothing: it is often a date or a part
/// of the name.
static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[-_ v])(\d+(?:\.\d+)+)").expect("valid regex"));

/// Files that hold a new version. The others are logs and notes.
const DOWNLOADS: &[&str] = &["crx", "crx3", "dmg", "pkg", "tar", "tbz", "xz", "zip", "gz", "bz2"];

/// Microsoft Edge has one updater for all of its channels.
const EDGE: &[(&str, &str)] = &[
    ("msedge-stable", "com.microsoft.edgemac"),
    ("msedge-beta", "com.microsoft.edgemac.Beta"),
    ("msedge-dev", "com.microsoft.edgemac.Dev"),
    ("msedge-canary", "com.microsoft.edgemac.Canary"),
];

/// Something that an updater put on the disk.
struct Staged {
    updater: &'static str,
    path: PathBuf,
    /// The app it is for, as far as the updater says.
    app: App,
    version: Option<String>,
    build: Option<String>,
}

enum App {
    Id(String),
    Name(String),
    /// The updater itself, with the newest version of it that is there.
    Updater(String),
    Unknown,
}

pub fn look(reporter: &Reporter, programs: &Programs, draft: &mut Draft) {
    let home = reporter.guard.home();
    let mut staged = Vec::new();
    let off_limits = draft.ledger.walk().off_limits.clone();
    let mut caches =
        vec![home.join("Library/Caches"), reporter.places.system.join("Library/Caches")];
    let containers = home.join("Library/Containers");
    if off_limits.covering(&containers).is_some() {
        draft.partly(Section::Updaters, NEEDS_ACCESS);
    } else {
        // Without Full Disk Access, the containers of sandboxed apps are skipped one by one.
        let (skipped, open): (Vec<_>, Vec<_>) = children(&containers)
            .into_iter()
            .partition(|container| off_limits.covering(container).is_some());
        if !skipped.is_empty() {
            draft.partly(Section::Updaters, NEEDS_ACCESS);
        }
        let inside = open.into_iter().map(|c| c.join("Data/Library/Caches"));
        caches.extend(inside.filter(|caches| caches.is_dir()));
    }
    for folder in caches.iter().flat_map(|caches| children(caches)) {
        if off_limits.covering(&folder).is_none() {
            in_caches(&folder, &mut staged);
        }
    }
    let support = home.join("Library/Application Support");
    for (channel, id) in EDGE {
        for version in children(&support.join("Microsoft/EdgeUpdater/apps").join(channel)) {
            staged.push(Staged {
                updater: "Microsoft's updater",
                app: App::Id((*id).into()),
                version: named_version(&version),
                build: None,
                path: version,
            });
        }
    }
    for library in [home.join("Library"), reporter.places.system.join("Library")] {
        google(&library.join("Application Support/Google/GoogleUpdater"), &mut staged);
    }

    for staged in staged {
        let id = format!(
            "{}:{}",
            staged.path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy(),
            staged.path.file_name().unwrap_or_default().to_string_lossy()
        );
        let app = match &staged.app {
            App::Id(id) => programs.by_id(id),
            App::Name(name) => programs.by_name(name),
            App::Updater(_) | App::Unknown => None,
        };
        let name = match (&staged.app, app) {
            (_, Some(app)) => app.name.clone(),
            (App::Id(name) | App::Name(name), None) => name.clone(),
            (App::Updater(_) | App::Unknown, None) => staged.updater.into(),
        };
        let (tier, reason) = verdict(&staged, app);
        let bundle_id = match &staged.app {
            App::Id(id) => Some(id.as_str()),
            _ => app.and_then(|app| app.bundle_id.as_deref()),
        };
        let finding = Finding::new(Section::Updaters, id, format!("Update of {name}"), tier)
            .because(reason)
            .owned_by(app.map(|app| app.name.as_str()), bundle_id);
        let Some(mut finding) = draft.ledger.fill(finding, vec![staged.path]) else { continue };
        if tier == Tier::CheckFirst && !finding.in_use.is_clear() {
            finding.suggestion = Suggestion::Keep;
            finding.tier = Tier::Keep;
            finding.declared_tier = Tier::Keep;
            finding.reason = "This version is installed already, but a program uses the download \
                              or Undust cannot tell. Look again later."
                .into();
        }
        finding.paths.iter().for_each(|path| draft.ledger.remember(path, &finding.id));
        draft.findings.push(finding);
    }
}

/// What to say about a download, and whether it can go.
fn verdict(staged: &Staged, app: Option<&Installed>) -> (Tier, String) {
    let keep = |why: String| (Tier::Keep, why);
    let Some(version) = &staged.version else {
        return keep(
            "Undust cannot see which version this is, so it may be about to be installed.".into(),
        );
    };
    if let App::Updater(newest) = &staged.app {
        return if compare(version, newest) == Ordering::Less {
            (
                Tier::CheckFirst,
                format!("Version {version} of the updater. Version {newest} is there too."),
            )
        } else {
            keep(format!("Version {version} of the updater, which is the newest one here."))
        };
    }
    let Some(app) = app else {
        return keep(format!(
            "Version {version} for an app that Undust does not find. It may be about to be installed."
        ));
    };
    let Some(installed) = &app.version else {
        return keep("The installed app does not say which version it is.".into());
    };
    let order = match (compare(version, installed), &staged.build, &app.build) {
        // The same name for two builds happens in test versions.
        (Ordering::Equal, Some(new), Some(old)) => compare(new, old),
        (order, ..) => order,
    };
    if order == Ordering::Greater {
        keep(format!("Version {version} is about to be installed. You have {installed}."))
    } else {
        (
            Tier::CheckFirst,
            format!(
                "Version {version} was downloaded for an update, and you have {installed} already."
            ),
        )
    }
}

fn children(folder: &Path) -> Vec<PathBuf> {
    let mut children = list(folder).unwrap_or_default();
    // Links lead somewhere else.
    children.retain(|path| path.symlink_metadata().is_ok_and(|meta| !meta.is_symlink()));
    children
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// `folder` is what one app has in a `Caches` folder.
fn in_caches(folder: &Path, staged: &mut Vec<Staged>) {
    let name = name_of(folder);
    let mut add = |updater, app: &dyn Fn() -> App, places: Vec<PathBuf>| {
        for path in places {
            let Some(content) = content(&path) else { continue };
            let (version, build) = content;
            staged.push(Staged { updater, app: app(), version, build, path });
        }
    };

    let sparkle = folder.join("org.sparkle-project.Sparkle");
    let of_sparkle = ["PersistentDownloads", "Installation"];
    let places = of_sparkle.iter().flat_map(|place| children(&sparkle.join(place))).collect();
    add("Sparkle", &|| App::Id(name.clone()), places);

    if let Some(id) = name.strip_suffix(".ShipIt") {
        let updates = children(folder).into_iter().filter(|p| name_of(p).starts_with("update."));
        add("Squirrel", &|| App::Id(id.into()), updates.collect());
    }
    if let Some(app) = name.strip_suffix("-updater") {
        // Electron's updater names the folder after the package.
        add("Electron's updater", &|| App::Name(app.into()), children(&folder.join("pending")));
    }
    if ["com.microsoft.autoupdate2", "com.microsoft.autoupdate.helper"]
        .iter()
        .any(|id| name.eq_ignore_ascii_case(id))
    {
        for path in children(folder) {
            // `Microsoft_Word_16.80.23121017_Updater.pkg`
            let file = name_of(&path);
            let app = VERSION.find(&file).map(|found| file[..found.start()].to_string());
            add(
                "Microsoft AutoUpdate",
                &|| app.clone().map_or(App::Unknown, App::Name),
                vec![path],
            );
        }
    }
    if ["com.google.SoftwareUpdate", "com.google.Keystone"].contains(&name.as_str()) {
        add("Google's updater", &|| App::Unknown, children(folder));
    }
}

/// The versions of Google's updater, and what it downloaded.
fn google(folder: &Path, staged: &mut Vec<Staged>) {
    const UPDATER: &str = "Google's updater";
    let versions: Vec<(PathBuf, String)> = children(folder)
        .into_iter()
        .filter_map(|path| Some((path.clone(), named_version(&path)?)))
        .collect();
    let newest = versions.iter().map(|(_, v)| v).max_by(|a, b| compare(a, b)).cloned();
    for (path, version) in versions {
        let app = App::Updater(newest.clone().unwrap_or_default());
        staged.push(Staged { updater: UPDATER, app, version: Some(version), build: None, path });
    }
    let downloads = folder.join("crx_cache");
    if !children(&downloads).is_empty() {
        let app = App::Unknown;
        staged.push(Staged { updater: UPDATER, app, version: None, build: None, path: downloads });
    }
}

/// A folder that is called like a version and nothing else.
fn named_version(path: &Path) -> Option<String> {
    let name = name_of(path);
    let is_plain = name.contains('.') && name.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    (is_plain && is_version(&name)).then_some(name)
}

type Versions = (Option<String>, Option<String>);

/// Version and build of what is in a download. `None` if there is no download in it.
fn content(path: &Path) -> Option<Versions> {
    if let Some(app) = find(path, MAX_DEPTH, &|path| has_ending(path, &["app"])) {
        return Some(Installed::read(&app).map_or((None, None), |app| (app.version, app.build)));
    }
    let file = find(path, MAX_DEPTH, &|path| has_ending(path, DOWNLOADS))?;
    let name = name_of(&file);
    // The difference between two versions names both, and only Sparkle knows which is which.
    let mut versions = VERSION.captures_iter(&name).map(|found| found[1].to_string());
    match (versions.next(), versions.next()) {
        (Some(only), None) => Some((Some(only), None)),
        _ => Some((None, None)),
    }
}

fn has_ending(path: &Path, endings: &[&str]) -> bool {
    path.extension().is_some_and(|e| endings.iter().any(|ending| e.eq_ignore_ascii_case(ending)))
}

fn find(path: &Path, depth: usize, wanted: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    if wanted(path) {
        return Some(path.into());
    }
    // Apps are not looked into.
    if depth == 0 || has_ending(path, &["app"]) {
        return None;
    }
    children(path).iter().find_map(|child| find(child, depth - 1, wanted))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(version: &str, build: Option<&str>) -> Installed {
        Installed {
            path: "/Applications/App.app".into(),
            name: "App".into(),
            bundle_id: Some("com.example.app".into()),
            version: Some(version.into()),
            build: build.map(Into::into),
        }
    }

    #[test]
    fn only_what_is_installed_by_now_can_go() {
        let tier = |version: Option<&str>, build: Option<&str>, app: Option<&Installed>| {
            let staged = Staged {
                updater: "Sparkle",
                path: PathBuf::new(),
                app: App::Id("com.example.app".into()),
                version: version.map(Into::into),
                build: build.map(Into::into),
            };
            verdict(&staged, app).0.number()
        };
        let app = installed("2.0", Some("200"));
        for (version, build, expected) in [
            (Some("2.1"), None, 4),
            (Some("2.0"), None, 2),
            (Some("2.0"), Some("200"), 2),
            (Some("2.0"), Some("201"), 4),
            (Some("1.9"), Some("300"), 2),
            (Some("2.0b1"), None, 2),
            (Some("10.0"), None, 4),
            (None, None, 4),
        ] {
            assert_eq!(tier(version, build, Some(&app)), expected, "{version:?} {build:?}");
        }
        assert_eq!(tier(Some("1.0"), None, None), 4, "the app is somewhere else, or gone");
        let silent = Installed { version: None, ..app };
        assert_eq!(tier(Some("1.0"), None, Some(&silent)), 4);
    }

    #[test]
    fn versions_are_read_from_names_only_if_they_are_clear() {
        let version = |name: &str| {
            let mut found = VERSION.captures_iter(name).map(|f| f[1].to_string());
            found.next().filter(|_| found.next().is_none())
        };
        for (name, expected) in [
            ("Example-1.2.3-arm64-mac.zip", Some("1.2.3")),
            ("Microsoft_Word_16.80.23121017_Updater.pkg", Some("16.80.23121017")),
            ("App v2.0.dmg", Some("2.0")),
            ("App2.0-1.9.delta", Some("1.9")),
            ("App 2.0-1.9.zip", None),
            ("App 7.dmg", None),
            ("update.zip", None),
        ] {
            assert_eq!(version(name).as_deref(), expected, "{name}");
        }
        assert_eq!(named_version(Path::new("/a/131.0.2903.51")).as_deref(), Some("131.0.2903.51"));
        assert_eq!(named_version(Path::new("/a/131.0.2903.51.old")), None);
    }
}
