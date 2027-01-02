//! macOS keeps its list of login items and background programs, the one shown in
//! System Settings, in a small database: an archive written by `NSKeyedArchiver`.
//!
//! The format is not documented. This was written against what macOS 26 stores
//! and `sudo sfltool dumpbtm` prints for it. Undust never runs that command,
//! because it asks for an administrator password.

use std::{
    fs,
    path::{Path, PathBuf},
};

use plist::{Dictionary, Value};

use super::plist::{MAX_DATABASE, ReadError, read};

const APP: u64 = 0x2;
const LOGIN_ITEM: u64 = 0x4;
const AGENT: u64 = 0x8;
const DAEMON: u64 = 0x10;

const ENABLED: u64 = 0x1;
const ALLOWED: u64 = 0x2;

/// One entry, reduced to what the audit uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The account it belongs to, as a UUID.
    pub user: String,
    kind: u64,
    disposition: u64,
    pub identifier: String,
    pub name: Option<String>,
    /// A `file:` address, or a path inside `container`.
    pub url: Option<String>,
    pub executable: Option<String>,
    /// The identifier of the app this is part of, or of its developer.
    pub container: Option<String>,
}

impl Entry {
    pub fn is_app(&self) -> bool {
        self.kind & APP != 0
    }

    pub fn is_login_item(&self) -> bool {
        self.kind & LOGIN_ITEM != 0
    }

    pub fn is_agent(&self) -> bool {
        self.kind & AGENT != 0
    }

    pub fn is_daemon(&self) -> bool {
        self.kind & DAEMON != 0
    }

    /// Registered by the app and not switched off by the user.
    pub fn is_on(&self) -> bool {
        self.disposition & (ENABLED | ALLOWED) == ENABLED | ALLOWED
    }

    /// Where the item is on disk: its settings file, or the app itself.
    pub fn path(&self, all: &[Entry]) -> Option<PathBuf> {
        let url = self.url.as_deref()?;
        if let Some(path) = file_url(url) {
            return Some(path);
        }
        // Must stay inside the app.
        let relative = PathBuf::from(percent_decode(url)?);
        let inside = relative.components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if !inside {
            return None;
        }
        Some(self.app(all)?.join(relative))
    }

    /// The app that contains this entry.
    pub fn app(&self, all: &[Entry]) -> Option<PathBuf> {
        let container = self.container.as_deref()?;
        let app = all.iter().find(|e| e.user == self.user && e.identifier == container)?;
        file_url(app.url.as_deref()?)
    }
}

pub fn file_url(url: &str) -> Option<PathBuf> {
    let path = percent_decode(url.strip_prefix("file://")?)?;
    // `components` drops the slash at the end of a folder's address.
    path.starts_with('/').then(|| Path::new(&path).components().collect())
}

fn percent_decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            out.push(u8::from_str_radix(str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok().filter(|text| !text.contains('\0'))
}

/// Reads the newest `BackgroundItems-v*.btm` in `folder`.
/// Also says how many entries it could not make sense of.
pub fn load(folder: &Path) -> Result<(Vec<Entry>, usize), ReadError> {
    let mut newest = None;
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let version = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("BackgroundItems-v")?.strip_suffix(".btm"))
            .and_then(|n| n.parse::<u32>().ok());
        if let Some(version) = version {
            newest = newest.max(Some((version, path)));
        }
    }
    let (_, path) = newest.ok_or(ReadError::Missing)?;
    parse(&read(&path, MAX_DATABASE)?)
        .ok_or_else(|| ReadError::Malformed("not a list of background items".into()))
}

pub fn parse(value: &Value) -> Option<(Vec<Entry>, usize)> {
    let archive = Archive::new(value)?;
    let store = archive.dict(value.as_dictionary()?.get("$top")?.as_dictionary()?.get("store")?)?;
    let users = archive.dict(store.get("itemsByUserIdentifier")?)?;
    let mut entries = Vec::new();
    let mut skipped = 0;
    let ids = users.get("NS.keys")?.as_array()?;
    for (user, items) in ids.iter().zip(users.get("NS.objects")?.as_array()?) {
        let user = archive.text(user)?;
        for item in archive.list(items)? {
            match archive.dict(item).and_then(|item| archive.entry(&user, item)) {
                Some(entry) => entries.push(entry),
                None => skipped += 1,
            }
        }
    }
    Some((entries, skipped))
}

