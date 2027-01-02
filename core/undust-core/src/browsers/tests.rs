use std::{fs, io};

use serde_json::json;

use super::*;

const ID: &str = "abcdefghijklmnopabcdefghijklmnop";
const OTHER: &str = "ponmlkjihgfedcbaponmlkjihgfedcba";
const CHROME: &str = "Library/Application Support/Google/Chrome";
const FIREFOX: &str = "Library/Application Support/Firefox/Profiles/x1.default-release";

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.path().join(relative)
    }

    fn write(&self, relative: &str, bytes: impl AsRef<[u8]>) {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        // Before that, macOS does not know the size on the disk.
        fs::File::open(path).unwrap().sync_all().unwrap();
    }

    fn places(&self, access: FullDiskAccess) -> BrowserPlaces {
        BrowserPlaces::new(self.0.path(), vec![self.path("Applications")], access)
    }

    fn report(&self) -> ExtensionReport {
        extensions(&self.places(FullDiskAccess::Granted), ProfileAccess::Allowed)
    }

    /// A profile of Chrome with these settings of extensions.
    fn chrome(&self, settings: serde_json::Value) {
        self.write(&format!("{CHROME}/Default/Preferences"), "{\"account\": \"secret\"}");
        self.write(
            &format!("{CHROME}/Default/Secure Preferences"),
            json!({"extensions": {"settings": settings}}).to_string(),
        );
    }
}

fn problem<'a>(report: &'a ExtensionReport, browser: &str) -> Option<&'a str> {
    report.coverage.iter().find(|c| c.what == browser).unwrap().problem.as_deref()
}

#[test]
fn nothing_is_read_without_the_consent() {
    let home = Home::new();
    home.chrome(json!({ID: {"location": 1, "manifest": {"name": "x"}}}));
    let places = home.places(FullDiskAccess::Granted);
    let report = extensions(&places, ProfileAccess::NotAllowed);
    assert!(!report.checked && report.extensions.is_empty() && report.coverage.is_empty());
    assert!(traces(&places, ProfileAccess::NotAllowed, &Running(vec![])).is_empty());
}

#[test]
fn chrome_extensions_are_listed_with_what_they_may_do() {
    let home = Home::new();
    home.write(
        &format!("{CHROME}/Local State"),
        json!({"profile": {"info_cache": {"Default": {"name": "Work"}}}}).to_string(),
    );
    let folder = format!("{CHROME}/Default/Extensions/{ID}/1.2_0");
    home.write(
        &format!("{folder}/manifest.json"),
        json!({"name": "__MSG_appName__", "version": "1.2", "default_locale": "en",
               "permissions": ["history", "storage"], "host_permissions": ["<all_urls>"]})
        .to_string(),
    );
    home.write(
        &format!("{folder}/_locales/en/messages.json"),
        json!({"APPNAME": {"message": "Blocker"}}).to_string(),
    );
    home.write(&format!("{CHROME}/Default/Local Extension Settings/{ID}/1.log"), [7; 9000]);
    home.chrome(json!({
        ID: {"location": 1, "from_webstore": true, "state": 1, "path": format!("{ID}/1.2_0"),
             "active_permissions": {"api": ["history", "storage", "nativeMessaging"],
                                    "explicit_host": ["https://a.example/*"],
                                    "scriptable_host": []}},
        OTHER: {"location": 7, "disable_reasons": [1], "manifest": {
            "name": "Company", "version": "3", "permissions": ["tabs", {"usb": []}],
            "content_scripts": [{"matches": ["*://*/*"]}],
            "chrome_settings_overrides": {"homepage": "x"}}},
        // A part of the browser, one that is gone, and two that make no sense.
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa": {"location": 5, "manifest": {"name": "PDF"}},
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb": {"location": 1},
        "../../../../../../../etc": {"location": 1, "manifest": {"name": "x"}},
        "cccccccccccccccccccccccccccccccc": 7,
    }));
    let report = home.report();
    assert_eq!(problem(&report, "Chrome"), None);
    let [blocker, company] = &report.extensions[..] else { panic!("{report:#?}") };

    assert_eq!((blocker.name.as_str(), blocker.version.as_deref()), ("Blocker", Some("1.2")));
    assert_eq!(blocker.profile.as_deref(), Some("Work"));
    assert_eq!((blocker.enabled, blocker.origin), (Some(true), Origin::Store));
    assert_eq!(blocker.permissions, ["history", "nativeMessaging", "storage"]);
    assert_eq!((blocker.all_sites, blocker.sites.len()), (false, 1), "less than the manifest");
    assert_eq!(
        blocker.access,
        [
            "Read and change pages on 1 group of sites",
            "Exchange data with programs on this Mac",
            "Read and change your history"
        ]
    );
    assert!(blocker.program_bytes > 0 && blocker.stored_bytes >= 8192 && blocker.complete);
    assert_eq!(blocker.page.as_deref(), Some(&*format!("chrome://extensions/?id={ID}")));
    assert_eq!(blocker.path, Some(home.path(&format!("{CHROME}/Default/Extensions/{ID}"))));

    assert_eq!((company.enabled, company.origin), (Some(false), Origin::Policy));
    assert!(company.all_sites && company.changes_browser);
    assert_eq!(company.permissions, ["tabs", "usb"]);
}

