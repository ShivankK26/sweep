//! The path guard for single files that the user picked.
//!
//! [`PathGuard`] refuses everything in the user's document folders, because no rule has
//! any business there. In the Duplicates and Large & Old Files screens the user looks at
//! their own files and picks some of them, and `undust installers` lists the installers among
//! them. This is the only code that lets such a file through, and [`PathGuard`] itself knows
//! nothing about it.
//!
//! It is not a way around the guard. It lifts exactly one refusal, "this is inside of
//! `~/Documents`" (or another folder in [`USER_FOLDERS`]), and is stricter everywhere
//! else:
//!
//! * only in the home folder and on other disks,
//! * nothing in `~/Library` and `~/Applications`, not even caches,
//! * nothing hidden, so no `.ssh`, `.config` or `.git`,
//! * nothing that an app keeps as a package, such as a photo library,
//! * nothing that looks like a key or a password store,
//! * only ordinary files, never folders. So a pick can never include more than what
//!   the user saw.

use std::{fs, path::Path};

use super::{
    DenyReason, GuardedPath, HOME_FOLDERS, HOME_TREES, PathGuard, deny_restricted, deny_tree,
    path_key, split, system_denial,
};

/// The document folders of a user. All of them are in [`HOME_TREES`], and a test makes
/// sure that this list does not grow unnoticed.
const USER_FOLDERS: &[&str] = &["Desktop", "Documents", "Movies", "Music", "Pictures"];

/// Folders at the top of the home folder that hold the files of programs.
const PROGRAM_TREES: &[&str] = &["Library", "Applications"];

/// The same at the top of another disk, which may hold a whole macOS.
const DISK_TREES: &[&str] = &["Library", "Applications", "Users", "Volumes"];

/// Folders that a program manages, wherever they are. A file missing in there breaks it.
const PROGRAM_FOLDERS: &[&str] =
    &["backups.backupdb", "node_modules", "site-packages", "$recycle.bin"];

/// Folders that Finder shows as one document or app. See also [`is_bundle`].
const PACKAGES: &[&str] = &[
    "app",
    "appex",
    "aplibrary",
    "band",
    "bundle",
    "component",
    "download",
    "dsym",
    "fcpbundle",
    "framework",
    "git",
    "imovielibrary",
    "imovieproject",
    "key",
    "kext",
    "logicx",
    "lrdata",
    "lrlibrary",
    "migratedphotolibrary",
    "mpkg",
    "musiclibrary",
    "numbers",
    "pages",
    "photolibrary",
    "photoslibrary",
    "pkg",
    "playground",
    "plugin",
    "prefpane",
    "pvm",
    "qlgenerator",
    "rtfd",
    "saver",
    "sparsebundle",
    "theater",
    "tvlibrary",
    "utm",
    "vmwarevm",
    "vst",
    "vst3",
    "xcarchive",
    "xcodeproj",
    "xcworkspace",
];

/// Files with keys or passwords. In case someone keeps theirs in Documents.
const SECRET_EXTENSIONS: &[&str] =
    &["agilekeychain", "kdb", "kdbx", "keychain", "keychain-db", "opvault", "p12", "pfx", "ppk"];
const SECRET_NAMES: &[&str] = &["id_dsa", "id_ecdsa", "id_ed25519", "id_rsa"];

/// See the module. Made with [`PathGuard::for_picks`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct PickGuard<'a>(&'a PathGuard);

impl PathGuard {
    /// The guard for single files that the user picked. Never use it for what a rule or
    /// Undust itself found.
    pub(crate) fn for_picks(&self) -> PickGuard<'_> {
        PickGuard(self)
    }
}

