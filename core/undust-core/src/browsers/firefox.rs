//! Firefox keeps a list of its add-ons in each profile.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use serde_json::Value;

use super::{
    Browser, BrowserPlaces, Extension, Found, Origin, Sizer, TraceKind,
    chromium::{read_json, text},
    collect,
};
use crate::{
    audit::plist::{ReadError, read_bytes},
    measure::list,
};

const MAX_LIST: u64 = 64 << 20;

/// Installed for this profile. Everything else is part of Firefox or for the whole Mac.
const PARTS_OF_FIREFOX: [&str; 4] =
    ["app-builtin", "app-builtin-addons", "app-system-defaults", "app-system-addons"];

pub fn profiles(places: &BrowserPlaces) -> Result<Vec<(String, PathBuf)>, ReadError> {
    let folders = list(&places.support().join("Firefox/Profiles"))?;
    let named = folders.into_iter().filter(|path| path.is_dir()).filter_map(|path| {
        // `x8f3kq1z.default-release`
        let folder = path.file_name()?.to_str()?;
        let name = folder.split_once('.').map_or(folder, |(_, name)| name);
        Some((name.to_string(), path.clone()))
    });
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for (name, path) in named {
        let taken = found.iter().any(|(other, _)| *other == name);
        let folder = || path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        found.push((if taken { folder() } else { name }, path));
    }
    Ok(found)
}

pub fn extensions(places: &BrowserPlaces, browser: &Browser) -> Found {
    let profiles = match profiles(places) {
        Err(ReadError::Missing) => return Ok(None),
        profiles => profiles?,
    };
    let mut sizer = places.sizer();
    Ok(Some(collect(profiles.into_iter().map(|(name, path)| {
        let found = match profile(browser, &name, &path, &mut sizer) {
            // A profile that was never started.
            Err(ReadError::Missing) => Ok(Vec::new()),
            found => found,
        };
        (name, found)
    }))))
}

fn profile(
    browser: &Browser,
    name: &str,
    path: &Path,
    sizer: &mut Sizer,
) -> Result<Vec<Extension>, ReadError> {
    #[derive(Deserialize)]
    struct List {
        addons: Vec<Value>,
    }
    let list: List = read_json(&path.join("extensions.json"), MAX_LIST)?;
    let ids = storage_ids(path);
    let databases = crate::measure::list(&path.join("storage/default")).unwrap_or_default();
    let mut found = Vec::new();
    for addon in &list.addons {
        let Some(mut extension) = extension(browser, name, path, addon) else { continue };
        let id = extension.id.clone();
        let mut stored = Vec::new();
        // The id goes into a path.
        if !id.contains('/') && id != ".." {
            stored.push(path.join("browser-extension-data").join(&id));
        }
        if let Some(uuid) = ids.get(&id) {
            let start = format!("moz-extension+++{uuid}");
            stored.extend(databases.iter().filter(|p| is_of(p, &start)).cloned());
        }
        let (stored, all_stored) = sizer.add(stored);
        let (program, all_program) = sizer.add(extension.path.clone());
        extension.stored_bytes = stored;
        extension.program_bytes = program;
        extension.complete = all_stored && all_program;
        found.push(extension);
    }
    Ok(found)
}

/// `moz-extension+++<uuid>`, or with `^userContextId=...` after it.
fn is_of(path: &Path, start: &str) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.strip_prefix(start).is_some_and(|rest| rest.is_empty() || rest.starts_with('^'))
}

fn extension(browser: &Browser, profile: &str, folder: &Path, addon: &Value) -> Option<Extension> {
    let location = text(addon, "location").unwrap_or_default();
    if text(addon, "type")? != "extension" || PARTS_OF_FIREFOX.contains(&location.as_str()) {
        return None;
    }
    let mut extension = Extension::new(browser, Some(profile), &text(addon, "id")?);
    let locale = addon.get("defaultLocale");
    if let Some(name) = locale.and_then(|locale| text(locale, "name")) {
        extension.name = name;
    }
    extension.version = text(addon, "version");
    extension.enabled = addon.get("active").and_then(Value::as_bool);
    let source = addon.get("installTelemetryInfo").and_then(|info| text(info, "source"));
    extension.origin = if source.as_deref() == Some("enterprise-policy") {
        Origin::Policy
    } else if location == "app-temporary" {
        Origin::File
    } else if location != "app-profile"
        || addon.get("foreignInstall").and_then(Value::as_bool) == Some(true)
    {
        Origin::OtherProgram
    } else {
        match source.as_deref() {
            Some("amo" | "disco" | "about:addons") => Origin::Store,
            Some("file-url" | "about:debugging") => Origin::File,
            // From other websites, too. Mozilla has signed it all the same.
            _ => Origin::Unknown,
        }
    };
    let granted = |key: &str| {
        let granted = addon.get(key);
        ["permissions", "origins"]
            .iter()
            .filter_map(|list| granted?.get(list)?.as_array())
            .flatten()
            .filter_map(|item| item.as_str().map(String::from))
            .collect::<Vec<_>>()
    };
    extension.grant(granted("userPermissions"));
    // Only what is in the profile. Others can be anywhere.
    extension.path = addon
        .get("path")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .filter(|path| path.parent() == Some(&folder.join("extensions")));
    Some(extension)
}

/// Firefox stores the data of an add-on under a random number, which is in `prefs.js`.
/// Nothing else of that file is kept.
fn storage_ids(profile: &Path) -> HashMap<String, String> {
    const START: &str = "user_pref(\"extensions.webextensions.uuids\", ";
    let read = || -> Option<HashMap<String, String>> {
        let bytes = read_bytes(&profile.join("prefs.js"), MAX_LIST).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let value = text.lines().find_map(|line| line.strip_prefix(START))?;
        let json: String = serde_json::from_str(value.trim_end().strip_suffix(");")?).ok()?;
        serde_json::from_str(&json).ok()
    };
    read().unwrap_or_default()
}

pub fn traces(places: &BrowserPlaces) -> Vec<(Option<String>, TraceKind, PathBuf)> {
    let mut found = Vec::new();
    for (name, path) in profiles(places).unwrap_or_default() {
        // It holds the bookmarks too.
        found.push((Some(name.clone()), TraceKind::History, path.join("places.sqlite")));
        found.push((Some(name), TraceKind::Cookies, path.join("cookies.sqlite")));
    }
    found
}
