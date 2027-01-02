//! The Updates screen's view of [`undust_core::updates`].

use std::path::Path;

use undust_core::{
    PathGuard, SystemSignatures,
    network::{Fetch, Online},
    uninstall::{AppList, Places, installed_apps},
    updates::{AppUpdate, Latest, Source, Status, UpdatePlaces, UpdateReport, check, report},
};

use crate::EngineError;

/// The newest version that somebody offers.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NewestVersion {
    pub version: String,
    /// Who says so, e.g. "Homebrew".
    pub source: String,
    /// A page about the app, always `https`. Not a download. `None` for the App Store.
    pub page: Option<String>,
    /// Opens the app in the App Store.
    pub store_url: Option<String>,
    /// What the user can run in Terminal. Undust does not run it.
    pub command: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum UpdateState {
    Available {
        newest: NewestVersion,
    },
    UpToDate {
        newest: NewestVersion,
    },
    /// Nobody could say, and why.
    Unknown {
        reason: String,
    },
    /// Undust did not go online since the app was installed.
    NotChecked,
    /// Apple updates it, and it is not from the App Store.
    MadeByApple,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AppVersion {
    pub path: String,
    pub name: String,
    pub version: Option<String>,
    pub state: UpdateState,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AppVersionList {
    /// `None` if Undust never went online for this.
    pub checked_at_unix_ms: Option<u64>,
    /// By name.
    pub apps: Vec<AppVersion>,
    /// What went wrong for more than one app. Show this.
    pub problems: Vec<String>,
}

/// Lists all apps with what the last check found. Does not go online.
#[uniffi::export]
pub fn app_versions(home: String) -> Result<AppVersionList, EngineError> {
    let (guard, apps) = installed(&home)?;
    Ok(report(&UpdatePlaces::new(guard.home()), &apps).into())
}

/// Asks Apple, Homebrew and the feeds of the apps for the newest versions. This is the
/// only function that goes online. Call it only if the user turned that on. It downloads
/// and installs no app.
#[uniffi::export]
pub fn check_app_versions_online(home: String) -> Result<AppVersionList, EngineError> {
    check_with(&home, &Online::with_consent())
}

fn check_with(home: &str, network: &dyn Fetch) -> Result<AppVersionList, EngineError> {
    let (guard, apps) = installed(home)?;
    Ok(check(&UpdatePlaces::new(guard.home()), &apps, network).into())
}

fn installed(home: &str) -> Result<(PathGuard, AppList), EngineError> {
    let guard = crate::guard(Path::new(home))?;
    let apps = installed_apps(&Places::new(guard.home()), &guard, &SystemSignatures);
    Ok((guard, apps))
}

impl From<UpdateReport> for AppVersionList {
    fn from(report: UpdateReport) -> Self {
        let mut problems = report.problems;
        problems.extend(
            report.gaps.iter().map(|gap| format!("{}: {}", gap.path.display(), gap.problem)),
        );
        Self {
            checked_at_unix_ms: report.checked_at_unix_ms,
            apps: report.apps.into_iter().map(Into::into).collect(),
            problems,
        }
    }
}

impl From<AppUpdate> for AppVersion {
    fn from(update: AppUpdate) -> Self {
        Self {
            path: update.app.path.display().to_string(),
            name: update.app.name,
            version: update.app.version.or(update.app.build),
            state: match update.status {
                Status::Available(latest) => UpdateState::Available { newest: latest.into() },
                Status::UpToDate(latest) => UpdateState::UpToDate { newest: latest.into() },
                Status::Unknown(reason) => UpdateState::Unknown { reason },
                Status::NotChecked => UpdateState::NotChecked,
                Status::MadeByApple => UpdateState::MadeByApple,
            },
        }
    }
}

impl From<Latest> for NewestVersion {
    fn from(latest: Latest) -> Self {
        let in_store = latest.source == Source::AppStore;
        Self {
            version: latest.version,
            source: latest.source.label().into(),
            page: latest.page.filter(|_| !in_store),
            store_url: latest.store_id.map(|id| format!("macappstore://apps.apple.com/app/id{id}")),
            command: latest.command,
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use undust_core::network::FetchError;

    use super::*;

    struct Store;

    impl Fetch for Store {
        fn get(&self, url: &str, _max: u64) -> Result<Vec<u8>, FetchError> {
            if !url.ends_with("bundleId=com.example.undust-notes") {
                return Err(FetchError::Status(404));
            }
            Ok(br#"{"results": [{"kind": "mac-software", "bundleId": "com.example.undust-notes",
                "version": "2", "trackId": 7}]}"#
                .to_vec())
        }
    }

    #[test]
    fn an_app_of_the_store_opens_there() {
        let home = tempfile::tempdir().unwrap();
        let app = home.path().join("Applications/UndustNotes.app/Contents");
        std::fs::create_dir_all(app.join("_MASReceipt")).unwrap();
        std::fs::write(app.join("_MASReceipt/receipt"), "x").unwrap();
        let info = "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key>\
             <string>com.example.undust-notes</string><key>CFBundleShortVersionString</key>\
             <string>1.5</string></dict></plist>";
        std::fs::write(app.join("Info.plist"), info).unwrap();
        let home = home.path().display().to_string();
        let state = |list: AppVersionList| {
            list.apps.into_iter().find(|app| app.name == "UndustNotes").unwrap().state
        };

        assert_eq!(state(app_versions(home.clone()).unwrap()), UpdateState::NotChecked);
        let newest = NewestVersion {
            version: "2".into(),
            source: "App Store".into(),
            page: None,
            store_url: Some("macappstore://apps.apple.com/app/id7".into()),
            command: None,
        };
        let expected = UpdateState::Available { newest };
        assert_eq!(state(check_with(&home, &Store).unwrap()), expected);
        assert_eq!(state(app_versions(home).unwrap()), expected, "it is remembered");
    }
}
