//! Which apps are installed, and what they call themselves.

use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
};

use plist::{Dictionary, Value};
use serde::Serialize;

use super::matcher::is_apple;
use crate::{
    PathGuard,
    audit::{
        SignatureProbe, Trust,
        plist::{MAX_CONFIG, read},
    },
    lens::trash::needs_admin,
    measure::{list, reason_for},
    scan::UnmeasuredReason,
};

/// How deep below an applications folder apps are found:
/// `/Applications/Maker/Suite/App.app`.
const MAX_DEPTH: usize = 2;

/// Where bundles inside an app are that have files of their own.
const HELPER_FOLDERS: &[&str] = &[
    "Contents/Extensions",
    "Contents/Frameworks",
    "Contents/Helpers",
    "Contents/Library/LoginItems",
    "Contents/PlugIns",
    "Contents/XPCServices",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct App {
    pub path: PathBuf,
    /// As Finder shows it.
    pub name: String,
    /// `None` if the app has none or it makes no sense.
    pub bundle_id: Option<String>,
    pub version: Option<String>,
    /// Only when Apple vouches for it.
    pub team_id: Option<String>,
    /// Why Undust cannot uninstall it.
    pub blocked: Option<Blocked>,
    /// All its names, for finding files that carry only a name.
    #[serde(skip)]
    pub(super) names: Vec<String>,
    /// Ids of helpers and extensions inside that begin with the app's own id.
    #[serde(skip)]
    pub(super) helper_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum Blocked {
    #[error("it is made by Apple, and Undust leaves Apple's apps alone")]
    Apple,
    #[error("refused by the path guard: {0}")]
    Guard(String),
    #[error(
        "it belongs to the system, so removing it needs administrator rights. Undust cannot do \
         that yet. Finder can: move it to the Trash there, then come back for its leftovers"
    )]
    NeedsAdmin,
}

/// A place that could not be looked into. Never the same as "nothing there".
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Gap {
    pub path: PathBuf,
    pub problem: String,
}

impl Gap {
    pub(super) fn new(path: &Path, error: &io::Error) -> Self {
        Self::because(path, reason_for(error))
    }

    pub(super) fn because(path: &Path, reason: UnmeasuredReason) -> Self {
        Self { path: path.into(), problem: reason.label().into() }
    }
}

/// The bundles of all apps in these folders. Links are not followed.
pub(crate) fn find_apps(folders: &[PathBuf]) -> (Vec<PathBuf>, Vec<Gap>) {
    let mut bundles = Vec::new();
    let mut gaps = Vec::new();
    for folder in folders {
        find(folder, MAX_DEPTH, &mut bundles, &mut gaps);
    }
    (bundles, gaps)
}

/// All apps in these folders, by name. Links are not followed.
pub(super) fn installed(
    folders: &[PathBuf],
    guard: &PathGuard,
    signatures: &(dyn SignatureProbe + Sync),
) -> (Vec<App>, Vec<Gap>) {
    let (bundles, gaps) = find_apps(folders);
    // Checking a signature reads the whole program.
    let threads = thread::available_parallelism().map_or(1, usize::from).min(8);
    let size = bundles.len().div_ceil(threads).max(1);
    let mut apps: Vec<App> = thread::scope(|scope| {
        let parts: Vec<_> = bundles
            .chunks(size)
            .map(|part| {
                scope.spawn(move || -> Vec<App> {
                    part.iter().filter_map(|path| App::read(path, guard, signatures)).collect()
                })
            })
            .collect();
        parts.into_iter().flat_map(|part| part.join().expect("no panic")).collect()
    });
    apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.path.clone()));
    (apps, gaps)
}

fn find(folder: &Path, depth: usize, out: &mut Vec<PathBuf>, gaps: &mut Vec<Gap>) {
    let children = match list(folder) {
        Ok(children) => children,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => return gaps.push(Gap::new(folder, &e)),
    };
    for path in children {
        let hidden = path.file_name().is_none_or(|name| name.to_string_lossy().starts_with('.'));
        if hidden || !fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        if is_app(&path) {
            out.push(path);
        } else if depth > 0 {
            find(&path, depth - 1, out, gaps);
        }
    }
}

fn is_app(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

impl App {
    /// `None` if the path is not valid text. Such an app cannot be guarded.
    fn read(
        path: &Path,
        guard: &PathGuard,
        signatures: &(dyn SignatureProbe + Sync),
    ) -> Option<Self> {
        path.to_str()?;
        let name = path.file_stem()?.to_str()?.to_string();
        let info = info(path).unwrap_or_default();
        let bundle_id = bundle_id(&info);
        let signature = signatures.check(path);

        let mut names = vec![name.clone()];
        for key in ["CFBundleName", "CFBundleDisplayName"] {
            names.extend(text(&info, key).filter(|other| !names.contains(other)));
        }
        let mut blocked = blocked(path, guard);
        if signature.trust == Trust::Apple || bundle_id.as_deref().is_some_and(is_apple) {
            blocked = Some(Blocked::Apple);
        }
        Some(Self {
            path: path.into(),
            name,
            version: text(&info, "CFBundleShortVersionString")
                .or_else(|| text(&info, "CFBundleVersion")),
            team_id: signature.team_id,
            blocked,
            names,
            helper_ids: bundle_id.as_deref().map(|id| helper_ids(path, id)).unwrap_or_default(),
            bundle_id,
        })
    }
}

fn blocked(path: &Path, guard: &PathGuard) -> Option<Blocked> {
    match guard.admit(path) {
        Err(why) => Some(Blocked::Guard(why.to_string())),
        Ok(_) => needs_admin(path).then_some(Blocked::NeedsAdmin),
    }
}

pub(crate) fn info(bundle: &Path) -> Option<Dictionary> {
    match read(&bundle.join("Contents/Info.plist"), MAX_CONFIG) {
        Ok(Value::Dictionary(info)) => Some(info),
        _ => None,
    }
}

pub(crate) fn text(info: &Dictionary, key: &str) -> Option<String> {
    let text = info.get(key)?.as_string()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

pub(crate) fn bundle_id(info: &Dictionary) -> Option<String> {
    text(info, "CFBundleIdentifier").filter(|id| is_bundle_id(id))
}

/// Anyone can write anything into an app. An id such as `com` would match the
/// files of every other app.
pub(crate) fn is_bundle_id(text: &str) -> bool {
    text.len() <= 255
        && text.contains('.')
        && text.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

/// Ids of other makers are left out: many apps contain the same updater.
fn helper_ids(app: &Path, id: &str) -> Vec<String> {
    let mut ids: Vec<String> = HELPER_FOLDERS
        .iter()
        .filter_map(|folder| list(&app.join(folder)).ok())
        .flatten()
        .filter_map(|bundle| bundle_id(&info(&bundle)?))
        .filter(|helper| super::matcher::is_below(helper, id))
        .collect();
    ids.sort();
    ids.dedup();
    ids
}
