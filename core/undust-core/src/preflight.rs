//! The last look before something moves. What macOS protects, or what belongs to someone
//! else, stays where it is, with the reason. Only reads.
//!
//! An item that moved but can never be deleted is worse than one that stayed: it blocks
//! emptying the Trash for good (Pearcleaner #616, a container of macOS in the Trash). So
//! everything in a folder is checked, not only the folder.

use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use crate::guard::{fold, is_restricted};

/// Extended attributes that say "hands off", with what they mean.
const PROTECTING: &[(&str, &str)] = &[
    ("com.apple.rootless", "System Integrity Protection guards it"),
    ("com.apple.macl", "macOS lets only certain apps change it (com.apple.macl)"),
];

/// Why an item may not move.
pub(crate) fn check(path: &Path, home: &Path) -> Result<(), String> {
    check_as(path, home, rustix::process::geteuid().as_raw())
}

fn check_as(path: &Path, home: &Path, uid: u32) -> Result<(), String> {
    apple_container(path, home)?;
    let mut folders: Vec<PathBuf> = Vec::new();
    look(path, path, uid, &mut folders)?;
    while let Some(folder) = folders.pop() {
        let entries = fs::read_dir(&folder).map_err(|e| cannot(path, &folder, &e))?;
        for entry in entries {
            let entry = entry.map_err(|e| cannot(path, &folder, &e))?;
            look(path, &entry.path(), uid, &mut folders)?;
        }
    }
    Ok(())
}

/// Checks one thing in the item, and remembers it if it is a folder.
fn look(item: &Path, path: &Path, uid: u32, folders: &mut Vec<PathBuf>) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| cannot(item, path, &e))?;
    let shown = || shown(item, path);
    if meta.uid() != uid {
        return Err(format!("{} belongs to another user", shown()));
    }
    if is_restricted(&meta) {
        return Err(format!("macOS marks {} as restricted or immutable", shown()));
    }
    let names = if meta.is_dir() || path == item {
        attributes(path).map_err(|e| cannot(item, path, &e))?
    } else {
        Vec::new()
    };
    if let Some(why) = protecting(&names) {
        return Err(format!("{}: {why}", shown()));
    }
    if meta.is_dir() {
        folders.push(path.to_path_buf());
    }
    Ok(())
}

/// The containers of Apple's own programs. macOS may refuse to delete one anywhere else,
/// even for an administrator.
fn apple_container(path: &Path, home: &Path) -> Result<(), String> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
    else {
        return Ok(());
    };
    let name = fold(name);
    let library = home.join("Library");
    let is_apple = (parent == library.join("Containers") && name.starts_with("com.apple."))
        || (parent == library.join("Group Containers")
            && (name.starts_with("group.com.apple.") || name.starts_with("com.apple.")));
    if is_apple {
        return Err("it is a container of macOS itself, which macOS may never let go".into());
    }
    Ok(())
}

/// The names of the extended attributes of `path`, one after the other with a zero after
/// each. Empty where the disk has none.
fn attributes(path: &Path) -> io::Result<Vec<u8>> {
    let mut names = vec![0; 1024];
    loop {
        match rustix::fs::llistxattr(path, &mut names[..]) {
            Ok(length) => {
                names.truncate(length);
                return Ok(names);
            }
            Err(rustix::io::Errno::RANGE) => {
                let length = rustix::fs::llistxattr_query(path)?;
                names.resize(length.max(names.len() * 2), 0);
            }
            // The same number on some systems, so not one pattern.
            Err(e) if e == rustix::io::Errno::NOTSUP || e == rustix::io::Errno::OPNOTSUPP => {
                return Ok(Vec::new());
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn protecting(names: &[u8]) -> Option<&'static str> {
    names.split(|&byte| byte == 0).find_map(|name| {
        PROTECTING.iter().find(|(protected, _)| name == protected.as_bytes()).map(|(_, why)| *why)
    })
}

fn cannot(item: &Path, path: &Path, error: &io::Error) -> String {
    format!("{} could not be checked: {error}", shown(item, path))
}

fn shown(item: &Path, path: &Path) -> String {
    match path.strip_prefix(item) {
        Ok(inner) if !inner.as_os_str().is_empty() => format!("{} in it", inner.display()),
        _ => "it".into(),
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    #[test]
    fn attributes_that_protect_are_recognised() {
        assert_eq!(protecting(b""), None);
        assert_eq!(protecting(b"com.apple.quarantine\0user.x\0"), None);
        assert!(protecting(b"com.apple.quarantine\0com.apple.macl\0").unwrap().contains("macl"));
        assert!(protecting(b"com.apple.rootless\0").unwrap().contains("Integrity"));
        assert_eq!(protecting(b"com.apple.rootlessX\0"), None);
    }

    #[test]
    fn containers_of_macos_stay_but_what_is_in_them_may_go() {
        let home = Path::new("/Users/alex");
        let container = |path: &str| apple_container(&home.join(path), home);
        assert!(container("Library/Containers/com.apple.quicklook.ThumbnailsAgent").is_err());
        assert!(container("Library/Containers/COM.APPLE.Notes").is_err());
        assert!(container("Library/Group Containers/group.com.apple.notes").is_err());
        assert!(container("Library/Containers/com.example.app").is_ok());
        assert!(container("Library/Containers/com.apple.x/Data/Library/Caches/y").is_ok());
        assert!(container("Library/Caches/com.apple.x").is_ok());
    }

    #[test]
    fn everything_inside_has_to_belong_to_the_user() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let item = home.join("cache");
        fs::create_dir_all(item.join("deep/er")).unwrap();
        fs::write(item.join("deep/er/file"), "x").unwrap();
        std::os::unix::fs::symlink("/", item.join("link")).unwrap();
        let uid = rustix::process::geteuid().as_raw();
        assert_eq!(check_as(&item, home, uid), Ok(()));
        assert_eq!(check_as(&item.join("deep/er/file"), home, uid), Ok(()));
        // As if someone else ran Undust.
        let why = check_as(&item, home, uid + 1).unwrap_err();
        assert_eq!(why, "it belongs to another user");
        let missing = check_as(&item.join("gone"), home, uid).unwrap_err();
        assert!(missing.contains("could not be checked"), "{missing}");
    }
}
