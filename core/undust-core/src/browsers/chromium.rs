//! Chrome and the browsers that are built on it.

use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use super::{Browser, BrowserPlaces, Extension, Found, Origin, Sizer, TraceKind, collect};
use crate::{
    audit::plist::{ReadError, read_bytes},
    measure::list,
};

/// The settings of a profile that was used for years have a few megabytes.
const MAX_SETTINGS: u64 = 64 << 20;
const MAX_MANIFEST: u64 = 4 << 20;

/// macOS and Windows sign some settings, and those are in the second file.
const SETTINGS: [&str; 2] = ["Preferences", "Secure Preferences"];

// From `extensions/common/manifest.h` in Chromium.
const INTERNAL: u64 = 1;
const OTHER_PROGRAM: [u64; 3] = [2, 3, 6];
const FROM_FOLDER: [u64; 2] = [4, 8];
const POLICY: [u64; 2] = [7, 9];
/// Parts of the browser.
const COMPONENT: [u64; 2] = [5, 10];

pub fn read_json<T: DeserializeOwned>(path: &Path, max: u64) -> Result<T, ReadError> {
    // Not the text of the error: it can quote the file.
    serde_json::from_slice(&read_bytes(path, max)?)
        .map_err(|_| ReadError::Malformed("not the expected JSON".into()))
}

pub fn extensions(places: &BrowserPlaces, browser: &Browser, folder: &str, scheme: &str) -> Found {
    let folder = places.support().join(folder);
    let profiles = match profiles(&folder) {
        Err(ReadError::Missing) => return Ok(None),
        profiles => profiles?,
    };
    let mut sizer = places.sizer();
    Ok(Some(collect(profiles.into_iter().map(|(name, path)| {
        let found = profile(browser, &name, &path, scheme, &mut sizer);
        (name, found)
    }))))
}

/// The folders with a profile, with the names that the user gave them.
pub fn profiles(folder: &Path) -> Result<Vec<(String, PathBuf)>, ReadError> {
    #[derive(Default, Deserialize)]
    struct LocalState {
        #[serde(default)]
        profile: Profiles,
    }
    #[derive(Default, Deserialize)]
    struct Profiles {
        #[serde(default)]
        info_cache: Map<String, Value>,
    }
    let children = list(folder)?;
    let state: LocalState =
        read_json(&folder.join("Local State"), MAX_SETTINGS).unwrap_or_default();
    let is_profile = |path: &PathBuf| SETTINGS.iter().any(|file| path.join(file).is_file());
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for path in children.into_iter().filter(is_profile) {
        let id = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // These two never have extensions of the user.
        if id == "System Profile" || id == "Guest Profile" {
            continue;
        }
        let named = state.profile.info_cache.get(&id).and_then(|info| text(info, "name"));
        let name = match named {
            // Two profiles may have the same name.
            Some(name) if found.iter().all(|(other, _)| *other != name) => name,
            _ => id,
        };
        found.push((name, path));
    }
    Ok(found)
}

fn profile(
    browser: &Browser,
    name: &str,
    path: &Path,
    scheme: &str,
    sizer: &mut Sizer,
) -> Result<Vec<Extension>, ReadError> {
    #[derive(Deserialize)]
    struct Settings {
        #[serde(default)]
        extensions: Extensions,
    }
    #[derive(Default, Deserialize)]
    struct Extensions {
        #[serde(default)]
        settings: BTreeMap<String, Value>,
    }
    let mut all = BTreeMap::new();
    for file in SETTINGS {
        match read_json::<Settings>(&path.join(file), MAX_SETTINGS) {
            Ok(settings) => all.extend(settings.extensions.settings),
            Err(ReadError::Missing) => {}
            Err(e) => return Err(e),
        }
    }
    let mut found = Vec::new();
    for (id, setting) in &all {
        if is_id(id)
            && let Some(mut extension) = extension(browser, name, path, id, setting)
        {
            extension.page = Some(format!("{scheme}://extensions/?id={id}"));
            measure(&mut extension, path, sizer);
            found.push(extension);
        }
    }
    Ok(found)
}

