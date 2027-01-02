//! Reasons to leave a process alone. A process can go only if none of them applies,
//! and an answer that Undust cannot get is a reason too.

use std::{
    collections::{BTreeSet, HashSet},
    path::Path,
};

use super::{Candidate, FORGOTTEN, Facts, FreeKind, Target, sockets::SocketState};
use crate::{
    memory::{
        Look, Suspect, SuspectKind,
        process::{Reading, Table, bundle, bundle_name},
    },
    processes::ProcessKey,
    uninstall::matcher::is_apple,
};

/// macOS itself, and Undust. Most of macOS belongs to other users or is found by its
/// path, so this is a second net for what runs as the user.
const PROTECTED: &[&str] = &[
    "airplayuiagent",
    "cfprefsd",
    "controlcenter",
    "coreaudiod",
    "coreservicesuiagent",
    "dock",
    "finder",
    "kernel_task",
    "launchd",
    "loginwindow",
    "notificationcenter",
    "screencaptureui",
    "spotlight",
    "sweep",
    "sweephelper",
    "systemuiserver",
    "talagentd",
    "tccd",
    "undust",
    "universalaccessd",
    "wallpaperagent",
    "windowmanager",
    "windowserver",
];

/// Whatever runs in these would go with them.
const TERMINALS: &[&str] = &[
    "alacritty",
    "dtach",
    "ghostty",
    "hyper",
    "iterm",
    "iterm2",
    "kitty",
    "login",
    "mosh-client",
    "mosh-server",
    "rio",
    "screen",
    "ssh",
    "sshd",
    "sshd-session",
    "tabby",
    "terminal",
    "tmux",
    "ttyd",
    "warp",
    "wave",
    "wezterm",
    "wezterm-gui",
    "wezterm-mux-server",
    "zellij",
];

const SHELLS: &[&str] =
    &["bash", "csh", "dash", "elvish", "fish", "ksh", "nu", "pwsh", "sh", "tcsh", "xonsh", "zsh"];

/// Parts of macOS.
const SYSTEM_FOLDERS: &[&str] = &["/System", "/bin", "/sbin", "/usr", "/Library/Apple"];
/// The user's own programs in there.
const OWN_FOLDER: &str = "/usr/local";

const OWN_ID: &str = "io.github.shivankk26.sweep";

pub fn kind(suspect: SuspectKind) -> FreeKind {
    match suspect {
        SuspectKind::Growing => FreeKind::RestartApp,
        SuspectKind::IdleDevServer => FreeKind::StopServer,
        SuspectKind::OrphanedHelper => FreeKind::QuitHelper,
        SuspectKind::BootedSimulator => FreeKind::ShutDownSimulator,
    }
}

/// Restarting an app closes its windows, and commands of other tools are never
/// selected for the user.
pub fn can_be_preselected(kind: FreeKind) -> bool {
    matches!(kind, FreeKind::StopServer | FreeKind::QuitHelper)
}

pub struct Judge<'a> {
    facts: &'a dyn Facts,
    table: Table<'a>,
    /// Undust and the processes that started it, such as a terminal.
    own_line: HashSet<i32>,
}

/// What a kind of check adds to a candidate.
struct Verdict {
    name: Option<String>,
    /// Added to the reason of the suspect.
    evidence: String,
    not_preselected_because: Option<String>,
    target: Target,
}

type Judged<T> = Result<T, String>;

impl<'a> Judge<'a> {
    pub fn new(facts: &'a dyn Facts, look: &'a Look) -> Self {
        let table = Table::new(&look.readings);
        let own = facts.own_pid();
        let mut own_line = HashSet::from([own]);
        if let Some(me) = look.readings.iter().find(|r| r.pid == own) {
            own_line.extend(table.ancestors(me).map(|r| r.pid));
        }
        Self { facts, table, own_line }
    }

