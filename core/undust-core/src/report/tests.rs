//! Reports about a made-up Mac: a home folder, a folder that stands for the rest of the disk,
//! and recorded answers of other programs.

use std::{
    collections::HashMap,
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde_json::{Value, json};

use super::*;
use crate::{
    OpenPath, Program,
    audit::{Signature, Trust},
};

const CHROME: &str = "Library/Application Support/Google/Chrome";
const FIREFOX: &str = "Library/Application Support/Firefox/Profiles/x1.default-release";
const SAFARI: &str = "Library/Containers/com.apple.Safari/Data/Library";
const WALLET: &str = "abcdefghijklmnopabcdefghijklmnop";
const BLOCKER: &str = "ponmlkjihgfedcbaponmlkjihgfedcba";
const PHONE: &str = "74815C59-F2D8-41E2-BEEC-1E9FF785356A";
const OLD_PHONE: &str = "8060E8D6-ADAF-40E7-B4A5-AB3667C76B6F";

/// Texts that are in the files of the made-up Mac and in no report, ever.
const SECRETS: &[&str] = &[
    "://",
    "s3cret",
    "/private-page",
    "session_cookie_value",
    "hunter2",
    "--password",
    "alex@example.com",
];

struct Mac {
    tmp: tempfile::TempDir,
    answers: HashMap<String, String>,
    asked: Mutex<Vec<String>>,
    running: Vec<&'static str>,
    programs: Vec<Program>,
    access: FullDiskAccess,
    profiles: ProfileAccess,
}

impl Ask for Mac {
    fn ask(&self, argv: &[&str]) -> Result<String, NoAnswer> {
        let question = argv.join(" ");
        self.asked.lock().unwrap().push(question.clone());
        self.answers.get(&question).cloned().ok_or(NoAnswer::NotInstalled)
    }
}

impl InUseProbe for Mac {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(self.running.iter().map(|name| name.to_string()).collect())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        let open = self.programs.iter().flat_map(|program| {
            let process = program.name.clone();
            program
                .open
                .iter()
                .map(move |path| OpenPath { process: process.clone(), path: path.clone() })
        });
        Ok(open.collect())
    }

    fn running_programs(&self) -> io::Result<Vec<PathBuf>> {
        Ok(Vec::new())
    }

    fn programs(&self) -> io::Result<Vec<Program>> {
        Ok(self.programs.clone())
    }
}

impl SignatureProbe for Mac {
    fn check(&self, _path: &Path) -> Signature {
        Signature::new(Trust::Unsigned)
    }
}

/// Nothing is anywhere else.
struct NoApps;

impl AppRegistry for NoApps {
    fn find(&self, _bundle_id: &str) -> Vec<PathBuf> {
        Vec::new()
    }
}

impl Mac {
    fn new() -> Self {
        let mac = Self {
            tmp: tempfile::tempdir().unwrap(),
            answers: HashMap::new(),
            asked: Mutex::default(),
            running: Vec::new(),
            programs: Vec::new(),
            access: FullDiskAccess::Granted,
            profiles: ProfileAccess::Allowed,
        };
        for folder in ["home/Library", "system/Library"] {
            fs::create_dir_all(mac.tmp.path().join(folder)).unwrap();
        }
        mac
    }

    fn home(&self) -> PathBuf {
        self.tmp.path().join("home").canonicalize().unwrap()
    }

    /// In the home folder, or with a `/` in front of it on the rest of the disk.
    fn path(&self, place: &str) -> PathBuf {
        match place.strip_prefix('/') {
            Some(place) => self.tmp.path().canonicalize().unwrap().join("system").join(place),
            None => self.home().join(place),
        }
    }

    fn write(&self, place: &str, bytes: impl AsRef<[u8]>) {
        let path = self.path(place);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        // Before that, macOS does not know the size on the disk.
        fs::File::open(path).unwrap().sync_all().unwrap();
    }

    fn fill(&self, place: &str, kilobytes: usize) {
        self.write(place, vec![7; kilobytes * 1000]);
    }

    fn plist(&self, place: &str, entries: &[(&str, &str)]) {
        let entries: String =
            entries.iter().map(|(k, v)| format!("<key>{k}</key><string>{v}</string>")).collect();
        self.write(place, format!("<plist version=\"1.0\"><dict>{entries}</dict></plist>"));
    }

    fn app(&self, place: &str, id: &str, version: &str) {
        self.plist(
            &format!("{place}/Contents/Info.plist"),
            &[
                ("CFBundleIdentifier", id),
                ("CFBundleShortVersionString", version),
                ("CFBundleVersion", version),
            ],
        );
    }

    fn answer(&mut self, question: &str, answer: impl Into<String>) {
        self.answers.insert(question.into(), answer.into());
    }

    fn report(&self, sections: &[Section]) -> Report {
        let guard = PathGuard::for_home(&self.home()).unwrap();
        // Rules about places outside of the home folder would find what the real Mac has.
        let catalog = Catalog::embedded()
            .unwrap()
            .filtered(|rule| rule.targets.iter().all(|target| target.path.starts_with("~/")));
        let tools = Tools::in_dirs(guard.home(), [self.path(".bin")]);
        let reporter = Reporter {
            guard: &guard,
            catalog: &catalog,
            probe: self,
            signatures: self,
            registry: &NoApps,
            ask: self,
            tools: &tools,
            places: ReportPlaces {
                system: self.path("/"),
                applications: vec![self.path("/Applications"), self.path("Applications")],
            },
            kept: KeptPlaces {
                home: guard.home().into(),
                system: self.path("/"),
                user_folder: Some(self.path("/private/var/folders/ab/cd")),
                disks: Vec::new(),
                user_id: 501,
                full_disk_access: self.access,
            },
            disk: Some(DiskSpace {
                total_bytes: 500_000_000_000,
                free_bytes: 20_000_000_000,
                purgeable_bytes: Some(1_000_000_000),
            }),
            full_disk_access: self.access,
            profiles: self.profiles,
            walk: WalkOptions::default(),
            now: SystemTime::now(),
            progress: Default::default(),
        };
        reporter.run(sections).unwrap()
    }
}

impl Report {
    #[track_caller]
    fn get(&self, id: &str) -> &Finding {
        let known = || self.findings.iter().map(|f| f.id.as_str()).collect::<Vec<_>>();
        self.findings
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("no {id} in {:#?}", known()))
    }

    fn has(&self, id: &str) -> bool {
        self.findings.iter().any(|f| f.id == id)
    }

    fn section(&self, section: Section) -> &SectionReport {
        self.sections.iter().find(|s| s.id == section).unwrap()
    }
}

fn parts(finding: &Finding) -> Vec<&str> {
    finding.parts.iter().map(|part| part.name.as_str()).collect()
}

