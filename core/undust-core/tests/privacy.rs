//! App permissions and traces in fake home folders.
#![allow(clippy::disallowed_methods)]

use std::{
    cell::RefCell,
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use undust_core::{
    Catalog, CleanReport, Cleaner, FolderTrash, FullDiskAccess, InUseProbe, Journal, OpenPath,
    PathGuard, ScanOptions, Selection, SkipReason, Tier, Tools, UndoTarget,
    browsers::ProfileAccess,
    privacy::{
        AppAccess, Decision, PermissionPlaces, Trace, TraceError, TraceKind, TracePlan, TraceScan,
        permissions,
    },
    scan, undo,
};

#[derive(Default)]
struct Machine {
    running: RefCell<Vec<String>>,
    open: RefCell<Vec<PathBuf>>,
    blind: bool,
}

impl InUseProbe for Machine {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(self.running.borrow().clone())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        if self.blind {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let open = self.open.borrow();
        Ok(open.iter().map(|path| OpenPath { process: "x".into(), path: path.clone() }).collect())
    }
}

const DOWNLOADS: &str = "Library/Preferences/com.apple.LaunchServices.QuarantineEventsV2";
const DOWNLOADS_ID: &str = "privacy.download_history:com.apple.LaunchServices.QuarantineEventsV2";
const ZSH_ID: &str = "privacy.zsh_history:.zsh_history";

struct Home {
    tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    catalog: Catalog,
    machine: Machine,
}

impl Home {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("home")).unwrap();
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let home = Self {
            trash: FolderTrash::new(guard.home()),
            catalog: Catalog::embedded().unwrap(),
            machine: Machine::default(),
            guard,
            tmp,
        };
        home.write(".zsh_history", "ls\n");
        home.write(".zsh_sessions/a.history", "ls\n");
        fs::create_dir_all(home.path("Library/Preferences")).unwrap();
        let database = Connection::open(home.path(DOWNLOADS)).unwrap();
        database
            .execute_batch(
                "CREATE TABLE LSQuarantineEvent (LSQuarantineDataURLString TEXT);
                 INSERT INTO LSQuarantineEvent VALUES ('https://secret.example'), ('b');",
            )
            .unwrap();
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn options(&self) -> ScanOptions {
        ScanOptions {
            tools: Tools::in_dirs(self.guard.home(), Vec::<PathBuf>::new()),
            ..ScanOptions::new(self.guard.home())
        }
    }

    fn with<T>(&self, work: impl FnOnce(&Cleaner) -> T) -> T {
        work(&Cleaner {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &self.machine,
            trash: &self.trash,
            tools: &self.options().tools,
        })
    }

    fn traces(&self, browsers: ProfileAccess) -> Vec<Trace> {
        let scan = TraceScan {
            catalog: &self.catalog,
            options: &self.options(),
            probe: &self.machine,
            browsers,
        };
        scan.run().unwrap().traces
    }

    fn plan(&self, id: &str) -> Result<TracePlan, TraceError> {
        self.with(|cleaner| cleaner.plan_trace(id, &self.options()))
    }

    fn run(&self, plan: &TracePlan) -> CleanReport {
        let mut journal = Journal::open(self.guard.home()).unwrap();
        self.with(|cleaner| cleaner.trash_trace(plan, &mut journal)).unwrap()
    }
}

#[test]
fn traces_are_listed_without_what_is_in_them() {
    let home = Home::new();
    home.write("Library/Application Support/Google/Chrome/Default/Preferences", "{}");
    home.write("Library/Application Support/Google/Chrome/Default/History", "x");
    let own = |traces: &[Trace]| -> Vec<(TraceKind, String)> {
        let own = traces.iter().filter(|trace| trace.kind != TraceKind::Thumbnails);
        own.map(|trace| (trace.kind, trace.id.clone())).collect()
    };
    let traces = home.traces(ProfileAccess::NotAllowed);
    let expected = [
        (TraceKind::Downloads, DOWNLOADS_ID.to_string()),
        (TraceKind::ShellHistory, ZSH_ID.to_string()),
        (TraceKind::ShellHistory, "privacy.zsh_history:.zsh_sessions".to_string()),
    ];
    assert_eq!(own(&traces), expected);
    assert_eq!(traces[0].contents.as_deref(), Some("2 downloads"));
    assert!(traces[..2].iter().all(|trace| trace.bytes.is_some()));
    assert!(!format!("{traces:?}").contains("secret"));

    let with_browsers = home.traces(ProfileAccess::Allowed);
    assert_eq!(with_browsers.len(), traces.len() + 1);
    let history = with_browsers.last().unwrap();
    assert_eq!(
        (history.kind, history.name.as_str()),
        (TraceKind::BrowserHistory, "Chrome, Default")
    );
    assert!(history.kept_because.as_ref().unwrap().contains("protected"));
    assert!(matches!(home.plan(&history.id), Err(TraceError::Kept(_))));
}