impl PickGuard<'_> {
    /// Checks the text of a path. Does not touch the disk.
    pub fn check(&self, path: &Path) -> Result<(), DenyReason> {
        let key = path_key(path)?;
        let home = &self.0.home_key;
        system_denial(&key, Some(home))?;
        if home.starts_with(&key) {
            return Err(DenyReason::ContainsProtected("the home folder".into()));
        }
        let names = if let Some(inside) = key.strip_prefix(home.as_slice()) {
            for tree in HOME_TREES {
                let tree_key = split(tree);
                let is_lifted = USER_FOLDERS.contains(tree)
                    && inside.len() > tree_key.len()
                    && inside.starts_with(&tree_key);
                if !is_lifted {
                    deny_tree(inside, &tree_key, || format!("~/{tree}"))?;
                }
            }
            for folder in HOME_FOLDERS {
                if inside == split(folder) {
                    return Err(DenyReason::Protected(format!("~/{folder}")));
                }
            }
            for tree in PROGRAM_TREES {
                deny_tree(inside, &split(tree), || format!("~/{tree}"))?;
            }
            inside
        } else if let [volumes, disk, inside @ ..] = key.as_slice()
            && volumes == "volumes"
            && !disk.starts_with('.')
        {
            for tree in DISK_TREES {
                deny_tree(inside, &split(tree), || format!("{tree} on that disk"))?;
            }
            inside
        } else {
            return Err(DenyReason::OutsideUserFiles);
        };
        check_names(names)
    }

    /// The full check of something on disk. Only reads metadata.
    pub fn admit(&self, path: &Path) -> Result<GuardedPath, DenyReason> {
        self.check_parents(path)?;
        let meta = fs::symlink_metadata(path).map_err(|e| DenyReason::Unverifiable(e.kind()))?;
        if !meta.is_file() {
            return Err(DenyReason::NotAFile);
        }
        deny_restricted(path)?;
        Ok(GuardedPath(path.to_path_buf()))
    }

    /// The same check for the place where a picked file is about to be put back.
    pub fn admit_destination(&self, path: &Path) -> Result<GuardedPath, DenyReason> {
        deny_restricted(self.check_parents(path)?)?;
        Ok(GuardedPath(path.to_path_buf()))
    }

    /// The deny list, that no parent folder is a link, and that none is a bundle.
    /// Returns the parent.
    fn check_parents<'p>(&self, path: &'p Path) -> Result<&'p Path, DenyReason> {
        self.check(path)?;
        let parent = path.parent().ok_or(DenyReason::OutsideUserFiles)?;
        let real = fs::canonicalize(parent).map_err(|e| DenyReason::Unverifiable(e.kind()))?;
        if path_key(&real)? != path_key(parent)? {
            return Err(DenyReason::SymlinkedParent);
        }
        let own = self.0.home();
        // Above the home folder or a disk there is nothing of the user's.
        for folder in parent.ancestors().take_while(|&folder| folder != own) {
            deny_bundle(folder)?;
        }
        Ok(parent)
    }

    /// Whether there can be files to pick right in this folder, or below. The finders
    /// look into no other.
    pub fn enters(&self, folder: &Path) -> bool {
        self.check(&folder.join("file")).is_ok() && deny_bundle(folder).is_ok()
    }

    /// Whether the user may ask to look into this folder, which has to be a real path.
    /// Besides those of [`PickGuard::enters`] that is the home folder and a whole disk.
    pub fn check_root(&self, folder: &Path) -> Result<(), DenyReason> {
        let key = path_key(folder)?;
        let is_disk = key.len() == 2 && key[0] == "volumes" && !key[1].starts_with('.');
        if key == self.0.home_key || is_disk {
            return Ok(());
        }
        self.check(&folder.join("file"))?;
        folder.ancestors().take_while(|&f| f != self.0.home()).try_for_each(deny_bundle)
    }
}

/// `names` are the folders below the home folder or disk, and the file.
fn check_names(names: &[String]) -> Result<(), DenyReason> {
    let Some((file, folders)) = names.split_last() else {
        return Err(DenyReason::OutsideUserFiles);
    };
    if let Some(hidden) = names.iter().find(|name| name.starts_with('.')) {
        return Err(DenyReason::Protected(format!("the hidden '{hidden}'")));
    }
    if let Some(folder) = folders.iter().find(|name| is_managed_name(name)) {
        return Err(DenyReason::Protected(format!("the inside of '{folder}'")));
    }
    // 1Password and Apple's old keychains can be folders too.
    let is_secret = |name: &&String| {
        SECRET_NAMES.contains(&name.as_str())
            || extension(name).is_some_and(|extension| SECRET_EXTENSIONS.contains(&extension))
    };
    if names.iter().any(|name| is_secret(&name)) {
        return Err(DenyReason::Protected(format!("'{file}', which may hold keys or passwords,")));
    }
    Ok(())
}

/// Whether a folder with this name belongs to a program as a whole, such as an app, a photo
/// library or `site-packages`.
pub(crate) fn is_managed_name(name: &str) -> bool {
    let name = super::fold(name);
    PROGRAM_FOLDERS.contains(&name.as_str())
        || extension(&name).is_some_and(|extension| PACKAGES.contains(&extension))
}

/// What is after the last dot of a folded name.
fn extension(name: &str) -> Option<&str> {
    name.rsplit_once('.').map(|(_, extension)| extension)
}

