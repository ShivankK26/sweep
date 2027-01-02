//! Reads the database where macOS notes what the user allowed apps to do.

use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
};

use rusqlite::Connection;
use serde::Serialize;

use crate::{
    FullDiskAccess,
    audit::{Coverage, is_on_network, plist::ReadError},
    database,
    uninstall::{
        apps::{bundle_id, info},
        find_apps,
    },
};

/// Something that an app has to ask the user for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppAccess {
    Camera,
    Microphone,
    ScreenRecording,
    Accessibility,
    InputMonitoring,
    FullDiskAccess,
}

impl AppAccess {
    pub const ALL: [Self; 6] = [
        Self::Camera,
        Self::Microphone,
        Self::ScreenRecording,
        Self::Accessibility,
        Self::InputMonitoring,
        Self::FullDiskAccess,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Camera => "Camera",
            Self::Microphone => "Microphone",
            Self::ScreenRecording => "Screen recording",
            Self::Accessibility => "Accessibility",
            Self::InputMonitoring => "Input monitoring",
            Self::FullDiskAccess => "Full Disk Access",
        }
    }

    pub fn meaning(self) -> &'static str {
        match self {
            Self::Camera => "Use the camera",
            Self::Microphone => "Listen with the microphone",
            Self::ScreenRecording => "See what is on the screen",
            Self::Accessibility => "Control the Mac and other apps, like you do",
            Self::InputMonitoring => "See what you type in every app",
            Self::FullDiskAccess => "Read the data of all apps, such as Mail and Messages",
        }
    }

    /// Where the user can change it.
    pub fn settings_url(self) -> String {
        let pane = match self {
            Self::Camera => "Privacy_Camera",
            Self::Microphone => "Privacy_Microphone",
            Self::ScreenRecording => "Privacy_ScreenCapture",
            Self::Accessibility => "Privacy_Accessibility",
            Self::InputMonitoring => "Privacy_ListenEvent",
            Self::FullDiskAccess => "Privacy_AllFiles",
        };
        format!("x-apple.systempreferences:com.apple.preference.security?{pane}")
    }

    fn service(self) -> &'static str {
        match self {
            Self::Camera => "kTCCServiceCamera",
            Self::Microphone => "kTCCServiceMicrophone",
            Self::ScreenRecording => "kTCCServiceScreenCapture",
            Self::Accessibility => "kTCCServiceAccessibility",
            Self::InputMonitoring => "kTCCServiceListenEvent",
            Self::FullDiskAccess => "kTCCServiceSystemPolicyAllFiles",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allowed,
    /// Only a part, such as some photos.
    Limited,
    Denied,
    /// macOS has a note about it, but no decision that Undust understands.
    Unknown,
}

impl Decision {
    pub fn label(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Limited => "partly allowed",
            Self::Denied => "not allowed",
            Self::Unknown => "unknown",
        }
    }
}

/// An app or program that asked for something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Client {
    pub access: AppAccess,
    pub decision: Decision,
    /// Its bundle id or path, as macOS notes it.
    pub id: String,
    /// The name of the app, if it was found.
    pub name: Option<String>,
    pub path: Option<PathBuf>,
    /// `Some(false)` only for a program whose file is gone. An app can be anywhere.
    pub exists: Option<bool>,
    /// It is a part of macOS.
    pub made_by_apple: bool,
    pub changed_unix_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PermissionReport {
    /// By permission, then what is allowed first, then by name.
    pub clients: Vec<Client>,
    /// What could not be read. Missing is never "no app may do that".
    pub coverage: Vec<Coverage>,
}

/// Where to look. Tests use folders of their own.
#[derive(Clone, Debug)]
pub struct PermissionPlaces {
    pub home: PathBuf,
    /// Holds `Library`.
    pub system: PathBuf,
    /// For the names of apps.
    pub applications: Vec<PathBuf>,
}

impl PermissionPlaces {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.into(),
            system: "/".into(),
            applications: vec![
                "/Applications".into(),
                home.join("Applications"),
                "/System/Applications".into(),
                "/System/Library/CoreServices".into(),
            ],
        }
    }
}

const DATABASE: &str = "Library/Application Support/com.apple.TCC/TCC.db";

