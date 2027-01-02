//! Uninstalling in fake home folders, including attempts to trick it.
#![allow(clippy::disallowed_methods)]

use std::{
    cell::RefCell,
    collections::HashMap,
    fs, io,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

use undust_core::{
    Catalog, FolderTrash, FullDiskAccess, GuardedPath, InUseProbe, Journal, OpenPath, PathGuard,
    SkipReason, Trash, UndoTarget, UninstallError, Uninstaller,
    audit::{Signature, SignatureProbe, Trust},
    journal::Event,
    undo,
    uninstall::{
        AppList, AppRegistry, Blocked, Confidence, Leftover, Location, Places, Refusal, Selection,
        UninstallPlan, UninstallReport,
    },
};

/// A machine where these programs run and these files are open.
#[derive(Default)]
struct Machine {
    programs: Vec<PathBuf>,
    open: Vec<PathBuf>,
    /// Programs and open files cannot be listed, like on Linux.
    blind: bool,
    access: FullDiskAccess,
    /// By bundle id: apps in unusual places.
    elsewhere: HashMap<&'static str, PathBuf>,
}

impl InUseProbe for Machine {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        if self.blind {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let open = |path: &PathBuf| OpenPath { process: "editor".into(), path: path.clone() };
        Ok(self.open.iter().map(open).collect())
    }

    fn running_programs(&self) -> io::Result<Vec<PathBuf>> {
        if self.blind { Err(io::ErrorKind::Unsupported.into()) } else { Ok(self.programs.clone()) }
    }
}

impl AppRegistry for Machine {
    fn find(&self, bundle_id: &str) -> Vec<PathBuf> {
        self.elsewhere.get(bundle_id).cloned().into_iter().collect()
    }
}

/// Reads the Team ID from a file in the app.
struct Signatures;

impl SignatureProbe for Signatures {
    fn check(&self, path: &Path) -> Signature {
        match fs::read_to_string(path.join("team")) {
            Ok(team) if team == "apple" => Signature::new(Trust::Apple),
            Ok(team) => Signature { team_id: Some(team), ..Signature::new(Trust::DeveloperId) },
            Err(_) => Signature::new(Trust::Unsigned),
        }
    }
}

const TEAM: &str = "AB12CD34EF";

struct Home {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    places: Places,
    catalog: Catalog,
}

impl Home {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("home")).unwrap();
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let home = guard.home();
        Self {
            trash: FolderTrash::new(home),
            places: Places {
                applications: vec![home.join("System Applications"), home.join("Applications")],
                system_library: home.join("System Library"),
            },
            catalog: Catalog::embedded().unwrap(),
            guard,
            _tmp: tmp,
        }
    }

    /// Example.app with one of everything, and things that only look like its own.
    fn with_example() -> Self {
        let home = Self::new();
        home.app("Example", "com.example.app", Some(TEAM));
        for file in EXACT.iter().chain(RELATED).chain(NAME_ONLY).chain(FOREIGN) {
            home.write(file);
        }
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }

    /// Every file contains its own path.
    fn write(&self, file: &str) {
        self.write_text(file, file);
    }

    fn write_text(&self, file: &str, text: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn app(&self, name: &str, id: &str, team: Option<&str>) {
        self.app_at(&format!("Applications/{name}.app"), name, id, team);
    }

    fn app_at(&self, path: &str, name: &str, id: &str, team: Option<&str>) {
        self.write_text(&format!("{path}/Contents/Info.plist"), &info(name, id));
        self.write_text(&format!("{path}/Contents/MacOS/{name}"), "program");
        if let Some(team) = team {
            self.write_text(&format!("{path}/team"), team);
        }
    }

    fn agent(&self, file: &str, label: &str, program: &str) {
        self.write_text(
            file,
            &format!(
                "<plist version=\"1.0\"><dict><key>Label</key><string>{label}</string>\
                 <key>ProgramArguments</key><array><string>{program}</string></array>\
                 </dict></plist>"
            ),
        );
    }

    fn with<T>(&self, machine: &Machine, work: impl FnOnce(&Uninstaller, &AppList) -> T) -> T {
        self.with_trash(machine, &self.trash, work)
    }

    fn with_trash<T>(
        &self,
        machine: &Machine,
        trash: &dyn Trash,
        work: impl FnOnce(&Uninstaller, &AppList) -> T,
    ) -> T {
        let uninstaller = Uninstaller {
            places: &self.places,
            catalog: &self.catalog,
            guard: &self.guard,
            probe: machine,
            trash,
            signatures: &Signatures,
            registry: machine,
            full_disk_access: machine.access,
        };
        let apps = uninstaller.apps();
        work(&uninstaller, &apps)
    }

    /// The leftovers of an app by their path below the home folder.
    fn leftovers(&self, machine: &Machine, app: &str) -> HashMap<String, Leftover> {
        let items =
            self.with(machine, |u, apps| u.leftovers(apps, apps.find(app).unwrap()).unwrap().items);
        items.into_iter().map(|item| (self.relative(&item.path), item)).collect()
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(self.guard.home()).unwrap().to_str().unwrap().to_string()
    }

    fn plan(
        &self,
        machine: &Machine,
        app: &str,
        paths: &[&str],
    ) -> Result<UninstallPlan, UninstallError> {
        let paths = paths.iter().map(|path| self.path(path)).collect();
        self.with(machine, |u, apps| u.plan(apps, apps.find(app)?, &Selection { paths }))
    }

    fn uninstall(
        &self,
        machine: &Machine,
        app: &str,
        paths: &[&str],
    ) -> Result<UninstallReport, UninstallError> {
        let plan = self.plan(machine, app, paths)?;
        self.with(machine, |u, _| u.run(&plan, &mut self.journal()))
    }

    /// Uninstalls with the leftovers that the list recommends, as a user who ticks them.
    fn uninstall_recommended(
        &self,
        machine: &Machine,
        app: &str,
    ) -> Result<UninstallReport, UninstallError> {
        let found = self.leftovers(machine, app);
        let picked: Vec<&str> = found
            .iter()
            .filter(|(_, item)| item.recommended)
            .map(|(path, _)| path.as_str())
            .collect();
        self.uninstall(machine, app, &picked)
    }

    fn journal(&self) -> Journal {
        Journal::open(self.guard.home()).unwrap()
    }

    /// Everything below the home folder with its contents, without what Undust
    /// itself writes.
    fn snapshot(&self) -> Vec<(String, String)> {
        fn visit(home: &Home, dir: &Path, out: &mut Vec<(String, String)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let name = home.relative(&path);
                if name == ".local" || name == "Library/Application Support/Undust" {
                    continue;
                }
                if fs::symlink_metadata(&path).unwrap().is_dir() {
                    visit(home, &path, out);
                } else {
                    out.push((name, fs::read_to_string(&path).unwrap_or_default()));
                }
            }
        }
        let mut out = Vec::new();
        visit(self, self.guard.home(), &mut out);
        out.sort();
        out
    }
}

