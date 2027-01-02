//! What a browser keeps in its profiles, sorted by what losing it would mean. For
//! `undust report`.
//!
//! This only says where things are. Of the contents it reads two kinds of small file that
//! say which website a folder with a random name belongs to, and keeps the name of the
//! host, never an address. Like everything about profiles, it needs the consent of the user.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use super::{BROWSERS, Browser, BrowserPlaces, Engine, ProfileAccess, chromium, firefox};
use crate::{audit::plist::read_bytes, measure::list};

/// Enough for a list of caches with long names.
const MAX_INDEX: u64 = 4 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum StoreKind {
    /// Pages, code, graphics and icons.
    Caches,
    ServiceWorkers,
    IndexedDb,
    LocalStorage,
    /// Files and older kinds of database that websites keep.
    OtherSiteData,
    History,
    Cookies,
    Passwords,
    Sessions,
}

/// One kind of data in one profile.
#[derive(Debug)]
pub(crate) struct Store {
    pub browser: &'static str,
    pub browser_id: &'static str,
    /// As the browser shows it. `None` if it is for all profiles.
    pub profile: Option<String>,
    /// The name of its folder.
    pub folder: Option<String>,
    pub kind: StoreKind,
    /// What it consists of, by website or by kind of cache. Not all of it has to exist.
    pub parts: Vec<(String, Vec<PathBuf>)>,
}

/// For everything whose website is not known.
pub(crate) const UNKNOWN_SITE: &str = "unknown website";

/// The browsers of this Mac, with the names of their processes.
pub(crate) fn processes(bundle_id: &str) -> &'static [&'static str] {
    BROWSERS.iter().find(|b| b.bundle_id == bundle_id).map_or(&[], |browser| browser.processes)
}

/// Looks at nothing without the consent.
pub(crate) fn stores(places: &BrowserPlaces, access: ProfileAccess) -> Vec<Store> {
    if access == ProfileAccess::NotAllowed {
        return Vec::new();
    }
    let mut found = Vec::new();
    for browser in &BROWSERS {
        match browser.kind {
            Engine::Chromium { folder, .. } => {
                chromium_stores(&places.support().join(folder), browser, &mut found);
            }
            Engine::Firefox => firefox_stores(places, browser, &mut found),
            Engine::Safari => safari_stores(places, browser, &mut found),
        }
    }
    found.retain(|store| {
        store.parts.iter().any(|(_, paths)| paths.iter().any(|path| is_there(path)))
    });
    found
}

fn is_there(path: &Path) -> bool {
    // Not being allowed to look is not the same as nothing.
    path.symlink_metadata().map_or_else(|e| e.kind() != std::io::ErrorKind::NotFound, |_| true)
}

struct Profile<'a> {
    browser: &'static Browser,
    name: Option<String>,
    folder: Option<String>,
    path: &'a Path,
}

impl Profile<'_> {
    fn store(&self, kind: StoreKind, parts: Vec<(String, Vec<PathBuf>)>) -> Store {
        Store {
            browser: self.browser.name,
            browser_id: self.browser.bundle_id,
            profile: self.name.clone(),
            folder: self.folder.clone(),
            kind,
            parts,
        }
    }

    /// Parts with fixed names in the profile.
    fn fixed(&self, kind: StoreKind, parts: &[(&str, &[&str])]) -> Store {
        let parts = parts.iter().map(|(what, names)| {
            (what.to_string(), names.iter().map(|name| self.path.join(name)).collect())
        });
        self.store(kind, parts.collect())
    }

    /// Everything directly in the profile whose name begins like this: SQLite and the
    /// browsers put `-journal`, `-wal` and numbers behind the names of their files.
    fn starting(&self, kind: StoreKind, what: &str, starts: &[&str], all: &[PathBuf]) -> Store {
        let fits = |path: &&PathBuf| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            starts.iter().any(|start| {
                name.strip_prefix(start)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', ' ', '.']))
            })
        };
        self.store(kind, vec![(what.into(), all.iter().filter(fits).cloned().collect())])
    }
}

/// Files and folders by website.
#[derive(Default)]
struct Sites(BTreeMap<String, Vec<PathBuf>>);

impl Sites {
    fn add(&mut self, site: Option<String>, path: PathBuf) {
        self.0.entry(site.unwrap_or_else(|| UNKNOWN_SITE.into())).or_default().push(path);
    }

    fn into_parts(self) -> Vec<(String, Vec<PathBuf>)> {
        self.0.into_iter().collect()
    }
}