fn is_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// `None` for parts of the browser, and for notes about extensions that are gone.
fn extension(
    browser: &Browser,
    profile_name: &str,
    profile: &Path,
    id: &str,
    setting: &Value,
) -> Option<Extension> {
    let location = setting.get("location")?.as_u64()?;
    let state = setting.get("state").and_then(Value::as_u64);
    // 2 means that the user removed an extension which another program had added.
    if COMPONENT.contains(&location) || state == Some(2) {
        return None;
    }
    let is_folder = FROM_FOLDER.contains(&location);
    let installed = profile.join("Extensions").join(id);
    let version_folder = setting
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| Path::new(path).components().all(|c| matches!(c, Component::Normal(_))))
        .map(|path| profile.join("Extensions").join(path))
        // Not below its own folder means somebody else wrote this.
        .filter(|path| !is_folder && path.starts_with(&installed));
    let from_disk = version_folder
        .as_ref()
        .and_then(|folder| read_json::<Value>(&folder.join("manifest.json"), MAX_MANIFEST).ok());
    let manifest = from_disk.as_ref().or_else(|| setting.get("manifest"));
    if manifest.is_none() && !is_folder && !installed.exists() {
        return None;
    }

    let mut extension = Extension::new(browser, Some(profile_name), id);
    extension.enabled = Some(is_enabled(setting, state));
    extension.origin = if POLICY.contains(&location) {
        Origin::Policy
    } else if OTHER_PROGRAM.contains(&location) {
        Origin::OtherProgram
    } else if is_folder {
        Origin::File
    } else if location == INTERNAL {
        match setting.get("from_webstore").and_then(Value::as_bool) {
            Some(true) => Origin::Store,
            Some(false) => Origin::File,
            None => Origin::Unknown,
        }
    } else {
        Origin::Unknown
    };
    if is_folder {
        // It can be anywhere, such as in the user's documents. Undust does not look there.
        let folder = setting.get("path").and_then(Value::as_str).map(PathBuf::from);
        let name = folder.as_ref().and_then(|path| path.file_name());
        if let Some(name) = name {
            extension.name = name.to_string_lossy().into_owned();
        }
        extension.path = folder.filter(|path| path.is_absolute());
    } else {
        extension.path = Some(installed);
    }
    if let Some(manifest) = manifest {
        extension.version = text(manifest, "version");
        if let Some(name) = name(manifest, version_folder.as_deref()) {
            extension.name = name;
        }
        extension.changes_browser = ["chrome_settings_overrides", "chrome_url_overrides"]
            .iter()
            .any(|key| manifest.get(key).is_some_and(Value::is_object));
    }
    // What it may do now. The user can allow less than the manifest asks for.
    let active = setting.get("active_permissions").filter(|active| active.is_object());
    extension.grant(match (active, manifest) {
        (Some(active), _) => {
            strings(active, &["api", "manifest_permissions", "explicit_host", "scriptable_host"])
        }
        (None, Some(manifest)) => declared(manifest),
        (None, None) => Vec::new(),
    });
    Some(extension)
}

/// Newer versions only write down why an extension is off.
fn is_enabled(setting: &Value, state: Option<u64>) -> bool {
    let disabled = match setting.get("disable_reasons") {
        Some(Value::Number(reasons)) => reasons.as_u64() != Some(0),
        Some(Value::Array(reasons)) => !reasons.is_empty(),
        _ => false,
    };
    !disabled && state != Some(0)
}

pub fn text(value: &Value, key: &str) -> Option<String> {
    let text = value.get(key)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.chars().take(200).collect())
}

/// The texts in these lists. Some permissions are objects with settings.
fn strings(value: &Value, keys: &[&str]) -> Vec<String> {
    let lists = keys.iter().filter_map(|key| value.get(key)?.as_array());
    lists
        .flatten()
        .filter_map(|item| match item {
            Value::String(text) => Some(text.clone()),
            Value::Object(map) => map.keys().next().cloned(),
            _ => None,
        })
        .collect()
}

/// What the manifest of an extension asks for.
pub fn declared(manifest: &Value) -> Vec<String> {
    let mut all = strings(manifest, &["permissions", "host_permissions"]);
    let scripts = manifest.get("content_scripts").and_then(Value::as_array);
    all.extend(scripts.into_iter().flatten().flat_map(|script| strings(script, &["matches"])));
    all
}

/// The name in the manifest, or in its translations. `folder` holds the manifest.
pub fn name(manifest: &Value, folder: Option<&Path>) -> Option<String> {
    let name = text(manifest, "name")?;
    let Some(key) = name.strip_prefix("__MSG_").and_then(|name| name.strip_suffix("__")) else {
        return Some(name);
    };
    let locale = text(manifest, "default_locale")?;
    if !locale.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return None;
    }
    let file = folder?.join("_locales").join(locale).join("messages.json");
    let messages: Map<String, Value> = read_json(&file, MAX_MANIFEST).ok()?;
    let (_, message) = messages.iter().find(|(name, _)| name.eq_ignore_ascii_case(key))?;
    text(message, "message")
}

fn measure(extension: &mut Extension, profile: &Path, sizer: &mut Sizer) {
    let id = &extension.id;
    let (program, all_program) = sizer.add([profile.join("Extensions").join(id)]);
    let mut stored = vec![
        profile.join("Local Extension Settings").join(id),
        profile.join("Sync Extension Settings").join(id),
        profile.join("Managed Extension Settings").join(id),
        profile.join("Storage/ext").join(id),
    ];
    for end in ["leveldb", "blob"] {
        stored.push(profile.join(format!("IndexedDB/chrome-extension_{id}_0.indexeddb.{end}")));
    }
    let (stored, all_stored) = sizer.add(stored);
    extension.program_bytes = program;
    extension.stored_bytes = stored;
    extension.complete = all_program && all_stored;
}

pub fn traces(places: &BrowserPlaces, folder: &str) -> Vec<(Option<String>, TraceKind, PathBuf)> {
    let profiles = profiles(&places.support().join(folder)).unwrap_or_default();
    let mut found = Vec::new();
    for (name, path) in profiles {
        found.push((Some(name.clone()), TraceKind::History, path.join("History")));
        // Newer versions moved it.
        for cookies in ["Cookies", "Network/Cookies"] {
            found.push((Some(name.clone()), TraceKind::Cookies, path.join(cookies)));
        }
    }
    found
}
