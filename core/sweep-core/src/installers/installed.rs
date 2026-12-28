//! Whether what a file would install is on this Mac already. Reads only, and starts nothing.
//!
//! **Yes needs proof.** What cannot be compared, or only looks alike, is not a yes.

use std::{
    cmp::Ordering,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use plist::Value;
use serde::Serialize;

use super::inspect::{Component, Contents, Name, Product, name_key};
use crate::{
    audit::plist::{MAX_CONFIG, read},
    uninstall::apps::{bundle_id, find_apps, info, text},
    updates::version::{compare, is_version},
};

/// Where to look for what is installed. Other folders are for tests.
#[derive(Clone, Debug)]
pub struct InstalledPlaces {
    pub app_folders: Vec<PathBuf>,
    /// What the installer of macOS notes about each package, as `pkgutil` shows it.
    pub receipts: Vec<PathBuf>,
    /// Says which macOS this is.
    pub system_version: PathBuf,
}

impl InstalledPlaces {
    pub fn system(home: &Path) -> Self {
        Self {
            app_folders: vec!["/Applications".into(), home.join("Applications")],
            receipts: ["/var/db/receipts", "/Library/Apple/System/Library/Receipts"]
                .map(PathBuf::from)
                .into(),
            system_version: "/System/Library/CoreServices/SystemVersion.plist".into(),
        }
    }
}

/// Whether this Mac has what is in an installer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Installed {
    /// The same version or a newer one.
    Yes {
        what: String,
        basis: Basis,
    },
    /// Only an older one, so this may be an update that is not done yet.
    Older {
        what: String,
    },
    No {
        what: String,
    },
    Unknown {
        reason: String,
    },
}

/// How Sweep knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// The id of the app in the file is that of the installed one.
    BundleId,
    /// The installer of macOS noted that it installed this package.
    Receipt,
    /// An app has the name of the file.
    Name,
    /// It is the macOS that runs.
    System,
}

fn unknown(reason: impl Into<String>) -> Installed {
    Installed::Unknown { reason: reason.into() }
}

struct App {
    path: PathBuf,
    /// As [`name_key`].
    names: Vec<String>,
    bundle_id: Option<String>,
    version: Option<String>,
    /// When its files last changed, in seconds and nanoseconds. Programs cannot set it.
    since: (i64, i64),
}

impl App {
    fn read(path: &Path) -> Option<Self> {
        let dictionary = info(path)?;
        let meta = fs::symlink_metadata(path.join("Contents/Info.plist")).ok()?;
        let mut names = vec![name_key(path.file_stem()?.to_str()?)];
        for key in ["CFBundleName", "CFBundleDisplayName"] {
            names.extend(text(&dictionary, key).map(|name| name_key(&name)));
        }
        Some(Self {
            names,
            bundle_id: bundle_id(&dictionary),
            version: text(&dictionary, "CFBundleShortVersionString")
                .or_else(|| text(&dictionary, "CFBundleVersion"))
                .filter(|version| is_version(version)),
            since: (meta.ctime(), meta.ctime_nsec()),
            path: path.into(),
        })
    }

    fn is_apples(&self) -> bool {
        self.bundle_id.as_deref().is_some_and(|id| id.to_lowercase().starts_with("com.apple."))
    }

    fn shown(&self) -> String {
        with_version(&self.path.display().to_string(), self.version.as_deref())
    }
}

fn with_version(name: &str, version: Option<&str>) -> String {
    version.map_or_else(|| name.into(), |version| format!("{name} {version}"))
}

/// What is known about a file apart from its content.
pub struct Origin {
    /// It has the mark of a download.
    pub is_download: bool,
    /// When it came to this disk, in seconds and nanoseconds.
    pub since: Option<(i64, i64)>,
}

pub struct OnThisMac {
    apps: Vec<App>,
    receipts: Vec<PathBuf>,
    /// Version and build.
    system: Option<(String, Option<String>)>,
}

impl OnThisMac {
    pub fn look(places: &InstalledPlaces) -> Self {
        // A folder that cannot be read only leads to fewer matches.
        let (bundles, _) = find_apps(&places.app_folders);
        let system = match read(&places.system_version, MAX_CONFIG) {
            Ok(Value::Dictionary(info)) => text(&info, "ProductVersion")
                .map(|version| (version, text(&info, "ProductBuildVersion"))),
            _ => None,
        };
        Self {
            apps: bundles.iter().filter_map(|path| App::read(path)).collect(),
            receipts: places.receipts.clone(),
            system,
        }
    }

    pub fn has(&self, contents: &Contents, origin: &Origin) -> Installed {
        match contents {
            Contents::Apps { other: Some(other), .. } => {
                unknown(format!("it also holds {other}, which may be yours"))
            }
            Contents::Apps { apps, other: None } => all(apps.iter().map(|app| self.app(app))),
            Contents::Package(components) => all(components.iter().map(|c| self.component(c))),
            Contents::Named(name) => self.named(name, origin),
            Contents::System { name, version, build, for_mac } => {
                self.runs(&with_version(name, Some(version)), version, build.as_deref(), *for_mac)
            }
            Contents::OwnImage => unknown(
                "it is not a finished disk image: it can be written to, needs a password or is \
                 damaged. It may hold your own files",
            ),
            Contents::Unclear(why) => unknown(why.clone()),
            Contents::NotAnInstaller => unknown("it is not an installer"),
        }
    }