/// A cache of a service worker, with the address of a page in the name of the cache.
fn worker_index(site: &str) -> Vec<u8> {
    let cache = b"https://s3cret.example/private-page";
    let mut bytes = vec![0x0a, cache.len() as u8 + 2, 0x0a, cache.len() as u8];
    bytes.extend(cache);
    bytes.extend([0x12, site.len() as u8]);
    bytes.extend(site.as_bytes());
    bytes
}

fn with_browsers(mac: &Mac) {
    mac.write(
        &format!("{CHROME}/Local State"),
        json!({"profile": {"info_cache": {"Default": {"name": "Work", "user_name": "alex@example.com"}}}})
            .to_string(),
    );
    let profile = format!("{CHROME}/Default");
    mac.write(&format!("{profile}/Preferences"), "{\"home\": \"https://s3cret.example\"}");
    let extension = |name: &str| json!({"location": 1, "from_webstore": true, "manifest": {"name": name, "version": "1"}});
    mac.write(
        &format!("{profile}/Secure Preferences"),
        json!({"extensions": {"settings": {
            WALLET: extension("Some Wallet"), BLOCKER: extension("Ad Blocker")
        }}})
        .to_string(),
    );
    for id in [WALLET, BLOCKER] {
        mac.fill(&format!("{profile}/Extensions/{id}/1/code.js"), 40);
        mac.fill(&format!("{profile}/Local Extension Settings/{id}/1.log"), 20);
    }
    mac.fill("Library/Caches/Google/Chrome/Default/Cache/Cache_Data/f_1", 90);
    mac.fill("Library/Caches/Google/Chrome/Profile 1/Cache/Cache_Data/f_1", 50);
    mac.fill(&format!("{profile}/GPUCache/data_1"), 30);
    mac.write(&format!("{profile}/Favicons"), "https://s3cret.example/icon");
    let caches = format!("{profile}/Service Worker/CacheStorage");
    mac.write(&format!("{caches}/0a1b/index.txt"), worker_index("https://video.example/"));
    mac.fill(&format!("{caches}/0a1b/11-22/film_0"), 300);
    mac.fill(&format!("{caches}/ffff/index.txt"), 1);
    let databases = format!("{profile}/IndexedDB");
    mac.fill(&format!("{databases}/https_docs.example_0.indexeddb.leveldb/1.log"), 60);
    mac.fill(&format!("{databases}/https_docs.example_0.indexeddb.blob/1/0"), 70);
    mac.fill(&format!("{databases}/chrome-extension_{WALLET}_0.indexeddb.leveldb/1.log"), 10);
    mac.write(
        &format!("{profile}/Local Storage/leveldb/1.log"),
        "_https://s3cret.example\0\u{1}token hunter2",
    );
    mac.write(&format!("{profile}/History"), "https://s3cret.example/private-page");
    mac.write(&format!("{profile}/Network/Cookies"), "session_cookie_value");
    mac.write(&format!("{profile}/Login Data"), "hunter2");
    mac.write(&format!("{profile}/Sessions/Tabs_1"), "https://s3cret.example/private-page");

    mac.write(&format!("{FIREFOX}/prefs.js"), "");
    mac.write(&format!("{FIREFOX}/places.sqlite"), "https://s3cret.example/private-page");
    mac.write(&format!("{FIREFOX}/logins.json"), "hunter2");
    let origin = format!("{FIREFOX}/storage/default/https+++www.mail.example^userContextId=1");
    mac.fill(&format!("{origin}/idb/1.sqlite"), 80);
    mac.fill(&format!("{origin}/cache/morgue/1"), 25);
    mac.fill(&format!("{origin}/ls/data.sqlite"), 5);
    mac.fill(&format!("{FIREFOX}/storage/default/moz-extension+++1/idb/1"), 5);

    let site = format!("{SAFARI}/WebKit/WebsiteData/Default/aa/bb");
    let mut origin = Vec::new();
    for text in ["https", "news.example"] {
        origin.extend((text.len() as u32).to_le_bytes());
        origin.push(1);
        origin.extend(text.as_bytes());
    }
    mac.write(&format!("{site}/origin"), origin);
    mac.fill(&format!("{site}/CacheStorage/x"), 35);
    mac.write("Library/Safari/History.db", "https://s3cret.example/private-page");
}

fn with_developer_tools(mac: &mut Mac) {
    mac.fill("Library/Developer/Xcode/DerivedData/App-1/x", 500);
    mac.fill("Library/Developer/Xcode/Archives/2026-01-01/App.xcarchive/x", 100);
    mac.fill(".npm/_logs/1.log", 5);
    mac.fill(".cargo/registry/cache/x", 200);
    mac.fill("Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw", 700);
    mac.answer(
        "docker context inspect --format {{.Endpoints.docker.Host}}",
        "unix:///var/run/docker.sock\n",
    );
    mac.answer(
        "docker system df --format {{json .}}",
        r#"{"Active":"1","Reclaimable":"300kB (60%)","Size":"500kB","TotalCount":"4","Type":"Images"}
{"Active":"0","Reclaimable":"0B","Size":"0B","TotalCount":"0","Type":"Containers"}
{"Active":"1","Reclaimable":"50kB (50%)","Size":"100kB","TotalCount":"2","Type":"Local Volumes"}
{"Active":"0","Reclaimable":"90kB","Size":"100kB","TotalCount":"9","Type":"Build Cache"}
"#,
    );

    let devices = "Library/Developer/CoreSimulator/Devices";
    mac.fill(&format!("{devices}/{PHONE}/data/Containers/Data/Application/A/Documents/x"), 150);
    mac.fill(&format!("{devices}/{PHONE}/data/Containers/Data/Application/A/Library/Caches/x"), 40);
    mac.fill(&format!("{devices}/{OLD_PHONE}/data/Media/x"), 60);
    let runtime = |version: &str| format!("com.apple.CoreSimulator.SimRuntime.iOS-{version}");
    mac.answer(
        "xcrun simctl list -j",
        json!({
            "runtimes": [{"identifier": runtime("26-2"), "name": "iOS 26.2", "isAvailable": true}],
            "devices": {
                runtime("26-2"): [
                    {"udid": PHONE, "name": "iPhone 17", "state": "Booted", "isAvailable": true,
                     "lastBootedAt": "2026-12-20T10:11:12Z"},
                    {"udid": "../../../..", "name": "Trick", "state": "Shutdown"},
                ],
                runtime("16-0"): [
                    {"udid": OLD_PHONE, "name": "iPhone 14", "state": "Shutdown", "isAvailable": false},
                ],
            },
        })
        .to_string(),
    );
    mac.answer(
        "xcrun simctl runtime list -j",
        json!({
            "1111": {"runtimeIdentifier": runtime("26-2"), "version": "26.2", "deletable": true,
                     "sizeBytes": 8_000_000_000_u64, "lastUsedAt": "2026-12-20T10:11:12Z"},
            "2222": {"runtimeIdentifier": runtime("18-0"), "version": "18.0", "deletable": true,
                     "sizeBytes": 7_000_000_000_u64},
        })
        .to_string(),
    );

    for (version, size) in [("2.0.1", 10), ("2.0.9", 20), ("2.0.10", 30), ("2.1.0", 40)] {
        mac.fill(&format!(".local/share/claude/versions/{version}"), size);
    }
    fs::create_dir_all(mac.path(".local/bin")).unwrap();
    std::os::unix::fs::symlink(
        mac.path(".local/share/claude/versions/2.0.10"),
        mac.path(".local/bin/claude"),
    )
    .unwrap();
    mac.fill(".claude/projects/-code-app/1.jsonl", 90);
    mac.fill("code/app/.claude/worktrees/fix/src/main.rs", 15);
    mac.write("code/app/package.json", "{}");
    mac.fill("code/app/node_modules/a/index.js", 120);
}