fn info(name: &str, id: &str) -> String {
    format!(
        "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{id}</string>\
         <key>CFBundleName</key><string>{name}</string>\
         <key>CFBundleShortVersionString</key><string>1.2</string></dict></plist>"
    )
}

/// Files of Example.app. The leftover is the entry right in the place.
const EXACT: &[&str] = &[
    "Library/Application Support/com.example.app/data",
    "Library/Caches/com.example.app/x",
    "Library/Preferences/com.example.app.plist",
    "Library/Preferences/ByHost/com.example.app.01234567-89AB-CDEF-0123-456789ABCDEF.plist",
    "Library/Containers/com.example.app/Data/x",
    "Library/Saved Application State/com.example.app.savedState/x",
    "Library/HTTPStorages/com.example.app/x",
    "Library/WebKit/com.example.app/x",
    "Library/Logs/com.example.app/x",
];
const RELATED: &[&str] = &[
    "Library/Caches/com.example.app.ShipIt/x",
    "Library/Group Containers/AB12CD34EF.shared/x",
    "Library/Group Containers/group.com.example.app/x",
];
const NAME_ONLY: &[&str] = &["Library/Application Support/Example/x", "Library/Logs/Example/x"];
const FOREIGN: &[&str] = &[
    "Library/Application Support/Examples/x",
    "Library/Caches/com.example.application/x",
    "Library/Containers/com.apple.example/x",
    "Library/Group Containers/group.com.apple.example/x",
    "Documents/com.example.app/x",
    ".ssh/com.example.app",
];