    fn app(&self, wanted: &Product) -> Installed {
        let what = with_version(&wanted.name, wanted.version.as_deref());
        let Some(id) = &wanted.bundle_id else {
            return unknown(format!("{} does not say which app it is", wanted.name));
        };
        let same = |app: &&App| app.bundle_id.as_ref().is_some_and(|b| b.eq_ignore_ascii_case(id));
        // The newest, if there are several.
        let found = self.apps.iter().filter(same).max_by(|a, b| {
            compare(a.version.as_deref().unwrap_or(""), b.version.as_deref().unwrap_or(""))
        });
        match found {
            Some(app) => judge(
                app.shown(),
                app.version.as_deref(),
                wanted.version.as_deref(),
                Basis::BundleId,
            ),
            None => Installed::No { what },
        }
    }

    fn component(&self, wanted: &Component) -> Installed {
        // The note stays when the app goes, and does not know about updates since then.
        if !wanted.apps.is_empty() {
            return all(wanted.apps.iter().map(|app| self.app(app)));
        }
        let receipt = self.receipts.iter().find_map(|folder| {
            let file = folder.join(format!("{}.plist", wanted.id));
            match read(&file, MAX_CONFIG) {
                Ok(Value::Dictionary(receipt)) => Some(receipt),
                _ => None,
            }
        });
        match receipt {
            Some(receipt) => {
                let version = text(&receipt, "PackageVersion").filter(|v| is_version(v));
                let what = format!("package {}", with_version(&wanted.id, version.as_deref()));
                judge(what, version.as_deref(), wanted.version.as_deref(), Basis::Receipt)
            }
            None => Installed::No { what: with_version(&wanted.id, wanted.version.as_deref()) },
        }
    }

    /// The weakest way to know, so it asks for more: the file is a download, the app is not
    /// one of Apple's, whose names people use for their own things, and the installed one is
    /// not older.
    fn named(&self, name: &Name, origin: &Origin) -> Installed {
        if name.key.is_empty() {
            return unknown("its name does not say what it is");
        }
        let Some(app) = self.apps.iter().find(|app| app.names.contains(&name.key)) else {
            // The name can be written in many ways.
            return unknown("no installed app has its name");
        };
        let shown = app.shown();
        if name.is_test {
            return unknown(format!("it is a test version, and {shown} is installed"));
        }
        if app.is_apples() && !is_developer_tool(app) {
            return unknown(format!("{shown} has the same name, but comes with macOS"));
        }
        if !origin.is_download {
            return unknown(format!(
                "{shown} has the same name, but nothing marks it as a download"
            ));
        }
        if name.version.is_some() {
            return judge(shown, app.version.as_deref(), name.version.as_deref(), Basis::Name);
        }
        match origin.since {
            Some(since) if app.since >= since => Installed::Yes { what: shown, basis: Basis::Name },
            _ => unknown(format!("it may be newer than {shown}, which was there before")),
        }
    }

    fn runs(&self, what: &str, version: &str, build: Option<&str>, for_mac: bool) -> Installed {
        if !for_mac {
            return unknown(format!("{what} is for another device"));
        }
        let Some((running, running_build)) = &self.system else {
            return unknown("cannot tell which macOS this is");
        };
        let is_same_build = match (build, running_build) {
            (Some(build), Some(running)) => build == running,
            _ => true,
        };
        if compare(running, version) == Ordering::Equal && is_same_build {
            Installed::Yes { what: what.into(), basis: Basis::System }
        } else {
            // An older one is not of no use: somebody may want to go back.
            Installed::No { what: what.into() }
        }
    }
}

/// Xcode comes from Apple, but as a download.
fn is_developer_tool(app: &App) -> bool {
    app.bundle_id.as_deref().is_some_and(|id| id.eq_ignore_ascii_case("com.apple.dt.Xcode"))
}

fn judge(what: String, installed: Option<&str>, wanted: Option<&str>, basis: Basis) -> Installed {
    match (installed, wanted) {
        (Some(installed), Some(wanted)) if compare(installed, wanted) == Ordering::Less => {
            Installed::Older { what }
        }
        (Some(_), Some(_)) => Installed::Yes { what, basis },
        _ => unknown(format!("cannot compare its version with {what}")),
    }
}

/// The least certain answer counts for all, and the first one names itself.
fn all(answers: impl Iterator<Item = Installed>) -> Installed {
    let certainty = |answer: &Installed| match answer {
        Installed::No { .. } => 0,
        Installed::Older { .. } => 1,
        Installed::Unknown { .. } => 2,
        Installed::Yes { .. } => 3,
    };
    answers.min_by_key(certainty).unwrap_or_else(|| unknown("it does not say what it installs"))
}