fn children(folder: &Path) -> Vec<PathBuf> {
    list(folder).unwrap_or_default()
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn chromium_stores(folder: &Path, browser: &'static Browser, found: &mut Vec<Store>) {
    let mut roots = vec![folder];
    // Arc keeps its profiles in `User Data`, and older versions kept caches next to it.
    if folder.ends_with("User Data") {
        roots.extend(folder.parent());
    }
    let shared: [(&str, &[&str]); 3] = [
        ("graphics", &["GrShaderCache", "GraphiteDawnCache", "ShaderCache"]),
        ("extension downloads", &["component_crx_cache", "extensions_crx_cache"]),
        ("crash reports that were sent", &["Crashpad/completed"]),
    ];
    let parts = shared.iter().map(|(what, names)| {
        let paths = roots.iter().flat_map(|root| names.iter().map(|name| root.join(name)));
        (what.to_string(), paths.collect())
    });
    let profile = Profile { browser, name: None, folder: None, path: folder };
    found.push(profile.store(StoreKind::Caches, parts.collect()));
    for (name, path) in chromium::profiles(folder).unwrap_or_default() {
        let folder = Some(name_of(&path));
        let profile = Profile { browser, name: Some(name), folder, path: &path };
        found.push(profile.fixed(
            StoreKind::Caches,
            &[
                ("pages", &["Cache", "Application Cache", "Media Cache"]),
                ("code", &["Code Cache"]),
                (
                    "graphics",
                    &[
                        "GPUCache",
                        "DawnCache",
                        "DawnGraphiteCache",
                        "DawnWebGPUCache",
                        "GrShaderCache",
                        "GraphiteDawnCache",
                        "ShaderCache",
                    ],
                ),
                ("icons", &["Favicons", "Favicons-journal"]),
            ],
        ));

        let mut workers = Sites::default();
        for cache in children(&path.join("Service Worker/CacheStorage")) {
            workers.add(cache_owner(&cache.join("index.txt")), cache);
        }
        let mut workers = workers.into_parts();
        let shared = ["Service Worker/ScriptCache", "Service Worker/Database"];
        workers.push(("programs of websites".into(), shared.map(|p| path.join(p)).into()));
        found.push(profile.store(StoreKind::ServiceWorkers, workers));

        let mut databases = Sites::default();
        for database in children(&path.join("IndexedDB")) {
            let name = name_of(&database);
            // Those are counted with the extensions.
            if !name.starts_with("chrome-extension_") {
                databases.add(origin_in_name(&name), database);
            }
        }
        found.push(profile.store(StoreKind::IndexedDb, databases.into_parts()));
        found.push(profile.fixed(
            StoreKind::LocalStorage,
            &[("all websites", &["Local Storage"]), ("open tabs", &["Session Storage"])],
        ));
        found.push(profile.fixed(
            StoreKind::OtherSiteData,
            &[
                ("files", &["File System", "blob_storage"]),
                ("databases", &["databases"]),
                ("storage buckets", &["WebStorage"]),
            ],
        ));

        let mut all = children(&path);
        all.extend(children(&path.join("Network")));
        for (kind, what, starts) in [
            (
                StoreKind::History,
                "history and bookmarks",
                &["History", "Top Sites", "Visited Links", "Shortcuts", "Bookmarks"][..],
            ),
            (StoreKind::Cookies, "cookies", &["Cookies"]),
            (StoreKind::Passwords, "passwords and forms", &["Login Data", "Web Data"]),
            (StoreKind::Sessions, "windows and tabs", &["Sessions", "Current", "Last"]),
        ] {
            found.push(profile.starting(kind, what, starts, &all));
        }
    }
}

fn firefox_stores(places: &BrowserPlaces, browser: &'static Browser, found: &mut Vec<Store>) {
    for (name, path) in firefox::profiles(places).unwrap_or_default() {
        let folder = Some(name_of(&path));
        let profile = Profile { browser, name: Some(name), folder, path: &path };
        found.push(profile.fixed(
            StoreKind::Caches,
            &[
                ("pages", &["cache2"]),
                ("code", &["startupCache"]),
                ("graphics", &["shader-cache"]),
                ("icons", &["favicons.sqlite", "favicons.sqlite-wal", "favicons.sqlite-shm"]),
            ],
        ));
        let mut by_kind: [(StoreKind, &[&str], Sites); 4] = [
            (StoreKind::ServiceWorkers, &["cache"], Sites::default()),
            (StoreKind::IndexedDb, &["idb"], Sites::default()),
            (StoreKind::LocalStorage, &["ls"], Sites::default()),
            (StoreKind::OtherSiteData, &["fs", "sdb"], Sites::default()),
        ];
        for origin in children(&path.join("storage/default")) {
            let name = name_of(&origin);
            if name.starts_with("moz-extension+++") {
                continue;
            }
            for (_, parts, sites) in &mut by_kind {
                for part in parts.iter().map(|part| origin.join(part)).filter(|path| is_there(path))
                {
                    sites.add(origin_in_name(&name), part);
                }
            }
        }
        for (kind, _, sites) in by_kind {
            found.push(profile.store(kind, sites.into_parts()));
        }
        let all = children(&path);
        for (kind, what, starts) in [
            (
                StoreKind::History,
                "history and bookmarks",
                &["places.sqlite", "bookmarkbackups"][..],
            ),
            (StoreKind::Cookies, "cookies", &["cookies.sqlite"]),
            (
                StoreKind::Passwords,
                "passwords and forms",
                &["logins", "key4.db", "cert9.db", "formhistory.sqlite", "autofill"],
            ),
            (StoreKind::Sessions, "windows and tabs", &["sessionstore"]),
        ] {
            found.push(profile.starting(kind, what, starts, &all));
        }
    }
}

fn safari_stores(places: &BrowserPlaces, browser: &'static Browser, found: &mut Vec<Store>) {
    let container = places.home.join("Library/Containers/com.apple.Safari/Data/Library");
    let own = places.home.join("Library/Safari");
    let profile = Profile { browser, name: None, folder: None, path: &container };
    // Without Full Disk Access, not even what is there is known. Measuring says so.
    let closed = places.is_off_limits(&container);
    let web = container.join("WebKit");
    let mut roots = vec![(None, web.join("WebsiteData/Default"))];
    if !closed {
        found.push(
            profile.fixed(
                StoreKind::Caches,
                &[("pages", &["Caches/com.apple.Safari", "Caches/WebKit"])],
            ),
        );
        for store in children(&web.join("WebsiteDataStore")) {
            // Its name is a random number, and only Safari knows which profile that is.
            let short: String = name_of(&store).chars().take(8).collect();
            roots.push((Some(format!("profile {short}")), store.join("Origins")));
        }
        for (name, root) in roots {
            let profile = Profile { browser, folder: name.clone(), name, path: &root };
            let mut by_kind: [(StoreKind, &[&str], Sites); 4] = [
                (StoreKind::ServiceWorkers, &["CacheStorage", "ServiceWorkers"], Sites::default()),
                (StoreKind::IndexedDb, &["IndexedDB"], Sites::default()),
                (StoreKind::LocalStorage, &["LocalStorage"], Sites::default()),
                (StoreKind::OtherSiteData, &["FileSystem", "MediaKeys"], Sites::default()),
            ];
            for origin in children(&root).iter().flat_map(|top| children(top)) {
                let owner = origin_file(&origin.join("origin"));
                for (_, parts, sites) in &mut by_kind {
                    for part in
                        parts.iter().map(|part| origin.join(part)).filter(|path| is_there(path))
                    {
                        sites.add(owner.clone(), part);
                    }
                }
            }
            for (kind, _, sites) in by_kind {
                found.push(profile.store(kind, sites.into_parts()));
            }
        }
        found.push(profile.fixed(StoreKind::Cookies, &[("cookies", &["Cookies"])]));
    }
    let profile = Profile { browser, name: None, folder: None, path: &own };
    for (kind, what, names) in [
        (
            StoreKind::History,
            "history and bookmarks",
            &["History.db", "History.db-wal", "History.db-shm", "Bookmarks.plist"][..],
        ),
        (StoreKind::Sessions, "windows and tabs", &["LastSession.plist"]),
    ] {
        found.push(profile.fixed(kind, &[(what, names)]));
    }
}

/// The host in the name of a folder: `https_www.example.com_0.indexeddb.leveldb` in
/// Chromium, `https+++www.example.com+8443^userContextId=1` in Firefox.
fn origin_in_name(name: &str) -> Option<String> {
    let host = if let Some((_, rest)) = name.split_once("+++") {
        rest.split(['+', '^']).next()?
    } else {
        let origin = name.split(".indexeddb").next()?;
        let (_, rest) = origin.split_once('_')?;
        rest.rsplit_once('_')?.0
    };
    is_host(host).then(|| host.to_ascii_lowercase())
}

/// The host of an address or of what browsers put in front of the keys of a website.
fn host_of(origin: &str) -> Option<String> {
    let (_, rest) = origin.split_once("://")?;
    let authority = rest.split(['/', '^', '?', '#']).next()?;
    // With a user name in it, this is no origin.
    let host = authority.split(':').next().filter(|_| !authority.contains('@'))?;
    is_host(host).then(|| host.to_ascii_lowercase())
}

/// Nothing else ever gets out of here: no path, no user name, no text of a website.
fn is_host(text: &str) -> bool {
    (1..=253).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
}

/// Which website a cache of a service worker belongs to. The file is a protocol buffer
/// with the caches in field 1, whose names can be anything, and the website in field 2.
fn cache_owner(index: &Path) -> Option<String> {
    let bytes = read_bytes(index, MAX_INDEX).ok()?;
    let mut rest = &bytes[..];
    while !rest.is_empty() {
        let tag = varint(&mut rest)?;
        match tag & 7 {
            0 => drop(varint(&mut rest)?),
            1 => rest = rest.get(8..)?,
            5 => rest = rest.get(4..)?,
            2 => {
                let length = usize::try_from(varint(&mut rest)?).ok()?;
                let (field, after) = rest.split_at_checked(length)?;
                if tag >> 3 == 2 {
                    return host_of(std::str::from_utf8(field).ok()?);
                }
                rest = after;
            }
            _ => return None,
        }
    }
    None
}

fn varint(rest: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, after) = rest.split_first()?;
        *rest = after;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

/// Safari's note about the website of a folder: scheme and host, each with its length in
/// front and a byte that says whether it is plain text.
fn origin_file(path: &Path) -> Option<String> {
    let bytes = read_bytes(path, 64 << 10).ok()?;
    let mut rest = &bytes[..];
    let mut text = || -> Option<&str> {
        let (length, after) = rest.split_first_chunk::<4>()?;
        let (&is_plain, after) = after.split_first()?;
        let length = usize::try_from(u32::from_le_bytes(*length)).ok()?;
        let (text, after) = after.split_at_checked(length)?;
        rest = after;
        std::str::from_utf8(text).ok().filter(|_| is_plain == 1)
    };
    let (_scheme, host) = (text()?, text()?);
    is_host(host).then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn only_the_host_is_taken_from_a_name() {
        for (name, host) in [
            ("https_www.example.com_0.indexeddb.leveldb", Some("www.example.com")),
            ("http_localhost_3000.indexeddb.blob", Some("localhost")),
            ("https_a_b.example_0", Some("a_b.example")),
            ("https+++www.Example.com", Some("www.example.com")),
            ("https+++example.com+8443^userContextId=1", Some("example.com")),
            ("https+++example.com^partitionKey=%28https%2Cother.example%29", Some("example.com")),
            ("file__0.indexeddb.leveldb", None),
            ("nothing", None),
            ("https_user@example.com_0", None),
        ] {
            assert_eq!(origin_in_name(name).as_deref(), host, "{name}");
        }
        for (origin, host) in [
            ("https://www.example.com/", Some("www.example.com")),
            ("https://example.com/^0https://top.example", Some("example.com")),
            ("https://example.com:8443/secret?token=1", Some("example.com")),
            ("https://name:password@example.com/", None),
            ("https://name@example.com/", None),
            ("www.example.com", None),
        ] {
            assert_eq!(host_of(origin).as_deref(), host, "{origin}");
        }
    }

    #[test]
    fn the_owner_of_a_cache_is_read_and_the_names_of_its_caches_are_not() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("index.txt");
        let owner = |bytes: &[u8]| {
            fs::write(&file, bytes).unwrap();
            cache_owner(&file)
        };
        let site = b"https://video.example/";
        let mut index = vec![0x0a, 6, 0x0a, 4];
        index.extend(b"name");
        index.extend([0x18, 0x96, 0x01, 0x12, site.len() as u8]);
        index.extend(site);
        assert_eq!(owner(&index).as_deref(), Some("video.example"));
        for broken in [&index[..index.len() - 1], &index[..8], b"", b"\x12\xff\xff", b"\x0b"] {
            assert_eq!(owner(broken), None);
        }
        assert_eq!(cache_owner(&tmp.path().join("missing")), None);
    }

    #[test]
    fn safari_notes_the_website_in_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("origin");
        let mut bytes = Vec::new();
        for text in ["https", "www.example.com"] {
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.push(1);
            bytes.extend(text.as_bytes());
        }
        bytes.extend([0; 24]);
        fs::write(&file, &bytes).unwrap();
        assert_eq!(origin_file(&file).as_deref(), Some("www.example.com"));
        fs::write(&file, &bytes[..12]).unwrap();
        assert_eq!(origin_file(&file), None);
    }
}
