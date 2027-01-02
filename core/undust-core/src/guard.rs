//! The central path guard: Undust's hard deny list.
//!
//! Every path Undust might offer for cleanup goes through [`PathGuard::admit`].
//! Rules, the CLI and the app cannot loosen it. When the guard is unsure it
//! says no.
//!
//! A path is denied when it is
//!
//! * inside a protected location,
//! * a protected location itself, or
//! * an *ancestor* of one (removing `~/Library` would remove iCloud's root).
//!
//! Comparison ignores case, because the default macOS volume does too:
//! `/system` opens `/System`.
//!
//! Single files that the user picked go through `guard/picked.rs` instead. Nothing here
//! depends on it.

mod agents;
mod picked;
pub mod rules_off;

pub(crate) use picked::is_managed_name;

use std::{
    fmt, fs, io,
    path::{Component, Path, PathBuf},
};

use serde::{Serialize, Serializer};

/// System locations that are off limits together with everything below them.
const SYSTEM_TREES: &[&str] = &[
    // Protected by SIP or the sealed system volume. `/System` also covers
    // `/System/Volumes/Data`, the firmlink alias of every user path.
    "/System",
    "/bin",
    "/sbin",
    "/usr", // except /usr/local, see `system_denial`
    "/Library/Apple",
    "/Library/SystemExtensions",
    "/Library/StagedExtensions",
    "/Library/Updates",
    "/Applications/Safari.app",
    // System state and databases (`/private` is stripped before comparing).
    "/var/db",
    "/var/protected",
    "/var/audit",
    "/var/root",
    "/var/run",
    "/var/vm",
    "/etc",
    "/dev",
    "/private",
    // Credentials and privacy databases.
    "/Library/Keychains",
    "/Library/Application Support/com.apple.TCC",
    // Time Machine backups on a disk that is not APFS. Only `tmutil` may change them.
    "/Backups.backupdb",
];

/// System folders that must survive themselves, though things inside may go.
const SYSTEM_FOLDERS: &[&str] = &[
    "/",
    "/Applications",
    "/Applications/Utilities",
    "/Library",
    "/Library/Application Support",
    "/Library/Caches",
    "/Library/LaunchAgents",
    "/Library/LaunchDaemons",
    "/Library/Logs",
    "/Library/Preferences",
    "/Library/PrivilegedHelperTools",
    "/Users",
    "/Volumes",
    "/home",
    "/opt",
    "/opt/homebrew",
    "/tmp",
    "/usr/local",
    "/var",
    "/var/folders",
    "/var/log",
    "/var/tmp",
];