/// The folder of such an extension can be in the user's documents.
#[test]
fn an_extension_from_a_folder_is_not_looked_into() {
    let home = Home::new();
    home.write("Documents/tool/manifest.json", json!({"name": "Secret"}).to_string());
    let path = home.path("Documents/tool");
    home.chrome(json!({ID: {"location": 4, "path": path, "state": 1}}));
    let report = home.report();
    let extension = &report.extensions[0];
    assert_eq!((extension.name.as_str(), extension.origin), ("tool", Origin::File));
    assert_eq!(extension.path.as_ref(), Some(&path));
    assert_eq!(extension.clone().finding().severity, Severity::Review);
}

#[test]
fn paths_in_the_settings_cannot_lead_out_of_the_profile() {
    let home = Home::new();
    home.write("outside/manifest.json", json!({"name": "Outside"}).to_string());
    let up = "../".repeat(6) + "outside";
    for path in [up, home.path("outside").display().to_string(), format!("{OTHER}/1")] {
        home.chrome(json!({ID: {"location": 1, "path": path, "manifest": {"name": "Inside"}}}));
        assert_eq!(home.report().extensions[0].name, "Inside", "{path}");
    }
    // Neither can the language of the names.
    let folder = format!("{CHROME}/Default/Extensions/{ID}/1");
    let manifest = json!({"name": "__MSG_x__", "default_locale": "../../../../x"});
    home.write(&format!("{folder}/manifest.json"), manifest.to_string());
    home.chrome(json!({ID: {"location": 1, "path": format!("{ID}/1")}}));
    assert_eq!(home.report().extensions[0].name, ID);
}

#[test]
fn a_damaged_profile_is_reported_and_does_not_hide_the_others() {
    let home = Home::new();
    home.chrome(json!({ID: {"location": 1, "manifest": {"name": "Fine"}}}));
    home.write(&format!("{CHROME}/Profile 1/Preferences"), "{\"password\": hunter2");
    let report = home.report();
    assert_eq!(report.extensions.len(), 1);
    let problem = problem(&report, "Chrome").unwrap();
    assert!(problem.contains("Profile 1") && !problem.contains("hunter2"), "{problem}");
}

