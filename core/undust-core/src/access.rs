//! Full Disk Access: whether macOS lets this program read everything, and what a
//! scan leaves alone when it does not.
//!
//! macOS has no function that answers the first question. Undust opens a file that
//! only programs with this permission may open, reads nothing from it and closes
//! it again. This never shows a permission prompt.
//!
//! Without the permission a scan does not try its luck. Looking into the data of
//! other apps makes macOS ask the user, once for every app. So the places below
//! are skipped and reported instead: that is *partial mode*.
//!
//! This decides what is *read*. What may be cleaned is up to [`crate::PathGuard`],
//! with or without the permission.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use rustix::io::Errno;
use serde::Serialize;

use crate::{
    guard::path_key,
    scan::{Unmeasured, UnmeasuredReason},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FullDiskAccess {
    Granted,
    NotGranted,
    /// Undust could not tell, or this is not a Mac. A scan then tries everything
    /// and reports what it could not read.
    #[default]
    Unknown,
}

/// macOS keeps the permissions themselves here, for the whole Mac and per user.
/// Every user may read the first one as far as file permissions go.
const PROBES: [&str; 3] = [
    "/Library/Application Support/com.apple.TCC/TCC.db",
    "Library/Application Support/com.apple.TCC/TCC.db",
    "Library/Safari",
];

/// Asks macOS whether this program has Full Disk Access. `home` is the folder of
/// the user who runs it. In a terminal, the permission of the terminal app counts.
pub fn full_disk_access(home: &Path) -> FullDiskAccess {
    if !cfg!(target_os = "macos") {
        return FullDiskAccess::Unknown;
    }
    // `File::open` is read-only and creates nothing.
    probe(PROBES.iter().map(|place| home.join(place)), |path| File::open(path).map(drop))
}

/// The first place that gives a clear answer decides.
fn probe(
    places: impl IntoIterator<Item = PathBuf>,
    open: impl Fn(&Path) -> io::Result<()>,
) -> FullDiskAccess {
    for place in places {
        match open(&place) {
            Ok(()) => return FullDiskAccess::Granted,
            Err(e) if is_privacy_refusal(&e) => return FullDiskAccess::NotGranted,
            // Missing, or ordinary file permissions, which say nothing about this.
            Err(_) => {}
        }
    }
    FullDiskAccess::Unknown
}

/// macOS refuses with "operation not permitted" when a privacy permission is
/// missing, and with "permission denied" when file permissions are the reason.
/// Full Disk Access only helps with the first.
pub(crate) fn is_privacy_refusal(error: &io::Error) -> bool {
    error.raw_os_error() == Some(Errno::PERM.raw_os_error())
}

/// Places that need Full Disk Access, by whose data they hold. Relative ones are in
/// the home folder. Desktop, Documents and Downloads are not listed: macOS asks for
/// those by name, and the user may allow just one of them.
const AREAS: &[(&str, &[&str])] = &[
    (
        "Data of sandboxed apps",
        &["Library/Containers", "Library/Group Containers", "Library/Daemon Containers"],
    ),
    (
        "Safari",
        &[
            "Library/Safari",
            "Library/Cookies",
            "Library/Caches/com.apple.Safari",
            "Library/Caches/com.apple.Safari.SafeBrowsing",
        ],
    ),
    ("Mail", &["Library/Mail"]),
    (
        "Messages and calls",
        &[
            "Library/Messages",
            "Library/Application Support/CallHistoryDB",
            "Library/Application Support/CallHistoryTransactions",
            "Library/Application Support/FaceTime",
        ],
    ),
    (
        "Contacts, calendars and reminders",
        &["Library/Application Support/AddressBook", "Library/Calendars", "Library/Reminders"],
    ),
    ("iPhone and iPad backups", &["Library/Application Support/MobileSync"]),
    (
        "iCloud sync data",
        &[
            "Library/Application Support/CloudDocs",
            "Library/Application Support/FileProvider",
            "Library/Caches/CloudKit",
        ],
    ),
    (
        "Siri, Home and other macOS data",
        &[
            "Library/Application Support/Knowledge",
            "Library/Application Support/com.apple.TCC",
            "Library/Application Support/com.apple.sharedfilelist",
            "Library/Caches/FamilyCircle",
            "Library/Caches/com.apple.HomeKit",
            "Library/Caches/com.apple.homed",
            "Library/HomeKit",
            "Library/IdentityServices",
            "Library/Metadata/CoreSpotlight",
            "Library/PersonalizationPortrait",
            "Library/Suggestions",
            "Library/Caches/com.apple.ap.adprivacyd",
            "Library/Caches/familycircled",
            "Library/Application Support/DifferentialPrivacy",
            "Library/Application Support/com.apple.avfoundation/Frecents",
            "/Library/Caches/com.apple.aned",
            "/Library/Caches/com.apple.aneuserd",
            "/Library/Caches/com.apple.amsengagementd.classicdatavault",
        ],
    ),
    ("Trash", &[".Trash"]),
    // Only the audit reads this.
    ("Login items", &["/private/var/db/com.apple.backgroundtaskmanagement"]),
];

/// Since macOS 27, the data of a few apps that are not sandboxed is locked as well, for
/// every program without Full Disk Access, root included. Apple keeps the list in
/// `sandboxd` and can extend it with XProtect. Older versions of macOS let anyone read
/// these, so they are tried and not skipped: what macOS refuses is grouped here.
const LOCKED_APP_DATA: (&str, &[&str]) = (
    "Apps whose data macOS 27 locks (Discord, browsers, wallets)",
    &[
        "Library/Application Support/discord",
        "Library/Application Support/Google/Chrome",
        "Library/Application Support/BraveSoftware/Brave-Browser",
        "Library/Application Support/Microsoft Edge",
        "Library/Application Support/Firefox",
        "Library/Application Support/Ledger Live",
        "Library/Application Support/Exodus",
        ".walletwasabi",
    ],
);

/// Containers are checked one by one: not every folder in there belongs to a sandboxed
/// app.
const CONTAINERS: &str = "Library/Containers";

/// Whether macOS ties this folder to the code of an app, which it does with the
/// `com.apple.macl` mark: then only the app, or a program with Full Disk Access, may look
/// inside, and trying it can make macOS ask the user. A folder without the mark, such as
/// one that an app that is not sandboxed made for itself, can be read like any other.
/// Reading the mark reads nothing inside. If it cannot be read, the folder counts as tied.
/// The containers of Apple's own apps always do.
fn is_bound_to_an_app(folder: &Path) -> bool {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const NO_MARK: [Errno; 2] = [Errno::NOATTR, Errno::NOTSUP];
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    const NO_MARK: [Errno; 2] = [Errno::NODATA, Errno::OPNOTSUPP];
    let name = folder.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    name.starts_with("com.apple.")
        || !matches!(rustix::fs::lgetxattr_query(folder, "com.apple.macl"),
            Err(e) if NO_MARK.contains(&e))
}

/// What a scan without Full Disk Access does with `~/Library/Containers`, see [`OffLimits`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ContainerAccess {
    /// Containers of Apple's own apps, and those macOS marks for their app.
    pub skipped: usize,
    pub read: usize,
}

