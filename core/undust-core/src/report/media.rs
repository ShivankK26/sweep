//! Libraries, cloud folders and databases: what is the user's own, by its name. A rule knows
//! the backups of phones, and `kept.rs` Mail and Messages.

use std::path::{Path, PathBuf};

use super::{Accuracy, Draft, Finding, Reporter, Section, gigabytes, rules::NEEDS_ACCESS};
use crate::{Tier, measure::list};

/// What a library is, by the ending of its folder.
const LIBRARIES: &[(&str, &str, &str)] = &[
    ("photoslibrary", "Photos library", "Your photos and videos. Manage them in Photos."),
    ("aplibrary", "Aperture library", "Photos of an app that Apple no longer makes."),
    ("migratedaplibrary", "Aperture library", "Photos that were taken over into Photos."),
    ("lrlibrary", "Lightroom library", "Your photos. Manage them in Lightroom."),
    ("imovielibrary", "iMovie library", "Your films and clips. Manage them in iMovie."),
    ("fcpbundle", "Final Cut library", "Your films and clips. Manage them in Final Cut Pro."),
    ("tvlibrary", "TV library", "The list of your films. Manage it in TV."),
    ("musiclibrary", "Music library", "The list of your music. Manage it in Music."),
    ("band", "GarageBand project", "Your music."),
    ("logicx", "Logic project", "Your music."),
];

/// Folders with a fixed name, below the home folder.
const FOLDERS: &[(&str, &str, &str)] = &[
    (
        "Pictures/Photo Booth Library",
        "Photo Booth library",
        "Pictures that you took in Photo Booth. They are not in Photos.",
    ),
    ("Music/Music/Media.localized", "Music files", "Songs and albums. Manage them in Music."),
    ("Music/iTunes", "iTunes library", "Songs, films and maybe old backups of iPhone apps."),
    ("Movies/TV/Media.localized", "Films", "Films and shows. Manage them in TV."),
];

/// Cloud services with a folder of their own. The new ones are all in `CloudStorage`.
const CLOUDS: &[(&str, &str)] = &[
    ("Library/Mobile Documents", "iCloud Drive"),
    ("Dropbox", "Dropbox"),
    ("Google Drive", "Google Drive"),
    ("OneDrive", "OneDrive"),
];
const CLOUD_STORAGE: &str = "Library/CloudStorage";

/// Servers that keep their data in the home folder, or below Homebrew's `var`.
const DATABASES_AT_HOME: &[(&str, &str)] = &[
    ("Library/Application Support/Postgres", "Postgres.app"),
    ("Library/Application Support/com.tinyapp.DBngin", "DBngin"),
    ("Library/Application Support/Herd/config/mysql", "MySQL of Herd"),
];
const DATABASES: &[&str] = &[
    "clickhouse",
    "couchdb",
    "elasticsearch",
    "influxdb",
    "mongodb",
    "mysql",
    "postgres",
    "redis",
];

const KEYS: &[&str] = &[".ssh", ".gnupg", "Library/Keychains"];

pub fn look(reporter: &Reporter, draft: &mut Draft) {
    let home = reporter.guard.home();
    if !draft.ledger.walk().off_limits.is_empty() {
        draft.partly(Section::Media, NEEDS_ACCESS);
    }
    let children = |folder: &Path| list(folder).unwrap_or_default();

    for folder in ["Pictures", "Movies", "Music"] {
        for path in children(&home.join(folder)) {
            let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            if let Some((_, what, reason)) = LIBRARIES.iter().find(|(e, ..)| *e == ending) {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let title = format!("{what} \"{name}\"");
                add(draft, &format!("{folder}/{name}"), &title, Tier::Personal, reason, path);
            }
        }
    }
    for (place, what, reason) in FOLDERS {
        add(draft, place, what, Tier::Personal, reason, home.join(place));
    }

    let mut clouds: Vec<(PathBuf, String)> =
        CLOUDS.iter().map(|(place, name)| (home.join(place), name.to_string())).collect();
    clouds.extend(children(&home.join(CLOUD_STORAGE)).into_iter().filter_map(|path| {
        // `OneDrive-Company` or `GoogleDrive-name@example.com`: only the service.
        let name = path.file_name()?.to_string_lossy().into_owned();
        let service = name.split(['-', ' ']).next()?.to_string();
        Some((path, service))
    }));
    for (path, name) in clouds {
        cloud(draft, &name, path);
    }

    for (place, name) in DATABASES_AT_HOME {
        database(draft, place, name, home.join(place));
    }
    for var in ["opt/homebrew/var", "usr/local/var"] {
        for path in children(&reporter.places.system.join(var)) {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if DATABASES.iter().any(|known| name.starts_with(known)) {
                database(draft, &format!("{var}/{name}"), &name, path);
            }
        }
    }
    for place in KEYS {
        add(
            draft,
            place,
            &format!("Keys in ~/{place}"),
            Tier::Keep,
            "Without them you cannot sign in or read what they lock. Undust never touches them.",
            home.join(place),
        );
    }
}

/// Nothing if a rule or an earlier finding covers the place: it says the same.
fn add(draft: &mut Draft, id: &str, title: &str, tier: Tier, reason: &str, path: PathBuf) {
    if draft.ledger.owner(&path).is_some() {
        return;
    }
    let finding = Finding::new(Section::Media, id, title, tier).because(reason);
    if let Some(finding) = draft.ledger.fill(finding, vec![path.clone()]) {
        draft.ledger.remember(&path, &finding.id);
        draft.findings.push(finding);
    }
}

fn database(draft: &mut Draft, id: &str, name: &str, path: PathBuf) {
    let title = format!("Databases of {name}");
    add(
        draft,
        id,
        &title,
        Tier::Keep,
        "Your data. Only the database itself can remove a part of it.",
        path,
    );
}

/// A folder that is the same on all devices.
fn cloud(draft: &mut Draft, service: &str, path: PathBuf) {
    if draft.ledger.owner(&path).is_some() {
        return;
    }
    let Some(size) = draft.ledger.measure(std::slice::from_ref(&path)) else { return };
    let mut reason =
        String::from("Deleting here also deletes on your other devices and on the server.");
    let elsewhere = size.logical.saturating_sub(size.bytes.unwrap_or(0));
    if size.in_cloud > 0 {
        reason += &format!(
            " {} files and folders are only online and take no space here.",
            size.in_cloud
        );
    } else if elsewhere > 0 && elsewhere > size.logical / 10 {
        reason += &format!(" About {} are only online.", gigabytes(elsewhere));
    }
    let title = format!("Files of {service}");
    // The folder can be called after the account.
    let mut finding = Finding::new(Section::Media, format!("cloud:{service}"), title, Tier::Keep)
        .because(reason)
        .at(vec![path.clone()])
        .sized(size.bytes, if size.complete { Accuracy::Exact } else { Accuracy::AtLeast });
    finding.in_use = draft.ledger.in_use(std::slice::from_ref(&path));
    draft.ledger.remember(&path, &finding.id);
    draft.findings.push(finding);
}
