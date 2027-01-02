//! Reads Homebrew's public list of all apps it knows.
//!
//! Undust downloads the whole list, about 2 MB, and searches it on this Mac. So Homebrew
//! does not learn which apps are installed.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

use serde::Deserialize;
use serde_json::value::RawValue;

use super::{
    Installed,
    appcast::is_page,
    version::{is_newer, is_version},
};
use crate::{guard::fold, measure::list};

pub const LIST: &str = "https://formulae.brew.sh/api/cask.json";
/// It has 20 MB today.
pub const MAX_LIST: u64 = 100 << 20;

/// Where Homebrew notes what it installed.
pub const CASKROOMS: [&str; 2] = ["/opt/homebrew/Caskroom", "/usr/local/Caskroom"];

#[derive(Deserialize)]
struct Entry<'a> {
    token: String,
    version: String,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(borrow)]
    artifacts: &'a RawValue,
    #[serde(default)]
    depends_on: Option<Dependencies>,
    #[serde(default)]
    disabled: Option<bool>,
}

#[derive(Default, Deserialize)]
struct Dependencies {
    /// `{">=": ["14"]}`
    #[serde(default)]
    macos: Option<serde_json::Value>,
}

/// An app in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cask {
    pub token: String,
    pub version: String,
    pub homepage: Option<String>,
    /// Homebrew installed it, so it can also update it.
    pub is_managed: bool,
    /// The list mentions the bundle id of the app, not only its name.
    pub is_certain: bool,
}

/// The entries for some installed apps, by the path of the app.
#[derive(Debug, Default)]
pub struct Casks(HashMap<PathBuf, Cask>);

impl Casks {
    pub fn get(&self, app: &Path) -> Option<&Cask> {
        self.0.get(app)
    }

    /// Finds `apps` in the list. `tokens` is what Homebrew installed here.
    pub fn find(
        list: &[u8],
        apps: &[&Installed],
        tokens: &HashSet<String>,
        macos: Option<&str>,
    ) -> Result<Self, serde_json::Error> {
        let mut by_file: BTreeMap<String, Vec<&Installed>> = BTreeMap::new();
        for app in apps {
            let Some(file) = app.path.file_name().and_then(|name| name.to_str()) else { continue };
            by_file.entry(fold(file)).or_default().push(app);
        }
        let mut found = Self::default();
        // Entry by entry, because one odd entry must not hide all others.
        for entry in serde_json::from_slice::<Vec<&RawValue>>(list)? {
            let Ok(entry) = serde_json::from_str::<Entry>(entry.get()) else { continue };
            // "3.7.10,249122" has the build after the comma.
            let version = entry.version.split(',').next().unwrap_or_default();
            if entry.disabled == Some(true) || !is_token(&entry.token) || !is_version(version) {
                continue;
            }
            if !runs_on(entry.depends_on.as_ref(), macos) {
                continue;
            }
            for file in app_files(entry.artifacts) {
                for app in by_file.get(&fold(&file)).into_iter().flatten() {
                    let cask = Cask {
                        token: entry.token.clone(),
                        version: version.into(),
                        homepage: entry.homepage.clone().filter(|url| is_page(url)),
                        is_managed: tokens.contains(&entry.token),
                        is_certain: app
                            .bundle_id
                            .as_deref()
                            .is_some_and(|id| mentions(entry.artifacts.get(), id)),
                    };
                    let best = found.0.get(&app.path);
                    if cask.is_usable() && best.is_none_or(|best| cask.rank() > best.rank()) {
                        found.0.insert(app.path.clone(), cask);
                    }
                }
            }
        }
        Ok(found)
    }
}

impl Cask {
    /// Two apps can have the same name. Then the version of one says nothing about the
    /// other.
    fn is_usable(&self) -> bool {
        self.is_managed || self.is_certain
    }

    /// `firefox` comes before `firefox@beta`, unless that is what is installed.
    fn rank(&self) -> (bool, bool, bool) {
        (self.is_managed, !self.token.contains('@'), self.is_certain)
    }

    pub fn upgrade_command(&self) -> Option<String> {
        self.is_managed.then(|| format!("brew upgrade --cask {}", self.token))
    }
}

/// Goes into a command that people paste.
pub fn is_token(token: &str) -> bool {
    token.len() <= 100
        && token.starts_with(|c: char| c.is_ascii_alphanumeric())
        && token.bytes().all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b))
}

/// The names under which the app ends up in the applications folder.
fn app_files(artifacts: &RawValue) -> Vec<String> {
    // Most entries are about something else, and reading them all is slow.
    if !artifacts.get().contains("\"app\"") {
        return Vec::new();
    }
    let Ok(artifacts) = serde_json::from_str::<Vec<serde_json::Value>>(artifacts.get()) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for app in artifacts.iter().filter_map(|artifact| artifact.get("app")?.as_array()) {
        // `["Source.app", {"target": "Name.app"}]`
        let target = app.iter().find_map(|part| part.get("target")?.as_str());
        let name =
            target.or_else(|| app.first()?.as_str()).and_then(|path| path.rsplit('/').next());
        files.extend(name.map(String::from));
    }
    files
}