fn with_apps(mac: &mut Mac) {
    mac.app("/Applications/Editor.app", "com.example.editor", "2.0");
    mac.app("/Applications/Chat.app", "com.example.chat", "5.1");
    mac.app("/Applications/Microsoft Word.app", "com.microsoft.Word", "16.80");
    let sparkle = "Library/Caches/com.example.editor/org.sparkle-project.Sparkle";
    mac.app(&format!("{sparkle}/Installation/r4nd/x/Editor.app"), "com.example.editor", "2.1");
    mac.fill(&format!("{sparkle}/Installation/r4nd/x/Editor.app/Contents/MacOS/Editor"), 90);
    mac.fill(&format!("{sparkle}/PersistentDownloads/0ld/Editor-2.0.zip"), 60);
    mac.app(
        "Library/Caches/com.example.chat.ShipIt/update.Ab1/Chat.app",
        "com.example.chat",
        "5.0",
    );
    mac.fill("Library/Caches/com.example.chat.ShipIt/update.Ab1/Chat.app/Contents/x", 80);
    mac.write("Library/Caches/com.example.chat.ShipIt/ShipIt_stderr.log", "log");
    mac.fill("Library/Caches/chat-updater/pending/Chat-5.2-arm64-mac.zip", 70);
    mac.fill(
        "/Library/Caches/com.microsoft.autoupdate.helper/Microsoft_Word_16.79.1_Updater.pkg",
        50,
    );
    let google = "Library/Application Support/Google/GoogleUpdater";
    mac.fill(&format!("{google}/140.0.7300.0/x"), 10);
    mac.fill(&format!("{google}/141.0.7300.0/x"), 10);
    mac.fill(&format!("{google}/crx_cache/abc"), 10);

    let agent = |label: &str, program: &str| {
        format!(
            "<plist version=\"1.0\"><dict><key>Label</key><string>{label}</string>\
             <key>ProgramArguments</key><array><string>{program}</string>\
             <string>--password</string><string>hunter2</string></array></dict></plist>"
        )
    };
    let editor = mac.path("/Applications/Editor.app/Contents/MacOS/Helper");
    mac.fill("/Applications/Editor.app/Contents/MacOS/Helper", 1);
    let agents = "Library/LaunchAgents";
    mac.write(
        &format!("{agents}/com.example.editor.helper.plist"),
        agent("com.example.editor.helper", editor.to_str().unwrap()),
    );
    mac.write(&format!("{agents}/com.example.idle.plist"), agent("com.example.idle", "/bin/sh"));
    mac.write(
        &format!("{agents}/com.gone.tool.plist"),
        agent("com.gone.tool", "/nonexistent/tool"),
    );
    mac.write(
        "/Library/LaunchDaemons/com.example.daemon.plist",
        agent("com.example.daemon", "/bin/sh"),
    );
    mac.write("/System/Library/LaunchDaemons/com.apple.x.plist", agent("com.apple.x", "/bin/sh"));
    let helpers = "/Library/PrivilegedHelperTools";
    mac.fill(&format!("{helpers}/com.example.editor.helper"), 3);
    mac.fill(&format!("{helpers}/com.gone.vpn.helper"), 4);
    mac.fill(&format!("{helpers}/com.gone.vpn.helper.json"), 1);
    mac.fill(&format!("{helpers}/com.apple.x"), 1);
    mac.fill(&format!("{helpers}/com.unknown.started"), 2);
    let started = mac.path(&format!("{helpers}/com.unknown.started"));
    mac.write(
        "/Library/LaunchDaemons/com.unknown.started.plist",
        agent("com.unknown.started", started.to_str().unwrap()),
    );
    let user = fs::metadata(mac.home()).unwrap().uid();
    mac.answer(
        &format!("launchctl print gui/{user}"),
        "gui = {\n\tenvironment = {\n\t\tKEY => hunter2\n\t}\n\tservices = {\n\
         \t\t 77 - com.example.editor.helper\n\t}\n}\n",
    );
    mac.answer(
        "launchctl print system",
        "system = {\n\tservices = {\n\t\t 0 - com.example.daemon\n\t}\n}\n",
    );

    mac.fill("Library/Caches/com.gone.caches/x", 45);
    mac.fill("Library/Application Support/com.gone.data/x", 55);
    mac.fill("Library/Application Support/com.gone.undusttool/x", 5);
    mac.write(".bin/undusttool", "#!/bin/sh\n");
    fs::set_permissions(mac.path(".bin/undusttool"), fs::Permissions::from_mode(0o755)).unwrap();
}

fn with_media(mac: &Mac) {
    mac.fill("Pictures/Family.photoslibrary/originals/1.heic", 400);
    mac.fill("Pictures/Photo Booth Library/Pictures/1.jpg", 65);
    mac.fill("Library/CloudStorage/GoogleDrive-alex@example.com/My Drive/a.txt", 35);
    mac.fill("Library/Application Support/MobileSync/Backup/0000-1111/Manifest.db", 85);
    mac.fill("Library/Messages/Attachments/aa/1.jpg", 75);
    mac.fill("/private/var/folders/ab/cd/C/com.example/com.apple.metal/x", 20);
    mac.fill("/private/var/folders/ab/cd/C/x", 20);
    mac.fill("/opt/homebrew/var/postgresql@17/base/1", 95);
    mac.write(".ssh/id_ed25519", "hunter2");
}

fn full_mac() -> Mac {
    let mut mac = Mac::new();
    with_browsers(&mac);
    with_developer_tools(&mut mac);
    with_apps(&mut mac);
    with_media(&mac);
    mac.answer(
        "tmutil listlocalsnapshots /",
        "Snapshots for disk /:\ncom.apple.TimeMachine.2026-12-27-101112.local\n\
         com.apple.TimeMachine.2026-12-28-101112.local\ncom.apple.os.update-0123\n",
    );
    mac.fill("/private/var/log/x.log", 25);
    mac.programs = vec![Program {
        name: "node".into(),
        parent: Some("zsh".into()),
        folder: Some(mac.path("code/app")),
        ports: vec![3000],
        open: vec![mac.path("code/app"), mac.path("code/app/node_modules/a/index.js")],
    }];
    mac
}