#[test]
fn firefox_add_ons_are_listed_without_its_own_parts() {
    let home = Home::new();
    let addon = |id: &str, more: serde_json::Value| {
        let mut addon = json!({"id": id, "type": "extension", "location": "app-profile",
            "version": "2", "active": true, "defaultLocale": {"name": id.to_uppercase()}});
        addon.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        addon
    };
    let xpi = home.path(&format!("{FIREFOX}/extensions/a@x.xpi"));
    home.write(&format!("{FIREFOX}/extensions/a@x.xpi"), [1; 5000]);
    home.write(&format!("{FIREFOX}/storage/default/moz-extension+++12-34^x/idb/1"), [1; 9000]);
    home.write(&format!("{FIREFOX}/storage/default/moz-extension+++12-345/idb/1"), [1; 90_000]);
    home.write(
        &format!("{FIREFOX}/prefs.js"),
        "// x\nuser_pref(\"a\", 1);\n\
         user_pref(\"extensions.webextensions.uuids\", \"{\\\"a@x\\\":\\\"12-34\\\"}\");\n",
    );
    home.write(
        &format!("{FIREFOX}/extensions.json"),
        json!({"schemaVersion": 37, "addons": [
            addon("a@x", json!({"path": xpi, "installTelemetryInfo": {"source": "amo"},
                "userPermissions": {"permissions": ["cookies"], "origins": ["<all_urls>"]}})),
            addon("b@x", json!({"location": "app-global", "active": false, "path": "/etc/hosts"})),
            addon("c@x", json!({"installTelemetryInfo": {"source": "enterprise-policy"}})),
            addon("theme@x", json!({"type": "theme"})),
            addon("screenshots@mozilla.org", json!({"location": "app-builtin"})),
            {"broken": true},
        ]})
        .to_string(),
    );
    home.write("Library/Application Support/Firefox/Profiles/new.default/times.json", "{}");
    let report = home.report();
    assert_eq!(problem(&report, "Firefox"), None);
    let [a, b, c] = &report.extensions[..] else { panic!("{report:#?}") };
    assert_eq!((a.name.as_str(), a.origin, a.enabled), ("A@X", Origin::Store, Some(true)));
    assert_eq!(a.profile.as_deref(), Some("default-release"));
    assert!(a.all_sites && a.program_bytes >= 4096);
    assert!((8192..50_000).contains(&a.stored_bytes), "{}", a.stored_bytes);
    assert_eq!((b.origin, b.enabled, &b.path), (Origin::OtherProgram, Some(false), &None));
    assert_eq!(c.origin, Origin::Policy);
}

#[test]
fn safari_extensions_come_with_apps() {
    let home = Home::new();
    let info = |id: &str, kind: &str, more: &str| {
        format!(
            "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{id}</string>\
             <key>CFBundleDisplayName</key><string>{id} name</string><key>NSExtension</key><dict>\
             <key>NSExtensionPointIdentifier</key><string>{kind}</string>{more}</dict></dict></plist>"
        )
    };
    let app = "Applications/Tool.app/Contents/PlugIns";
    let kind = "com.apple.Safari.web-extension";
    home.write(&format!("{app}/Web.appex/Contents/Info.plist"), info("com.x.web", kind, ""));
    home.write(
        &format!("{app}/Web.appex/Contents/Resources/manifest.json"),
        json!({"name": "Web Tool", "permissions": ["tabs"]}).to_string(),
    );
    let sites = "<key>SFSafariWebsiteAccess</key><dict><key>Level</key><string>Some</string>\
         <key>Allowed Domains</key><array><string>*.example.com</string></array></dict>";
    let kind = "com.apple.Safari.extension";
    home.write(&format!("{app}/Old.appex/Contents/Info.plist"), info("com.x.old", kind, sites));
    home.write(
        &format!("{app}/Share.appex/Contents/Info.plist"),
        info("com.x.share", "com.apple.share-services", ""),
    );
    home.write(
        "Library/Containers/com.apple.Safari/Data/Library/Safari/WebExtensions/Extensions.plist",
        "<plist version=\"1.0\"><dict><key>com.x.web (AB12CD34EF)</key><dict><key>Enabled</key>\
         <true/></dict><key>odd</key><string>x</string></dict></plist>",
    );
    let report = home.report();
    assert_eq!(problem(&report, "Safari"), None);
    let [old, web] = &report.extensions[..] else { panic!("{report:#?}") };
    assert_eq!((web.name.as_str(), web.enabled), ("Web Tool", Some(true)));
    assert_eq!(web.access, ["See the addresses of your open tabs"]);
    assert_eq!(web.path, Some(home.path("Applications/Tool.app")));
    assert_eq!((old.enabled, &old.sites[..]), (None, &["*://*.example.com/*".to_string()][..]));

    // Without Full Disk Access Undust does not try to look at Safari's notes.
    let places = home.places(FullDiskAccess::NotGranted);
    let report = extensions(&places, ProfileAccess::Allowed);
    assert!(report.extensions.iter().all(|extension| extension.enabled.is_none()));
    assert!(problem(&report, "Safari").unwrap().contains("Full Disk Access"));
}

