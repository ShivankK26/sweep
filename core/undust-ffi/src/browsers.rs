//! Browser extensions for the Privacy screen, see [`undust_core::browsers`].

use std::path::Path;

use undust_core::{
    browsers::{BrowserPlaces, Extension, ExtensionReport, Origin, ProfileAccess, extensions},
    full_disk_access,
    uninstall::Places,
};

use crate::{EngineError, audit::AuditGap};

pub(crate) fn profile_access(allowed: bool) -> ProfileAccess {
    if allowed { ProfileAccess::Allowed } else { ProfileAccess::NotAllowed }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BrowserExtension {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    /// `None` if the browser does not say.
    pub enabled: Option<bool>,
    /// Where it came from, in a few words.
    pub origin: String,
    /// Not added by the user in the browser, or from no store.
    pub needs_a_look: bool,
    /// Installed by a policy, so the browser does not let the user remove it.
    pub managed: bool,
    /// What it may do, in plain words, the most powerful first.
    pub access: Vec<String>,
    /// The names of its permissions.
    pub permissions: Vec<String>,
    /// The sites it may work on, as patterns. Empty if that is all of them.
    pub sites: Vec<String>,
    /// The program and what it stored.
    pub allocated_bytes: u64,
    /// `false` if parts could not be measured, so the real size is larger.
    pub complete: bool,
    /// What to show in Finder.
    pub path: Option<String>,
    /// The page of the browser about it.
    pub page: Option<String>,
}

/// The extensions of one profile.
#[derive(Clone, Debug, uniffi::Record)]
pub struct BrowserProfile {
    pub browser: String,
    /// The bundle id of the browser.
    pub browser_id: String,
    /// `None` for Safari.
    pub profile: Option<String>,
    /// By name.
    pub extensions: Vec<BrowserExtension>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BrowserExtensionList {
    /// `false` without the consent. Then the list says nothing.
    pub checked: bool,
    pub profiles: Vec<BrowserProfile>,
    /// What could not be read. Show this.
    pub gaps: Vec<AuditGap>,
}

/// Lists browser extensions. Reads nothing unless the user allowed Undust to read browser
/// profiles.
#[uniffi::export]
pub fn browser_extensions(
    home: String,
    may_read_browser_profiles: bool,
) -> Result<BrowserExtensionList, EngineError> {
    let guard = crate::guard(Path::new(&home))?;
    let home = guard.home();
    let places = BrowserPlaces::new(home, Places::new(home).applications, full_disk_access(home));
    Ok(list(extensions(&places, profile_access(may_read_browser_profiles))))
}

fn list(report: ExtensionReport) -> BrowserExtensionList {
    let mut profiles: Vec<BrowserProfile> = Vec::new();
    for extension in report.extensions {
        let (browser, profile) = (extension.browser.clone(), extension.profile.clone());
        if profiles.last().is_none_or(|last| (&last.browser, &last.profile) != (&browser, &profile))
        {
            let browser_id = extension.browser_id.clone();
            profiles.push(BrowserProfile { browser, browser_id, profile, extensions: Vec::new() });
        }
        if let Some(last) = profiles.last_mut() {
            last.extensions.push(extension.into());
        }
    }
    let gaps = report.coverage.into_iter();
    BrowserExtensionList {
        checked: report.checked,
        profiles,
        gaps: gaps.filter_map(|c| Some(AuditGap { what: c.what, problem: c.problem? })).collect(),
    }
}

impl From<Extension> for BrowserExtension {
    fn from(extension: Extension) -> Self {
        let mut access = extension.access;
        if extension.changes_browser {
            access.push("Change the search engine, the start page or new tabs".into());
        }
        Self {
            id: extension.id,
            name: extension.name,
            version: extension.version,
            enabled: extension.enabled,
            origin: extension.origin.label().into(),
            needs_a_look: extension.changes_browser
                || matches!(extension.origin, Origin::Policy | Origin::OtherProgram | Origin::File),
            managed: extension.origin == Origin::Policy,
            access,
            permissions: extension.permissions,
            sites: extension.sites,
            allocated_bytes: extension.program_bytes + extension.stored_bytes,
            complete: extension.complete,
            path: extension.path.map(|path| path.display().to_string()),
            page: extension.page,
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_grouped_by_profile_and_need_the_consent() {
        let tmp = tempfile::tempdir().unwrap();
        for profile in ["Default", "Profile 1"] {
            let folder = tmp.path().join("Library/Application Support/Vivaldi").join(profile);
            std::fs::create_dir_all(&folder).unwrap();
            let (a, b) = ("a".repeat(32), "b".repeat(32));
            let settings = format!(
                r#"{{"extensions": {{"settings": {{
                    "{a}": {{"location": 1, "from_webstore": true, "manifest": {{"name": "A"}}}},
                    "{b}": {{"location": 7, "manifest": {{"name": "B"}}}}}}}}}}"#
            );
            std::fs::write(folder.join("Preferences"), settings).unwrap();
        }
        let home = tmp.path().display().to_string();
        let none = browser_extensions(home.clone(), false).unwrap();
        assert!(!none.checked && none.profiles.is_empty());

        let list = browser_extensions(home, true).unwrap();
        let profiles = list.profiles.iter().filter(|profile| profile.browser == "Vivaldi");
        let profiles: Vec<_> = profiles.collect();
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[1].profile.as_deref(), Some("Profile 1"));
        let [a, b] = &profiles[0].extensions[..] else { panic!() };
        assert!(!a.needs_a_look && b.needs_a_look && b.managed);
        assert!(a.page.as_ref().unwrap().starts_with("vivaldi://extensions/?id=aaaa"));
    }
}
