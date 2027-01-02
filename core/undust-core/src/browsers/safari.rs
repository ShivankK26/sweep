//! Safari's extensions are parts of installed apps. Safari only notes which are on.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use plist::{Dictionary, Value};

use super::{
    Browser, BrowserPlaces, Extension, Found, Origin, TraceKind,
    chromium::{declared, name, read_json},
};
use crate::{
    audit::plist::{MAX_CONFIG, ReadError, read},
    measure::list,
    uninstall::{
        apps::{bundle_id, info},
        find_apps,
    },
};

const MAX_MANIFEST: u64 = 4 << 20;

const WEB_EXTENSION: &str = "com.apple.Safari.web-extension";
const KINDS: [&str; 3] =
    [WEB_EXTENSION, "com.apple.Safari.extension", "com.apple.Safari.content-blocker"];

/// Where Safari notes which extensions are on. Newer versions use the first folder.
const NOTES: [&str; 2] =
    ["Library/Containers/com.apple.Safari/Data/Library/Safari", "Library/Safari"];

pub fn extensions(places: &BrowserPlaces, browser: &Browser) -> Found {
    let (apps, _) = find_apps(&places.applications);
    let (states, problem) = states(places);
    let mut sizer = places.sizer();
    let mut found = Vec::new();
    for app in &apps {
        for bundle in list(&app.join("Contents/PlugIns")).unwrap_or_default() {
            let Some(mut extension) = extension(browser, app, &bundle) else { continue };
            extension.enabled = states.get(&extension.id).copied();
            let (bytes, complete) = sizer.add([bundle]);
            (extension.program_bytes, extension.complete) = (bytes, complete);
            found.push(extension);
        }
    }
    if found.is_empty() && !cfg!(target_os = "macos") {
        return Ok(None);
    }
    Ok(Some((found, problem)))
}

fn extension(browser: &Browser, app: &Path, bundle: &Path) -> Option<Extension> {
    if bundle.extension()? != "appex" {
        return None;
    }
    let info = info(bundle)?;
    let settings = info.get("NSExtension")?.as_dictionary()?;
    let kind = settings.get("NSExtensionPointIdentifier")?.as_string()?;
    if !KINDS.contains(&kind) {
        return None;
    }
    let mut extension = Extension::new(browser, None, &bundle_id(&info)?);
    let text = |key: &str| Some(info.get(key)?.as_string()?.trim().to_string());
    let app_name = app.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    extension.name = text("CFBundleDisplayName")
        .or_else(|| text("CFBundleName"))
        .filter(|name| !name.is_empty())
        .unwrap_or(app_name);
    extension.version = text("CFBundleShortVersionString");
    extension.origin = Origin::Store;
    extension.path = Some(app.into());
    let resources = bundle.join("Contents/Resources");
    let manifest = (kind == WEB_EXTENSION)
        .then(|| {
            read_json::<serde_json::Value>(&resources.join("manifest.json"), MAX_MANIFEST).ok()
        })
        .flatten();
    if let Some(manifest) = manifest {
        if let Some(name) = name(&manifest, Some(&resources)) {
            extension.name = name;
        }
        extension.changes_browser =
            manifest.get("chrome_url_overrides").is_some_and(serde_json::Value::is_object);
        extension.grant(declared(&manifest));
    } else {
        extension.grant(website_access(settings));
    }
    Some(extension)
}

/// The older kind of extension names its sites in its settings. A content blocker gives
/// Safari a list and sees nothing itself.
fn website_access(settings: &Dictionary) -> Vec<String> {
    let access = settings.get("SFSafariWebsiteAccess").and_then(Value::as_dictionary);
    let Some(access) = access else { return Vec::new() };
    match access.get("Level").and_then(Value::as_string) {
        Some("All") => vec!["<all_urls>".into()],
        Some("Some") => {
            let sites = access.get("Allowed Domains").and_then(Value::as_array);
            let sites = sites.into_iter().flatten().filter_map(Value::as_string);
            sites.map(|site| format!("*://{site}/*")).collect()
        }
        _ => Vec::new(),
    }
}

/// Which extensions are on, by bundle id, and why that is not known for all.
fn states(places: &BrowserPlaces) -> (HashMap<String, bool>, Option<String>) {
    let mut states = HashMap::new();
    let mut problem = None;
    for folder in NOTES.iter().rev().map(|folder| places.home.join(folder)) {
        if places.is_off_limits(&folder) {
            problem = Some(ReadError::NoAccess);
            continue;
        }
        for file in ["AppExtensions/Extensions.plist", "WebExtensions/Extensions.plist"] {
            match read(&folder.join(file), MAX_CONFIG) {
                Ok(Value::Dictionary(notes)) => {
                    states.extend(notes.iter().filter_map(|(key, note)| {
                        // "com.example.extension (TEAMID1234)"
                        let id = key.split(" (").next()?.to_string();
                        Some((id, note.as_dictionary()?.get("Enabled")?.as_boolean()?))
                    }));
                }
                Ok(_) => problem = Some(ReadError::Malformed("not a list".into())),
                Err(ReadError::Missing) => {}
                Err(e) => problem = Some(e),
            }
        }
    }
    let problem = problem.map(|why| {
        let why = match why {
            ReadError::NoAccess => "that needs Full Disk Access".into(),
            why => why.to_string(),
        };
        format!("Undust cannot see which extensions are on: {why}")
    });
    (states, problem)
}

pub fn traces(places: &BrowserPlaces) -> Vec<(Option<String>, TraceKind, PathBuf)> {
    let home = &places.home;
    vec![
        (None, TraceKind::History, home.join("Library/Safari/History.db")),
        (
            None,
            TraceKind::Cookies,
            home.join(
                "Library/Containers/com.apple.Safari/Data/Library/Cookies/Cookies.binarycookies",
            ),
        ),
    ]
}
