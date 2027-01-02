//! Finds out what a downloaded file would install, as far as it says so itself. Reads only.

use std::{collections::BTreeSet, io, path::Path, sync::LazyLock};

use plist::{Dictionary, Value};
use regex::Regex;
use roxmltree::Document;

use super::{
    InstallerKind,
    archive::{Zip, is_finished_image, is_xar, read_xar},
};
use crate::{
    audit::plist::parse,
    disk,
    uninstall::apps::{bundle_id, info, text},
    updates::version::is_version,
};

/// What a file is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Contents {
    /// A zip with apps in it.
    Apps {
        apps: Vec<Product>,
        /// Something that is neither an app nor a note about it. It may be the user's.
        other: Option<String>,
    },
    /// A package of the installer of macOS, by component.
    Package(Vec<Component>),
    /// Only the name of the file says what it is.
    Named(Name),
    /// A macOS, iOS or other system.
    System { name: String, version: String, build: Option<String>, for_mac: bool },
    /// An image that can be written to, or that needs a password. More likely a place where
    /// somebody keeps files than something to install.
    OwnImage,
    /// An installer, but nothing says of what.
    Unclear(String),
    /// Not an installer at all, such as a zip with photos.
    NotAnInstaller,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Product {
    /// Without `.app`.
    pub name: String,
    pub bundle_id: Option<String>,
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub id: String,
    pub version: Option<String>,
    /// Those that it puts into the applications folder.
    pub apps: Vec<Product>,
}

pub fn inspect(path: &Path, kind: InstallerKind) -> io::Result<Contents> {
    if path.symlink_metadata()?.is_dir() {
        return Ok(bundle(path));
    }
    let mut file = disk::open_file_to_read(path)?;
    let name = || Name::read(&path.file_stem().unwrap_or_default().to_string_lossy());
    Ok(match kind {
        InstallerKind::DiskImage if is_finished_image(&mut file)? => Contents::Named(name()),
        InstallerKind::DiskImage => Contents::OwnImage,
        InstallerKind::DiscImage => {
            Contents::Unclear("Undust cannot see what is on this disc image".into())
        }
        // Only Apple can sign such a file, so it is what its name says.
        InstallerKind::SignedArchive if is_xar(&mut file) => Contents::Named(name()),
        InstallerKind::SignedArchive => Contents::Unclear("it is damaged".into()),
        InstallerKind::Package => {
            let infos = read_xar(&mut file, &["PackageInfo"])?;
            let components: Option<Vec<_>> = infos.iter().map(|info| component(info)).collect();
            match components {
                Some(components) if !components.is_empty() => Contents::Package(components),
                _ => Contents::Unclear("the package does not say what it installs".into()),
            }
        }
        InstallerKind::Archive => zip(Zip::open(file)?),
        InstallerKind::Firmware => firmware(&mut Zip::open(file)?)?,
        InstallerKind::PartialDownload => Contents::Unclear("it is not complete".into()),
    })
}

/// A package from before 2007, which is a folder.
fn bundle(path: &Path) -> Contents {
    let info = info(path).unwrap_or_default();
    match bundle_id(&info) {
        Some(id) => {
            let version = version(&info);
            Contents::Package(vec![Component { id, version, apps: Vec::new() }])
        }
        None => Contents::Unclear("the package does not say what it installs".into()),
    }
}

fn version(info: &Dictionary) -> Option<String> {
    ["CFBundleShortVersionString", "CFBundleVersion"]
        .into_iter()
        .filter_map(|key| text(info, key))
        .find(|version| is_version(version))
}

/// `None` if it makes no sense.
fn component(info: &[u8]) -> Option<Component> {
    let info = std::str::from_utf8(info).ok()?;
    let document = Document::parse(info).ok()?;
    let root = document.root_element();
    let is_id = |id: &&str| {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || ".-_ +".contains(c);
        !id.is_empty() && id.len() <= 200 && !id.starts_with('.') && id.chars().all(is_plain)
    };
    let id = root.attribute("identifier").filter(is_id)?;
    let known = |version: &str| is_version(version).then(|| version.to_string());
    let folder = root.attribute("install-location").unwrap_or("/");

    let mut apps = Vec::new();
    for bundle in root.descendants().filter(|node| node.has_tag_name("bundle")) {
        let (Some(path), Some(id)) = (bundle.attribute("path"), bundle.attribute("id")) else {
            continue;
        };
        let whole = format!("{folder}/{path}");
        let parts: Vec<_> = whole.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
        // Not the helpers inside of it.
        if let ["Applications", .., app] = parts[..]
            && let Some(name) = app.strip_suffix(".app")
            && parts.iter().filter(|part| part.ends_with(".app")).count() == 1
        {
            let version = ["CFBundleShortVersionString", "CFBundleVersion"]
                .into_iter()
                .find_map(|key| known(bundle.attribute(key)?));
            apps.push(Product { name: name.into(), bundle_id: Some(id.into()), version });
        }
    }
    let version = root.attribute("version").and_then(known);
    Some(Component { id: id.into(), version, apps })
}