#[test]
fn every_section_finds_its_part_of_a_mac() {
    let report = full_mac().report(&[]);
    let tier = |id: &str| report.get(id).tier.number();
    for (id, expected) in [
        ("xcode.derived_data", 2),
        ("xcode.archives", 3),
        ("cargo.registry", 2),
        ("snapshots:time_machine", 3),
        ("snapshots:macos_updates", 4),
        ("docker:build_cache", 2),
        ("docker:images", 2),
        ("docker:volumes", 3),
        ("docker.vm_disk", 4),
        ("simulators:runtime:1111", 2),
        ("claude_code.chats", 3),
    ] {
        assert_eq!(tier(id), expected, "{id}");
    }
    let expected: Vec<_> = Section::ALL.map(|section| (section, SectionStatus::Checked)).into();
    let found: Vec<_> = report.sections.iter().map(|s| (s.id, s.status)).collect();
    assert_eq!(found, expected, "{:#?}", report.sections);
    for section in &report.sections {
        assert!(section.findings > 0, "{section:?}");
    }
    assert!(!report.changed_anything);
    assert_eq!(report.findings.len(), {
        let ids: BTreeSet<_> = report.findings.iter().map(|f| &f.id).collect();
        ids.len()
    });
}

#[test]
fn findings_are_ranked_by_tier_and_then_by_size() {
    let report = full_mac().report(&[]);
    let ranks: Vec<_> = report.findings.iter().map(|f| (f.tier, Reverse(f.bytes))).collect();
    assert!(ranks.is_sorted());
    for total in &report.tiers {
        let of_tier = |unknown: bool| {
            report
                .findings
                .iter()
                .filter(move |f| f.tier == total.tier && f.is_unknown_folder() == unknown)
                .filter(|f| f.part_of.is_none())
                .filter_map(|f| f.bytes)
                .sum::<u64>()
        };
        assert_eq!((total.bytes, total.unknown_bytes), (of_tier(false), of_tier(true)));
    }
    // Only to look at, so they are not in the headline of their tier.
    let unknown = report.findings.iter().filter(|f| f.is_unknown_folder());
    assert!(unknown.clone().all(|f| f.tier == Tier::CheckFirst));
    assert_eq!(report.tiers[1].unknown_folders, unknown.count());
    let cleanable = report.findings.iter().filter(|f| f.is_cleanable());
    assert_eq!(report.cleanable_bytes, cleanable.filter_map(|f| f.bytes).sum::<u64>());
    // 20 of 500 GB are free.
    assert!(report.main_finding.starts_with("The disk is nearly full. Undust could clean up to "));
    assert!(report.main_finding.contains("The largest part is Xcode"), "{}", report.main_finding);
}

/// Nothing of tier 3 or 4 comes with a command, and no command does more than show.
#[test]
fn suggestions_only_look_and_only_at_what_may_be_cleaned() {
    let mac = full_mac();
    let report = mac.report(&[]);
    let catalog = Catalog::embedded().unwrap();
    for finding in &report.findings {
        match &finding.suggestion {
            Suggestion::Run(command) => {
                assert!(finding.tier.is_actionable(), "{finding:?}");
                assert!(!command.contains("--yes") && !command.contains("--allow"), "{command}");
                assert!(command.starts_with("undust "), "{command}");
                if let Some(rule) = command.strip_prefix("undust clean --rule ") {
                    assert!(catalog.get(rule).unwrap().effective_tier().is_actionable());
                }
            }
            Suggestion::Keep => assert_eq!(finding.tier, Tier::Keep, "{finding:?}"),
            Suggestion::ReviewOnly => assert_ne!(finding.tier, Tier::Keep, "{finding:?}"),
        }
        assert!(!finding.reason.is_empty() && !finding.reason.contains('\n'), "{finding:?}");
        assert_eq!(finding.estimate, finding.accuracy != Accuracy::Exact);
        assert_eq!(finding.bytes.is_none(), finding.accuracy == Accuracy::Unknown, "{finding:?}");
    }
    for question in mac.asked.lock().unwrap().iter() {
        let argv: Vec<String> = question.split(' ').map(String::from).collect();
        // Two of them have a part with a space in it.
        let is_format = question.starts_with("docker");
        assert!(is_format || crate::tool::only_answers(&argv), "{question}");
    }
}

#[test]
fn browsers_are_split_by_profile_and_by_what_the_data_is() {
    let report = full_mac().report(&[Section::Browsers]);
    let chrome = |what: &str| report.get(&format!("browsers:com.google.Chrome:Default:{what}"));

    let cache = report.get("browser.chrome.cache:Default");
    assert_eq!((cache.tier.number(), cache.declared_tier.number()), (2, 1));
    assert_eq!(cache.title, "Caches of pages and code, Google Chrome (Work)");
    assert_eq!(
        cache.suggestion,
        Suggestion::Run("undust clean --rule browser.chrome.cache".into())
    );
    assert!(report.has("browser.chrome.cache:Profile 1"));
    let small = chrome("caches");
    assert_eq!((small.tier.number(), small.declared_tier.number()), (2, 1));
    assert_eq!(small.suggestion, Suggestion::ReviewOnly, "the path guard refuses profiles");
    assert_eq!(parts(small), ["graphics", "icons"]);

    let workers = chrome("service_workers");
    assert_eq!(workers.tier.number(), 3);
    assert_eq!(parts(workers), ["video.example", "unknown website"]);
    assert_eq!(parts(chrome("indexed_db")), ["docs.example"], "without the wallet");
    assert_eq!(chrome("local_storage").tier.number(), 3);
    for kept in ["history", "cookies", "passwords", "sessions"] {
        let finding = chrome(kept);
        assert_eq!((finding.tier.number(), &finding.suggestion), (4, &Suggestion::Keep), "{kept}");
        assert!(finding.bytes.is_some_and(|bytes| bytes > 0));
    }

    let of_extension = |what: &str| report.get(&format!("browsers:com.google.Chrome:Work:{what}"));
    assert_eq!(parts(of_extension("extension_programs")).len(), 2);
    assert_eq!(parts(of_extension("extension_data")), ["Ad Blocker"]);
    assert_eq!(of_extension("extension_data").tier.number(), 3);
    assert_eq!(of_extension(WALLET).tier.number(), 4);
    assert!(of_extension(WALLET).title.starts_with("Data of Some Wallet"));

    let firefox =
        |what: &str| report.get(&format!("browsers:org.mozilla.firefox:x1.default-release:{what}"));
    for kind in ["indexed_db", "service_workers", "local_storage"] {
        assert_eq!(parts(firefox(kind)), ["www.mail.example"], "{kind}");
    }
    assert_eq!(firefox("passwords").tier.number(), 4);
    let safari = report.get("browsers:com.apple.Safari:shared:service_workers");
    assert_eq!(parts(safari), ["news.example"]);
    assert_eq!(report.get("browsers:com.apple.Safari:shared:history").tier.number(), 4);
}