/// The entry right in one of the places that a file is in.
fn entry(file: &str) -> String {
    let depth = if file.contains("/ByHost/") { 4 } else { 3 };
    file.split('/').take(depth).collect::<Vec<_>>().join("/")
}

#[test]
fn apps_are_found_with_what_they_say_about_themselves() {
    let home = Home::new();
    home.app("Example", "com.example.app", Some(TEAM));
    home.app_at("System Applications/Maker/Deep.app", "Deep", "com.deep.app", None);
    home.app_at("System Applications/A/B/C/Buried.app", "Buried", "com.buried.app", None);
    home.app("Bad Id", "com", None);
    home.app("Tool", "com.apple.tool", None);
    home.app("Signed", "com.example.pretender", Some("apple"));
    home.write("Applications/Empty.app/x");
    home.write("Applications/note.txt");
    symlink(home.path("Applications/Example.app"), home.path("Applications/Link.app")).unwrap();
    // An app inside an app is not an app of its own.
    home.app_at("Applications/Example.app/Contents/Inner.app", "Inner", "com.inner.app", None);

    home.with(&Machine::default(), |_, list| {
        let names: Vec<&str> = list.apps.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(names, ["Bad Id", "Deep", "Empty", "Example", "Signed", "Tool"]);
        assert!(list.gaps.is_empty());

        let example = list.find("example").unwrap();
        assert_eq!(example.bundle_id.as_deref(), Some("com.example.app"));
        assert_eq!(example.version.as_deref(), Some("1.2"));
        assert_eq!(example.team_id.as_deref(), Some(TEAM));
        assert_eq!(example.blocked, None);
        assert_eq!(list.find("Bad Id").unwrap().bundle_id, None);
        for apple in ["Tool", "Signed"] {
            assert_eq!(list.find(apple).unwrap().blocked, Some(Blocked::Apple));
        }
        let path = home.path("Applications/Example.app");
        for query in ["Example.app", "COM.example.APP", path.to_str().unwrap()] {
            assert_eq!(list.find(query).unwrap(), example, "{query}");
        }
        assert!(matches!(list.find("Nope"), Err(UninstallError::NoSuchApp(_))));
    });

    home.app_at("System Applications/Example.app", "Example", "com.example.other", None);
    home.with(&Machine::default(), |_, list| {
        assert!(matches!(list.find("Example"), Err(UninstallError::Ambiguous { .. })));
        assert!(list.find("com.example.other").is_ok());
    });
}

#[test]
fn leftovers_say_how_sure_undust_is() {
    let home = Home::with_example();
    let found = home.leftovers(&Machine::default(), "Example");
    for (files, confidence) in [
        (EXACT, Confidence::Exact),
        (RELATED, Confidence::Related),
        (NAME_ONLY, Confidence::NameOnly),
    ] {
        for file in files {
            let item = found.get(&entry(file)).unwrap_or_else(|| panic!("{file} is missing"));
            assert_eq!(item.confidence, confidence, "{file}");
            assert_eq!(item.recommended, confidence == Confidence::Exact, "{file}");
            assert_eq!(item.blocked, None, "{file}");
            assert!(item.size.complete && item.size.reclaimable_bytes > 0, "{file}");
            assert!(!item.reason.is_empty());
        }
    }
    assert_eq!(found.len(), EXACT.len() + RELATED.len() + NAME_ONLY.len(), "{found:#?}");
}