/// Files that come with an app and are not worth keeping without it.
const NOTES: &[&str] = &["readme", "license", "licence", "changelog", "copying", "release notes"];

fn zip(mut zip: Zip) -> Contents {
    let mut apps = BTreeSet::new();
    let mut installer = None;
    let mut other = None;
    for name in zip.entries.iter().map(|entry| entry.name.as_str()) {
        let parts: Vec<&str> = name.split('/').collect();
        let (file, folders) = parts.split_last().expect("at least one part");
        // Of an app, only macOS's kind has `Contents`. Its id can end in `.app` too.
        let app = parts.windows(2).position(|two| two[0].ends_with(".app") && two[1] == "Contents");
        if let Some(at) = app {
            apps.insert(parts[..=at].join("/"));
            continue;
        }
        let is_in_app = folders.iter().any(|folder| folder.ends_with(".app"));
        let is_noise = folders.first() == Some(&"__MACOSX") || *file == ".DS_Store";
        if file.is_empty() || is_in_app || is_noise {
            continue;
        }
        let lower = file.to_lowercase();
        if [".pkg", ".mpkg", ".dmg", ".xip"].iter().any(|end| lower.ends_with(end)) {
            installer.get_or_insert_with(|| file.to_string());
        } else if !NOTES.iter().any(|note| lower.starts_with(note)) {
            other.get_or_insert_with(|| name.to_string());
        }
    }
    match installer {
        None if apps.is_empty() => Contents::NotAnInstaller,
        Some(file) if apps.is_empty() => {
            Contents::Unclear(format!("it holds {file}, and Undust does not look into that"))
        }
        // What stays packed cannot be compared, so this is not only about the apps.
        installer => {
            let apps = apps.iter().map(|app| product(&mut zip, app)).collect();
            Contents::Apps { apps, other: installer.or(other) }
        }
    }
}

fn product(zip: &mut Zip, app: &str) -> Product {
    let info = zip.read(&format!("{app}/Contents/Info.plist")).ok();
    let info = match info.and_then(|bytes| parse(&bytes).ok()) {
        Some(Value::Dictionary(info)) => info,
        _ => Dictionary::new(),
    };
    let name = app.rsplit('/').next().unwrap_or(app);
    Product {
        name: name.strip_suffix(".app").unwrap_or(name).into(),
        bundle_id: bundle_id(&info),
        version: version(&info),
    }
}

fn firmware(zip: &mut Zip) -> io::Result<Contents> {
    // Small, unlike the manifest of the build.
    let Ok(Value::Dictionary(info)) = parse(&zip.read("Restore.plist")?) else {
        return Ok(Contents::Unclear("it does not say for which device it is".into()));
    };
    let devices: Vec<&str> = match info.get("SupportedProductTypes") {
        Some(Value::Array(devices)) => devices.iter().filter_map(Value::as_string).collect(),
        _ => Vec::new(),
    };
    let is_mac =
        |device: &&str| ["Mac", "iMac", "VirtualMac"].iter().any(|start| device.starts_with(start));
    let for_mac = devices.iter().any(is_mac);
    let Some(version) = text(&info, "ProductVersion").filter(|v| is_version(v)) else {
        return Ok(Contents::Unclear("it does not say which version it is".into()));
    };
    let name = match devices.first() {
        _ if for_mac => "macOS",
        Some(device) if device.starts_with("iPad") => "iPadOS",
        Some(device) if device.starts_with("iPhone") || device.starts_with("iPod") => "iOS",
        Some(device) if device.starts_with("AppleTV") => "tvOS",
        _ => "a system",
    };
    let build = text(&info, "ProductBuildVersion");
    Ok(Contents::System { name: name.into(), version, build, for_mac })
}

/// What the name of a file says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    /// Only letters and digits, folded. Empty if nothing is left.
    pub key: String,
    pub version: Option<String>,
    /// A test version. Its number alone does not say whether it is newer.
    pub is_test: bool,
}

static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[0-9]+(?:\.[0-9]+)+|[0-9]+(?:_[0-9]+)+").expect("valid regex"));
/// `Tool (1)` is the second download of `Tool`.
static COPY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r" ?\([0-9]{1,3}\)$").expect("valid regex"));
static PROCESSOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)x86[_-]64|x64|amd64|arm64|aarch64").expect("valid regex"));

