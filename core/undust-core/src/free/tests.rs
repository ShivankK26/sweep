//! With a made-up Mac: its processes, their connections, and what apps say.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use super::{
    facts::{AppFacts, Documents, Facts},
    simulators::Device,
    sockets::{SocketState, TcpSocket},
    *,
};
use crate::memory::{
    process::{Reading, Role, Usage},
    sampler::Histories,
};

const MB: u64 = 1 << 20;
const ME: i32 = 900;
const USER: u32 = 501;
const PHONE: &str = "74815C59-F2D8-41E2-BEEC-1E9FF785356A";

struct Mac {
    readings: RefCell<Vec<Reading>>,
    user: u32,
    sockets: RefCell<HashMap<i32, Vec<TcpSocket>>>,
    hidden_sockets: bool,
    apps: HashMap<PathBuf, AppFacts>,
    helper_team: Option<String>,
    starts: Result<bool, String>,
    documents: RefCell<Result<Documents, String>>,
    simulators: Result<Vec<Device>, String>,
    /// These do not listen.
    stubborn: HashSet<i32>,
    /// These end their children with them.
    tidy: bool,
    reopens: bool,
    asked_apps: Cell<usize>,
    log: RefCell<Vec<String>>,
}

impl Mac {
    fn with(mut readings: Vec<Reading>) -> Self {
        // Undust runs in a shell in a terminal.
        let terminal = "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal";
        readings.extend([
            process(1, "/sbin/launchd"),
            process(890, terminal),
            Reading { foreground: true, ..child(895, 890, "/bin/zsh") },
            Reading { foreground: true, ..child(ME, 895, "/opt/homebrew/bin/undust") },
        ]);
        Self {
            readings: RefCell::new(readings),
            user: USER,
            sockets: RefCell::default(),
            hidden_sockets: false,
            apps: HashMap::new(),
            helper_team: Some("TEAM".into()),
            starts: Ok(false),
            documents: RefCell::new(Ok(Documents { open: 2, unsaved: 0 })),
            simulators: Ok(vec![Device { id: PHONE.into(), name: "iPhone 17 Pro".into() }]),
            stubborn: HashSet::new(),
            tidy: true,
            reopens: true,
            asked_apps: Cell::new(0),
            log: RefCell::default(),
        }
    }

    fn app(mut self, bundle: &str, facts: AppFacts) -> Self {
        self.apps.insert(bundle.into(), facts);
        self
    }

    /// After this many minutes in which every process grew by `growth` MB a minute.
    fn look_after(&self, minutes: u64, growth: u64) -> Look {
        let readings = self.readings.borrow();
        let mut histories = Histories::default();
        let mut last = None;
        for at in (0..=minutes * 60).step_by(30) {
            let now: Vec<Reading> = readings
                .iter()
                .cloned()
                .map(|mut r| {
                    if let Some(usage) = &mut r.usage {
                        usage.footprint += growth * MB * at / 60;
                    }
                    r
                })
                .collect();
            let system = SystemMemory { used_bytes: MB * now.len() as u64, ..Default::default() };
            last = Some(histories.record(Duration::from_secs(at), system, &now));
        }
        Look { snapshot: last.unwrap(), readings: readings.clone() }
    }

    fn cleaner(&self) -> MemoryCleaner<'_> {
        let short = Duration::from_millis(5);
        let patience = Patience { process: short, app: short, settle: Duration::ZERO };
        MemoryCleaner { facts: self, control: self, patience }
    }

    fn plan(&self, minutes: u64) -> FreePlan {
        self.cleaner().plan(&self.look_after(minutes, 0), Depth::Full)
    }

    /// The only candidate, or why there is none.
    fn judge(&self, minutes: u64) -> Result<Candidate, String> {
        one(self.plan(minutes))
    }

    fn judge_growing(&self) -> Result<Candidate, String> {
        one(self.cleaner().plan(&self.look_after(20, 20), Depth::Full))
    }

    fn end(&self, pid: i32) {
        self.readings.borrow_mut().retain(|r| r.pid != pid && (!self.tidy || r.parent != pid));
        for r in self.readings.borrow_mut().iter_mut().filter(|r| r.parent == pid) {
            r.parent = 1;
        }
    }

    fn log(&self) -> String {
        self.log.borrow().join(", ")
    }
}