#[test]
fn helpers_inside_an_app_are_part_of_it() {
    let home = Home::new();
    home.app("Example", "com.example.app", None);
    let inside = "Applications/Example.app/Contents";
    home.write_text(
        &format!("{inside}/PlugIns/Share.appex/Contents/Info.plist"),
        &info("Share", "com.example.app.Share"),
    );
    // Many apps contain this one, so its files are not theirs.
    home.write_text(
        &format!("{inside}/Frameworks/Updater.app/Contents/Info.plist"),
        &info("Updater", "org.updater.Updater"),
    );
    home.write("Library/Containers/com.example.app.Share/x");
    home.write("Library/Caches/org.updater.Updater/x");
    let found = home.leftovers(&Machine::default(), "Example");
    assert_eq!(found.len(), 1);
    assert_eq!(found["Library/Containers/com.example.app.Share"].confidence, Confidence::Exact);
}

#[test]
fn launch_agents_are_matched_by_what_they_start() {
    let home = Home::new();
    home.app("Example", "com.example.app", None);
    let program = home.path("Applications/Example.app/Contents/MacOS/Example");
    let program = program.to_str().unwrap();
    home.agent("Library/LaunchAgents/odd-name.plist", "odd", program);
    home.agent("Library/LaunchAgents/other.plist", "com.example.app", "/bin/true");
    home.agent("Library/LaunchAgents/foreign.plist", "foreign", "/bin/true");
    home.agent("System Library/LaunchDaemons/com.example.app.helper.plist", "x", "/bin/true");
    home.agent("System Library/LaunchAgents/com.example.app.plist", "x", program);

    let found = home.leftovers(&Machine::default(), "Example");
    assert_eq!(found.len(), 4, "{found:#?}");
    for file in ["odd-name", "other"] {
        let item = &found[&format!("Library/LaunchAgents/{file}.plist")];
        assert_eq!((item.confidence, item.recommended), (Confidence::Exact, true), "{file}");
    }
    for (file, location) in [
        ("System Library/LaunchAgents/com.example.app.plist", Location::SystemLaunchAgents),
        (
            "System Library/LaunchDaemons/com.example.app.helper.plist",
            Location::SystemLaunchDaemons,
        ),
    ] {
        let item = &found[file];
        assert_eq!((item.location, item.recommended), (location, false));
        assert!(item.blocked.as_ref().unwrap().contains("administrator"));
        // Not even if the user asks for it.
        let error = home.plan(&Machine::default(), "Example", &[file]).unwrap_err();
        assert!(matches!(error, UninstallError::Kept { .. }), "{error}");
    }
    let report = home.uninstall_recommended(&Machine::default(), "Example").unwrap();
    assert_eq!(report.moved.len(), 3);
    assert!(home.path("System Library/LaunchDaemons/com.example.app.helper.plist").exists());
}

#[test]
fn files_of_other_apps_are_left_out_or_marked_as_shared() {
    let home = Home::with_example();
    home.app("Example Beta", "com.example.app.beta", Some(TEAM));
    home.write("Library/Caches/com.example.app.beta/x");
    home.write("Library/Caches/com.example.app.beta.ShipIt/x");
    let found = home.leftovers(&Machine::default(), "com.example.app");
    assert!(!found.keys().any(|path| path.contains("beta")), "{found:#?}");
    assert!(found["Library/Preferences/com.example.app.plist"].recommended);
    let group = &found["Library/Group Containers/AB12CD34EF.shared"];
    assert_eq!(group.shared_with, ["Example Beta"]);

    // A second copy of the same app still needs everything.
    home.app_at("System Applications/Copy.app", "Copy", "com.example.app", None);
    let path = home.path("Applications/Example.app");
    let found = home.leftovers(&Machine::default(), path.to_str().unwrap());
    assert!(found.values().all(|item| !item.recommended));
    assert_eq!(found["Library/Preferences/com.example.app.plist"].shared_with, ["Copy"]);
}

#[test]
fn a_copy_in_an_unusual_place_counts_too() {
    let home = Home::with_example();
    let machine = Machine {
        elsewhere: [("com.example.app", "/Volumes/USB/Example.app".into())].into(),
        ..Machine::default()
    };
    let found = home.leftovers(&machine, "Example");
    let item = &found["Library/Preferences/com.example.app.plist"];
    assert_eq!(item.shared_with, ["/Volumes/USB/Example.app"]);
    assert!(!item.recommended);
}