/// What Mole V1.42.0 deletes inside of profiles, which the path guard refuses.
#[test]
fn the_caches_that_mole_cleans_in_profiles_are_measured() {
    let mac = full_mac();
    mac.fill(&format!("{CHROME}/Default/GrShaderCache/data_1"), 10);
    mac.fill(&format!("{CHROME}/Crashpad/completed/a.dmp"), 10);
    mac.fill(&format!("{FIREFOX}/cache2/entries/1"), 10);
    mac.fill("Library/Application Support/Arc/ShaderCache/data_1", 10);
    mac.fill("Library/Application Support/Arc/User Data/Crashpad/completed/a.dmp", 10);
    mac.write("Library/Application Support/Arc/User Data/Default/Preferences", "{}");
    let yandex = "Library/Application Support/Yandex/YandexBrowser";
    mac.write(&format!("{yandex}/Default/Preferences"), "{}");
    mac.fill(&format!("{yandex}/Default/GPUCache/data_1"), 10);
    mac.write(&format!("{yandex}/Default/Login Data"), "hunter2");
    let report = mac.report(&[Section::Browsers]);

    let chrome = report.get("browsers:com.google.Chrome:Default:caches");
    assert_eq!(parts(chrome), ["graphics", "icons"]);
    let shared = report.get("browsers:com.google.Chrome:shared:caches");
    assert_eq!(parts(shared), ["crash reports that were sent"]);
    let firefox = report.get("browsers:org.mozilla.firefox:x1.default-release:caches");
    assert_eq!(parts(firefox), ["pages"]);
    let arc = report.get("browsers:company.thebrowser.Browser:shared:caches");
    assert_eq!(parts(arc), ["crash reports that were sent", "graphics"], "one finding for both");
    let id = "browsers:ru.yandex.desktop.yandex-browser:Default";
    assert_eq!(parts(report.get(&format!("{id}:caches"))), ["graphics"]);
    assert_eq!(report.get(&format!("{id}:passwords")).tier.number(), 4);
}

#[test]
fn profiles_are_only_read_with_the_consent() {
    let mut mac = full_mac();
    mac.profiles = ProfileAccess::NotAllowed;
    let report = mac.report(&[Section::Browsers]);
    let ids: Vec<_> = report.findings.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["browser.chrome.cache:Default", "browser.chrome.cache:Profile 1"]);
    assert!(report.findings[0].title.ends_with("(Default)"), "its name is in the profile");
    let section = report.section(Section::Browsers);
    assert_eq!(section.status, SectionStatus::Partly);
    assert!(section.notes[0].contains("--read-profiles"));
    assert!(!report.browser_profiles_read);
}

#[test]
fn a_running_browser_makes_its_sizes_estimates() {
    let mut mac = full_mac();
    mac.running = vec!["Google Chrome"];
    let report = mac.report(&[Section::Browsers]);
    let finding = report.get("browsers:com.google.Chrome:Default:indexed_db");
    assert_eq!((finding.accuracy, finding.estimate), (Accuracy::About, true));
    assert!(matches!(finding.in_use, InUse::Yes { .. }));
    let other = report.get("browsers:org.mozilla.firefox:x1.default-release:indexed_db");
    assert_eq!((other.accuracy, &other.in_use), (Accuracy::Exact, &InUse::No));
}

#[test]
fn updates_that_are_not_installed_yet_stay() {
    let report = full_mac().report(&[Section::Updaters]);
    let found: BTreeMap<_, _> = report
        .findings
        .iter()
        .map(|f| (f.id.as_str(), (f.tier.number(), f.title.as_str())))
        .collect();
    let expected = [
        ("updaters:GoogleUpdater:140.0.7300.0", (2, "Update of Google's updater")),
        ("updaters:GoogleUpdater:141.0.7300.0", (4, "Update of Google's updater")),
        ("updaters:GoogleUpdater:crx_cache", (4, "Update of Google's updater")),
        ("updaters:Installation:r4nd", (4, "Update of Editor")),
        ("updaters:PersistentDownloads:0ld", (2, "Update of Editor")),
        (
            "updaters:com.microsoft.autoupdate.helper:Microsoft_Word_16.79.1_Updater.pkg",
            (2, "Update of Microsoft Word"),
        ),
        ("updaters:com.example.chat.ShipIt:update.Ab1", (2, "Update of Chat")),
        ("updaters:pending:Chat-5.2-arm64-mac.zip", (4, "Update of Chat")),
    ];
    assert_eq!(found, expected.into());
    let old = report.get("updaters:PersistentDownloads:0ld");
    assert_eq!(old.reason, "Version 2.0 was downloaded for an update, and you have 2.0 already.");
    assert_eq!(old.owner.as_ref().unwrap().bundle_id.as_deref(), Some("com.example.editor"));
}

#[test]
fn a_download_that_somebody_uses_stays() {
    let mut mac = full_mac();
    let path = "Library/Caches/com.example.chat.ShipIt/update.Ab1/Chat.app/Contents/x";
    let path = mac.path(path);
    mac.programs[0].open.push(path);
    let report = mac.report(&[Section::Updaters]);
    let finding = report.get("updaters:com.example.chat.ShipIt:update.Ab1");
    assert_eq!((finding.tier, &finding.suggestion), (Tier::Keep, &Suggestion::Keep));
}

#[test]
fn docker_counts_for_the_disk_it_is_in_and_can_be_missing() {
    let mut mac = full_mac();
    let report = mac.report(&[Section::Docker]);
    let volumes = report.get("docker:volumes");
    assert_eq!((volumes.bytes, volumes.items), (Some(100_000), 2));
    assert_eq!(volumes.part_of.as_deref(), Some("docker.vm_disk"));
    assert_eq!(report.tiers[2].bytes, 0, "it is in the disk already");
    assert!(report.get("docker.vm_disk").bytes.unwrap() >= 700_000);

    let host = "docker context inspect --format {{.Endpoints.docker.Host}}";
    mac.answer(host, "ssh://alex@example.com\n");
    let report = mac.report(&[Section::Docker]);
    assert!(!report.has("docker:volumes") && report.has("docker.vm_disk"));
    assert!(report.section(Section::Docker).notes[0].contains("not on this Mac"));
    let asked = mac.asked.lock().unwrap().iter().filter(|q| q.contains("system df")).count();
    assert_eq!(asked, 1, "another machine is not asked");

    let report = Mac::new().report(&[Section::Docker]);
    assert_eq!(report.findings, []);
    let section = report.section(Section::Docker);
    assert_eq!(section.status, SectionStatus::Skipped);
    assert_eq!(section.notes, ["Docker is not installed"]);
}

