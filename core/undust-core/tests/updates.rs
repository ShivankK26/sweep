//! Looking for app updates with recorded answers. No test uses the network.
#![allow(clippy::disallowed_methods)]

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

use undust_core::{
    PathGuard,
    audit::{Signature, SignatureProbe, Trust},
    network::{Fetch, FetchError},
    uninstall::{AppList, Places, installed_apps},
    updates::{self, Source, Status, UpdatePlaces, UpdateReport},
};

const FEED: &str = "https://paint.example/appcast.xml";
const CASKS: &str = "https://formulae.brew.sh/api/cask.json";
const STORE: &str =
    "https://itunes.apple.com/lookup?entity=desktopSoftware&bundleId=com.example.notes";

fn fixture(name: &str) -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/updates").join(name))
        .unwrap()
}

/// Answers from files, and writes down what was asked.
struct Recorded {
    answers: BTreeMap<String, Vec<u8>>,
    asked: Mutex<Vec<String>>,
}

impl Recorded {
    fn new() -> Self {
        let answers = [(FEED, "appcast.xml"), (CASKS, "cask.json"), (STORE, "lookup.json")];
        Self {
            answers: answers.map(|(url, file)| (url.into(), fixture(file))).into(),
            asked: Mutex::default(),
        }
    }

    fn offline() -> Self {
        Self { answers: BTreeMap::new(), asked: Mutex::default() }
    }

    fn asked(&self) -> Vec<String> {
        let mut asked = self.asked.lock().unwrap().clone();
        asked.sort();
        asked
    }
}

impl Fetch for Recorded {
    fn get(&self, url: &str, _max: u64) -> Result<Vec<u8>, FetchError> {
        self.asked.lock().unwrap().push(url.into());
        self.answers.get(url).cloned().ok_or(FetchError::Status(404))
    }
}

struct Nothing;

impl SignatureProbe for Nothing {
    fn check(&self, _path: &Path) -> Signature {
        Signature::new(Trust::DeveloperId)
    }
}

struct Mac {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    places: UpdatePlaces,
}

impl Mac {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("home")).unwrap();
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let system = guard.home().parent().unwrap().join("system");
        let places = UpdatePlaces {
            home: guard.home().into(),
            caskrooms: vec![system.join("Caskroom"), system.join("none")],
            system: system.clone(),
        };
        let mac = Self { _tmp: tmp, guard, places };
        let version = system.join("System/Library/CoreServices/SystemVersion.plist");
        fs::create_dir_all(version.parent().unwrap()).unwrap();
        fs::write(version, plist(&[("ProductVersion", "15.2")])).unwrap();

        mac.app("Paint", "com.example.paint", "2.0", "200", &[("SUFeedURL", FEED)]);
        mac.app("Notes", "com.example.notes", "3.9", "77", &[]);
        let receipt = mac.path("Notes").join("Contents/_MASReceipt/receipt");
        fs::create_dir_all(receipt.parent().unwrap()).unwrap();
        fs::write(receipt, "x").unwrap();
        mac.app("Chat", "com.example.chat", "5.1", "1", &[]);
        fs::create_dir_all(mac.places.caskrooms[0].join("chat/5.1,20260101")).unwrap();
        mac.app("Editor", "com.example.editor", "1.9", "19", &[]);
        mac.app("Unknown", "com.example.unknown", "1", "1", &[]);
        mac.app("Old", "com.example.old", "1", "1", &[("SUFeedURL", "http://old.example/x")]);
        mac.app("Safari Tool", "com.apple.tool", "1", "1", &[]);
        mac
    }

    fn path(&self, name: &str) -> PathBuf {
        self.guard.home().join(format!("Applications/{name}.app"))
    }

    fn app(&self, name: &str, id: &str, version: &str, build: &str, more: &[(&str, &str)]) {
        let mut info = vec![
            ("CFBundleIdentifier", id),
            ("CFBundleShortVersionString", version),
            ("CFBundleVersion", build),
        ];
        info.extend(more);
        let contents = self.path(name).join("Contents");
        fs::create_dir_all(&contents).unwrap();
        fs::write(contents.join("Info.plist"), plist(&info)).unwrap();
    }

    fn apps(&self) -> AppList {
        let home = self.guard.home();
        let places = Places {
            applications: vec![home.join("Applications")],
            system_library: home.join("none"),
        };
        installed_apps(&places, &self.guard, &Nothing)
    }

    fn report(&self) -> UpdateReport {
        updates::report(&self.places, &self.apps())
    }

    fn check(&self, network: &Recorded) -> UpdateReport {
        updates::check(&self.places, &self.apps(), network)
    }
}

fn plist(values: &[(&str, &str)]) -> String {
    let values: String =
        values.iter().map(|(k, v)| format!("<key>{k}</key><string>{v}</string>")).collect();
    format!("<plist version=\"1.0\"><dict>{values}</dict></plist>")
}

fn status<'a>(report: &'a UpdateReport, name: &str) -> &'a Status {
    &report.apps.iter().find(|update| update.app.name == name).unwrap().status
}

fn available(report: &UpdateReport) -> Vec<(&str, &str)> {
    report.available().map(|(app, latest)| (app.name.as_str(), latest.version.as_str())).collect()
}