#[test]
fn uninstall_and_undo_restore_every_byte() {
    let home = Home::with_example();
    let before = home.snapshot();
    let machine = Machine::default();

    // Planning alone changes nothing.
    // Nothing but the app moves unless it is named, exact matches included.
    let plan = home.plan(&machine, "Example", &[]).unwrap();
    assert_eq!(plan.refusal, None);
    assert_eq!(plan.moves().len(), 1);
    assert_eq!(plan.kept.len(), EXACT.len() + RELATED.len() + NAME_ONLY.len());
    assert_eq!(home.snapshot(), before);

    let named: Vec<String> = EXACT.iter().chain(&NAME_ONLY[..1]).map(|f| entry(f)).collect();
    let named: Vec<&str> = named.iter().map(String::as_str).collect();
    let report = home.uninstall(&machine, "Example", &named).unwrap();
    assert!(report.is_ok(), "{report:?}");
    assert_eq!(report.moved.len(), 2 + EXACT.len());
    assert!(report.moved[0].original_path.ends_with("Example.app"), "the app goes first");
    assert!(!home.path("Applications/Example.app").exists());
    for file in EXACT.iter().chain(&NAME_ONLY[..1]) {
        assert!(!home.path(&entry(file)).exists(), "{file}");
    }
    for file in RELATED.iter().chain(&NAME_ONLY[1..]).chain(FOREIGN) {
        assert_eq!(fs::read_to_string(home.path(file)).unwrap(), *file);
    }

    // It is one run in the journal.
    let mut journal = home.journal();
    assert!(journal.entries().iter().all(|e| e.run_id == report.run_id));
    assert!(journal.entries().iter().all(|e| e.rule_id == "uninstall:com.example.app"));
    let done = undo(&home.guard, &home.trash, &mut journal, &UndoTarget::Id(report.run_id));
    assert!(done.unwrap().iter().all(|item| item.outcome.is_back()));
    drop(journal);
    assert_eq!(home.snapshot(), before);
}

#[test]
fn only_what_undust_found_itself_can_be_selected() {
    let home = Home::with_example();
    let machine = Machine::default();
    let before = home.snapshot();
    for path in FOREIGN.iter().map(|file| entry(file)).chain(
        [
            "",
            "Library",
            "Library/Preferences",
            "Library/Preferences/com.example.app.plist/../../..",
            "Library/Caches/com.example.app/x",
            "Applications/Example.app",
        ]
        .map(String::from),
    ) {
        let error = home.uninstall(&machine, "Example", &[&path]).unwrap_err();
        assert!(matches!(error, UninstallError::NotALeftover(_)), "{path}: {error}");
    }
    assert_eq!(home.snapshot(), before);
}

#[test]
fn the_deny_list_wins_over_every_match() {
    let home = Home::new();
    home.app("Firefox", "org.mozilla.firefox", None);
    home.app("Docker", "com.docker.docker", None);
    for file in [
        "Library/Application Support/Firefox/Profiles/x/logins.json",
        "Library/Cookies/org.mozilla.firefox.binarycookies",
        "Library/Caches/org.mozilla.firefox/x",
        "Library/Containers/com.docker.docker/Data/vms/0/Docker.raw",
    ] {
        home.write(file);
    }
    let found = home.leftovers(&Machine::default(), "Firefox");
    assert_eq!(found.len(), 3);
    for path in [
        "Library/Application Support/Firefox",
        "Library/Cookies/org.mozilla.firefox.binarycookies",
        // A tier 4 rule protects this one.
        "Library/Containers/com.docker.docker",
    ] {
        let app = if path.contains("docker") { "Docker" } else { "Firefox" };
        let item = &home.leftovers(&Machine::default(), app)[path];
        assert!(item.blocked.is_some() && !item.recommended, "{item:?}");
        let error = home.uninstall(&Machine::default(), app, &[path]).unwrap_err();
        assert!(matches!(error, UninstallError::Kept { .. }), "{error}");
        assert!(home.path(path).exists());
    }
    assert!(home.uninstall(&Machine::default(), "Firefox", &[]).unwrap().is_ok());
    assert!(home.path("Library/Application Support/Firefox/Profiles/x/logins.json").exists());
    assert!(home.path("Library/Cookies/org.mozilla.firefox.binarycookies").exists());
}