    /// The candidate, or why the process has to stay.
    pub fn judge(&self, suspect: &Suspect) -> Judged<Candidate> {
        let reading = self
            .table
            .readings()
            .find(|r| (r.pid, r.started) == (suspect.pid, suspect.started))
            .ok_or("it ended just now")?;
        let kind = kind(suspect.kind);
        let verdict = match kind {
            FreeKind::RestartApp => self.growing_app(reading),
            FreeKind::StopServer => self.idle_server(reading, suspect),
            FreeKind::QuitHelper => self.orphaned_helper(reading, suspect),
            FreeKind::ShutDownSimulator => self.simulator(reading),
        }?;
        let id = verdict.target.device.clone().unwrap_or_else(|| suspect.pid.to_string());
        Ok(Candidate {
            id: format!("{}-{id}", kind.prefix()),
            kind,
            name: verdict.name.unwrap_or_else(|| suspect.name.clone()),
            app: suspect.app.clone(),
            footprint_bytes: suspect.footprint_bytes,
            reason: format!("{}{}", suspect.reason, verdict.evidence),
            effect: kind.effect(),
            preselected: can_be_preselected(kind) && verdict.not_preselected_because.is_none(),
            not_preselected_because: verdict.not_preselected_because,
            undoable: false,
            needs_command: kind == FreeKind::ShutDownSimulator,
            target: verdict.target,
        })
    }

    /// Checks that apply to everything that would get a signal: the process itself, and
    /// everything it started, because that goes with it. Returns what it started.
    fn may_end(&self, root: &'a Reading) -> Judged<Vec<ProcessKey>> {
        if let Some(path) = &root.path
            && SYSTEM_FOLDERS.iter().any(|folder| path.starts_with(folder))
            && !path.starts_with(OWN_FOLDER)
        {
            return Err("it is a program of macOS itself".into());
        }
        if is_one_of(root, SHELLS) {
            return Err("it is a shell".into());
        }
        let family = self.table.family(root);
        for member in &family {
            self.may_be_touched(member)?;
        }
        Ok(family[1..].iter().map(|member| key(member)).collect())
    }

    fn may_be_touched(&self, process: &Reading) -> Judged<()> {
        let name = &process.name;
        if process.pid <= 1 || is_one_of(process, PROTECTED) {
            return Err(format!("{name} is protected"));
        }
        if self.own_line.contains(&process.pid) {
            return Err("Undust itself runs in it".into());
        }
        if is_one_of(process, TERMINALS) {
            return Err(format!("{name} may have something running in it"));
        }
        match process.owner {
            _ if self.facts.user() == 0 => return Err("Undust runs as root".into()),
            Some(owner) if owner == self.facts.user() => {}
            Some(_) => return Err(format!("{name} belongs to another user")),
            None => return Err(format!("it is not clear whose process {name} is")),
        }
        if process.usage.is_none() || process.started == 0 {
            return Err(format!("macOS does not show enough about {name}"));
        }
        if process.foreground {
            return Err("it runs in an open terminal. Press Ctrl-C there to end it".into());
        }
        Ok(())
    }

    /// A development server that did nothing for a while, see `memory/suspects.rs`.
    fn idle_server(&self, root: &'a Reading, suspect: &Suspect) -> Judged<Verdict> {
        let children = self.may_end(root)?;
        // `npm run dev` stays in front of the terminal and waits for the server. A shell
        // there may only be showing its prompt, after `vite &`.
        if self.table.ancestors(root).any(|r| r.foreground && !is_one_of(r, SHELLS)) {
            return Err(
                "it is part of a command in an open terminal. Press Ctrl-C there to end it".into(),
            );
        }

        let mut sockets = Vec::new();
        for pid in std::iter::once(root.pid).chain(children.iter().map(|child| child.pid)) {
            let found = self.facts.sockets(pid);
            sockets.extend(found.map_err(|e| format!("its connections cannot be seen: {e}"))?);
        }
        let listening = || sockets.iter().filter(|socket| socket.state == SocketState::Listening);
        let ports: BTreeSet<u16> = listening().map(|socket| socket.local.port()).collect();
        if ports.is_empty() {
            return Err(
                "it does not wait for connections, so it may be doing something else".into()
            );
        }
        if !listening().all(|socket| socket.is_local()) {
            return Err("it serves other computers in the network".into());
        }
        let connected = sockets.iter().any(|socket| {
            socket.state == SocketState::Connected && ports.contains(&socket.local.port())
        });
        if connected {
            return Err("something is connected to it, such as a page in your browser".into());
        }

        let ports: Vec<String> = ports.iter().map(u16::to_string).collect();
        Ok(Verdict {
            name: None,
            evidence: format!(" It waits on port {}, and nobody is connected.", ports.join(", ")),
            not_preselected_because: used_recently(suspect),
            target: Target { process: key(root), children, bundle: None, device: None },
        })
    }