#[test]
fn simulators_have_names_and_booted_ones_are_in_use() {
    let report = full_mac().report(&[Section::Simulators]);
    let runtime = report.get("simulators:runtime:1111");
    assert_eq!(runtime.title, "iOS 26.2 simulator runtime");
    assert_eq!((runtime.bytes, runtime.accuracy), (Some(8_000_000_000), Accuracy::About));
    assert_eq!(runtime.in_use, InUse::Yes { evidence: "iPhone 17 is booted".into() });
    assert!(runtime.reason.contains("1 simulator needs it, last used on 2026-12-20"));
    let unused = report.get("simulators:runtime:2222");
    assert_eq!((unused.title.as_str(), &unused.in_use), ("iOS 18.0 simulator runtime", &InUse::No));

    let phone = report.get(&format!("simulators:device:{PHONE}"));
    assert_eq!(
        (phone.tier, phone.title.as_str()),
        (Tier::Personal, "Simulator iPhone 17 (iOS 26.2)")
    );
    let caches = report.get("simulator.app_caches");
    assert!(
        phone.bytes.unwrap() >= 150_000 && phone.bytes.unwrap() < 190_000,
        "without its caches"
    );
    assert!(caches.bytes.unwrap() >= 40_000);
    let old = report.get(&format!("simulators:device:{OLD_PHONE}"));
    assert_eq!(old.tier, Tier::CheckFirst);
    let command = "undust clean --rule xcode.unavailable_simulators";
    assert_eq!(old.suggestion, Suggestion::Run(command.into()));
    assert!(!report.findings.iter().any(|f| f.title.contains("Trick")));
    assert!(!report.has("simulator.app_data"), "the devices say it better");
}

#[test]
fn startup_items_say_whether_they_are_loaded_and_never_that_nobody_needs_them() {
    let report = full_mac().report(&[Section::Startup]);
    let helper = report.get("startup:user:com.example.editor.helper");
    assert_eq!(helper.owner.as_ref().unwrap().name.as_deref(), Some("Editor"));
    assert!(helper.reason.contains("It is loaded and runs."), "{}", helper.reason);
    assert!(matches!(helper.in_use, InUse::Yes { .. }));
    let idle = report.get("startup:user:com.example.idle");
    assert_eq!(idle.tier, Tier::Personal);
    assert!(idle.reason.contains("That does not mean that nobody needs it."));
    let gone = report.get("startup:user:com.gone.tool");
    assert_eq!(gone.tier, Tier::CheckFirst);
    assert_eq!(gone.suggestion, Suggestion::Run("undust uninstall --orphans".into()));
    assert!(report.get("startup:daemon:com.example.daemon").reason.contains("It is loaded"));
    assert_eq!(report.get("startup:macos").tier, Tier::Keep);

    let helper = |name: &str| report.get(&format!("startup:helper:{name}"));
    assert_eq!(helper("com.example.editor.helper").tier, Tier::Keep);
    let gone = helper("com.gone.vpn.helper");
    assert_eq!(gone.tier, Tier::CheckFirst);
    assert!(gone.reason.contains("left behind"), "{}", gone.reason);
    assert_eq!(gone.suggestion, Suggestion::ReviewOnly);
    assert_eq!(helper("com.unknown.started").tier, Tier::Personal);
    assert!(!report.has("startup:helper:com.gone.vpn.helper.json"));
    assert!(!report.has("startup:helper:com.apple.x"));
}

#[test]
fn leftovers_are_told_apart_by_what_may_be_lost() {
    let report = full_mac().report(&[Section::Leftovers]);
    let tier = |id: &str| report.get(&format!("leftovers:{id}")).tier.number();
    assert_eq!(tier("com.gone.caches"), 2);
    assert_eq!(tier("com.gone.data"), 3);
    assert_eq!(tier("com.gone.undusttool"), 4, "there is a tool with this name");
    assert!(!report.has("leftovers:com.example.editor"));
}

#[test]
fn media_has_names_and_clouds_have_a_warning() {
    let report = full_mac().report(&[Section::Media]);
    let photos = report.get("media:Pictures/Family");
    assert_eq!((photos.tier, photos.title.as_str()), (Tier::Personal, "Photos library \"Family\""));
    assert_eq!(report.get("media:Pictures/Photo Booth Library").title, "Photo Booth library");
    assert_eq!(report.get("ios.device_backups").tier, Tier::Personal);
    let attachments = report.get("media:attachments_in_messages");
    assert_eq!(
        (attachments.tier, &attachments.suggestion),
        (Tier::Personal, &Suggestion::ReviewOnly)
    );
    assert!(attachments.reason.contains("System Settings"));
    assert_eq!(report.get("media:opt/homebrew/var/postgresql@17").tier, Tier::Keep);
    assert_eq!(report.get("media:.ssh").tier, Tier::Keep);
    // A rule knows this one.
    let cloud =
        report.findings.iter().find(|f| f.path.as_ref().is_some_and(|p| p.contains("Drive")));
    assert_eq!(cloud.unwrap().tier, Tier::Keep);
}

#[test]
fn agents_keep_the_versions_that_the_scan_keeps() {
    let report = full_mac().report(&[Section::Agents]);
    let version = |version: &str| {
        let finding =
            report.get(&format!("agents:version:~/.local/share/claude/versions/{version}"));
        (finding.tier.number(), finding.reason.split('.').next().unwrap())
    };
    assert_eq!(version("2.0.10"), (4, "~/"));
    assert!(
        report
            .get("agents:version:~/.local/share/claude/versions/2.0.10")
            .reason
            .contains(".local/bin/claude leads to this version")
    );
    assert_eq!(version("2.1.0"), (4, "The newest version in its folder, so Undust keeps it"));
    assert_eq!((version("2.0.9").0, version("2.0.1").0), (2, 2));
    assert!(!report.has("claude_code.versions"));
    let tree = report.get("agents:worktree:~/code/app/.claude/worktrees/fix");
    assert_eq!((tree.tier, tree.title.as_str()), (Tier::Personal, "Work tree \"fix\" in app"));
}

#[test]
fn the_same_version_in_two_places_says_whose_it_is() {
    let mac = full_mac();
    mac.fill("Library/Application Support/Claude/claude-code-vm/2.1.0/claude", 5);
    let report = mac.report(&[Section::Agents]);
    let app =
        report.get("agents:version:~/Library/Application Support/Claude/claude-code-vm/2.1.0");
    assert_eq!(
        (app.tier, app.title.as_str()),
        (Tier::Keep, "Claude Code 2.1.0 (Claude app, claude-code-vm)")
    );
    assert_eq!(app.owner.as_ref().unwrap().name.as_deref(), Some("Claude"));
    let cli = report.get("agents:version:~/.local/share/claude/versions/2.1.0");
    assert_eq!(cli.title, "Claude Code 2.1.0 (command line)");
    assert!(!report.findings.iter().any(|f| f.reason.contains("in use")), "the column says that");
}