/// Whether the text contains this bundle id, and not only a longer one.
fn mentions(text: &str, id: &str) -> bool {
    let (text, id) = (text.to_ascii_lowercase(), id.to_ascii_lowercase());
    let is_id = |b: &u8| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_';
    text.match_indices(&id).any(|(start, _)| {
        let after = &text.as_bytes()[start + id.len()..];
        let before = &text.as_bytes()[..start];
        let ends = !after.first().is_some_and(is_id)
            // `com.example.app.helper` is another one, `com.example.app.plist` is not.
            && (after.first() != Some(&b'.')
                || [".plist", ".sfl", ".savedstate", ".binarycookies"]
                    .iter()
                    .any(|end| after.starts_with(end.as_bytes())));
        ends && !before.last().is_some_and(|b| is_id(b) || *b == b'.')
    })
}

fn runs_on(needs: Option<&Dependencies>, macos: Option<&str>) -> bool {
    let (Some(needs), Some(mac)) = (needs.and_then(|needs| needs.macos.as_ref()), macos) else {
        return true;
    };
    let min = needs.get(">=").and_then(|versions| versions.get(0)).and_then(|v| v.as_str());
    min.is_none_or(|min| !is_newer(min, mac))
}

/// What Homebrew installed here. Reads folder names only, and starts nothing.
pub fn installed_tokens(caskrooms: &[PathBuf]) -> HashSet<String> {
    caskrooms
        .iter()
        .filter_map(|folder| list(folder).ok())
        .flatten()
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_string()))
        .filter(|token| is_token(token))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(path: &str, id: &str) -> Installed {
        Installed { path: path.into(), bundle_id: Some(id.into()), ..Installed::default() }
    }

    fn find(list: &str, app: &Installed, tokens: &[&str]) -> Option<Cask> {
        let tokens = tokens.iter().map(ToString::to_string).collect();
        let casks = Casks::find(list.as_bytes(), &[app], &tokens, Some("14.5")).unwrap();
        casks.get(&app.path).cloned()
    }

    const NOTES: &str = r#"[
        {"token": "odd", "version": 7},
        {"token": "notes", "version": "2.1,300", "homepage": "https://notes.example/",
         "depends_on": {"macos": {">=": ["14"]}}, "disabled": false, "artifacts": [
            {"uninstall": [{"quit": "com.example.notes"}]}, {"app": ["Notes.app"]}]},
        {"token": "notes@beta", "version": "3.0b1", "homepage": "https://notes.example/",
         "artifacts": [{"app": ["Notes.app"]}, {"zap": [{"trash":
            "~/Library/Preferences/com.example.notes.plist"}]}]},
        {"token": "notes-next", "version": "9", "depends_on": {"macos": {">=": ["26"]}},
         "artifacts": [{"app": ["Notes.app"]}, {"uninstall": [{"quit": "com.example.notes"}]}]}
    ]"#;

    #[test]
    fn an_app_is_found_by_its_file_and_its_id() {
        let notes = app("/Applications/Notes.app", "com.example.Notes");
        let cask = find(NOTES, &notes, &[]).unwrap();
        assert_eq!((cask.token.as_str(), cask.version.as_str()), ("notes", "2.1"));
        assert_eq!(cask.upgrade_command(), None);

        let cask = find(NOTES, &notes, &["notes@beta"]).unwrap();
        assert_eq!(cask.upgrade_command().unwrap(), "brew upgrade --cask notes@beta");
    }

    #[test]
    fn another_app_of_the_same_name_is_not_taken_for_it() {
        for id in ["org.other.notes", "com.example.note", "example.notes", "com.example"] {
            assert_eq!(find(NOTES, &app("/Applications/Notes.app", id), &[]), None, "{id}");
        }
        assert_eq!(find(NOTES, &app("/Applications/Other.app", "com.example.notes"), &[]), None);
    }

    #[test]
    fn renamed_apps_are_found_under_the_new_name() {
        let list = r#"[{"token": "thorium", "version": "1", "artifacts": [
            {"app": ["Thorium.app", {"target": "Thorium Browser.app"}]},
            {"uninstall": [{"quit": "org.thorium"}]}]}]"#;
        assert!(
            find(list, &app("/Applications/Thorium Browser.app", "org.thorium"), &[]).is_some()
        );
        assert!(find(list, &app("/Applications/Thorium.app", "org.thorium"), &[]).is_none());
    }

    #[test]
    fn a_token_that_is_not_safe_to_paste_is_ignored() {
        for token in ["x; rm -rf ~", "--force", "$(id)", "", "a b"] {
            assert!(!is_token(token), "{token}");
        }
        assert!(is_token("font-0xproto") && is_token("1password@7.beta"));
        assert!(Casks::find(b"<html>", &[], &HashSet::new(), None).is_err());
    }
}