/// Words that are about the download and not about the app.
const FILLER: &[&str] = &[
    "app",
    "apple",
    "darwin",
    "dmg",
    "for",
    "install",
    "installer",
    "intel",
    "latest",
    "mac",
    "macos",
    "osx",
    "release",
    "setup",
    "silicon",
    "stable",
    "universal",
    "x86",
];
const TEST: &[&str] = &["alpha", "beta", "canary", "dev", "nightly", "preview", "rc"];

impl Name {
    /// Reads the name of a file without its extension.
    pub fn read(stem: &str) -> Self {
        let stem = PROCESSOR.replace_all(stem, " ");
        let stem = COPY.replace(stem.trim(), "");
        let found = VERSION.find(&stem);
        let version = found.map(|found| found.as_str().replace('_', "."));
        // What comes after the version is about the version.
        let start = found.map_or(&*stem, |found| &stem[..found.start()]);
        let words = |text: &str| -> Vec<String> {
            let words = text.split(|c: char| !c.is_alphanumeric());
            words.filter(|word| !word.is_empty()).map(str::to_lowercase).collect()
        };
        let is_test = words(&stem)
            .iter()
            .any(|word| TEST.contains(&word.trim_end_matches(|c: char| c.is_ascii_digit())));
        let mut kept = words(start);
        // The `v` of `v1.2`.
        if version.is_some() && kept.last().is_some_and(|last| last == "v") {
            kept.pop();
        }
        kept.retain(|word| !FILLER.contains(&word.as_str()));
        Self { key: kept.concat(), version, is_test }
    }
}

/// The name of an app, to compare with [`Name::key`].
pub fn name_key(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_file_is_split_into_app_and_version() {
        for (stem, key, version) in [
            ("Firefox 128.0.3", "firefox", Some("128.0.3")),
            ("googlechrome", "googlechrome", None),
            ("Slack-4.39.95-macOS", "slack", Some("4.39.95")),
            ("KeePassXC-2.7.9-arm64", "keepassxc", Some("2.7.9")),
            ("Rectangle0.80", "rectangle", Some("0.80")),
            ("Alfred_5.5_2257", "alfred", Some("5.5")),
            ("iTerm2-3_5_2", "iterm2", Some("3.5.2")),
            ("Tool-v1.2", "tool", Some("1.2")),
            ("Docker Desktop Installer (2)", "dockerdesktop", None),
            ("Visual Studio Code-darwin-universal", "visualstudiocode", None),
            ("tool_x86_64", "tool", None),
            ("Tool for Mac", "tool", None),
            ("Sketch-101", "sketch101", None),
            ("installer", "", None),
            ("1.2.3", "", Some("1.2.3")),
            ("Überblick", "überblick", None),
        ] {
            let name = Name::read(stem);
            assert_eq!((name.key.as_str(), name.version.as_deref()), (key, version), "{stem}");
            assert!(!name.is_test, "{stem}");
        }
        for test in ["Xcode_26.1_beta_3", "Tool-2.0-rc1", "Tool Nightly"] {
            assert!(Name::read(test).is_test, "{test}");
        }
        assert_eq!(name_key("Visual Studio Code"), "visualstudiocode");
    }

    #[test]
    fn a_package_lists_only_the_apps_it_puts_among_the_others() {
        let read = |xml: &str| component(xml.as_bytes());
        let found = read(
            r#"<pkg-info identifier="com.example.pkg" version="2.0" install-location="/">
              <bundle path="./Applications/Tool.app" id="com.example.tool"
                CFBundleShortVersionString="2.0.1"/>
              <bundle path="./Applications/Tool.app/Contents/Helper.app" id="com.example.helper"/>
              <bundle path="./Library/Tool/Agent.app" id="com.example.agent"/>
            </pkg-info>"#,
        );
        let found = found.unwrap();
        assert_eq!((found.id.as_str(), found.version.as_deref()), ("com.example.pkg", Some("2.0")));
        assert_eq!(found.apps.len(), 1);
        assert_eq!(found.apps[0].version.as_deref(), Some("2.0.1"));

        let found = read(
            r#"<pkg-info identifier="a.b" version="1" install-location="/Applications">
              <bundle path="./Tool.app" id="a.tool"/></pkg-info>"#,
        );
        assert_eq!(found.unwrap().apps[0].name, "Tool");
        // An id becomes the name of a file.
        for id in ["", "../../x", "a/b", ".x", "a\u{0}b"] {
            assert_eq!(read(&format!("<pkg-info identifier=\"{id}\"/>")), None, "{id}");
        }
        assert_eq!(read("<pkg-info/>"), None);
        assert_eq!(read("no"), None);
    }
}