#[test]
fn apples_apps_and_protected_places_are_refused() {
    let home = Home::new();
    home.app("Tool", "com.apple.tool", None);
    home.write("Library/Preferences/com.apple.tool.plist");
    home.write("Library/Application Support/Tool/x");
    // An applications folder in a place the guard protects.
    home.app_at("Documents/Mine.app", "Mine", "com.mine.app", None);
    let mut places = home.places.clone();
    places.applications.push(home.path("Documents"));
    let home = Home { places, ..home };

    assert!(home.leftovers(&Machine::default(), "Tool").is_empty());
    for app in ["Tool", "Mine"] {
        let plan = home.plan(&Machine::default(), app, &[]).unwrap();
        assert!(matches!(plan.refusal, Some(Refusal::Blocked(_))), "{plan:?}");
        let error = home.uninstall(&Machine::default(), app, &[]).unwrap_err();
        assert!(matches!(error, UninstallError::Refused(_)), "{error}");
    }
    assert!(home.path("Applications/Tool.app").exists());
    assert!(home.path("Documents/Mine.app").exists());
}

#[test]
fn linked_folders_lead_nowhere() {
    let home = Home::new();
    home.app("Example", "com.example.app", None);
    home.write("elsewhere/com.example.app/x");
    fs::create_dir_all(home.path("Library")).unwrap();
    symlink(home.path("elsewhere"), home.path("Library/Caches")).unwrap();
    // The link itself is a leftover; what it points to is not.
    fs::create_dir_all(home.path("Library/Logs")).unwrap();
    symlink(home.path("elsewhere"), home.path("Library/Logs/com.example.app")).unwrap();

    let found = home.leftovers(&Machine::default(), "Example");
    assert!(found["Library/Caches/com.example.app"].blocked.is_some());
    assert!(found["Library/Logs/com.example.app"].recommended);
    let report = home.uninstall_recommended(&Machine::default(), "Example").unwrap();
    assert_eq!(report.moved.len(), 2);
    assert!(fs::symlink_metadata(home.path("Library/Logs/com.example.app")).is_err());
    assert!(home.path("elsewhere/com.example.app/x").exists());
}

#[test]
fn a_running_app_is_refused() {
    let home = Home::with_example();
    let before = home.snapshot();
    let program = |path: &str| Machine { programs: vec![path.into()], ..Machine::default() };
    let own = home.path("Applications/Example.app/Contents/MacOS/Example");
    for machine in [
        program(own.to_str().unwrap()),
        program("/private/var/folders/x/T/AppTranslocation/1/d/example.app/Contents/MacOS/Example"),
        Machine { blind: true, ..Machine::default() },
    ] {
        let plan = home.plan(&machine, "Example", &[]).unwrap();
        let refused = if machine.blind {
            matches!(plan.refusal, Some(Refusal::Unknown(_)))
        } else {
            matches!(plan.refusal, Some(Refusal::Running(_)))
        };
        assert!(refused, "{:?}", plan.refusal);
        assert!(!plan.moves().is_empty(), "the preview still shows what it would do");
        assert!(matches!(
            home.uninstall(&machine, "Example", &[]),
            Err(UninstallError::Refused(_))
        ));
    }

    // It started after the preview.
    let plan = home.plan(&Machine::default(), "Example", &[]).unwrap();
    let report = home
        .with(&program(own.to_str().unwrap()), |u, _| u.run(&plan, &mut home.journal()).unwrap());
    assert!(report.moved.is_empty() && report.stopped.is_some(), "{report:?}");
    // A document in it is open.
    let machine = Machine { open: vec![own], ..Machine::default() };
    let report = home.uninstall(&machine, "Example", &[]).unwrap();
    assert!(report.moved.is_empty() && report.stopped.is_some(), "{report:?}");
    assert_eq!(home.snapshot(), before);
}