#[test]
fn programs_are_described_without_their_arguments() {
    let report = full_mac().report(&[Section::Builds, Section::Activity]);
    let project = report.get("builds:project:~/code/app:stays");
    assert!(matches!(project.in_use, InUse::Yes { .. }));
    assert_eq!(project.suggestion, Suggestion::ReviewOnly);
    let node = report.get("activity:builds:project:~/code/app:stays");
    assert_eq!(
        node.reason,
        "One process, started by zsh, working in ~/code/app, listening on port 3000. Quit it \
         before you remove anything there."
    );
    assert_eq!(node.title, "Build outputs of app in use by node");
    assert_eq!(node.part_of.as_ref(), Some(&project.id));
}

#[test]
fn a_place_that_many_programs_use_is_listed_once() {
    let mut mac = full_mac();
    let used = |name: &str| Program {
        name: name.into(),
        parent: Some("launchd".into()),
        folder: None,
        ports: Vec::new(),
        open: vec![mac.path("code/app/node_modules/a/index.js")],
    };
    let more = ["node", "node", "esbuild", "tsc", "vite"].map(used);
    mac.programs.extend(more);
    let report = mac.report(&[Section::Builds, Section::Activity]);
    let in_use: Vec<&Finding> =
        report.findings.iter().filter(|f| f.section == Section::Activity).collect();
    assert_eq!(in_use.len(), 1, "{in_use:#?}");
    assert_eq!(in_use[0].items, 6);
    assert_eq!(in_use[0].title, "Build outputs of app in use by node, esbuild and 2 more");
    assert!(in_use[0].reason.starts_with("6 processes"));
    let keep = report.tiers.iter().find(|t| t.tier == Tier::Keep).unwrap();
    let listed: u64 = report
        .findings
        .iter()
        .filter(|f| f.tier == Tier::Keep && f.part_of.is_none())
        .filter_map(|f| f.bytes)
        .sum();
    assert_eq!(keep.bytes, listed, "what another line counts is in no total");
}

#[test]
fn the_overview_counts_nothing_twice() {
    let mac = full_mac();
    let report = mac.report(&[Section::Measure]);
    let overview = report.overview.as_ref().unwrap();
    fn check(folder: &Folder) {
        assert!(folder.folders.iter().map(|f| f.bytes).sum::<u64>() <= folder.bytes, "{folder:?}");
        assert!(folder.folders.is_sorted_by_key(|f| Reverse(f.bytes)));
        folder.folders.iter().for_each(check);
    }
    overview.folders.iter().for_each(check);
    let folder =
        |path: PathBuf| overview.folders.iter().find(|f| Path::new(&f.path) == path).unwrap();
    let home = folder(mac.home());
    let library = home.folders.iter().find(|f| f.path.ends_with("/Library")).unwrap();
    assert!(!library.folders.is_empty(), "always looked into");
    let pictures = home.folders.iter().find(|f| f.path.ends_with("/Pictures")).unwrap();
    assert!(pictures.folders.is_empty(), "nobody's business");
    assert!(folder(mac.path("/private/var")).bytes >= 25_000);
    let system = &overview.system_data;
    assert!(system.explanation.contains("a label and no folder"));
    assert!(system.parts.iter().any(|part| part.name == "~/Library/Containers"));
    // What `undust kept` lists by itself can be a part of something else.
    let graphics = report.get("measure:compiled_graphics_programs");
    assert_eq!(graphics.part_of.as_deref(), Some("measure:caches_that_macos_manages"));
    // Other sections have none, because it takes a while.
    assert!(mac.report(&[Section::Docker]).overview.is_none());
}

#[test]
fn no_private_text_is_in_a_report() {
    let mut mac = full_mac();
    let shown = |report: &Report| {
        let mut value = serde_json::to_value(report).unwrap();
        // The path of a cloud folder has the name of the account. It is the user's own path.
        fn without_paths(value: &mut Value) {
            match value {
                Value::Object(map) => {
                    map.retain(|key, _| key != "path");
                    map.values_mut().for_each(without_paths);
                }
                Value::Array(list) => list.iter_mut().for_each(without_paths),
                _ => {}
            }
        }
        without_paths(&mut value);
        value.to_string()
    };
    let text = shown(&mac.report(&[]));
    for secret in SECRETS {
        assert!(!text.contains(secret), "{secret} is in the report");
    }
    assert!(text.contains("video.example"), "the name of the website is all there is");

    // Tools that fail may say anything.
    mac.answers.values_mut().for_each(|answer| *answer = "error: https://s3cret hunter2".into());
    let text = shown(&mac.report(&[]));
    for secret in SECRETS {
        assert!(!text.contains(secret), "{secret} is in the report");
    }
}

#[test]
fn no_rule_brings_an_address_into_the_report() {
    for rule in Catalog::embedded().unwrap().rules() {
        let reason = rules::one_line(&rule.explanation);
        assert!(!reason.is_empty() && !reason.contains("://"), "{}: {reason}", rule.id);
    }
}

/// Every name, time and size in a folder.
fn snapshot(folder: &Path) -> Vec<(PathBuf, u32, u64, i64, i64)> {
    let mut found = Vec::new();
    let mut queue = vec![folder.to_path_buf()];
    while let Some(path) = queue.pop() {
        let meta = path.symlink_metadata().unwrap();
        found.push((path.clone(), meta.mode(), meta.len(), meta.mtime_nsec(), meta.ctime_nsec()));
        if meta.is_dir() {
            queue.extend(fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
        }
    }
    found.sort();
    found
}

#[test]
fn a_report_works_where_nothing_can_be_written_and_writes_nothing() {
    fn set_modes(folder: &Path, folder_mode: u32) {
        for (path, mode, ..) in snapshot(folder) {
            if mode & 0o170_000 == 0o040_000 {
                fs::set_permissions(path, fs::Permissions::from_mode(folder_mode)).unwrap();
            }
        }
    }
    let mac = full_mac();
    // In a folder that is not the user's own, a build output stays for another reason.
    let ids = |report: Report| {
        let ids = report.findings.into_iter().map(|finding| finding.id);
        ids.filter(|id| !id.contains("project:")).collect::<BTreeSet<_>>()
    };
    let expected = ids(mac.report(&[]));
    set_modes(mac.tmp.path(), 0o555);
    let before = snapshot(mac.tmp.path());
    let report = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mac.report(&[])));
    let after = snapshot(mac.tmp.path());
    // So that the folder can be removed.
    set_modes(mac.tmp.path(), 0o755);
    assert_eq!(before, after);
    assert_eq!(ids(report.unwrap()), expected);
}