/// `NSKeyedArchiver` stores a flat list of objects that refer to each other by
/// number.
struct Archive<'a> {
    objects: &'a [Value],
}

impl<'a> Archive<'a> {
    fn new(value: &'a Value) -> Option<Self> {
        Some(Self { objects: value.as_dictionary()?.get("$objects")?.as_array()? })
    }

    /// Follows one reference. Never more, so a circle of them cannot trap us.
    fn resolve(&self, value: &'a Value) -> Option<&'a Value> {
        match value.as_uid() {
            Some(uid) => self.objects.get(usize::try_from(uid.get()).ok()?),
            None => Some(value),
        }
    }

    fn dict(&self, value: &'a Value) -> Option<&'a Dictionary> {
        self.resolve(value)?.as_dictionary()
    }

    fn list(&self, value: &'a Value) -> Option<&'a Vec<Value>> {
        self.dict(value)?.get("NS.objects")?.as_array()
    }

    fn text(&self, value: &'a Value) -> Option<String> {
        self.resolve(value)?.as_string().filter(|t| *t != "$null").map(String::from)
    }

    fn entry(&self, user: &str, item: &'a Dictionary) -> Option<Entry> {
        let number = |key: &str| item.get(key).and_then(Value::as_unsigned_integer);
        let text = |key: &str| item.get(key).and_then(|v| self.text(v)).filter(|t| !t.is_empty());
        Some(Entry {
            user: user.to_string(),
            kind: number("type")?,
            disposition: number("disposition")?,
            identifier: text("identifier")?,
            name: text("name"),
            url: item
                .get("url")
                .and_then(|url| self.dict(url))
                .and_then(|url| self.text(url.get("NS.relative")?)),
            executable: text("executablePath"),
            container: text("container"),
        })
    }
}

/// The UUID macOS uses for the account with this number in the database.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn user_uuid(uid: u32) -> Option<String> {
    unsafe extern "C" {
        // From <membership.h>, part of the system library.
        fn mbr_uid_to_uuid(uid: libc::uid_t, uuid: *mut u8) -> libc::c_int;
    }
    let mut uuid = [0u8; 16];
    // SAFETY: the function writes exactly 16 bytes.
    if unsafe { mbr_uid_to_uuid(uid, uuid.as_mut_ptr()) } != 0 {
        return None;
    }
    let hex: String = uuid.iter().map(|byte| format!("{byte:02X}")).collect();
    Some([&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-"))
}

#[cfg(not(target_os = "macos"))]
pub fn user_uuid(_uid: u32) -> Option<String> {
    None
}

/// Daemons are filed under the made-up user -2, and some things under root.
pub fn is_system_user(uuid: &str) -> bool {
    matches!(uuid, "FFFFEEEE-DDDD-CCCC-BBBB-AAAAFFFFFFFE" | "FFFFEEEE-DDDD-CCCC-BBBB-AAAA00000000")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_become_paths() {
        assert_eq!(
            file_url("file:///Applications/My%20App.app/"),
            Some("/Applications/My App.app".into())
        );
        for bad in ["file://host/x", "https://example.com/", "file:///a%2", "file:///a%+1"] {
            assert_eq!(file_url(bad), None, "{bad}");
        }
        assert_eq!(file_url("file:///a%00b"), None);
    }

    #[test]
    fn parts_of_an_app_are_found_inside_it() {
        let app = Entry {
            user: "U".into(),
            identifier: "2.com.example".into(),
            url: Some("file:///Applications/Example.app/".into()),
            ..Entry::default()
        };
        let part = |url: &str| Entry {
            user: "U".into(),
            url: Some(url.into()),
            container: Some("2.com.example".into()),
            ..Entry::default()
        };
        let all = [app];
        assert_eq!(
            part("Contents/Library/LoginItems/Helper.app").path(&all),
            Some("/Applications/Example.app/Contents/Library/LoginItems/Helper.app".into())
        );
        assert_eq!(part("../Other.app").path(&all), None);
        assert_eq!(part("Contents").path(&[]), None);
    }
}