fn one(plan: FreePlan) -> Result<Candidate, String> {
    match (plan.candidates.as_slice(), plan.left_alone.as_slice()) {
        ([candidate], []) => Ok(candidate.clone()),
        ([], [left]) => Err(left.reason.clone()),
        _ => panic!("{plan:?}"),
    }
}

impl Facts for Mac {
    fn user(&self) -> u32 {
        self.user
    }

    fn own_pid(&self) -> i32 {
        ME
    }

    fn sockets(&self, pid: i32) -> io::Result<Vec<TcpSocket>> {
        if self.hidden_sockets {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(self.sockets.borrow().get(&pid).cloned().unwrap_or_default())
    }

    fn app(&self, bundle: &Path) -> Option<AppFacts> {
        self.apps.get(bundle).cloned()
    }

    fn team_id(&self, _path: &Path) -> Option<String> {
        self.helper_team.clone()
    }

    fn starts_by_itself(&self, _bundle: &Path) -> Result<bool, String> {
        self.starts.clone()
    }

    fn documents(&self, _bundle_id: &str) -> Result<Documents, String> {
        self.asked_apps.set(self.asked_apps.get() + 1);
        self.documents.borrow().clone()
    }

    fn booted_simulators(&self) -> Result<Vec<Device>, String> {
        self.simulators.clone()
    }
}

impl ProcessControl for Mac {
    fn is_running(&self, process: ProcessKey) -> bool {
        let key = (process.pid, process.started);
        self.readings.borrow().iter().any(|r| (r.pid, r.started) == key)
    }

    fn ask_to_end(&self, process: ProcessKey) -> io::Result<()> {
        self.log.borrow_mut().push(format!("end {}", process.pid));
        if !self.stubborn.contains(&process.pid) {
            self.end(process.pid);
        }
        Ok(())
    }

    fn ask_app_to_quit(&self, process: ProcessKey) -> io::Result<()> {
        self.log.borrow_mut().push(format!("quit {}", process.pid));
        if !self.stubborn.contains(&process.pid) {
            self.end(process.pid);
        }
        Ok(())
    }

    fn open_app(&self, bundle: &Path) -> io::Result<()> {
        if !self.reopens {
            return Err(io::Error::other("no"));
        }
        self.log.borrow_mut().push(format!("open {}", bundle.display()));
        Ok(())
    }