/// `None` if the folder cannot be listed: then all of it is skipped. Reads no container.
pub fn container_access(home: &Path) -> Option<ContainerAccess> {
    let mut access = ContainerAccess { skipped: 0, read: 0 };
    for entry in fs::read_dir(home.join(CONTAINERS)).ok()? {
        if is_bound_to_an_app(&entry.ok()?.path()) {
            access.skipped += 1;
        } else {
            access.read += 1;
        }
    }
    Some(access)
}

/// Something Undust cannot look at without Full Disk Access.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProtectedArea {
    pub name: String,
    pub paths: Vec<String>,
}

fn area(home: &Path, (name, places): &(&str, &[&str])) -> ProtectedArea {
    ProtectedArea {
        name: (*name).into(),
        paths: places.iter().map(|place| home.join(place).display().to_string()).collect(),
    }
}

/// Everything Undust skips without Full Disk Access.
pub fn protected_areas(home: &Path) -> Vec<ProtectedArea> {
    AREAS.iter().map(|places| area(home, places)).collect()
}

/// The folders of apps that macOS 27 and later lock without Full Disk Access, although the
/// apps are not sandboxed. Undust tries them, so they are not in [`protected_areas`].
pub fn locked_app_data(home: &Path) -> ProtectedArea {
    area(home, &LOCKED_APP_DATA)
}