#[test]
fn a_leftover_in_use_stays() {
    let home = Home::with_example();
    let machine = Machine {
        open: vec![home.path("Library/Containers/com.example.app/Data/x")],
        ..Machine::default()
    };
    let report = home.uninstall_recommended(&machine, "Example").unwrap();
    assert!(!report.is_ok() && report.stopped.is_none());
    assert_eq!(report.moved.len(), EXACT.len());
    assert_eq!(report.skipped.len(), 1);
    assert!(matches!(report.skipped[0].reason, SkipReason::InUse(_)));
    assert!(home.path("Library/Containers/com.example.app/Data/x").exists());
}

/// Fails for the app, and swaps nothing.
struct FailingTrash<'a> {
    real: &'a FolderTrash,
    asked: RefCell<Vec<PathBuf>>,
}

impl Trash for FailingTrash<'_> {
    fn folder(&self) -> PathBuf {
        self.real.folder()
    }

    fn put(&self, item: &GuardedPath) -> io::Result<PathBuf> {
        self.asked.borrow_mut().push(item.as_path().into());
        Err(io::ErrorKind::PermissionDenied.into())
    }

    fn holds(&self, path: &Path) -> bool {
        self.real.holds(path)
    }
}

#[test]
fn if_the_app_cannot_go_its_files_stay() {
    let home = Home::with_example();
    let before = home.snapshot();
    let machine = Machine::default();
    let plan = home.plan(&machine, "Example", &[]).unwrap();
    let trash = FailingTrash { real: &home.trash, asked: RefCell::default() };
    let report =
        home.with_trash(&machine, &trash, |u, _| u.run(&plan, &mut home.journal()).unwrap());
    assert!(report.moved.is_empty() && report.stopped.is_some());
    assert_eq!(*trash.asked.borrow(), [home.path("Applications/Example.app")]);
    assert_eq!(home.snapshot(), before);
    let journal = home.journal();
    assert!(matches!(journal.entries().last().unwrap().event, Event::TrashFailed { .. }));
    drop(journal);

    // Something in the app changed since the preview.
    home.write("Applications/Example.app/Contents/new");
    let report = home.with(&machine, |u, _| u.run(&plan, &mut home.journal()).unwrap());
    assert!(report.moved.is_empty());
    assert_eq!(report.skipped[0].reason, SkipReason::Changed);
}

#[test]
fn an_app_of_the_system_needs_an_administrator() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let home = Home::with_example();
    let app = home.path("Applications/Example.app");
    fs::set_permissions(&app, fs::Permissions::from_mode(0o555)).unwrap();
    let plan = home.plan(&Machine::default(), "Example", &[]).unwrap();
    fs::set_permissions(&app, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(plan.refusal, Some(Refusal::Blocked(Blocked::NeedsAdmin)));
}