pub fn permissions(places: &PermissionPlaces, access: FullDiskAccess) -> PermissionReport {
    let mut report = PermissionReport { clients: Vec::new(), coverage: Vec::new() };
    let apps = installed(&places.applications);
    for (what, folder) in
        [("Permissions of this user", &places.home), ("Permissions of this Mac", &places.system)]
    {
        let path = folder.join(DATABASE);
        let result = if access == FullDiskAccess::NotGranted {
            Err(ReadError::NoAccess)
        } else {
            database::open(&path).and_then(|db| read(&db).map_err(database::malformed))
        };
        let problem = match result {
            Ok(rows) => {
                report.clients.extend(rows.into_iter().map(|row| row.client(&apps)));
                database::has_log(&path).then(|| "the latest changes may be missing".to_string())
            }
            Err(ReadError::NoAccess) => {
                Some("macOS shows this list only to apps with Full Disk Access".into())
            }
            Err(e) => Some(e.to_string()),
        };
        report.coverage.push(Coverage { what: what.into(), problem });
    }
    report.clients.sort_by_cached_key(|client| {
        let name = client.name.as_ref().unwrap_or(&client.id).to_lowercase();
        (client.access, client.decision != Decision::Allowed, name, client.id.clone())
    });
    // An app can be in both databases.
    report.clients.dedup_by(|a, b| (a.access, a.decision, &a.id) == (b.access, b.decision, &b.id));
    report
}

struct Row {
    access: AppAccess,
    client: String,
    is_path: bool,
    decision: Decision,
    changed_unix: Option<i64>,
}

fn read(database: &Connection) -> rusqlite::Result<Vec<Row>> {
    let mut query = database
        .prepare("SELECT service, client, client_type, auth_value, last_modified FROM access")?;
    let rows = query.query_map([], |row| {
        let service: String = row.get(0)?;
        let Some(access) = AppAccess::ALL.into_iter().find(|a| a.service() == service) else {
            return Ok(None);
        };
        Ok(Some(Row {
            access,
            client: row.get(1)?,
            is_path: row.get::<_, i64>(2)? == 1,
            decision: match row.get::<_, i64>(3)? {
                0 => Decision::Denied,
                2 => Decision::Allowed,
                3 => Decision::Limited,
                _ => Decision::Unknown,
            },
            changed_unix: row.get(4)?,
        }))
    })?;
    rows.filter_map(Result::transpose).collect()
}

impl Row {
    fn client(self, apps: &HashMap<String, (String, PathBuf)>) -> Client {
        let (name, path, exists) = if self.is_path {
            let path = PathBuf::from(&self.client);
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
            let exists = (path.is_absolute() && !is_on_network(&path)).then(|| path.exists());
            (name, Some(path), exists)
        } else {
            match apps.get(&self.client.to_lowercase()) {
                Some((name, path)) => (Some(name.clone()), Some(path.clone()), Some(true)),
                None => (None, None, None),
            }
        };
        Client {
            access: self.access,
            decision: self.decision,
            made_by_apple: path.as_deref().is_some_and(is_sealed),
            id: self.client,
            name,
            path,
            exists,
            changed_unix_ms: self
                .changed_unix
                .and_then(|at| u64::try_from(at).ok())
                .map(|at| at.saturating_mul(1000)),
        }
    }
}

/// Whether only macOS itself has files there. A bundle id proves nothing: anyone can call
/// their app `com.apple.something`.
fn is_sealed(path: &Path) -> bool {
    // The disk of the user has a second name in there.
    ["/System", "/usr/libexec", "/usr/bin", "/usr/sbin"].iter().any(|f| path.starts_with(f))
        && !path.starts_with("/System/Volumes")
        && !path.components().any(|part| part == Component::ParentDir)
}

/// Name and path by bundle id.
fn installed(folders: &[PathBuf]) -> HashMap<String, (String, PathBuf)> {
    let (apps, _) = find_apps(folders);
    let mut found = HashMap::new();
    for path in apps {
        let Some(id) = info(&path).and_then(|info| bundle_id(&info)) else { continue };
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        found.entry(id.to_lowercase()).or_insert((name, path));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sealed_places_count_as_apple() {
        for (path, expected) in [
            ("/System/Applications/Mail.app", true),
            ("/usr/bin/tmutil", true),
            ("/System/Volumes/Data/Users/x/tool", false),
            ("/System/../Users/x/tool", false),
            ("/usr/local/bin/tool", false),
            ("/Applications/Mail.app", false),
        ] {
            assert_eq!(is_sealed(Path::new(path)), expected, "{path}");
        }
    }
}