/// Groups what a scan could not look at for lack of Full Disk Access.
pub(crate) fn skipped_areas(home: &Path, unmeasured: &[Unmeasured]) -> Vec<ProtectedArea> {
    let known_areas: Vec<_> = AREAS.iter().chain([&LOCKED_APP_DATA]).collect();
    let mut areas: Vec<_> = known_areas.iter().map(|places| area(home, places)).collect();
    for area in &mut areas {
        area.paths.clear();
    }
    let skipped = unmeasured.iter().filter(|u| u.reason == UnmeasuredReason::NeedsFullDiskAccess);
    for path in skipped.filter_map(|u| u.path.as_ref()) {
        let known = known_areas.iter().position(|(_, places)| {
            places.iter().any(|place| is_or_contains(&home.join(place), Path::new(path)))
        });
        let known = known.or_else(|| areas.iter().position(|area| area.name == *path));
        let index = known.unwrap_or_else(|| {
            // macOS refused somewhere else.
            areas.push(ProtectedArea { name: path.clone(), paths: Vec::new() });
            areas.len() - 1
        });
        if !areas[index].paths.contains(path) {
            areas[index].paths.push(path.clone());
        }
    }
    areas.retain(|area| !area.paths.is_empty());
    areas
}

fn is_or_contains(place: &Path, path: &Path) -> bool {
    match (path_key(place), path_key(path)) {
        (Ok(place), Ok(path)) => path.starts_with(&place),
        _ => false,
    }
}

/// Places the scanner does not enter, not even to see what exists there.
#[derive(Clone, Debug, Default)]
pub struct OffLimits(Arc<[(Vec<String>, PathBuf)]>);

impl OffLimits {
    /// What to skip in `home` with this access. Nothing unless it is known to be
    /// missing.
    pub fn new(access: FullDiskAccess, home: &Path) -> Self {
        Self::with_check(access, home, is_bound_to_an_app)
    }

    /// Of `~/Library/Containers`, only the containers that `bound` says macOS keeps for
    /// their app are skipped. If the folder cannot be listed, all of it is.
    fn with_check(access: FullDiskAccess, home: &Path, bound: impl Fn(&Path) -> bool) -> Self {
        if access != FullDiskAccess::NotGranted {
            return Self::default();
        }
        let containers = home.join(CONTAINERS);
        let one_by_one: Option<Vec<PathBuf>> = fs::read_dir(&containers).ok().and_then(|entries| {
            let entries = entries.map(|entry| Ok::<_, io::Error>(entry?.path()));
            entries.collect::<Result<Vec<_>, _>>().ok()
        });
        let places = AREAS.iter().flat_map(|(_, places)| *places).map(|place| home.join(place));
        let places: Vec<PathBuf> = match one_by_one {
            Some(found) => places
                .filter(|place| *place != containers)
                .chain(found.into_iter().filter(|container| bound(container)))
                .collect(),
            None => places.collect(),
        };
        let keyed = places.into_iter().filter_map(|place| Some((path_key(&place).ok()?, place)));
        Self(keyed.collect())
    }

    /// Whether nothing is skipped.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The place that is, or contains, `path`.
    pub(crate) fn covering(&self, path: &Path) -> Option<&Path> {
        if self.0.is_empty() {
            return None;
        }
        let key = path_key(path).ok()?;
        self.0.iter().find(|(place, _)| key.starts_with(place)).map(|(_, path)| path.as_path())
    }