/// Locations below the home folder that are off limits with everything in them.
const HOME_TREES: &[&str] = &[
    // iCloud and File Provider roots plus their metadata. Deleting here also
    // deletes on the user's other devices.
    "Library/Mobile Documents",
    "Library/CloudStorage",
    "Library/Application Support/CloudDocs",
    "Library/Application Support/FileProvider",
    "Library/Caches/CloudKit",
    "Library/Caches/com.apple.bird",
    "iCloud Drive (Archive)",
    "Dropbox",
    "Google Drive",
    "OneDrive",
    // The user's own documents.
    "Desktop",
    "Documents",
    "Movies",
    "Music",
    "Pictures",
    // Credentials.
    ".aws",
    ".config/gcloud",
    ".cache/huggingface/stored_tokens",
    ".cache/huggingface/token",
    ".config/gh",
    ".docker/config.json",
    ".docker/contexts",
    ".gnupg",
    ".gradle/gradle.properties",
    ".gradle/init.d",
    ".kube",
    ".netrc",
    ".ollama/id_ed25519",
    ".ollama/id_ed25519.pub",
    ".ssh",
    "Library/Keychains",
    // Live personal databases.
    "Library/Accounts",
    "Library/Application Support/AddressBook",
    "Library/Application Support/CallHistoryDB",
    "Library/Application Support/com.apple.TCC",
    "Library/Calendars",
    "Library/Containers/com.apple.Notes",
    "Library/Containers/com.apple.mail",
    "Library/Cookies",
    "Library/Group Containers/group.com.apple.notes",
    "Library/HomeKit",
    "Library/Mail",
    "Library/Messages",
    "Library/Reminders",
    // What macOS itself keeps about the user, always in use.
    "Library/Biome",
    "Library/DuetExpertCenter",
    "Library/IdentityServices",
    "Library/IntelligencePlatform",
    "Library/PersonalizationPortrait",
    "Library/Suggestions",
    // Browser profiles: passwords, cookies, history, bookmarks and extensions.
    // The caches worth cleaning are in Library/Caches.
    "Library/Application Support/Arc",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/Chromium",
    "Library/Application Support/Comet",
    "Library/Application Support/Dia",
    "Library/Application Support/Firefox",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Google/Chrome Beta",
    "Library/Application Support/Google/Chrome Canary",
    "Library/Application Support/Google/Chrome Dev",
    "Library/Application Support/Microsoft Edge",
    "Library/Application Support/Microsoft Edge Beta",
    "Library/Application Support/Microsoft Edge Canary",
    "Library/Application Support/Microsoft Edge Dev",
    "Library/Application Support/Orion",
    "Library/Application Support/Vivaldi",
    "Library/Application Support/QQBrowser3",
    "Library/Application Support/Yandex/YandexBrowser",
    "Library/Application Support/com.operasoftware.Opera",
    "Library/Application Support/net.imput.helium",
    "Library/Application Support/zen",
    "Library/Containers/com.apple.Safari",
    "Library/Safari",
    // Chats with local models.
    ".cache/lm-studio/conversations",
    ".lmstudio/conversations",
    // Undust's undo journal and quarantine, and where they were while it was called Sweep.
    "Library/Application Support/Undust",
    "Library/Application Support/Sweep",
];

/// Folders below the home folder that must survive themselves.
const HOME_FOLDERS: &[&str] = &[
    "",
    ".cache",
    ".cargo",
    ".config",
    ".local",
    ".local/share",
    ".npm",
    ".Trash",
    "Applications",
    "Downloads",
    "Library",
    "Library/Application Support",
    "Library/Application Support/JetBrains",
    "Library/Caches",
    "Library/Caches/JetBrains",
    "Library/Containers",
    "Library/Developer",
    "Library/Developer/CoreSimulator",
    "Library/Developer/CoreSimulator/Devices",
    "Library/Developer/Xcode",
    "Library/Group Containers",
    "Library/HTTPStorages",
    "Library/LaunchAgents",
    "Library/Logs",
    "Library/Preferences",
    "Library/Preferences/ByHost",
    "Library/Saved Application State",
    "Library/WebKit",
    "Public",
];

/// Why the guard refused a path.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DenyReason {
    #[error("the path is not absolute")]
    NotAbsolute,
    #[error("the path contains '..'")]
    ParentTraversal,
    #[error("the path is not valid text")]
    NotText,
    #[error("{0} is protected")]
    Protected(String),
    #[error("it contains {0}, which is protected")]
    ContainsProtected(String),
    /// See `guard/agents.rs`.
    #[error("it is in {0}, where only named caches and logs of AI agents may change")]
    AgentData(String),
    #[error("it belongs to another user")]
    OtherUser,
    /// Only for files that the user picked, like the next one.
    #[error("only files in your home folder and on other disks can be picked")]
    OutsideUserFiles,
    #[error("it is not an ordinary file")]
    NotAFile,
    #[error("a parent folder is a symbolic link")]
    SymlinkedParent,
    #[error("macOS marks it as restricted or immutable")]
    RestrictedFlag,
    #[error("its real location could not be checked: {0}")]
    Unverifiable(io::ErrorKind),
    /// See `guard/rules_off.rs`.
    #[error("the rule {0} is turned off on this Mac; 'undust rules enable {0}' turns it on")]
    RuleOff(String),
    #[error("the list of rules turned off on this Mac cannot be read, so no rule runs: {0}")]
    RulesOffUnreadable(String),
}

/// A path that [`PathGuard`] accepted. There is no other way to make one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GuardedPath(PathBuf);