    /// A helper without its app, see `memory/suspects.rs`. That only knows where the
    /// programs are, not who they belong to.
    fn orphaned_helper(&self, root: &'a Reading, suspect: &Suspect) -> Judged<Verdict> {
        let children = self.may_end(root)?;
        let path = root.path.as_deref().ok_or("macOS does not say where it is")?;
        let home = bundle(path).ok_or("it is not part of an app")?;
        let app = self.facts.app(home).ok_or("its app does not say who it is")?;
        if is_apple(&app.bundle_id) || is_own(&app.bundle_id) {
            return Err("it belongs to macOS or to Undust".into());
        }
        // The same app may run from another place, and apps of one developer share helpers.
        let running = self.running_apps();
        if running.contains(home) {
            return Err("its app is running".into());
        }
        self.no_other_copy(home, &app.bundle_id)?;
        if app.team_id.is_some() {
            let same_team =
                |other: &&&Path| self.facts.app(other).is_some_and(|o| o.team_id == app.team_id);
            if let Some(other) = running.iter().find(same_team) {
                let name = bundle_name(other);
                return Err(format!("{name} is from the same developer and may use it"));
            }
        }
        if self
            .facts
            .starts_by_itself(home)
            .map_err(|e| format!("Undust cannot see whether macOS starts it by itself: {e}"))?
        {
            return Err(format!("macOS starts parts of {} by itself", bundle_name(home)));
        }

        let not_sure = if app.team_id.is_none() || self.facts.team_id(path) != app.team_id {
            Some("Undust cannot prove that it is from the same developer as the app.".into())
        } else {
            self.helper_is_busy(root, &children).or_else(|| used_recently(suspect))
        };
        Ok(Verdict {
            name: None,
            evidence: String::new(),
            not_preselected_because: not_sure,
            target: Target { process: key(root), children, bundle: None, device: None },
        })
    }

    /// One that talks to somebody may be there on purpose.
    fn helper_is_busy(&self, root: &Reading, children: &[ProcessKey]) -> Option<String> {
        for pid in std::iter::once(root.pid).chain(children.iter().map(|child| child.pid)) {
            match self.facts.sockets(pid) {
                Ok(sockets) if sockets.is_empty() => {}
                Ok(_) => return Some("It uses the network, so it may be at work.".into()),
                Err(_) => return Some("Undust cannot see whether it uses the network.".into()),
            }
        }
        None
    }