#[test]
fn unreadable_places_are_reported() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let home = Home::with_example();
    let locked =
        [home.path("Library/WebKit"), home.path("Library/Containers/com.example.app/Data")];
    let set = |mode| {
        for path in &locked {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    set(0o000);
    let (gaps, items) = home.with(&Machine::default(), |u, apps| {
        let found = u.leftovers(apps, apps.find("Example").unwrap()).unwrap();
        (found.gaps, found.items)
    });
    set(0o755);
    assert_eq!(gaps.len(), 1);
    assert!(gaps[0].path.ends_with("Library/WebKit"));
    let container = items.iter().find(|i| i.location == Location::Containers).unwrap();
    assert!(container.blocked.is_some() && !container.recommended);
}

#[test]
fn without_full_disk_access_private_places_are_skipped_and_reported() {
    let home = Home::with_example();
    let machine = Machine { access: FullDiskAccess::NotGranted, ..Machine::default() };
    home.write("Library/Cookies/com.example.app.binarycookies");
    // The example's container has no mark that ties it to the app, so it can be read.
    let private = ["Library/Group Containers", "Library/Cookies"];
    let is_private = |path: &Path| private.iter().any(|p| path.starts_with(home.path(p)));

    let plan = home.plan(&machine, "Example", &[]).unwrap();
    let gaps: Vec<_> = plan.gaps.iter().map(|gap| home.relative(&gap.path)).collect();
    assert_eq!(gaps, private);
    assert!(plan.gaps.iter().all(|gap| gap.problem == "needs Full Disk Access"));
    assert!(!plan.moves().iter().any(|item| is_private(item.path().as_path())));
    assert!(!plan.kept.iter().any(|item| is_private(&item.path)));

    let report = home.uninstall_recommended(&machine, "Example").unwrap();
    assert!(report.is_ok() && report.moved.len() == 1 + EXACT.len());
    assert!(!home.path("Library/Containers/com.example.app/Data/x").exists());
}

#[test]
fn orphans_belong_to_no_installed_app() {
    let home = Home::with_example();
    home.app("Old Suite", "com.maker.suite", None);
    for file in [
        "Library/Caches/com.gone.app/x",
        "Library/Preferences/com.gone.app.plist",
        "Library/Group Containers/group.com.gone.app/x",
        "Library/Caches/com.maker.other/x",
        "Library/Caches/com.elsewhere.app/x",
        "Library/Caches/Gone App/x",
        "Library/Caches/org.swift.swiftpm/x",
    ] {
        home.write(file);
    }
    home.agent("Library/LaunchAgents/com.gone.agent.plist", "com.gone.agent", "/no/such/program");
    home.agent("Library/LaunchAgents/com.works.agent.plist", "com.works.agent", "/bin/sh");
    home.agent("System Library/LaunchDaemons/com.gone.d.plist", "com.gone.d", "/no/such/program");
    let machine = Machine {
        elsewhere: [("com.elsewhere.app", "/Volumes/USB/E.app".into())].into(),
        ..Machine::default()
    };
    let found = home.with(&machine, |u, apps| u.orphans(apps).unwrap());
    let mut ids: Vec<(&str, usize)> =
        found.orphans.iter().map(|o| (o.bundle_id.as_str(), o.items.len())).collect();
    ids.sort();
    assert_eq!(
        ids,
        [
            ("com.example.application", 1),
            ("com.gone.agent", 1),
            ("com.gone.app", 3),
            ("com.gone.d", 1),
            ("com.maker.other", 1),
        ]
    );
    let items: Vec<&Leftover> = found.orphans.iter().flat_map(|o| &o.items).collect();
    assert!(items.iter().all(|item| !item.recommended));
    let other = items.iter().find(|i| i.path.ends_with("com.maker.other")).unwrap();
    assert_eq!(other.shared_with, ["Old Suite"]);

    // Removing them works like an uninstall, only for what was named.
    let before = home.snapshot();
    let path = home.path("Library/Caches/com.gone.app");
    let remove = |paths: &[PathBuf]| {
        home.with(&machine, |u, apps| {
            let plan = u.plan_orphans(apps, paths)?;
            u.run(&plan, &mut home.journal())
        })
    };
    assert!(matches!(remove(&[]), Err(UninstallError::NothingSelected)));
    for wrong in [
        "Library/Caches/com.example.app",
        "Library/Caches/com.elsewhere.app",
        "Library/Caches/Gone App",
        "Library/LaunchAgents/com.works.agent.plist",
    ] {
        let error = remove(&[path.clone(), home.path(wrong)]).unwrap_err();
        assert!(matches!(error, UninstallError::NotALeftover(_)), "{wrong}: {error}");
    }
    let daemon = home.path("System Library/LaunchDaemons/com.gone.d.plist");
    assert!(matches!(remove(&[daemon]), Err(UninstallError::Kept { .. })));
    assert_eq!(home.snapshot(), before);

    let report = remove(std::slice::from_ref(&path)).unwrap();
    assert_eq!((report.moved.len(), report.is_ok()), (1, true));
    assert!(!path.exists() && home.path("Library/Preferences/com.gone.app.plist").exists());
    undo(&home.guard, &home.trash, &mut home.journal(), &UndoTarget::Last).unwrap();
    assert_eq!(home.snapshot(), before);
}