impl GuardedPath {
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// The one exception, for `quarantine.rs`: an item that Undust moved into its quarantine
    /// earlier may go on to the Trash, though the guard protects the folder it is in.
    pub(crate) fn in_quarantine(path: &Path, folder: &Path) -> Option<Self> {
        let inside = path.parent() == Some(folder) && path.file_name().is_some();
        inside.then(|| Self(path.to_path_buf()))
    }
}

impl fmt::Display for GuardedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.display().fmt(f)
    }
}

impl Serialize for GuardedPath {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

/// Decides whether a path may ever be offered for cleanup.
#[derive(Clone, Debug)]
pub struct PathGuard {
    home: PathBuf,
    home_key: Vec<String>,
    rules_off: rules_off::RulesOff,
}

impl PathGuard {
    /// Creates a guard for a home folder, following symlinks in `home` itself.
    pub fn for_home(home: &Path) -> io::Result<Self> {
        let home = fs::canonicalize(home)?;
        let guard = Self::lexical(&home)
            .map_err(|why| io::Error::new(io::ErrorKind::InvalidInput, why.to_string()))?;
        Ok(Self { rules_off: rules_off::RulesOff::read(&home), ..guard })
    }

    /// Creates a guard without touching the disk, e.g. to validate rules
    /// against an imaginary home. `home` must already be free of symlinks.
    pub fn lexical(home: &Path) -> Result<Self, DenyReason> {
        let home_key = path_key(home)?;
        system_denial(&home_key, None)?;
        Ok(Self { home: home.to_path_buf(), home_key, rules_off: Default::default() })
    }

    /// Whether a rule may move or run anything, see `guard/rules_off.rs`.
    pub fn check_rule(&self, rule_id: &str) -> Result<(), DenyReason> {
        match &self.rules_off {
            rules_off::RulesOff::List(ids) if ids.contains(rule_id) => {
                Err(DenyReason::RuleOff(rule_id.into()))
            }
            rules_off::RulesOff::Unreadable(why) => {
                Err(DenyReason::RulesOffUnreadable(why.clone()))
            }
            _ => Ok(()),
        }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Checks the path text against the deny list. Does not touch the disk.
    pub fn check(&self, path: &Path) -> Result<(), DenyReason> {
        let key = path_key(path)?;
        system_denial(&key, Some(&self.home_key))?;

        if self.home_key.starts_with(&key) {
            return Err(DenyReason::ContainsProtected("the home folder".into()));
        }
        if let Some(inside) = key.strip_prefix(self.home_key.as_slice()) {
            for tree in HOME_TREES {
                deny_tree(inside, &split(tree), || format!("~/{tree}"))?;
            }
            for folder in HOME_FOLDERS {
                if inside == split(folder) {
                    return Err(DenyReason::Protected(format!("~/{folder}")));
                }
            }
        }
        Ok(())
    }

    /// [`PathGuard::check`] for a path that is about to move or be deleted. Adds the
    /// allowlist for folders of AI agents, which may still be shown.
    pub fn check_change(&self, path: &Path) -> Result<(), DenyReason> {
        self.check(path)?;
        self.check_agents(path)
    }

    /// Only the allowlist for folders of AI agents. Also applies to files the user picked,
    /// which have a guard of their own instead of [`PathGuard::check`].
    pub fn check_agents(&self, path: &Path) -> Result<(), DenyReason> {
        let key = path_key(path)?;
        agents::agent_denial(&key, key.strip_prefix(self.home_key.as_slice()))
    }

    /// [`PathGuard::admit`] for a path that is about to move or be deleted.
    pub fn admit_change(&self, path: &Path) -> Result<GuardedPath, DenyReason> {
        self.check_change(path)?;
        self.admit(path)
    }

    /// The places in the home folder that are off limits with everything in them.
    pub(crate) fn protected_places(&self) -> impl Iterator<Item = PathBuf> {
        HOME_TREES.iter().map(|tree| self.home.join(tree))
    }

    /// Full check of something on disk: the deny list, then where the path
    /// really leads, then macOS file flags. Only reads metadata.
    pub fn admit(&self, path: &Path) -> Result<GuardedPath, DenyReason> {
        self.check_parent(path)?;
        deny_restricted(path)?;
        Ok(GuardedPath(path.to_path_buf()))
    }

    /// The same check for a place where something is about to be put back. The
    /// path itself does not exist yet, but its folder must.
    pub fn admit_destination(&self, path: &Path) -> Result<GuardedPath, DenyReason> {
        deny_restricted(self.check_parent(path)?)?;
        Ok(GuardedPath(path.to_path_buf()))
    }

    /// The deny list, and that no parent folder is a link. Returns the parent.
    fn check_parent<'a>(&self, path: &'a Path) -> Result<&'a Path, DenyReason> {
        self.check(path)?;
        // The last component may be a symlink (acting on a link affects only
        // the link), but a linked parent could lead anywhere.
        let parent = path.parent().ok_or(DenyReason::Protected("/".into()))?;
        let real = fs::canonicalize(parent).map_err(|e| DenyReason::Unverifiable(e.kind()))?;
        if path_key(&real)? != path_key(parent)? {
            return Err(DenyReason::SymlinkedParent);
        }
        Ok(parent)
    }
}