    fn shut_down_simulator(&self, device: &str) -> io::Result<()> {
        self.log.borrow_mut().push(format!("shut down {device}"));
        self.end(5);
        Ok(())
    }
}

/// An old process of the user, started by launchd.
fn process(pid: i32, path: &str) -> Reading {
    Reading {
        pid,
        parent: 1,
        started: pid as u64 + 7000,
        age: Duration::from_secs(86_400),
        name: path.rsplit('/').next().unwrap().into(),
        path: Some(path.into()),
        usage: Some(Usage { footprint: 500 * MB, cpu: Duration::from_secs(10) }),
        role: Role::Other,
        owner: Some(USER),
        foreground: false,
    }
}

fn child(pid: i32, parent: i32, path: &str) -> Reading {
    Reading { parent, ..process(pid, path) }
}

fn socket(address: &str, state: SocketState) -> TcpSocket {
    TcpSocket { local: address.parse().unwrap(), state }
}

/// Vite with a helper of its own. Its terminal is closed.
fn server() -> Vec<Reading> {
    let role = Role::DevServer { tool: "vite", folder: Some("/code/shop".into()) };
    vec![
        Reading { role, ..process(5, "/opt/homebrew/bin/node") },
        child(6, 5, "/code/shop/node_modules/esbuild/bin/esbuild"),
    ]
}

fn serving(readings: Vec<Reading>) -> Mac {
    let mac = Mac::with(readings);
    mac.sockets.borrow_mut().insert(5, vec![socket("[::1]:5173", SocketState::Listening)]);
    mac
}

fn chat() -> AppFacts {
    AppFacts {
        bundle_id: "com.example.chat".into(),
        team_id: Some("TEAM".into()),
        program: Some("Chat".into()),
        ..Default::default()
    }
}

const CHAT: &str = "/Applications/Chat.app";
const HELPER: &str = "/Applications/Chat.app/Contents/Frameworks/Chat Helper.app/Contents/MacOS/H";

fn orphan() -> Mac {
    Mac::with(vec![process(5, HELPER)]).app(CHAT, chat())
}

const EDITOR: &str = "/Applications/Editor.app";

fn editor() -> AppFacts {
    AppFacts {
        bundle_id: "com.example.editor".into(),
        program: Some("Editor".into()),
        has_documents: true,
        ..Default::default()
    }
}

fn growing_editor() -> Mac {
    let mac = Mac::with(vec![]).app(EDITOR, editor());
    // Everything grows in these tests, so nothing else may have a known size.
    for r in mac.readings.borrow_mut().iter_mut() {
        r.usage = None;
    }
    mac.readings.borrow_mut().push(process(5, "/Applications/Editor.app/Contents/MacOS/Editor"));
    mac
}

fn simulator() -> Mac {
    let role = Role::Simulator { device: PHONE.into() };
    Mac::with(vec![
        Reading { role, ..process(5, "/Library/Developer/CoreSimulator/launchd_sim") },
        child(6, 5, "/Library/Developer/Runtimes/iOS.simruntime/SpringBoard"),
    ])
}

fn assert_stays(what: &str, judged: Result<Candidate, String>, why: &str) {
    match judged {
        Err(reason) => assert!(reason.contains(why), "{what}: {reason}"),
        Ok(candidate) => panic!("{what}: {candidate:?}"),
    }
}

#[test]
fn a_forgotten_server_can_go() {
    let server = serving(server()).judge(20).unwrap();
    assert_eq!((server.id.as_str(), server.kind), ("server-5", FreeKind::StopServer));
    assert_eq!((server.name.as_str(), server.footprint_bytes), ("vite", 1000 * MB));
    assert_eq!(
        server.reason,
        "A development server in /code/shop that has done nothing for 20 min or more. \
         It waits on port 5173, and nobody is connected."
    );
    assert!(server.preselected && !server.undoable && !server.needs_command);
    assert_eq!(server.target.children.len(), 1);
}

#[test]
fn idle_times_decide_what_is_listed_and_what_is_selected() {
    let mac = serving(server());
    let listed = |minutes| !mac.plan(minutes).candidates.is_empty();
    assert!(!listed(0) && !listed(4) && listed(5));
    let recent = mac.judge(14).unwrap();
    assert!(!recent.preselected);
    assert!(recent.not_preselected_because.unwrap().contains("15 minutes"));
    assert!(mac.judge(15).unwrap().preselected);
}

#[test]
fn servers_that_may_be_in_use_stay() {
    let with = |sockets: &[(i32, &str, SocketState)]| {
        let mac = Mac::with(server());
        for (pid, address, state) in sockets {
            let mut all = mac.sockets.borrow_mut();
            all.entry(*pid).or_default().push(socket(address, *state));
        }
        mac.judge(20)
    };
    use SocketState::*;
    assert_stays("no port", with(&[]), "does not wait for connections");
    assert_stays(
        "only a connection of its own",
        with(&[(5, "127.0.0.1:50000", Connected)]),
        "does not wait",
    );
    assert_stays("in the network", with(&[(5, "192.168.1.4:80", Listening)]), "other computers");
    assert_stays(
        "an open page",
        with(&[(6, "[::]:5173", Listening), (5, "127.0.0.1:5173", Connected)]),
        "connected",
    );
    // A connection to a database is not a visitor.
    let own = with(&[(6, "0.0.0.0:3000", Listening), (5, "127.0.0.1:50000", Connected)]);
    assert!(own.unwrap().preselected);

    let hidden = Mac { hidden_sockets: true, ..serving(server()) };
    assert_stays("unknown", hidden.judge(20), "cannot be seen");
}

#[test]
fn whatever_is_in_a_terminal_stays() {
    let front = |pid: i32| {
        let mut readings = server();
        readings.iter_mut().filter(|r| r.pid == pid).for_each(|r| r.foreground = true);
        serving(readings).judge(20)
    };
    assert_stays("in front", front(5), "open terminal");
    assert_stays("its child is", front(6), "open terminal");

    let started_by = |parent: Reading| {
        let mut readings = server();
        readings[0].parent = parent.pid;
        readings.push(parent);
        serving(readings).judge(20)
    };
    let npm = Reading { foreground: true, ..process(4, "/opt/homebrew/bin/npm") };
    assert_stays("npm run dev", started_by(npm), "open terminal");
    // `vite &`, and the shell shows its prompt.
    let shell = Reading { foreground: true, ..process(4, "/bin/zsh") };
    assert!(started_by(shell).is_ok());

    // tmux and shells are never ended, not even as part of something else.
    for name in ["/opt/homebrew/bin/tmux", "/usr/bin/ssh", "/Applications/iTerm.app/x/iTerm2"] {
        let mut readings = server();
        readings.push(child(7, 6, name));
        assert_stays(name, serving(readings).judge(20), "running in it");
    }
}

#[test]
fn processes_of_others_and_of_macos_stay() {
    let changed = |change: &dyn Fn(&mut Reading)| {
        [0, 1].map(|n| {
            let mut readings = server();
            change(&mut readings[n]);
            serving(readings).plan(20)
        })
    };
    let nothing_goes = |what: &str, plans: [FreePlan; 2]| {
        for plan in plans {
            assert!(plan.candidates.is_empty(), "{what}: {plan:?}");
        }
    };
    nothing_goes("another user", changed(&|r| r.owner = Some(502)));
    nothing_goes("root", changed(&|r| r.owner = Some(0)));
    nothing_goes("unknown owner", changed(&|r| r.owner = None));
    nothing_goes("hidden", changed(&|r| r.usage = None));
    for name in ["Finder", "WindowServer", "loginwindow", "Dock", "SystemUIServer", "Undust"] {
        nothing_goes(name, changed(&|r| r.name = name.into()));
        let path = format!("/Applications/{name}");
        nothing_goes(name, changed(&|r| r.path = Some(path.clone().into())));
    }

    for path in ["/usr/bin/node", "/System/Library/x/node", "/bin/node"] {
        let mut readings = server();
        readings[0].path = Some(path.into());
        assert_stays(path, serving(readings).judge(20), "macOS itself");
    }
    let mut readings = server();
    readings[0].path = Some("/usr/local/bin/node".into());
    assert!(serving(readings).judge(20).is_ok(), "Homebrew on Intel");

    let mac = Mac { user: 0, ..serving(server()) };
    assert_stays("as root", mac.judge(20), "root");
}

#[test]
fn undust_never_ends_itself_or_what_it_runs_in() {
    let mut readings = server();
    readings.push(child(897, 6, "/opt/x"));
    let mac = serving(readings);
    mac.readings.borrow_mut().iter_mut().filter(|r| r.pid == ME).for_each(|r| r.parent = 897);
    assert_stays("started by the server", mac.judge(20), "Undust itself");
}

#[test]
fn a_helper_of_a_closed_app_can_go() {
    let helper = orphan().judge(20).unwrap();
    assert_eq!((helper.id.as_str(), helper.kind), ("helper-5", FreeKind::QuitHelper));
    assert_eq!(helper.app, "Chat");
    assert!(helper.preselected && !helper.undoable);
    assert!(!orphan().judge(5).unwrap().preselected, "not idle for long enough");
    assert!(!orphan().judge(0).unwrap().preselected, "nobody watched yet");
}

#[test]
fn helpers_that_may_be_needed_stay() {
    let with = |other: &str, facts: Option<AppFacts>| {
        let mac = orphan();
        let program = format!("{other}/Contents/MacOS/Main");
        mac.readings.borrow_mut().push(Reading {
            // Also when another user runs it.
            owner: Some(502),
            ..process(8, &program)
        });
        match facts {
            Some(facts) => mac.app(other, facts).judge(20),
            None => mac.judge(20),
        }
    };
    let other = |bundle_id: &str, team: Option<&str>| {
        Some(AppFacts {
            bundle_id: bundle_id.into(),
            team_id: team.map(String::from),
            ..Default::default()
        })
    };
    let copy = other("com.example.Chat", None);
    assert_stays("a copy of the app", with("/Users/a/Chat 2.app", copy), "from another place");
    let sibling = other("com.example.mail", Some("TEAM"));
    assert_stays("same developer", with("/Applications/Mail.app", sibling), "same developer");
    assert_stays("no id", with("/Users/a/chat.app", None), "another chat is running");
    assert!(with("/Applications/Other.app", other("org.other", Some("X"))).is_ok());
    assert!(with("/Applications/Odd.app", None).is_ok());

    assert_stays("unknown app", Mac::with(vec![process(5, HELPER)]).judge(20), "who it is");
    let apple = AppFacts { bundle_id: "com.apple.iWork.Pages".into(), ..chat() };
    assert_stays("Apple's", orphan().app(CHAT, apple).judge(20), "macOS");
    let own = AppFacts { bundle_id: "io.github.shivankk26.sweep".into(), ..chat() };
    assert_stays("Undust's", orphan().app(CHAT, own).judge(20), "Undust");
    let agent = Mac { starts: Ok(true), ..orphan() };
    assert_stays("a launch agent", agent.judge(20), "by itself");
    let unreadable = Mac { starts: Err("denied".into()), ..orphan() };
    assert_stays("unknown launch agents", unreadable.judge(20), "denied");
}

#[test]
fn doubtful_helpers_are_listed_but_not_selected() {
    let why = |mac: Mac| {
        let helper = mac.judge(20).unwrap();
        assert!(!helper.preselected);
        helper.not_preselected_because.unwrap()
    };
    assert!(why(Mac { helper_team: None, ..orphan() }).contains("same developer"));
    assert!(why(Mac { helper_team: Some("X".into()), ..orphan() }).contains("same developer"));
    let unsigned = AppFacts { team_id: None, ..chat() };
    let mac = Mac { helper_team: None, ..orphan().app(CHAT, unsigned) };
    assert!(why(mac).contains("same developer"), "two times nothing is not the same");
    assert!(why(Mac { hidden_sockets: true, ..orphan() }).contains("cannot see"));
    let mac = orphan();
    mac.sockets.borrow_mut().insert(5, vec![socket("10.0.0.2:50000", SocketState::Connected)]);
    assert!(why(mac).contains("network"));
}

#[test]
fn a_growing_app_restarts_only_if_it_says_that_everything_is_saved() {
    let app = growing_editor().judge_growing().unwrap();
    assert_eq!((app.id.as_str(), app.kind), ("app-5", FreeKind::RestartApp));
    assert!(app.reason.ends_with("It says that all its documents are saved."), "{}", app.reason);
    assert!(!app.preselected, "restarting closes windows");
    assert_eq!(app.target.bundle.as_deref(), Some(Path::new(EDITOR)));

    let say = |documents| {
        let mac = growing_editor();
        *mac.documents.borrow_mut() = documents;
        mac.judge_growing()
    };
    assert!(say(Ok(Documents { open: 0, unsaved: 0 })).is_ok());
    assert_stays("unsaved", say(Ok(Documents { open: 2, unsaved: 1 })), "unsaved changes");
    assert_stays("no answer", say(Err("not allowed".into())), "not allowed");
}

#[test]
fn a_second_copy_of_a_growing_app_could_answer_for_it() {
    let with = |path: &str, facts: Option<AppFacts>| {
        let mut mac = growing_editor();
        let bundle = path.split("/Contents").next().unwrap();
        if let Some(facts) = facts {
            mac = mac.app(bundle, facts);
        }
        let other = Reading { owner: Some(502), usage: None, ..process(8, path) };
        mac.readings.borrow_mut().push(other);
        let judged = mac.judge_growing();
        (judged, mac.asked_apps.get())
    };
    let (twice, asked) = with("/Applications/Editor.app/Contents/MacOS/Editor", None);
    assert_stays("opened twice", twice, "more than once");
    assert_eq!(asked, 0);
    let (copy, _) = with("/Users/a/Editor 2.app/Contents/MacOS/Editor", Some(editor()));
    assert_stays("a copy", copy, "from another place");
    let (unclear, _) = with("/Users/a/Editor.app/Contents/MacOS/Editor", None);
    assert_stays("maybe a copy", unclear, "another Editor");
    assert!(with("/Applications/Chat.app/Contents/MacOS/Chat", Some(chat())).0.is_ok());
}

#[test]
fn growing_programs_that_undust_knows_too_little_about_stay() {
    let known_as = |facts: Option<AppFacts>| {
        let mut mac = growing_editor();
        mac.apps.clear();
        if let Some(facts) = facts {
            mac = mac.app(EDITOR, facts);
        }
        let judged = mac.judge_growing();
        assert_eq!(mac.asked_apps.get(), 0, "no reason to bother the user");
        judged
    };
    assert_stays("no id", known_as(None), "who it is");
    let plain = AppFacts { has_documents: false, ..editor() };
    assert_stays("no documents", known_as(Some(plain)), "unsaved work");
    let browser = AppFacts { is_browser: true, ..editor() };
    assert_stays("a browser", known_as(Some(browser)), "browser");
    let part = AppFacts { program: Some("Other".into()), ..editor() };
    assert_stays("a part", known_as(Some(part)), "only a part");
    let own = AppFacts { bundle_id: "io.github.shivankk26.sweep".into(), ..editor() };
    assert_stays("Undust", known_as(Some(own)), "itself");

    let at = |path: &str| {
        let mac = growing_editor();
        mac.readings.borrow_mut().last_mut().unwrap().path = Some(path.into());
        mac.judge_growing()
    };
    assert_stays("a tool", at("/opt/homebrew/bin/postgres"), "not an app");
    assert_stays("macOS", at("/System/Applications/Notes.app/Contents/MacOS/Notes"), "macOS");
    assert_stays("a terminal", at("/Applications/Warp.app/Contents/MacOS/stable"), "Warp");
}

#[test]
fn simulators_are_offered_by_name_but_never_selected() {
    let phone = simulator().judge(20).unwrap();
    assert_eq!(phone.id, format!("simulator-{PHONE}"));
    assert_eq!(phone.name, "iPhone 17 Pro");
    assert!(phone.needs_command && !phone.preselected);

    let tests = simulator();
    let xcodebuild = "/Applications/Xcode.app/Contents/Developer/usr/bin/xcodebuild";
    tests.readings.borrow_mut().push(process(8, xcodebuild));
    assert_stays("tests run", tests.judge(20), "xcodebuild is running");
    let gone = Mac { simulators: Ok(Vec::new()), ..simulator() };
    assert_stays("not listed", gone.judge(20), "does not list it");
    let silent = Mac { simulators: Err("xcrun is not installed".into()), ..simulator() };
    assert_stays("no Xcode", silent.judge(20), "not installed");
}

#[test]
fn a_quick_look_asks_nobody_and_offers_only_what_it_may_select() {
    let mac = growing_editor();
    let plan = mac.cleaner().plan(&mac.look_after(20, 20), Depth::Quick);
    assert!(plan.candidates.is_empty() && plan.left_alone.is_empty());
    assert_eq!(mac.asked_apps.get(), 0);
    let mac = Mac { simulators: Err("was asked".into()), ..simulator() };
    let plan = mac.cleaner().plan(&mac.look_after(20, 0), Depth::Quick);
    assert!(plan.left_alone.is_empty());
}

#[test]
fn purge_is_shown_as_not_available() {
    let plan = Mac::with(vec![]).plan(0);
    assert!(!plan.purge.available && plan.purge.reason.contains("administrator"));
    let json = serde_json::to_value(serving(server()).plan(20)).unwrap();
    assert_eq!(json["purge"]["available"], false);
    assert_eq!(json["candidates"][0]["undoable"], false);
}

struct Home {
    _dir: tempfile::TempDir,
    journal: Journal,
}

fn home() -> Home {
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::open(&dir.path().canonicalize().unwrap()).unwrap();
    Home { _dir: dir, journal }
}

fn ids(ids: &[&str]) -> Choice {
    Choice::Ids(ids.iter().map(|id| id.to_string()).collect())
}

impl Mac {
    /// Plans after 20 minutes, lets something happen, and runs.
    fn run(&self, choice: &Choice, commands: Commands, then: impl Fn(&Self)) -> FreeReport {
        let growth = if self.apps.contains_key(Path::new(EDITOR)) { 20 } else { 0 };
        let plan = self.cleaner().plan(&self.look_after(20, growth), Depth::Full);
        then(self);
        let mut look = || Ok(self.look_after(20, growth));
        self.cleaner().run(&plan, choice, commands, &mut home().journal, &mut look).unwrap()
    }
}

fn endings(report: &FreeReport) -> Vec<Ending> {
    report.results.iter().map(|freed| freed.ending.clone()).collect()
}

#[test]
fn chosen_processes_are_asked_and_remembered() {
    let mac = serving(server());
    let plan = mac.plan(20);
    let mut home = home();
    let mut look = || Ok(mac.look_after(20, 0));
    let journal = &mut home.journal;
    let report = mac
        .cleaner()
        .run(&plan, &Choice::Preselected, Commands::Forbidden, journal, &mut look)
        .unwrap();
    assert!(report.is_ok() && report.ended() == 1, "{report:?}");
    assert_eq!(mac.log(), "end 5", "its child went with it");
    assert!(report.after.unwrap().used_bytes < report.before.used_bytes);

    let entries = journal.entries();
    assert!(entries.iter().all(|e| !e.event.undoable() && e.run_id == report.run_id));
    let [intent, ended] = entries else { panic!("{entries:?}") };
    assert!(matches!(&intent.event, Event::ProcessIntent { pid: 5, .. }));
    let Event::ProcessEnded { intent_id, name, footprint_bytes, error, .. } = &ended.event else {
        panic!("{ended:?}")
    };
    assert_eq!((intent_id, name.as_str()), (&intent.id, "vite (node)"));
    assert_eq!((*footprint_bytes, error), (1000 * MB, &None));
    assert!(journal.open_intents().is_empty());
}

#[test]
fn children_that_stay_behind_are_asked_too() {
    let mac = Mac { tidy: false, ..serving(server()) };
    let report = mac.run(&Choice::Preselected, Commands::Forbidden, |_| {});
    assert_eq!((mac.log().as_str(), report.is_ok()), ("end 5, end 6", true));
}

#[test]
fn a_process_that_does_not_end_is_never_forced() {
    let mac = Mac { stubborn: HashSet::from([5]), ..serving(server()) };
    let report = mac.run(&Choice::Preselected, Commands::Forbidden, |_| {});
    assert_eq!(endings(&report), [Ending::StillRunning]);
    assert_eq!(mac.log(), "end 5", "once, and its child is left alone");
    assert!(!report.is_ok() && report.ended() == 0);
}

#[test]
fn everything_is_checked_again_right_before() {
    let run = |then: &dyn Fn(&Mac)| {
        let mac = serving(server());
        let report = mac.run(&ids(&["server-5"]), Commands::Allowed, then);
        assert_eq!(mac.log(), "", "nobody was asked");
        match endings(&report).as_slice() {
            [Ending::LeftAlone(why)] => why.clone(),
            other => panic!("{other:?}"),
        }
    };
    let why = run(&|mac| {
        let visitor = socket("[::1]:5173", SocketState::Connected);
        mac.sockets.borrow_mut().get_mut(&5).unwrap().push(visitor);
    });
    assert!(why.contains("connected"), "{why}");
    let why = run(&|mac| mac.end(5));
    assert!(why.contains("it ended"), "{why}");
    // Another process got its number.
    let why = run(&|mac| mac.readings.borrow_mut()[0].started += 1);
    assert!(why.contains("it ended"), "{why}");
    let why = run(&|mac| mac.readings.borrow_mut()[0].foreground = true);
    assert!(why.contains("terminal"), "{why}");
}

#[test]
fn what_undust_selected_has_to_be_what_it_would_still_select() {
    let mac = orphan();
    let report = mac.run(&Choice::Preselected, Commands::Allowed, |mac| {
        let busy = socket("10.0.0.2:50000", SocketState::Connected);
        mac.sockets.borrow_mut().insert(5, vec![busy]);
    });
    assert!(matches!(&endings(&report)[..], [Ending::LeftAlone(why)] if why.contains("network")));
    assert_eq!(mac.log(), "");
}

#[test]
fn an_app_is_asked_about_its_documents_again_and_then_restarted() {
    let mac = growing_editor();
    let report = mac.run(&ids(&["app-5"]), Commands::Forbidden, |_| {});
    assert!(report.is_ok(), "{report:?}");
    assert_eq!(mac.log(), "quit 5, open /Applications/Editor.app");
    assert_eq!(mac.asked_apps.get(), 2);

    let mac = growing_editor();
    let report = mac.run(&ids(&["app-5"]), Commands::Forbidden, |mac| {
        *mac.documents.borrow_mut() = Ok(Documents { open: 2, unsaved: 1 });
    });
    assert!(matches!(&endings(&report)[..], [Ending::LeftAlone(_)]), "{report:?}");
    assert_eq!(mac.log(), "");

    // It asks the user something. It is not opened a second time either.
    let mac = Mac { stubborn: HashSet::from([5]), ..growing_editor() };
    let report = mac.run(&ids(&["app-5"]), Commands::Forbidden, |_| {});
    assert_eq!((endings(&report), mac.log()), (vec![Ending::StillRunning], "quit 5".into()));

    let mac = Mac { reopens: false, ..growing_editor() };
    let report = mac.run(&ids(&["app-5"]), Commands::Forbidden, |_| {});
    assert_eq!(endings(&report), [Ending::NotReopened("no".into())]);
    assert!(!report.is_ok() && report.ended() == 1);
}

#[test]
fn a_simulator_needs_permission_for_commands() {
    let id = format!("simulator-{PHONE}");
    let mac = simulator();
    let report = mac.run(&ids(&[&id]), Commands::Forbidden, |_| {});
    assert!(matches!(&endings(&report)[..], [Ending::LeftAlone(why)] if why.contains("allowed")));
    assert_eq!(mac.log(), "");
    let report = mac.run(&ids(&[&id]), Commands::Allowed, |_| {});
    assert!(report.is_ok());
    assert_eq!(mac.log(), format!("shut down {PHONE}"));
}

#[test]
fn a_wrong_choice_ends_nothing() {
    let mac = serving(server());
    let plan = mac.plan(20);
    let mut home = home();
    let mut run = |mac: &Mac, choice: &Choice| {
        let mut look = || Ok(mac.look_after(20, 0));
        let journal = &mut home.journal;
        mac.cleaner().run(&plan, choice, Commands::Allowed, journal, &mut look).unwrap_err()
    };
    assert!(matches!(run(&mac, &ids(&[])), FreeError::NothingSelected));
    let error = run(&mac, &ids(&["server-5", "server-890"]));
    assert!(matches!(error, FreeError::NoSuchCandidate(id) if id == "server-890"));
    let root = Mac { user: 0, ..serving(server()) };
    assert!(matches!(run(&root, &Choice::Preselected), FreeError::Root));
    assert_eq!((mac.log(), root.log()), (String::new(), String::new()));
    assert!(home.journal.entries().is_empty());
}

#[test]
fn nothing_to_do_is_a_good_result() {
    let mac = Mac::with(vec![]);
    let report = mac.run(&Choice::Preselected, Commands::Forbidden, |_| {});
    assert!(report.is_ok() && report.ended() == 0);
}

#[test]
fn an_interrupted_run_is_settled_in_the_journal() {
    let mut home = home();
    let journal = &mut home.journal;
    let run = journal.new_run();
    let intent =
        Event::ProcessIntent { kind: FreeKind::StopServer, name: "vite (node)".into(), pid: 5 };
    journal.append(&run, RULE_ID, Tier::CheckFirst, intent).unwrap();
    assert_eq!(journal.open_intents().len(), 1);
    let trash = crate::FolderTrash::new(home._dir.path());
    assert_eq!(crate::undo::recover(&trash, journal).unwrap(), 0);
    assert!(journal.open_intents().is_empty());
}

/// The real Mac, or Linux machine. Only looks.
#[test]
fn planning_with_the_real_facts_works() {
    let tools = crate::Tools::in_dirs(Path::new("/"), []);
    let facts = SystemFacts::new(Path::new("/nonexistent"), tools.clone());
    let control = crate::SystemControl::new(tools);
    let cleaner = MemoryCleaner { facts: &facts, control: &control, patience: Patience::default() };
    let mut sampler = crate::Sampler::new();
    let plan = cleaner.plan(&sampler.look().unwrap(), Depth::Quick);
    assert!(plan.system.total_bytes > 0);
    assert!(plan.candidates.iter().all(|c| !c.preselected), "nobody has watched yet");
}