#[test]
fn without_a_check_nothing_is_known() {
    let mac = Mac::new();
    let report = mac.report();
    assert_eq!(report.checked_at_unix_ms, None);
    assert_eq!(report.apps.len(), 7);
    assert_eq!(status(&report, "Paint"), &Status::NotChecked);
    assert_eq!(status(&report, "Safari Tool"), &Status::MadeByApple);
    assert!(!mac.guard.home().join("Library").exists(), "looking writes nothing");
}

#[test]
fn each_app_is_asked_about_where_its_updates_come_from() {
    let mac = Mac::new();
    let network = Recorded::new();
    let report = mac.check(&network);
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(available(&report), [("Chat", "5.2"), ("Notes", "4.0"), ("Paint", "2.1")]);

    let find = |name: &str| report.available().find(|(app, _)| app.name == name).unwrap().1;
    let paint = find("Paint");
    assert_eq!(paint.source, Source::Sparkle);
    assert_eq!(paint.page.as_deref(), Some("https://paint.example/news/2.1"));
    assert_eq!(paint.command, None);
    let notes = find("Notes");
    assert_eq!((notes.source, notes.store_id), (Source::AppStore, Some(1_234_567_890)));
    let chat = find("Chat");
    assert_eq!(chat.command.as_deref(), Some("brew upgrade --cask chat"));
    assert_eq!(chat.page.as_deref(), Some("https://chat.example/"));

    assert!(matches!(status(&report, "Editor"), Status::UpToDate(_)));
    let Status::Unknown(why) = status(&report, "Unknown") else { panic!() };
    assert!(why.contains("does not say"), "{why}");
    let Status::Unknown(why) = status(&report, "Old") else { panic!() };
    assert!(why.contains("not encrypted"), "{why}");

    // One request each, and none that names an app which is not from the App Store.
    assert_eq!(network.asked(), [CASKS, STORE, FEED]);
}

#[test]
fn answers_are_kept_and_compared_with_what_is_installed_now() {
    let mac = Mac::new();
    let checked = mac.check(&Recorded::new());
    let report = mac.report();
    assert!(report.checked_at_unix_ms.is_some());
    assert_eq!(report.checked_at_unix_ms, checked.checked_at_unix_ms);
    assert_eq!(available(&report), available(&checked));

    mac.app("Paint", "com.example.paint", "2.1", "210", &[("SUFeedURL", FEED)]);
    mac.app("Chat", "org.other.chat", "0.1", "1", &[]);
    mac.app("New", "com.example.new", "1", "1", &[]);
    let report = mac.report();
    assert!(matches!(status(&report, "Paint"), Status::UpToDate(_)));
    assert_eq!(status(&report, "Chat"), &Status::NotChecked, "it is another app");
    assert_eq!(status(&report, "New"), &Status::NotChecked);

    // The same version with a newer build has to look newer.
    mac.app("Paint", "com.example.paint", "2.1", "205", &[("SUFeedURL", FEED)]);
    assert!(available(&mac.report()).contains(&("Paint", "2.1 (210)")));
}

#[test]
fn without_answers_nothing_looks_up_to_date() {
    let mac = Mac::new();
    let report = mac.check(&Recorded::offline());
    assert!(report.problems[0].contains("Homebrew's list of apps is missing"));
    for name in ["Paint", "Notes", "Chat", "Editor"] {
        assert!(matches!(status(&report, name), Status::Unknown(_)), "{name}");
    }
}

#[test]
fn a_version_for_a_newer_macos_is_not_offered() {
    let mac = Mac::new();
    let version = mac.places.system.join("System/Library/CoreServices/SystemVersion.plist");
    fs::write(version, plist(&[("ProductVersion", "12.7")])).unwrap();
    let report = mac.check(&Recorded::new());
    assert_eq!(available(&report), []);
    let Status::Unknown(why) = status(&report, "Notes") else { panic!() };
    assert!(why.contains("needs macOS 14.0"), "{why}");
    assert!(matches!(status(&report, "Paint"), Status::UpToDate(_)));
}

#[test]
fn a_damaged_or_hostile_copy_of_the_answers_does_no_harm() {
    let mac = Mac::new();
    mac.check(&Recorded::new());
    let file = mac.guard.home().join("Library/Application Support/Undust/updates.json");
    let text = fs::read_to_string(&file).unwrap();
    let hostile = text
        .replace("brew upgrade --cask chat", "brew upgrade --cask chat; rm -rf ~")
        .replace("https://paint.example/news/2.1", "file:///Applications/x.app");
    assert_ne!(hostile, text);
    fs::write(&file, hostile).unwrap();
    let report = mac.report();
    for (app, latest) in report.available() {
        match app.name.as_str() {
            "Chat" => assert_eq!(latest.command, None),
            "Paint" => assert_eq!(latest.page, None),
            _ => {}
        }
    }
    for damaged in ["", "{}", "[1]", &text.replace("\"v\":1", "\"v\":2")] {
        fs::write(&file, damaged).unwrap();
        assert_eq!(mac.report().checked_at_unix_ms, None, "{damaged}");
    }
}