/// Splits a path into case-folded components, resolving the aliases macOS
/// always has: `/private/{var,tmp,etc}` is the same as `/{var,tmp,etc}`.
pub(crate) fn path_key(path: &Path) -> Result<Vec<String>, DenyReason> {
    if !path.is_absolute() {
        return Err(DenyReason::NotAbsolute);
    }
    let mut key = Vec::new();
    for component in path.components() {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => return Err(DenyReason::ParentTraversal),
            Component::Prefix(_) => return Err(DenyReason::NotAbsolute),
            Component::Normal(name) => {
                let name = name.to_str().ok_or(DenyReason::NotText)?;
                if name.contains('\0') {
                    return Err(DenyReason::NotText);
                }
                key.push(fold(name));
            }
        }
    }
    if key.len() > 1 && key[0] == "private" && matches!(key[1].as_str(), "var" | "tmp" | "etc") {
        key.remove(0);
    }
    Ok(key)
}

/// Case folding. Upper-casing first catches letters such as 'ſ' (long s), which
/// APFS treats as 's' but plain lower-casing leaves alone.
pub(crate) fn fold(name: &str) -> String {
    name.chars().flat_map(char::to_uppercase).flat_map(char::to_lowercase).collect()
}

fn split(path: &str) -> Vec<String> {
    path.split('/').filter(|part| !part.is_empty()).map(fold).collect()
}

/// Denies `key` if it is inside `tree`, is `tree`, or contains `tree`.
fn deny_tree(key: &[String], tree: &[String], name: impl Fn() -> String) -> Result<(), DenyReason> {
    if key.starts_with(tree) {
        Err(DenyReason::Protected(name()))
    } else if tree.starts_with(key) {
        Err(DenyReason::ContainsProtected(name()))
    } else {
        Ok(())
    }
}

/// The part of the deny list that does not depend on the home folder's contents.
/// `home` is `None` while checking the home folder itself.
fn system_denial(key: &[String], home: Option<&[String]>) -> Result<(), DenyReason> {
    // Exact folders first: "/Library is protected" explains more than "/Library
    // contains /Library/Apple".
    for folder in SYSTEM_FOLDERS {
        if key == split(folder) {
            return Err(DenyReason::Protected((*folder).into()));
        }
    }

    // Hidden entries at the top of a volume are all system-owned: Spotlight,
    // FSEvents, Trash folders, and `/.vol`, which can address any file by inode.
    if key[0].starts_with('.') {
        return Err(DenyReason::Protected(format!("/{}", key[0])));
    }

    let in_usr_local = key.starts_with(&split("/usr/local"));
    for tree in SYSTEM_TREES {
        if !(in_usr_local && *tree == "/usr") {
            deny_tree(key, &split(tree), || (*tree).to_string())?;
        }
    }

    // Another disk may hold a whole macOS install, so the same list applies there.
    if key[0] == "volumes" {
        return match &key[1..] {
            [_] => Err(DenyReason::Protected("a volume's top folder".into())),
            [_, rest @ ..] if !home.is_some_and(|h| key.starts_with(h)) => {
                system_denial(rest, home)
            }
            _ => Ok(()),
        };
    }

    if let Some(home) = home
        && !key.starts_with(home)
        && !home.starts_with(key)
    {
        if key[0] == "users" || key[0] == "home" {
            return Err(DenyReason::OtherUser);
        }
        // Per-user temporary folders, which macOS manages by itself.
        if key.starts_with(&split("/var/folders")) {
            return Err(DenyReason::Protected("/var/folders".into()));
        }
    }
    Ok(())
}