#[test]
fn ordinary_extensions_are_information_and_managed_ones_need_a_look() {
    let extension = |origin, all_sites, changes_browser| {
        let new = Extension::new(&BROWSERS[1], Some("Work"), ID);
        Extension { origin, all_sites, changes_browser, ..new }.finding()
    };
    for (finding, severity, code) in [
        (extension(Origin::Store, false, false), Severity::Info, ReasonCode::ExtensionFromStore),
        (extension(Origin::Store, true, false), Severity::Info, ReasonCode::ExtensionOnAllSites),
        (extension(Origin::Policy, true, false), Severity::Review, ReasonCode::ExtensionByPolicy),
        (extension(Origin::File, false, false), Severity::Review, ReasonCode::ExtensionFromFile),
        (
            extension(Origin::Store, true, true),
            Severity::Review,
            ReasonCode::ExtensionChangesBrowser,
        ),
    ] {
        assert_eq!((finding.severity, finding.reasons[0].code), (severity, code));
        assert_eq!(finding.name, format!("{ID} (Chrome, Work)"));
    }
}

struct Running(Vec<&'static str>);

impl InUseProbe for Running {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(self.0.iter().map(ToString::to_string).collect())
    }
}

struct Blind;

impl InUseProbe for Blind {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[test]
fn history_and_cookies_are_measured_only_while_the_browser_is_closed() {
    let home = Home::new();
    home.chrome(json!({}));
    home.write(&format!("{CHROME}/Default/History"), [1; 9000]);
    home.write(&format!("{CHROME}/Default/Network/Cookies"), [1; 9000]);
    home.write(&format!("{FIREFOX}/places.sqlite"), [1; 9000]);
    home.write("Library/Safari/History.db", [1; 9000]);
    let places = home.places(FullDiskAccess::NotGranted);
    let look = |probe: &dyn InUseProbe| traces(&places, ProfileAccess::Allowed, probe);

    let found = look(&Running(vec!["Google Chrome"]));
    let known: Vec<_> = found.iter().map(|t| (t.browser, t.kind, t.bytes.is_some())).collect();
    use TraceKind::{Cookies, History};
    assert_eq!(
        known,
        [
            ("Safari", History, false),
            ("Safari", Cookies, false),
            ("Chrome", History, false),
            ("Chrome", Cookies, false),
            ("Firefox", History, true),
        ]
    );
    assert!(found[0].problem.as_ref().unwrap().contains("Full Disk Access"));
    assert!(found[2].problem.as_ref().unwrap().contains("Chrome is open"));
    let closed = look(&Running(vec!["Google Chrome Beta"]));
    assert!(closed[2].bytes.unwrap() >= 8192);
    assert!(look(&Blind).iter().all(|trace| trace.bytes.is_none()));
}

/// What Undust reads here, it must never offer to move.
#[test]
fn the_path_guard_protects_every_profile() {
    let guard = crate::PathGuard::lexical(Path::new("/Users/alex")).unwrap();
    for browser in &BROWSERS {
        let folder = match browser.kind {
            Engine::Safari => "Library/Safari".into(),
            Engine::Firefox => "Library/Application Support/Firefox".into(),
            Engine::Chromium { folder, .. } => format!("Library/Application Support/{folder}"),
        };
        for path in [folder.clone(), format!("{folder}/Default/History")] {
            let path = Path::new("/Users/alex").join(path);
            assert!(guard.check(&path).is_err(), "{}", path.display());
        }
    }
}