#[test]
fn no_cleanup_ever_takes_them() {
    let home = Home::new();
    let report = scan(&home.catalog, &home.options(), &home.machine).unwrap();
    let found: Vec<_> =
        report.findings.iter().filter(|f| f.rule_id.starts_with("privacy.")).collect();
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|f| f.tier == Tier::Personal && !f.preselected));
    let everything = Selection { tiers: Tier::ALL.to_vec(), rules: None };
    let plan = home.with(|cleaner| cleaner.plan(&report, &everything));
    assert!(plan.moves().is_empty());
}

#[test]
fn one_trace_goes_to_the_trash_and_comes_back() {
    let home = Home::new();
    let plan = home.plan(ZSH_ID).unwrap();
    assert_eq!(plan.path(), home.path(".zsh_history"));
    assert!(plan.path().exists(), "a plan changes nothing");
    let report = home.run(&plan);
    assert!(report.is_ok() && report.moved.len() == 1);
    assert_eq!(report.moved[0].tier, Tier::Personal);
    assert!(!home.path(".zsh_history").exists());
    assert!(home.path(".zsh_sessions").exists() && home.path(DOWNLOADS).exists());

    let mut journal = Journal::open(home.guard.home()).unwrap();
    undo(&home.guard, &home.trash, &mut journal, &UndoTarget::Last).unwrap();
    assert_eq!(fs::read_to_string(home.path(".zsh_history")).unwrap(), "ls\n");
}

#[test]
fn only_what_is_on_the_list_can_be_named() {
    let home = Home::new();
    home.write("Library/Caches/com.example/x", "x");
    for id in [
        "",
        ".zsh_history",
        "privacy.zsh_history",
        "privacy.zsh_history:../.ssh",
        "privacy.zsh_history:.zshrc",
        "user.app_caches:com.example",
        home.path(".zsh_history").to_str().unwrap(),
    ] {
        assert!(matches!(home.plan(id), Err(TraceError::NoSuchTrace(_))), "{id}");
    }
    for id in ["thumbnails:0", "browser:/x"] {
        assert!(matches!(home.plan(id), Err(TraceError::Kept(_))), "{id}");
    }
}

#[test]
fn what_is_in_use_or_unclear_stays() {
    let mut home = Home::new();
    let in_use = |home: &Home, id: &str| {
        matches!(home.plan(id), Err(TraceError::Skipped(SkipReason::InUse(_))))
    };
    // Between the question and the move, too.
    let plan = home.plan(ZSH_ID).unwrap();
    home.machine.running.replace(vec!["zsh".into()]);
    assert!(in_use(&home, ZSH_ID) && !in_use(&home, DOWNLOADS_ID));
    let report = home.run(&plan);
    assert!(matches!(report.skipped[0].reason, SkipReason::InUse(_)));
    home.machine.running.take();

    home.machine.open.replace(vec![home.path(DOWNLOADS)]);
    assert!(in_use(&home, DOWNLOADS_ID));
    home.machine.open.take();
    let journal = format!("{DOWNLOADS}-journal");
    home.write(&journal, "x");
    assert!(in_use(&home, DOWNLOADS_ID), "macOS writes to it right now");
    fs::remove_file(home.path(&journal)).unwrap();
    assert!(home.plan(DOWNLOADS_ID).is_ok());

    home.machine.blind = true;
    assert!(matches!(home.plan(ZSH_ID), Err(TraceError::Skipped(SkipReason::InUseUnknown(_)))));
    assert!(home.path(".zsh_history").exists());
}

#[test]
fn a_change_after_the_question_stops_the_move() {
    let home = Home::new();
    let plan = home.plan(ZSH_ID).unwrap();
    home.write(".zsh_history", "ls\nnew command\n");
    assert_eq!(home.run(&plan).skipped[0].reason, SkipReason::Changed);

    // Swapping a folder on the way for a link to somewhere else does not help either.
    let plan = home.plan(DOWNLOADS_ID).unwrap();
    let outside = home.tmp.path().join("outside");
    fs::rename(home.path("Library/Preferences"), &outside).unwrap();
    symlink(&outside, home.path("Library/Preferences")).unwrap();
    let report = home.run(&plan);
    assert!(report.moved.is_empty());
    assert!(matches!(report.skipped[0].reason, SkipReason::Guard(_)), "{:?}", report.skipped);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
}