fn deny_restricted(path: &Path) -> Result<(), DenyReason> {
    let meta = fs::symlink_metadata(path).map_err(|e| DenyReason::Unverifiable(e.kind()))?;
    if is_restricted(&meta) { Err(DenyReason::RestrictedFlag) } else { Ok(()) }
}

#[cfg(target_os = "macos")]
pub(crate) fn is_restricted(meta: &fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    // From <sys/stat.h>.
    const UF_IMMUTABLE: u32 = 0x0000_0002;
    const UF_DATAVAULT: u32 = 0x0000_0080;
    const SF_IMMUTABLE: u32 = 0x0002_0000;
    const SF_RESTRICTED: u32 = 0x0008_0000;
    const SF_NOUNLINK: u32 = 0x0010_0000;
    let blocked = UF_IMMUTABLE | UF_DATAVAULT | SF_IMMUTABLE | SF_RESTRICTED | SF_NOUNLINK;
    meta.st_flags() & blocked != 0
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn is_restricted(_: &fs::Metadata) -> bool {
    false
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    const HOME: &str = "/Users/alex";

    fn guard() -> PathGuard {
        PathGuard::lexical(Path::new(HOME)).unwrap()
    }

    fn check(path: &str) -> Result<(), DenyReason> {
        guard().check(Path::new(path))
    }

    #[track_caller]
    fn assert_denied(path: &str) {
        assert!(check(path).is_err(), "{path} must be denied");
    }

    #[track_caller]
    fn assert_allowed(path: &str) {
        assert_eq!(check(path), Ok(()), "{path} must be allowed");
    }

    /// Every way to name a protected tree must be refused.
    fn assert_tree_denied(tree: &str) {
        for path in [
            tree.to_string(),
            format!("{tree}/"),
            format!("{tree}/child"),
            format!("{tree}/deep/er/child"),
            tree.to_uppercase(),
            tree.to_lowercase(),
            tree.replace('/', "//"),
            tree.replace('/', "/./"),
            tree.replace('s', "ſ"),
        ] {
            assert_denied(&path);
        }
        for ancestor in Path::new(tree).ancestors() {
            assert_denied(ancestor.to_str().unwrap());
        }
    }

    #[test]
    fn every_system_tree_is_denied_however_it_is_written() {
        for tree in SYSTEM_TREES {
            assert_tree_denied(tree);
        }
    }

    #[test]
    fn every_home_tree_is_denied_however_it_is_written() {
        for tree in HOME_TREES {
            assert_tree_denied(&format!("{HOME}/{tree}"));
        }
    }

    #[test]
    fn protected_folders_are_denied_but_their_contents_may_be_allowed() {
        for folder in SYSTEM_FOLDERS {
            assert_denied(folder);
        }
        for folder in HOME_FOLDERS {
            assert_denied(&format!("{HOME}/{folder}"));
            assert_allowed(&format!("{HOME}/{folder}/com.example.thing"));
        }
    }

    /// Spelled out separately so that editing the lists above cannot silently
    /// drop something the safety model promises.
    #[test]
    fn promised_locations_are_denied() {
        for path in [
            "/",
            "/System",
            "/System/Library/Caches",
            "/System/Volumes/Data/Users/alex/Library/Caches/com.example",
            "/usr",
            "/usr/bin/ls",
            "/usr/lib/dyld",
            "/usr/libexec",
            "/usr/share/man",
            "/usr/localfoo",
            "/bin/sh",
            "/sbin/mount",
            "/Library/Apple/System/Library",
            "/var/db/receipts",
            "/private/var/db/dslocal",
            "/var/protected/trustd",
            "/private/var/protected/trustd",
            "/private/etc/hosts",
            "/private",
            "/private/something",
            "/Users/alex/Library/Mobile Documents/com~apple~CloudDocs/a.txt",
            "/Users/alex/Library/CloudStorage/GoogleDrive-x/file",
            "/Users/alex/Library/Keychains/login.keychain-db",
            "/Users/alex/.ssh/id_ed25519",
            "/Users/alex/Library/Application Support/Undust/journal.jsonl",
            "/Users/alex/Library/Application Support/Sweep/Quarantine/x",
            "/Users/alex/Documents/taxes.pdf",
            "/Users/alex/Library/Application Support/Google/Chrome/Default/Login Data",
            "/Users/alex/Library/Application Support/BraveSoftware/Brave-Browser/Default/Cookies",
            "/Users/alex/Library/Application Support/Microsoft Edge/Default/History",
            "/Users/alex/Library/Application Support/Arc/User Data/Default/Bookmarks",
            "/Users/alex/Library/Application Support/Firefox/Profiles/x/logins.json",
            "/Users/alex/Library/Safari/History.db",
            "/Users/alex/Library/Application Support/AddressBook/AddressBook-v22.abcddb",
            "/Users/alex/Library/Group Containers/group.com.apple.notes/NoteStore.sqlite",
            "/Users/alex/Library/Reminders",
            "/Users/alex/.gradle/gradle.properties",
            "/Users/alex/.docker/config.json",
            "/Users/alex/.ollama",
            "/Users/alex/.cache/huggingface/token",
            "/Users/alex/.lmstudio",
            "/Users/alex",
            "/Users/alex/Library",
            "/Users/alex/Library/Caches",
        ] {
            assert_denied(path);
        }
    }

    #[test]
    fn ordinary_cleanup_targets_are_allowed() {
        for path in [
            "/usr/local/Homebrew/thing",
            "/usr/local/lib/node_modules",
            "/opt/homebrew/var/log/x.log",
            "/Library/Caches/com.example",
            "/Library/Logs/DiagnosticReports/x.crash",
            "/private/var/log/install.log",
            "/Applications/Example.app",
            "/tmp/build",
            "/Users/alex/Library/Caches/com.example",
            "/Users/alex/Library/Developer/Xcode/DerivedData",
            "/Users/alex/Library/Developer/Xcode/DerivedData/App-abc",
            "/Users/alex/Downloads/installer.dmg",
            "/Users/alex/.npm/_cacache",
            "/Users/alex/.cargo/registry/cache",
            "/Users/ALEX/library/caches/com.example",
            // Similar names are not the protected ones.
            "/Systems",
            "/Library/AppleThing",
            "/Users/alex/Library/Mobile Documents Backup",
        ] {
            assert_allowed(path);
        }
    }

    #[test]
    fn hidden_top_level_entries_are_denied() {
        for path in ["/.vol/1/2", "/.Spotlight-V100", "/.fseventsd/x", "/.nofollow/System"] {
            assert_denied(path);
        }
    }

    #[test]
    fn other_volumes_follow_the_same_list() {
        for path in [
            "/Volumes",
            "/Volumes/Backup",
            "/Volumes/Backup/System/Library",
            "/Volumes/Backup/usr/bin",
            "/Volumes/Backup/private/var/db",
            "/Volumes/Backup/Library",
            "/Volumes/Backup/.Spotlight-V100",
            "/Volumes/Backup/Users/sam/file",
            "/Volumes/Backup/Backups.backupdb/Mac/2026-12-01-101010.inProgress",
        ] {
            assert_denied(path);
        }
        assert_allowed("/Volumes/Backup/old-builds/x");
    }

    #[test]
    fn other_users_and_shared_temp_are_denied() {
        assert_eq!(check("/Users/sam/Library/Caches/x"), Err(DenyReason::OtherUser));
        assert_eq!(check("/Users/alexander/x"), Err(DenyReason::OtherUser));
        assert_eq!(check("/Users/Shared/x"), Err(DenyReason::OtherUser));
        assert_denied("/var/folders/ab/xyz/C/com.apple.QuickLook.thumbnailcache");
        assert_denied("/private/var/folders/ab");
    }

    #[test]
    fn malformed_paths_are_denied() {
        assert_eq!(check(""), Err(DenyReason::NotAbsolute));
        assert_eq!(check("relative/path"), Err(DenyReason::NotAbsolute));
        assert_eq!(check("~/Library/Caches/x"), Err(DenyReason::NotAbsolute));
        assert_eq!(check("/tmp/../System"), Err(DenyReason::ParentTraversal));
        assert_eq!(check("/Users/alex/Library/Caches/x/.."), Err(DenyReason::ParentTraversal));
        assert_eq!(check("/tmp/a\0b"), Err(DenyReason::NotText));
    }

    #[test]
    fn reasons_name_the_protected_place() {
        assert_eq!(check("/usr/bin"), Err(DenyReason::Protected("/usr".into())));
        assert_eq!(
            check("/Users/alex/Library/Application Support"),
            Err(DenyReason::ContainsProtected("~/Library/Application Support/CloudDocs".into()))
        );
    }

    #[test]
    fn a_system_folder_cannot_pose_as_home() {
        for home in ["/", "/System", "/System/x", "/usr/lib", "/Library", "/Users", "/var/db/x"] {
            assert!(PathGuard::lexical(Path::new(home)).is_err(), "{home}");
        }
        for home in ["/Users/alex", "/home/alex", "/root", "/var/folders/a/T/h", "/Volumes/X/h"] {
            assert!(PathGuard::lexical(Path::new(home)).is_ok(), "{home}");
        }
    }

    #[test]
    fn a_home_on_another_volume_works() {
        let guard = PathGuard::lexical(Path::new("/Volumes/Ext/Users/alex")).unwrap();
        assert!(guard.check(Path::new("/Volumes/Ext/Users/alex/Library/Caches/x")).is_ok());
        assert!(guard.check(Path::new("/Volumes/Ext/Users/alex/.ssh/id")).is_err());
        assert!(guard.check(Path::new("/Volumes/Ext/Users/sam/x")).is_err());
        assert!(guard.check(Path::new("/Volumes/Ext/Users")).is_err());
    }

    #[test]
    fn admit_refuses_symlinked_parents_and_missing_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        fs::create_dir_all(home.join("real/child")).unwrap();
        fs::create_dir_all(tmp.path().join("outside/child")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("outside"), home.join("link")).unwrap();
        let guard = PathGuard::for_home(&home).unwrap();
        let home = guard.home().to_path_buf();

        assert!(guard.admit(&home.join("real/child")).is_ok());
        assert!(guard.admit(&home.join("link")).is_ok(), "the link itself is inside home");
        assert_eq!(guard.admit(&home.join("link/child")), Err(DenyReason::SymlinkedParent));
        assert_eq!(
            guard.admit(&home.join("real/missing")),
            Err(DenyReason::Unverifiable(io::ErrorKind::NotFound))
        );

        assert!(guard.admit_destination(&home.join("real/missing")).is_ok());
        assert_eq!(
            guard.admit_destination(&home.join("link/missing")),
            Err(DenyReason::SymlinkedParent)
        );
        assert!(guard.admit_destination(&home.join("missing/x")).is_err());
        assert!(guard.admit_destination(&home.join(".ssh/id")).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn admit_refuses_restricted_flags() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("locked");
        fs::write(&file, "x").unwrap();
        let guard = PathGuard::for_home(tmp.path()).unwrap();
        let file = guard.home().join("locked");
        let chflags = |flag| {
            assert!(
                std::process::Command::new("chflags")
                    .arg(flag)
                    .arg(&file)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        chflags("uchg");
        assert_eq!(guard.admit(&file), Err(DenyReason::RestrictedFlag));
        chflags("nouchg");
        assert!(guard.admit(&file).is_ok());
    }
}