    /// Only the places that matter to someone who walks `root`. Mostly none, and
    /// then checking folders costs nothing.
    pub(crate) fn within(&self, root: &Path) -> Self {
        if self.0.is_empty() {
            return Self::default();
        }
        // A path without a key is refused by the guard. Keep all to be safe.
        let Ok(root) = path_key(root) else { return self.clone() };
        let related = |place: &[String]| place.starts_with(&root) || root.starts_with(place);
        Self(self.0.iter().filter(|(place, _)| related(place)).cloned().collect())
    }
}

/// What to report instead of a path that is inside `place`. It names the whole
/// place, because even whether the path exists is not known. `None` if there is no
/// such place on this Mac.
pub(crate) fn skipped(place: &Path) -> Option<(PathBuf, UnmeasuredReason)> {
    // macOS allows this much for the places themselves.
    match fs::symlink_metadata(place) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        _ => Some((place.to_path_buf(), UnmeasuredReason::NeedsFullDiskAccess)),
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::{cell::RefCell, collections::HashSet};

    use super::*;

    /// Answers of a pretend macOS, in the order of the places.
    fn answer(results: &[Result<(), Errno>]) -> (FullDiskAccess, usize) {
        let asked = RefCell::new(0);
        let places = (0..results.len()).map(|i| PathBuf::from(i.to_string()));
        let access = probe(places, |path| {
            *asked.borrow_mut() += 1;
            let index: usize = path.to_str().unwrap().parse().unwrap();
            results[index].map_err(io::Error::from)
        });
        (access, asked.into_inner())
    }

    #[test]
    fn the_first_clear_answer_decides() {
        use FullDiskAccess::{Granted, NotGranted, Unknown};
        for (results, expected) in [
            (&[Ok(()), Err(Errno::PERM)][..], (Granted, 1)),
            (&[Err(Errno::PERM), Ok(())], (NotGranted, 1)),
            (&[Err(Errno::NOENT), Err(Errno::PERM)], (NotGranted, 2)),
            (&[Err(Errno::ACCESS), Ok(())], (Granted, 2)),
            // File permissions are not about Full Disk Access.
            (&[Err(Errno::ACCESS), Err(Errno::NOENT)], (Unknown, 2)),
            (&[Err(Errno::IO)], (Unknown, 1)),
            (&[], (Unknown, 0)),
        ] {
            assert_eq!(answer(results), expected, "{results:?}");
        }
    }

    #[test]
    fn folders_locked_by_file_permissions_are_not_an_answer() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let locked = tmp.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::write(locked.join("TCC.db"), "").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let open = |path: &Path| File::open(path).map(drop);
        let is_root = open(&locked).is_ok();
        let access = probe([locked.clone(), locked.join("TCC.db")], open);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if !is_root {
            assert_eq!(access, FullDiskAccess::Unknown);
        }
        assert_eq!(probe([locked.join("TCC.db")], open), FullDiskAccess::Granted);
    }

    /// Whichever it is, a Mac always has the first file.
    #[test]
    fn a_mac_gives_a_clear_answer_and_others_do_not() {
        let access = full_disk_access(Path::new("/nonexistent"));
        assert_eq!(access == FullDiskAccess::Unknown, !cfg!(target_os = "macos"));
    }

    #[test]
    fn off_limits_only_without_access_and_however_it_is_written() {
        let home = Path::new("/Users/alex");
        for access in [FullDiskAccess::Granted, FullDiskAccess::Unknown] {
            let none = OffLimits::new(access, home);
            assert_eq!(none.covering(&home.join("Library/Safari")), None);
        }
        let off = OffLimits::new(FullDiskAccess::NotGranted, home);
        let covering = |path: &str| off.covering(&home.join(path)).map(Path::to_path_buf);
        assert_eq!(covering("Library/Safari"), Some(home.join("Library/Safari")));
        assert_eq!(covering("library/containers/x/Data"), Some(home.join("Library/Containers")));
        assert!(covering("/var/db/com.apple.backgroundtaskmanagement/x").is_some());
        for allowed in ["", "Library", "Library/Caches/x", "Library/Safari2", "Downloads/x"] {
            assert_eq!(covering(allowed), None, "{allowed}");
        }

        assert!(off.within(&home.join("Library/Caches/x")).0.is_empty());
        assert_eq!(off.within(&home.join("Library/Mail/V10")).0.len(), 1);
        assert!(off.within(&home.join("Library/Caches")).0.len() > 3);
        // Older versions of macOS let everyone read these, so they are tried.
        assert_eq!(covering("Library/Application Support/discord/Cache"), None);
    }

    #[test]
    fn only_containers_that_macos_ties_to_an_app_are_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        for container in ["com.example.sandboxed", "com.example.helper"] {
            fs::create_dir_all(home.join(CONTAINERS).join(container).join("Data")).unwrap();
        }
        let bound = |path: &Path| path.ends_with("com.example.sandboxed");
        let off = OffLimits::with_check(FullDiskAccess::NotGranted, home, bound);
        let covering = |path: &str| off.covering(&home.join(path)).map(Path::to_path_buf);
        let sandboxed = home.join(CONTAINERS).join("com.example.sandboxed");
        assert_eq!(covering("Library/Containers/com.example.sandboxed/Data/x"), Some(sandboxed));
        assert_eq!(covering("Library/Containers/com.example.helper/Data/x"), None);
        assert_eq!(covering("Library/Containers"), None);
        assert!(covering("Library/Group Containers/x").is_some());
        // Without a mark that says otherwise, a folder counts as tied to an app.
        assert!(is_bound_to_an_app(&home.join("nowhere")));
        let apple = home.join(CONTAINERS).join("com.apple.Notes");
        fs::create_dir_all(&apple).unwrap();
        assert!(is_bound_to_an_app(&apple));
        // A folder without the mark is not, here and on a Mac.
        assert!(!is_bound_to_an_app(&home.join(CONTAINERS).join("com.example.helper")));
    }

    #[test]
    fn areas_have_distinct_names_and_places() {
        let home = Path::new("/Users/alex");
        let mut areas = protected_areas(home);
        areas.push(locked_app_data(home));
        let names: HashSet<_> = areas.iter().map(|area| &area.name).collect();
        assert_eq!(names.len(), areas.len());
        let paths: Vec<_> = areas.iter().flat_map(|area| &area.paths).collect();
        assert_eq!(paths.iter().collect::<HashSet<_>>().len(), paths.len());
        assert!(paths.iter().all(|path| path.starts_with('/')));
    }

    #[test]
    fn what_was_skipped_is_grouped_and_nothing_is_lost() {
        let home = Path::new("/Users/alex");
        let gap = |path: &str, reason| Unmeasured {
            rule_id: "t".into(),
            path: Some(home.join(path).display().to_string()),
            reason,
        };
        use UnmeasuredReason::{NeedsFullDiskAccess, PermissionDenied};
        let areas = skipped_areas(
            home,
            &[
                gap("odd/place", NeedsFullDiskAccess),
                gap("Library/Cookies", NeedsFullDiskAccess),
                gap("Library/Containers", NeedsFullDiskAccess),
                gap("Library/Containers", NeedsFullDiskAccess),
                gap("odd/place", NeedsFullDiskAccess),
                gap("Library/Safari", NeedsFullDiskAccess),
                gap("Library/Mail", PermissionDenied),
                gap("Library/Application Support/discord/Cache", NeedsFullDiskAccess),
                gap("Library/Application Support/discord", NeedsFullDiskAccess),
                gap("Library/Application Support/Google/Chrome/Default", NeedsFullDiskAccess),
            ],
        );
        let names: Vec<_> = areas.iter().map(|a| (a.name.as_str(), a.paths.len())).collect();
        let odd = "/Users/alex/odd/place";
        let locked = "Apps whose data macOS 27 locks (Discord, browsers, wallets)";
        assert_eq!(names, [("Data of sandboxed apps", 1), ("Safari", 2), (locked, 3), (odd, 1)]);
        assert_eq!(skipped_areas(home, &[]), []);
    }
}