/// Whether a folder is a bundle, for all the kinds that [`PACKAGES`] does not know. Not
/// every bundle has a name that says so: a Java runtime can be in a folder called `arm64`.
fn deny_bundle(folder: &Path) -> Result<(), DenyReason> {
    if folder.join("Contents/Info.plist").symlink_metadata().is_ok() {
        let name = folder.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
        return Err(DenyReason::Protected(format!("the inside of '{name}'")));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::{io, path::PathBuf};

    use super::*;

    const HOME: &str = "/Users/alex";

    fn check(path: &str) -> Result<(), DenyReason> {
        PathGuard::lexical(Path::new(HOME)).unwrap().for_picks().check(Path::new(path))
    }

    #[track_caller]
    fn assert_denied(path: &str) {
        assert!(check(path).is_err(), "{path} must be denied");
    }

    #[test]
    fn exactly_the_document_folders_are_opened() {
        // Adding a folder here has to be a decision, not an accident.
        assert_eq!(USER_FOLDERS, ["Desktop", "Documents", "Movies", "Music", "Pictures"]);
        let general = PathGuard::lexical(Path::new(HOME)).unwrap();
        for folder in USER_FOLDERS {
            assert!(HOME_TREES.contains(folder), "{folder}");
            let inside = format!("{HOME}/{folder}/a/b.zip");
            assert_eq!(check(&inside), Ok(()));
            assert!(general.check(Path::new(&inside)).is_err(), "the general guard still says no");
            assert_denied(&format!("{HOME}/{folder}"));
            assert_denied(&format!("{HOME}/{}/", folder.to_uppercase()));
        }
    }

    /// Everything else that the general guard refuses stays refused, however it is
    /// written.
    #[test]
    fn nothing_else_is_opened() {
        for tree in HOME_TREES.iter().filter(|tree| !USER_FOLDERS.contains(tree)) {
            for path in [
                format!("{HOME}/{tree}"),
                format!("{HOME}/{tree}/child"),
                format!("{HOME}/{tree}/deep/er/child"),
                format!("{HOME}/{}/child", tree.to_uppercase()),
                format!("{HOME}/./{}//child", tree.replace('s', "ſ")),
            ] {
                assert_denied(&path);
            }
        }
        for tree in super::super::SYSTEM_TREES.iter().chain(super::super::SYSTEM_FOLDERS) {
            assert_denied(tree);
            assert_denied(&format!("{tree}/child"));
        }
        for folder in HOME_FOLDERS {
            assert_denied(&format!("{HOME}/{folder}"));
        }
    }

    #[test]
    fn promised_places_are_denied() {
        for path in [
            "/Users/alex",
            "/Users/alex/Library/Caches/com.example/x",
            "/Users/alex/Library/Mail/V10/x.mbox",
            "/Users/alex/Library/Messages/chat.db",
            "/Users/alex/Library/Keychains/login.keychain-db",
            "/Users/alex/Applications/Example.app",
            "/Users/alex/.ssh/id_ed25519",
            "/Users/alex/.config/thing",
            "/Users/alex/.zshrc",
            "/Users/alex/.Trash/x",
            "/Users/alex/Dropbox/x",
            "/Users/alex/Documents/.env",
            "/Users/alex/Documents/project/.git/objects/ab/cd",
            "/Users/alex/Documents/project.git/objects/ab/cd",
            "/Users/alex/Documents/project/node_modules/x/index.js",
            "/Users/alex/Documents/../.ssh/id",
            "/Users/alex/Documents/passwords.kdbx",
            "/Users/alex/Documents/old/id_rsa",
            "/Users/alex/Documents/old/Login.Keychain",
            "/Users/alex/Pictures/Photos Library.photoslibrary/originals/1/x.heic",
            "/Users/alex/Pictures/PHOTOS LIBRARY.PHOTOSLIBRARY/originals/1/x.heic",
            "/Users/alex/Music/Music/Music Library.musiclibrary/Library.musicdb",
            "/Users/alex/Movies/iMovie Library.imovielibrary/x/clip.mov",
            "/Users/alex/Downloads/Tool.app/Contents/MacOS/Tool",
            "/Users/sam/Documents/x",
            "/Users/Shared/x",
            "/Applications/Example.app",
            "/usr/local/lib/x",
            "/opt/homebrew/Cellar/x",
            "/tmp/x",
            "/srv/x",
            "/var/folders/ab/x",
            "/Library/Caches/x",
            "/System/Volumes/Data/Users/alex/Documents/x",
            "/Volumes",
            "/Volumes/Backup",
            "/Volumes/Backup/Library/Caches/x",
            "/Volumes/Backup/Applications/x",
            "/Volumes/Backup/Users/alex/Documents/x",
            "/Volumes/Backup/System/x",
            "/Volumes/Backup/.Trashes/501/x",
            "/Volumes/Backup/Backups.backupdb/Mac/x",
            "relative",
            "",
        ] {
            assert_denied(path);
        }
    }

    #[test]
    fn ordinary_files_of_the_user_are_allowed() {
        for path in [
            "/Users/alex/Documents/taxes.pdf",
            "/Users/alex/documents/TAXES.pdf",
            "/Users/alex/Desktop/a.dmg",
            "/Users/alex/Downloads/a.zip",
            "/Users/alex/Documents/report.pages",
            "/Users/alex/code/app/target/debug/app",
            "/Users/alex/loose-file.iso",
            "/Users/alex/Public/x",
            "/Volumes/Backup/films/a.mkv",
            "/Volumes/Backup/a.mkv",
        ] {
            assert_eq!(check(path), Ok(()), "{path}");
        }
    }

    struct Disk {
        _tmp: tempfile::TempDir,
        guard: PathGuard,
        outside: PathBuf,
    }

    fn disk() -> Disk {
        let tmp = tempfile::tempdir().unwrap();
        for dir in [
            "home/Documents/inner",
            "home/Documents/Odd.thing/Contents",
            "home/java/arm64/Contents/Home/lib",
            "outside",
        ] {
            fs::create_dir_all(tmp.path().join(dir)).unwrap();
        }
        for file in [
            "home/Documents/inner/a",
            "home/Documents/Odd.thing/data",
            "home/Documents/Odd.thing/Contents/Info.plist",
            "home/java/arm64/Contents/Info.plist",
            "home/java/arm64/Contents/Home/lib/ct.sym",
            "outside/a",
        ] {
            fs::write(tmp.path().join(file), "x").unwrap();
        }
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let outside = tmp.path().canonicalize().unwrap().join("outside");
        std::os::unix::fs::symlink(&outside, guard.home().join("Documents/link")).unwrap();
        std::os::unix::fs::symlink(outside.join("a"), guard.home().join("Documents/file-link"))
            .unwrap();
        Disk { _tmp: tmp, guard, outside }
    }

    #[test]
    fn only_real_ordinary_files_are_admitted() {
        let disk = disk();
        let admit = |path: &str| {
            disk.guard.for_picks().admit(&disk.guard.home().join(path)).map(|path| path.to_string())
        };
        assert!(admit("Documents/inner/a").is_ok());
        assert_eq!(admit("Documents/inner"), Err(DenyReason::NotAFile));
        assert_eq!(admit("Documents/file-link"), Err(DenyReason::NotAFile));
        assert_eq!(admit("Documents/link/a"), Err(DenyReason::SymlinkedParent));
        for inside in ["Documents/Odd.thing/data", "java/arm64/Contents/Home/lib/ct.sym"] {
            assert!(matches!(admit(inside), Err(DenyReason::Protected(_))), "{inside}");
        }
        assert_eq!(
            admit("Documents/inner/missing"),
            Err(DenyReason::Unverifiable(io::ErrorKind::NotFound))
        );
        let picks = disk.guard.for_picks();
        assert!(picks.admit(&disk.outside.join("a")).is_err());

        let back = |path: &str| picks.admit_destination(&disk.guard.home().join(path)).is_ok();
        assert!(back("Documents/inner/missing"));
        for path in ["Documents/link/x", "Documents/Odd.thing/x", ".ssh/x", "Documents", "none/x"] {
            assert!(!back(path), "{path}");
        }
    }

    #[test]
    fn finders_stay_out_of_what_cannot_be_picked() {
        let disk = disk();
        let home = disk.guard.home();
        let picks = disk.guard.for_picks();
        for (folder, enters) in [
            ("Documents", true),
            ("Documents/inner", true),
            ("Documents/Odd.thing", false),
            ("java", true),
            ("java/arm64", false),
            ("Documents/a.photoslibrary", false),
            ("Library", false),
            (".cache", false),
            ("Dropbox", false),
        ] {
            assert_eq!(picks.enters(&home.join(folder)), enters, "{folder}");
            assert_eq!(picks.check_root(&home.join(folder)).is_ok(), enters, "{folder}");
        }
        assert!(picks.check_root(home).is_ok());
        assert!(picks.check_root(Path::new("/Volumes/Backup")).is_ok());
        assert!(picks.check_root(&home.join("Documents/Odd.thing/Contents")).is_err());
        for root in ["/", "/Users", "/etc", "/Volumes", "/Volumes/.hidden", "relative"] {
            assert!(picks.check_root(Path::new(root)).is_err(), "{root}");
        }
        assert!(picks.check_root(&disk.outside).is_err());
    }
}