/// The names of everything that changes something do not appear in the code of a report.
#[test]
fn the_code_of_a_report_knows_no_way_to_change_anything() {
    let files = [
        include_str!("mod.rs"),
        include_str!("activity.rs"),
        include_str!("agents.rs"),
        include_str!("ask.rs"),
        include_str!("browsers.rs"),
        include_str!("docker.rs"),
        include_str!("kept.rs"),
        include_str!("ledger.rs"),
        include_str!("leftovers.rs"),
        include_str!("media.rs"),
        include_str!("overview.rs"),
        include_str!("rules.rs"),
        include_str!("simulators.rs"),
        include_str!("snapshots.rs"),
        include_str!("startup.rs"),
        include_str!("updaters.rs"),
    ];
    assert!(files[0].contains("only_ask(|| self.look("), "everything happens in here");
    for code in files {
        let code: Vec<&str> =
            code.lines().filter(|line| !line.trim_start().starts_with("//")).collect();
        let code = code.join("\n");
        for name in [
            "Cleaner",
            "network::",
            "Journal",
            "system_trash",
            "FolderTrash",
            "SystemControl",
            "Commands",
            "disk::",
            "std::process",
            "undo",
            ".clean(",
            ".run_command(",
        ] {
            assert!(!code.contains(name), "{name} is in the code of the report");
        }
    }
}

#[test]
fn without_full_disk_access_the_report_says_what_is_missing() {
    let mut mac = full_mac();
    mac.access = FullDiskAccess::NotGranted;
    let report = mac.report(&[]);
    assert!(!report.has("browsers:com.apple.Safari:shared:service_workers"));
    assert!(
        report.skipped_areas.iter().any(|area| area.name == "Safari"),
        "{:?}",
        report.skipped_areas
    );
    for section in [Section::Browsers, Section::Media, Section::Leftovers, Section::Updaters] {
        assert_eq!(report.section(section).status, SectionStatus::Partly, "{section:?}");
    }
}

#[test]
fn an_empty_mac_has_an_empty_report() {
    let report = Mac::new().report(&[]);
    assert_eq!(report.findings, []);
    assert!(report.main_finding.ends_with("There is nothing here that Undust could clean."));
}

#[test]
fn sections_have_names() {
    for section in Section::ALL {
        assert_eq!(Section::from_id(section.id()), Some(section));
        assert_eq!(serde_json::to_value(section).unwrap(), section.id());
    }
    assert_eq!(Section::from_id("everything"), None);
}

/// The names and types in a report, without its values.
fn shape(value: &Value) -> Value {
    match value {
        Value::Null => json!(["null"]),
        Value::Bool(_) => json!(["boolean"]),
        Value::Number(_) => json!(["number"]),
        Value::String(_) => json!(["string"]),
        Value::Array(list) => {
            let items = list.iter().map(shape).reduce(merge);
            json!({"list of": items.unwrap_or_else(|| json!([]))})
        }
        Value::Object(map) => map.iter().map(|(key, value)| (key.clone(), shape(value))).collect(),
    }
}

/// What two things can be, taken together.
fn merge(a: Value, b: Value) -> Value {
    match (a, b) {
        (Value::Object(mut a), Value::Object(b)) => {
            for (key, value) in b {
                let merged = match a.remove(&key) {
                    Some(other) => merge(other, value),
                    None => value,
                };
                a.insert(key, merged);
            }
            a.into()
        }
        (Value::Array(a), Value::Array(b)) => {
            let mut types: Vec<_> = a.into_iter().chain(b).collect();
            types.sort_by_key(Value::to_string);
            types.dedup();
            types.into()
        }
        // `null`, or an object.
        (Value::Array(_), object) | (object, Value::Array(_)) => object,
        (a, _) => a,
    }
}

/// `docs/REPORT.md` explains this format. If it changes in a way that breaks a script,
/// `REPORT_VERSION` has to go up.
#[test]
fn the_json_format_matches_the_snapshot() {
    let mac = full_mac();
    let mut reports = shape(&serde_json::to_value(mac.report(&[])).unwrap());
    // One where nothing could be looked at, so that every part has been there once.
    let mut other = full_mac();
    other.access = FullDiskAccess::NotGranted;
    other.answers.clear();
    fs::set_permissions(other.path(".cargo/registry/cache"), fs::Permissions::from_mode(0o000))
        .unwrap();
    let report = other.report(&[]);
    fs::set_permissions(other.path(".cargo/registry/cache"), fs::Permissions::from_mode(0o755))
        .unwrap();
    reports = merge(reports, shape(&serde_json::to_value(report).unwrap()));
    // How deep they go depends on their sizes.
    let folder = &mut reports["overview"]["folders"]["list of"];
    folder["folders"] = json!({"list of": "the same"});
    let before: Value = serde_json::from_str(include_str!("snapshots/report.json")).unwrap();
    assert_eq!(reports, before, "{}", serde_json::to_string_pretty(&reports).unwrap());
}

/// `undust scan` and `undust report` measured the same folder differently when hard links or
/// clones share data: one showed what removing gives back, the other the space on the disk.
#[test]
fn scan_and_report_show_the_same_size() {
    let mac = Mac::new();
    mac.fill("Library/pnpm/store/v3/files/00/a", 300);
    mac.fill("Library/pnpm/store/v10/files/00/b", 200);
    mac.fill("conductor/workspaces/app/fix/big.bin", 400);
    // Projects link to most of the store, and a work tree shares a file with the project.
    fs::create_dir_all(mac.path("code/app/node_modules")).unwrap();
    fs::hard_link(
        mac.path("Library/pnpm/store/v3/files/00/a"),
        mac.path("code/app/node_modules/a"),
    )
    .unwrap();
    fs::hard_link(mac.path("conductor/workspaces/app/fix/big.bin"), mac.path("code/app/big.bin"))
        .unwrap();

    let report = mac.report(&[Section::Stores, Section::Agents]);
    let guard = PathGuard::for_home(&mac.home()).unwrap();
    let catalog = Catalog::embedded().unwrap();
    let found = scan(&catalog, &ScanOptions::new(guard.home()), &mac).unwrap();
    for id in ["pnpm.store", "conductor.workspaces"] {
        let scanned = found.findings.iter().find(|f| f.rule_id == id).unwrap();
        assert_eq!(report.get(id).bytes, Some(scanned.shown_bytes()), "{id}");
    }
    let store = report.get("pnpm.store");
    assert!(store.bytes.unwrap() < 250_000, "the linked file stays: {store:?}");
    let tree = report.get("conductor.workspaces");
    assert!(tree.bytes.unwrap() >= 400_000, "tier 3 is the space on the disk: {tree:?}");
}