    /// An error if the same app runs from another place, or if that is not clear.
    fn no_other_copy(&self, home: &Path, bundle_id: &str) -> Judged<()> {
        for other in self.running_apps().into_iter().filter(|other| *other != home) {
            let name = bundle_name(other);
            match self.facts.app(other) {
                Some(facts) if facts.bundle_id.eq_ignore_ascii_case(bundle_id) => {
                    return Err(format!("{name} is running from another place"));
                }
                // Not knowing who runs there only matters if it could be this one.
                None if name.eq_ignore_ascii_case(&bundle_name(home)) => {
                    return Err(format!("another {name} is running"));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Bundles whose main program runs, of any user.
    fn running_apps(&self) -> BTreeSet<&'a Path> {
        self.table
            .readings()
            .filter_map(|r| {
                let path = r.path.as_deref()?;
                let app = bundle(path)?;
                let is_main = path.starts_with(app.join("Contents/MacOS"));
                (is_main && !app.starts_with("/System")).then_some(app)
            })
            .collect()
    }

    /// An app whose memory keeps growing.
    fn growing_app(&self, root: &'a Reading) -> Judged<Verdict> {
        let children = self.may_end(root)?;
        let path = root.path.as_deref().ok_or("macOS does not say where it is")?;
        let home = bundle(path).ok_or("it is not an app, so Undust cannot open it again")?;
        let name = bundle_name(home);
        if [PROTECTED, TERMINALS].concat().contains(&&*name.to_lowercase()) {
            return Err(format!("{name} may have something running in it"));
        }
        let app = self.facts.app(home).ok_or("it does not say who it is")?;
        if is_own(&app.bundle_id) {
            return Err("Undust does not restart itself".into());
        }
        let main = app.program.as_ref().map(|program| home.join("Contents/MacOS").join(program));
        if main.as_deref() != Some(path) {
            return Err(format!(
                "it is only a part of {name}, and Undust restarts whole apps. Quit and open {name} \
                 yourself if you can"
            ));
        }
        if app.is_browser {
            return Err(
                "it is a browser, and nobody can tell what you typed into a page. Restart \
                        it yourself when it suits you"
                    .into(),
            );
        }
        if !app.has_documents {
            return Err("Undust cannot find out whether it has unsaved work. Restart it yourself \
                        when it suits you"
                .into());
        }
        // Apps are asked by id, so with two of them the wrong one could answer.
        let copies = self.table.readings().filter(|r| r.path.as_deref() == Some(path)).count();
        if copies > 1 {
            return Err(format!("{name} is open more than once"));
        }
        self.no_other_copy(home, &app.bundle_id)?;
        // Last, because macOS may ask the user first.
        let documents = self
            .facts
            .documents(&app.bundle_id)
            .map_err(|e| format!("it did not say whether it has unsaved work ({e})"))?;
        if documents.unsaved > 0 {
            return Err("it has documents with unsaved changes".into());
        }
        let evidence = match documents.open {
            0 => " It has no document open.",
            _ => " It says that all its documents are saved.",
        };
        Ok(Verdict {
            name: None,
            evidence: evidence.into(),
            not_preselected_because: Some("Restarting an app closes its windows.".into()),
            target: Target {
                process: key(root),
                children,
                bundle: Some(home.into()),
                device: None,
            },
        })
    }

    fn simulator(&self, root: &'a Reading) -> Judged<Verdict> {
        use crate::memory::process::Role;
        let Role::Simulator { device } = &root.role else {
            return Err("it is not a simulator".into());
        };
        // Its own processes have the names of iOS, so only the first one is checked.
        self.may_be_touched(root)?;
        let at_work = ["xcodebuild", "xctest", "debugserver"];
        if let Some(r) = self.table.readings().find(|r| is_one_of(r, &at_work)) {
            return Err(format!("{} is running and may be using it", r.name));
        }
        let booted = self
            .facts
            .booted_simulators()
            .map_err(|e| format!("Xcode's simctl did not answer: {e}"))?;
        let device = booted
            .into_iter()
            .find(|booted| booted.id == *device)
            .ok_or("Xcode's simctl does not list it as booted")?;
        Ok(Verdict {
            name: Some(device.name),
            evidence: String::new(),
            not_preselected_because: Some("You may have left something open in it.".into()),
            target: Target {
                process: key(root),
                children: Vec::new(),
                bundle: None,
                device: Some(device.id),
            },
        })
    }
}

fn key(process: &Reading) -> ProcessKey {
    ProcessKey { pid: process.pid, started: process.started }
}

/// By the name of the program, or of the app around it.
fn is_one_of(process: &Reading, names: &[&str]) -> bool {
    let is = |name: &str| names.contains(&name.to_lowercase().as_str());
    let file = process.path.as_deref().and_then(Path::file_name);
    is(&process.name) || file.is_some_and(|file| is(&file.to_string_lossy()))
}

fn is_own(bundle_id: &str) -> bool {
    bundle_id.to_ascii_lowercase().starts_with(OWN_ID)
}

fn used_recently(suspect: &Suspect) -> Option<String> {
    (suspect.idle < FORGOTTEN).then(|| {
        format!("Undust has not seen it idle for {} minutes yet.", FORGOTTEN.as_secs() / 60)
    })
}