/// The columns that macOS 14 to 26 have.
fn tcc(folder: &Path, rows: &str) {
    let path = folder.join("Library/Application Support/com.apple.TCC/TCC.db");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let database = Connection::open(path).unwrap();
    database
        .execute_batch(&format!(
            "CREATE TABLE access (service TEXT NOT NULL, client TEXT NOT NULL,
                client_type INTEGER NOT NULL, auth_value INTEGER NOT NULL,
                auth_reason INTEGER NOT NULL, auth_version INTEGER NOT NULL, csreq BLOB,
                policy_id INTEGER, indirect_object_identifier_type INTEGER,
                indirect_object_identifier TEXT NOT NULL DEFAULT 'UNUSED',
                indirect_object_code_identity BLOB, flags INTEGER,
                last_modified INTEGER NOT NULL DEFAULT 1700000000);
             INSERT INTO access (service, client, client_type, auth_value, auth_reason,
                auth_version) VALUES {rows};"
        ))
        .unwrap();
}

#[test]
fn permissions_are_listed_by_what_they_allow() {
    let home = Home::new();
    let system = home.tmp.path().join("system");
    home.write(
        "Applications/Meet.app/Contents/Info.plist",
        "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key>\
         <string>com.example.Meet</string></dict></plist>",
    );
    tcc(
        home.guard.home(),
        "('kTCCServiceCamera', 'com.example.zoo', 0, 0, 2, 1),
         ('kTCCServiceCamera', 'com.example.meet', 0, 2, 2, 1),
         ('kTCCServiceMicrophone', 'com.example.meet', 0, 7, 2, 1),
         ('kTCCServiceAppleEvents', 'com.example.meet', 0, 2, 2, 1)",
    );
    tcc(
        &system,
        "('kTCCServiceSystemPolicyAllFiles', '/nonexistent/tool', 1, 2, 4, 1),
         ('kTCCServiceSystemPolicyAllFiles', '/usr/libexec/sshd-keygen-wrapper', 1, 0, 4, 1),
         ('kTCCServiceAccessibility', 'com.apple.dock', 0, 2, 4, 1)",
    );
    let places = PermissionPlaces {
        home: home.guard.home().into(),
        system,
        applications: vec![home.path("Applications")],
    };
    let report = permissions(&places, FullDiskAccess::Granted);
    assert!(report.coverage.iter().all(|c| c.problem.is_none()), "{:?}", report.coverage);
    let clients: Vec<_> =
        report.clients.iter().map(|c| (c.access, c.decision, c.id.as_str())).collect();
    assert_eq!(
        clients,
        [
            (AppAccess::Camera, Decision::Allowed, "com.example.meet"),
            (AppAccess::Camera, Decision::Denied, "com.example.zoo"),
            (AppAccess::Microphone, Decision::Unknown, "com.example.meet"),
            (AppAccess::Accessibility, Decision::Allowed, "com.apple.dock"),
            (AppAccess::FullDiskAccess, Decision::Allowed, "/nonexistent/tool"),
            (AppAccess::FullDiskAccess, Decision::Denied, "/usr/libexec/sshd-keygen-wrapper"),
        ]
    );
    let meet = &report.clients[0];
    assert_eq!((meet.name.as_deref(), meet.exists), (Some("Meet"), Some(true)));
    assert_eq!(meet.changed_unix_ms, Some(1_700_000_000_000));
    assert_eq!(report.clients[1].exists, None, "it can be anywhere");
    assert_eq!(report.clients[4].exists, Some(false));
    let apple: Vec<_> = report.clients.iter().filter(|c| c.made_by_apple).collect();
    assert_eq!(apple.len(), 1, "a name that begins with com.apple proves nothing: {apple:?}");
    assert_eq!(apple[0].id, "/usr/libexec/sshd-keygen-wrapper");

    // Without access Undust does not try, and says so.
    let report = permissions(&places, FullDiskAccess::NotGranted);
    assert!(report.clients.is_empty());
    assert!(report.coverage.iter().all(|c| c.problem.as_ref().unwrap().contains("Full Disk")));

    fs::remove_file(home.path("Library/Application Support/com.apple.TCC/TCC.db")).unwrap();
    let report = permissions(&places, FullDiskAccess::Granted);
    assert_eq!(report.clients.len(), 3);
    assert!(report.coverage[0].problem.is_some() && report.coverage[1].problem.is_none());
}

#[test]
fn every_permission_has_its_own_page_in_system_settings() {
    let mut pages: Vec<_> = AppAccess::ALL.map(AppAccess::settings_url).to_vec();
    assert!(pages.iter().all(|url| url.starts_with("x-apple.systempreferences:")));
    pages.dedup();
    assert_eq!(pages.len(), AppAccess::ALL.len());
}
