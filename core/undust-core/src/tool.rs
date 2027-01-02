//! Running owner tools such as `brew`. The only module that starts programs.
//! Keep it small: like `disk.rs`, this is code to audit.
//!
//! * Only the exact commands in [`QUESTIONS`] and [`CLEANUPS`] can run. A rule
//!   picks from them; it cannot bring its own.
//! * The only exceptions end with the name of one AI model that the user picked, see
//!   [`MODEL_QUESTION`] and [`MODEL_REMOVAL`]. No rule can use them, and a name can
//!   be neither an option nor a path.
//! * Two more end with an id that is checked in the same way: [`DOCUMENTS_QUESTION`]
//!   with that of an app, and [`SIMULATOR_SHUTDOWN`] with that of a simulator.
//! * A [`SystemCommand`] is a repair by macOS itself, for `undust optimize`. Only this file can
//!   make one. Those are the only ones that may go through `sudo`, which asks the user for
//!   their password itself: Undust never sees it.
//! * [`LAUNCHD_QUESTION`] ends with the number of a user. `undust report` asks it what launchd
//!   has loaded.
//! * [`GIT_QUESTION`] asks git about one repository. What is not written here is its folder, and
//!   plain names of folders in it.
//! * There is no shell. Arguments go to the program one by one, as written here.
//! * Programs get a fresh environment, so variables such as `GOCACHE` cannot
//!   point them somewhere else, and `HOME` is the home folder Undust checked.
//! * Every run has a time limit and a limit on how much output is kept.

use std::{
    env,
    ffi::OsString,
    fmt, fs, io,
    io::Read,
    os::unix::{
        fs::PermissionsExt,
        process::{CommandExt, ExitStatusExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        LazyLock,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use regex::Regex;
use rustix::process::{Pid, Signal, kill_process, kill_process_group};

use crate::{
    read_only::{may_ask, may_change},
    uninstall::apps::is_bundle_id,
};

/// Commands that only report something. These also run for a preview.
const QUESTIONS: &[&[&str]] = &[
    &["brew", "--version"],
    &["brew", "--cache"],
    &["brew", "cleanup", "--prune=all", "--dry-run"],
    &["docker", "version", "--format", "{{.Server.Version}}"],
    &["docker", "context", "inspect", "--format", "{{.Endpoints.docker.Host}}"],
    &["docker", "system", "df", "--format", "{{json .}}"],
    &["go", "version"],
    &["go", "env", "GOCACHE"],
    &["go", "env", "GOMODCACHE"],
    &["go", "clean", "-n", "-cache"],
    &["go", "clean", "-n", "-modcache"],
    &["npm", "--version"],
    &["npm", "config", "get", "cache"],
    &["npm", "cache", "ls"],
    &["ollama", "--version"],
    &["ollama", "ps"],
    &["pip3", "--version"],
    &["pip3", "cache", "dir"],
    &["pnpm", "--version"],
    &["pnpm", "store", "path"],
    &["tmutil", "listlocalsnapshots", "/"],
    &["uv", "--version"],
    &["uv", "cache", "dir"],
    &["xcrun", "--version"],
    &["xcrun", "--find", "simctl"],
    &["xcrun", "simctl", "list", "-j"],
    &["xcrun", "simctl", "list", "-j", "devices"],
    &["xcrun", "simctl", "list", "devices", "unavailable"],
    &["xcrun", "simctl", "runtime", "list", "-j"],
];

/// Asks launchd what it has loaded. What follows is `system`, or `gui/` or `user/` and the
/// number of a user.
const LAUNCHD_QUESTION: &[&str] = &["launchctl", "print"];

/// Parts of macOS. They are only taken from here, whatever `$PATH` says.
const SYSTEM_PROGRAMS: &[(&str, &str)] =
    &[("launchctl", "/bin/launchctl"), ("tmutil", "/usr/bin/tmutil")];

/// Commands that delete, immediately and for good.
const CLEANUPS: &[&[&str]] = &[
    &["brew", "cleanup", "--prune=all"],
    &["docker", "builder", "prune", "--force"],
    &["go", "clean", "-cache"],
    &["go", "clean", "-modcache"],
    &["npm", "cache", "clean", "--force"],
    &["pip3", "cache", "purge"],
    &["pnpm", "store", "prune"],
    &["uv", "cache", "prune"],
    &["xcrun", "simctl", "delete", "unavailable"],
];

/// Asks where Ollama keeps the model whose name follows.
pub(crate) const MODEL_QUESTION: &[&str] = &["ollama", "show", "--modelfile"];

/// Deletes the model whose name follows, immediately and for good.
pub(crate) const MODEL_REMOVAL: &[&str] = &["ollama", "rm"];

/// Asks the app whose bundle id follows how many documents it has open, and how many of
/// them have unsaved changes. macOS asks the user first whether Undust may talk to that
/// app.
///
/// The id is an argument and not a part of the script. The codes are those of
/// `document` and `modified`, which are the same in every app. With the words, the
/// script would have to load the dictionary of an app first.
pub(crate) const DOCUMENTS_QUESTION: &[&str] = &[
    "osascript",
    "-e",
    "on run argv
    set theApp to item 1 of argv
    if application id theApp is not running then return \"not running\"
    with timeout of 30 seconds
        tell application id theApp to set states to «class imod» of every «class docu»
    end timeout
    set unsaved to 0
    repeat with state in states
        if contents of state is not false then set unsaved to unsaved + 1
    end repeat
    return ((count of states) as text) & \" \" & unsaved
end run",
];

/// Shuts down the simulator whose id follows.
const SIMULATOR_SHUTDOWN: &[&str] = &["xcrun", "simctl", "shutdown"];

/// Asks git which files it tracks (`H`), and which it neither tracks nor ignores (`?`).
/// Before `ls-files` goes the folder of a repository, or one in it, and at the end the names
/// of folders to ask about.
///
/// The settings of a repository can name a program that git starts to find changed files.
/// The first options turn that off, and keep git from writing anything.
const GIT_QUESTION: (&[&str], &[&str]) = (
    &["git", "--no-optional-locks", "-c", "core.fsmonitor=false", "--icase-pathspecs", "-C"],
    &[
        "ls-files",
        "-z",
        "-t",
        "--cached",
        "--others",
        "--exclude-standard",
        "--directory",
        "--no-empty-directory",
        "--",
    ],
);

/// Whether a repository has changes that are not committed, or new files that git does not
/// ignore. The folder and `.` follow the start of [`GIT_QUESTION`].
const GIT_STATUS_QUESTION: &[&str] =
    &["status", "--porcelain=v2", "-z", "--untracked-files=normal", "--no-renames", "--", "."];

/// A branch that was fetched from or pushed to another repository and holds what is checked
/// out. Nothing printed means that the commit is nowhere else.
const GIT_PUSHED_QUESTION: &[&str] =
    &["for-each-ref", "--count=1", "--contains", "HEAD", "--format=%(refname)", "refs/remotes"];

/// Lists the disk images that are open.
const DISK_IMAGES_QUESTION: [&str; 3] = ["hdiutil", "info", "-plist"];

/// A command of macOS that repairs or empties something that macOS makes again. All of them
/// are here, and nothing can be added to one. Programs are named by their whole path, because
/// with `sudo` it must not matter what `$PATH` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemCommand {
    program: &'static str,
    args: &'static [&'static str],
    needs_sudo: bool,
}

const SUDO: &str = "/usr/bin/sudo";

const fn own(program: &'static str, args: &'static [&'static str]) -> SystemCommand {
    SystemCommand { program, args, needs_sudo: false }
}

const fn sudo(program: &'static str, args: &'static [&'static str]) -> SystemCommand {
    SystemCommand { program, args, needs_sudo: true }
}

impl SystemCommand {
    pub(crate) const FLUSH_DNS: Self = sudo("/usr/bin/dscacheutil", &["-flushcache"]);
    /// The signal makes it read its settings again and forget its cache. It does not end.
    pub(crate) const RELOAD_DNS: Self = sudo("/usr/bin/killall", &["-HUP", "mDNSResponder"]);
    pub(crate) const FORGET_GONE_APPS: Self = own(LSREGISTER, &["-gc"]);
    pub(crate) const REGISTER_APPS: Self =
        own(LSREGISTER, &["-r", "-f", "-domain", "local", "-domain", "user", "-domain", "system"]);
    pub(crate) const RESET_QUICK_LOOK: Self = own("/usr/bin/qlmanage", &["-r", "cache"]);
    pub(crate) const RESET_FONTS: Self = own("/usr/bin/atsutil", &["databases", "-removeUser"]);
    pub(crate) const PERIODIC: Self = sudo("/usr/sbin/periodic", &["daily", "weekly", "monthly"]);
    pub(crate) const REINDEX_SPOTLIGHT: Self = sudo("/usr/bin/mdutil", &["-E", "/"]);
    /// Empties the disk cache in memory. Only root may.
    pub(crate) const PURGE_MEMORY: Self = sudo("/usr/sbin/purge", &[]);
    /// The Dock starts again by itself.
    pub(crate) const RESTART_DOCK: Self = own("/usr/bin/killall", &["Dock"]);

    pub fn program(&self) -> &'static Path {
        Path::new(self.program)
    }

    pub fn needs_sudo(&self) -> bool {
        self.needs_sudo
    }

    /// Everything that starts, `sudo` included.
    pub fn argv(&self) -> Vec<String> {
        let sudo = self.needs_sudo.then_some(SUDO);
        let parts = sudo.into_iter().chain([self.program]).chain(self.args.iter().copied());
        parts.map(String::from).collect()
    }
}

const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/\
                          LaunchServices.framework/Support/lsregister";

/// `simctl` also takes "all" and "booted" instead of an id, and names.
static DEVICE_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9A-F]{8}(?:-[0-9A-F]{4}){3}-[0-9A-F]{12}$").expect("valid regex")
});

/// Whether this can only mean one simulator.
pub(crate) fn is_device_id(text: &str) -> bool {
    DEVICE_ID.is_match(text)
}

/// `[host/][namespace/]model:tag`, as Ollama itself allows it. The tag has to be there,
/// so that nothing depends on a default.
static MODEL_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:(?:[A-Za-z0-9_][A-Za-z0-9_.:-]*/)?[A-Za-z0-9_][A-Za-z0-9_-]*/)?[A-Za-z0-9_][A-Za-z0-9_.-]*:[A-Za-z0-9_][A-Za-z0-9_.-]*$",
    )
    .expect("valid regex")
});

/// Ollama reads such a name as the start of a checksum, and then removes every model
/// that has it.
static CHECKSUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:sha256-)?[0-9a-fA-F]{12,64}:").expect("valid regex"));

/// The environment of every program, besides `HOME`, `PATH` and [`KEPT_ENV`].
const FIXED_ENV: &[(&str, &str)] = &[
    ("LANG", "en_US.UTF-8"),
    ("NO_COLOR", "1"),
    ("TERM", "dumb"),
    // `brew cleanup` would also uninstall packages it thinks nobody needs.
    ("HOMEBREW_NO_AUTOREMOVE", "1"),
    ("HOMEBREW_NO_AUTO_UPDATE", "1"),
    ("HOMEBREW_NO_ANALYTICS", "1"),
    ("HOMEBREW_NO_ENV_HINTS", "1"),
    // The engine's own builder, never a remote one the user switched to.
    ("BUILDX_BUILDER", "default"),
    ("DOCKER_CLI_HINTS", "false"),
    // No log files, update checks or downloads just for a question.
    ("npm_config_logs_max", "0"),
    ("npm_config_update_notifier", "false"),
    ("COREPACK_ENABLE_NETWORK", "0"),
    ("GOTOOLCHAIN", "local"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("PIP_DISABLE_PIP_VERSION_CHECK", "1"),
    ("MISE_AUTO_INSTALL", "false"),
    ("MISE_NOT_FOUND_AUTO_INSTALL", "false"),
];

/// Passed on if set. The last one lists packages the user wants `brew cleanup`
/// to leave alone.
const KEPT_ENV: &[&str] = &["USER", "LOGNAME", "TMPDIR", "HOMEBREW_NO_CLEANUP_FORMULAE"];

const SYSTEM_DIRS: &[&str] = &["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// On macOS the developer tools in `/usr/bin` are stand-ins. Without one of
/// these, starting one opens a window that offers to install Xcode's tools.
const DEVELOPER_DIRS: &[&str] = &[
    "/var/db/xcode_select_link",
    "/Library/Developer/CommandLineTools",
    "/Applications/Xcode.app",
];

/// Output beyond this is thrown away.
const MAX_OUTPUT: usize = 8 * 1024 * 1024;

const POLL: Duration = Duration::from_millis(20);

/// Between asking a program to stop and forcing it to.
const GRACE: Duration = Duration::from_secs(3);

fn is_listed(list: &[&[&str]], argv: &[String]) -> bool {
    list.iter().any(|known| argv == *known)
}

/// Whether `argv` is a command that only reports something.
pub(crate) fn is_question(argv: &[String]) -> bool {
    is_listed(QUESTIONS, argv)
}

/// Whether `argv` is a command that deletes.
pub(crate) fn is_cleanup(argv: &[String]) -> bool {
    is_listed(CLEANUPS, argv)
}

/// Whether this can only mean one model of Ollama.
pub(crate) fn is_model_name(name: &str) -> bool {
    name.len() <= 512 && MODEL_NAME.is_match(name) && !CHECKSUM.is_match(name)
}

fn is_launchd_question(argv: &[String]) -> bool {
    let is_domain = |text: &str| match text.split_once('/') {
        Some(("gui" | "user", user)) => {
            (1..=10).contains(&user.len()) && user.bytes().all(|b| b.is_ascii_digit())
        }
        _ => text == "system",
    };
    argv.split_last().is_some_and(|(last, start)| start == LAUNCHD_QUESTION && is_domain(last))
}

/// Whether a program with these arguments only answers. A report may start nothing else, so
/// this must not say yes to anything that it does not know.
pub(crate) fn only_answers(argv: &[String]) -> bool {
    is_question(argv)
        || is_about_a_model(MODEL_QUESTION, argv)
        || is_launchd_question(argv)
        || is_git_question(argv)
}

fn is_git_question(argv: &[String]) -> bool {
    let (start, end) = GIT_QUESTION;
    // The folder is in between.
    let rest = match argv.get(..start.len()) {
        Some(part) if part == start => argv.get(start.len() + 1..).unwrap_or_default(),
        _ => return false,
    };
    rest.get(..end.len()).is_some_and(|part| part == end)
        || rest == GIT_STATUS_QUESTION
        || rest == GIT_PUSHED_QUESTION
}

fn with_name(start: &[&str], name: &str) -> Vec<String> {
    start.iter().copied().chain([name]).map(String::from).collect()
}

fn is_about_a_model(command: &[&str], argv: &[String]) -> bool {
    argv.split_last().is_some_and(|(name, start)| start == command && is_model_name(name))
}

/// Numbers separated by dots. Missing ones count as 0, so 4 is 4.0.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(Vec<u64>);

impl Version {
    /// Reads "4.6" but not "v4.6" or "4.6-beta".
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts: Vec<u64> =
            text.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
        while parts.last() == Some(&0) {
            parts.pop();
        }
        Some(Self(parts))
    }

    /// The first version number in what a tool printed, with its text.
    pub fn find(output: &str) -> Option<(Self, &str)> {
        let start = output.find(|c: char| c.is_ascii_digit())?;
        let rest = &output[start..];
        let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
        let text = rest[..end].trim_end_matches('.');
        Some((Self::parse(text)?, text))
    }
}

/// Versions a rule was written for: `>=4` or `>=4, <8`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionRange {
    from: Version,
    below: Option<Version>,
    text: String,
}

impl VersionRange {
    pub fn parse(text: &str) -> Option<Self> {
        let (from, below) = match text.split_once(',') {
            Some((from, below)) => (from, Some(below.trim().strip_prefix('<')?)),
            None => (text, None),
        };
        let from = Version::parse(from.trim().strip_prefix(">=")?.trim())?;
        let below = below.map(|text| Version::parse(text.trim()).ok_or(())).transpose().ok()?;
        if below.as_ref().is_some_and(|below| *below <= from) {
            return None;
        }
        Some(Self { from, below, text: text.into() })
    }

    pub fn contains(&self, version: &Version) -> bool {
        *version >= self.from && self.below.as_ref().is_none_or(|below| version < below)
    }
}

impl fmt::Display for VersionRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// What a program did.
#[derive(Debug)]
pub(crate) struct Finished {
    pub stdout: String,
    /// `None` if a signal ended it.
    pub exit_code: Option<i32>,
    /// Some of the output is missing.
    pub truncated: bool,
    /// Why it did not succeed.
    pub problem: Option<String>,
}

/// Where owner tools are, and how long they may take.
#[derive(Clone, Debug)]
pub struct Tools {
    home: PathBuf,
    dirs: Vec<PathBuf>,
    /// For each question.
    pub question_timeout: Duration,
    /// For each cleanup.
    pub cleanup_timeout: Duration,
}

impl Tools {
    /// Looks in `$PATH` and then where package and version managers put tools.
    /// An app started from the Dock does not get the `$PATH` of a terminal.
    pub fn system(home: &Path) -> Self {
        let path = env::var_os("PATH").unwrap_or_default();
        let mut dirs: Vec<PathBuf> = env::split_paths(&path).collect();
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        dirs.extend([".local/share/mise/shims", ".asdf/shims"].map(|dir| home.join(dir)));
        dirs.extend(nvm_dirs(home));
        dirs.extend(
            ["Library/pnpm", ".local/share/pnpm", ".docker/bin", ".orbstack/bin"]
                .map(|dir| home.join(dir)),
        );
        dirs.extend(
            [
                "/usr/local/go/bin",
                "/Applications/Docker.app/Contents/Resources/bin",
                "/Applications/Ollama.app/Contents/Resources",
            ]
            .map(PathBuf::from),
        );
        dirs.extend(SYSTEM_DIRS.iter().map(PathBuf::from));
        Self::in_dirs(home, dirs)
    }

    /// Looks only in these folders. `home` must be free of symbolic links, like
    /// [`crate::PathGuard::home`].
    pub fn in_dirs(home: &Path, dirs: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut safe: Vec<PathBuf> = Vec::new();
        for dir in dirs {
            // A relative folder means a different one in every place.
            if dir.is_absolute() && !safe.contains(&dir) && is_safe(&dir, true) {
                safe.push(dir);
            }
        }
        Self {
            home: home.into(),
            dirs: safe,
            question_timeout: Duration::from_secs(120),
            cleanup_timeout: Duration::from_secs(30 * 60),
        }
    }

    /// Every program with this name, in search order. Starts nothing.
    pub fn find(&self, name: &str) -> Vec<PathBuf> {
        if name.is_empty() || name.contains('/') {
            return Vec::new();
        }
        self.dirs
            .iter()
            .filter(|dir| !is_stand_in(dir))
            // Not resolved further: many tools look at the name they were
            // started with.
            .map(|dir| dir.join(name))
            .filter(|path| is_safe(path, false))
            .collect()
    }

    /// The program that answers a question, or `None` if it is not on this Mac.
    pub(crate) fn who_answers(&self, name: &str) -> Option<PathBuf> {
        match SYSTEM_PROGRAMS.iter().find(|(system, _)| *system == name) {
            Some((_, path)) => {
                let path = PathBuf::from(path);
                (cfg!(target_os = "macos") && is_safe(&path, false)).then_some(path)
            }
            None => self.find(name).into_iter().next(),
        }
    }

    /// Runs a command that only reports something.
    pub(crate) fn ask(&self, program: &Path, argv: &[String]) -> Result<Finished, String> {
        let known = is_question(argv)
            || is_about_a_model(MODEL_QUESTION, argv)
            || is_launchd_question(argv);
        if !known {
            return Err(format!("'{}' is not a known question", argv.join(" ")));
        }
        let finished = self.run(program, argv, self.question_timeout, true)?;
        match finished.problem {
            Some(problem) => Err(problem),
            None => Ok(finished),
        }
    }

    /// Runs a command that deletes. `Err` means that it did not start.
    pub(crate) fn clean(&self, program: &Path, argv: &[String]) -> Result<Finished, String> {
        if !is_cleanup(argv) && !is_about_a_model(MODEL_REMOVAL, argv) {
            return Err(format!("'{}' is not a known cleanup", argv.join(" ")));
        }
        // Not in a group of its own: Ctrl-C has to stop the tool as well.
        self.run(program, argv, self.cleanup_timeout, false)
    }

    /// Asks a running app about its documents, see [`DOCUMENTS_QUESTION`].
    pub(crate) fn ask_about_documents(&self, bundle_id: &str) -> Result<Finished, String> {
        if !is_bundle_id(bundle_id) {
            return Err(format!("'{bundle_id}' is not the id of an app"));
        }
        let argv = with_name(DOCUMENTS_QUESTION, bundle_id);
        let finished =
            self.run(Path::new("/usr/bin/osascript"), &argv, self.question_timeout, true)?;
        match finished.problem {
            Some(problem) => Err(problem),
            None => Ok(finished),
        }
    }

    /// Asks git about everything in folders with these names, wherever they are below
    /// `folder`, see [`GIT_QUESTION`].
    pub(crate) fn ask_git(
        &self,
        program: &Path,
        folder: &Path,
        names: &[&str],
    ) -> Result<Finished, String> {
        let folder = folder.to_str().filter(|_| folder.is_absolute());
        let folder = folder.ok_or("its folder has no usable name")?;
        // Without a pattern git would list everything, and these must not become one.
        let is_plain = |name: &&str| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
        };
        if names.is_empty() || !names.iter().all(is_plain) {
            return Err("these are not names of folders".into());
        }
        let (start, end) = GIT_QUESTION;
        let mut argv = with_name(start, folder);
        argv.extend(end.iter().map(|part| part.to_string()));
        for name in names {
            // Here `*` also stands for several folders.
            argv.extend([name.to_string(), format!("*/{name}"), format!("*/{name}/*")]);
        }
        let finished = self.run(program, &argv, self.question_timeout, true)?;
        match finished.problem {
            Some(problem) => Err(problem),
            None => Ok(finished),
        }
    }

    /// Whether everything in the repository at `folder` is also somewhere else: committed,
    /// no new files that git does not ignore, and the commit that is checked out on a branch
    /// of another repository. `Ok(Some(why))` says what is not, `Err` that git did not say.
    pub(crate) fn ask_git_saved(
        &self,
        program: &Path,
        folder: &Path,
    ) -> Result<Option<String>, String> {
        let folder = folder.to_str().filter(|_| folder.is_absolute());
        let folder = folder.ok_or("its folder has no usable name")?;
        let ask = |end: &[&str]| {
            let mut argv = with_name(GIT_QUESTION.0, folder);
            argv.extend(end.iter().map(|part| part.to_string()));
            let finished = self.run(program, &argv, self.question_timeout, true)?;
            match finished.problem {
                Some(problem) => Err(problem),
                None if finished.truncated => Err("git said too much".to_string()),
                None => Ok(finished.stdout),
            }
        };
        let status = ask(GIT_STATUS_QUESTION)?;
        let mut changed = false;
        let mut new = false;
        for record in status.split_terminator('\0') {
            match record.split_once(' ').map_or(record, |(tag, _)| tag) {
                "?" => new = true,
                "#" | "!" => {}
                _ => changed = true,
            }
        }
        if changed {
            return Ok(Some("it has changes that are not committed".into()));
        }
        if new {
            return Ok(Some("it has new files that git does not ignore".into()));
        }
        // Also the answer for a repository without any commit.
        match ask(GIT_PUSHED_QUESTION) {
            Ok(pushed) if !pushed.trim().is_empty() => Ok(None),
            Ok(_) => Ok(Some("what is checked out is on no branch of another repository".into())),
            Err(_) if status.is_empty() => {
                Ok(Some("it has no commit that is in another repository".into()))
            }
            Err(problem) => Err(problem),
        }
    }

    /// What `hdiutil` says about the disk images that are open, as a property list.
    pub(crate) fn ask_about_disk_images(&self) -> Result<String, String> {
        if !cfg!(target_os = "macos") {
            return Err("disk images can only be checked on macOS".into());
        }
        let argv = DISK_IMAGES_QUESTION.map(String::from);
        let finished =
            self.run(Path::new("/usr/bin/hdiutil"), &argv, self.question_timeout, true)?;
        match finished.problem {
            Some(problem) => Err(problem),
            None if finished.truncated => Err("'hdiutil info' printed too much".into()),
            None => Ok(finished.stdout),
        }
    }

    /// Whether this Mac has the program of a command.
    pub(crate) fn has_system_command(&self, command: &SystemCommand) -> bool {
        cfg!(target_os = "macos") && is_safe(command.program(), false)
    }

    /// Runs a repair of macOS. `Err` means that it did not start.
    pub(crate) fn run_system_command(&self, command: &SystemCommand) -> Result<Finished, String> {
        if !self.has_system_command(command) {
            return Err(format!("{} is not on this Mac", command.program));
        }
        let argv = command.argv();
        // Not in a group of its own: `sudo` has to be able to ask in the terminal, and Ctrl-C
        // has to stop both. A user cannot stop what runs as root, so if time runs out, Undust
        // waits for its end after all.
        self.run(Path::new(&argv[0]), &argv, self.cleanup_timeout, false)
    }

    /// Starts a new copy of Undust once, before it takes the place of the one that runs, and
    /// asks for its version. Only the copy that `self_update.rs` wrote, by its name. It is a
    /// program that was just downloaded, so this counts as a change, not as a question.
    pub(crate) fn ask_new_undust(&self, program: &Path) -> Result<Finished, String> {
        let name = program.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let shown = program.to_str().filter(|_| program.is_absolute());
        let (Some(shown), true) = (shown, name.starts_with(crate::self_update::NEW_COPY_PREFIX))
        else {
            return Err(format!("{} is not a new copy of Undust", program.display()));
        };
        let argv = [shown.to_string(), "--version".into()];
        self.run(program, &argv, self.question_timeout, true)
    }

    /// Only for `processes.rs`. `Err` means that it did not start.
    pub(crate) fn shut_down_simulator(
        &self,
        program: &Path,
        device: &str,
    ) -> Result<Finished, String> {
        if !is_device_id(device) {
            return Err(format!("'{device}' is not the id of a simulator"));
        }
        self.run(program, &with_name(SIMULATOR_SHUTDOWN, device), self.question_timeout, true)
    }

    fn run(
        &self,
        program: &Path,
        argv: &[String],
        timeout: Duration,
        own_group: bool,
    ) -> Result<Finished, String> {
        // These are long and say nothing to people.
        let shown = match argv[0].as_str() {
            "osascript" => "osascript".into(),
            "git" => format!("git {}", argv.get(GIT_QUESTION.0.len() + 1).map_or("", |a| a)),
            _ => argv.join(" "),
        };
        let child = if only_answers(argv) { may_ask() } else { may_change() }
            .and_then(|()| self.start(program, &argv[1..], own_group))
            .map_err(|e| format!("'{shown}' could not be started: {e}"))?;
        let mut run = Running::new(child, own_group);
        let ended = run.wait(timeout);
        let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&run.stderr);
        let problem = match &ended {
            // It did start, so this must not look as if nothing happened.
            Err(e) => Some(format!("lost track of '{shown}': {e}")),
            Ok((_, true)) => {
                Some(format!("'{shown}' was stopped after {} seconds", timeout.as_secs_f32()))
            }
            Ok((status, _)) if status.success() => None,
            Ok((status, _)) => {
                let how = match status.signal() {
                    Some(signal) => format!("by signal {signal}"),
                    None => format!("with exit code {}", status.code().unwrap_or(-1)),
                };
                let why = reason(&stderr).or_else(|| reason(&stdout));
                Some(format!("'{shown}' ended {how}{}", why.unwrap_or_default()))
            }
        };
        Ok(Finished {
            exit_code: ended.ok().and_then(|(status, _)| status.code()),
            truncated: run.truncated,
            problem,
            stdout,
        })
    }

    #[allow(clippy::disallowed_methods)]
    fn start(&self, program: &Path, args: &[String], own_group: bool) -> io::Result<Child> {
        // Scripts look for their interpreter next to themselves, e.g. npm for node.
        let own_dir = program.parent().map(Path::to_path_buf);
        let system = SYSTEM_DIRS.iter().map(PathBuf::from);
        let path: OsString =
            env::join_paths(own_dir.into_iter().chain(self.dirs.clone()).chain(system))
                .map_err(io::Error::other)?;
        let kept = KEPT_ENV.iter().filter_map(|name| Some((name, env::var_os(name)?)));

        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .envs(kept)
            .envs(FIXED_ENV.iter().copied())
            .env("HOME", &self.home)
            .env("PATH", path)
            // Always the same, so a project's settings do not apply.
            .current_dir(&self.home)
            // Nobody is there to answer a question.
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if own_group {
            command.process_group(0);
        }
        command.spawn()
    }
}

/// The newest first.
fn nvm_dirs(home: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(home.join(".nvm/versions/node")) else { return Vec::new() };
    let mut versions: Vec<(Version, PathBuf)> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name();
            let version = Version::parse(name.to_str()?.strip_prefix('v')?)?;
            Some((version, entry.path().join("bin")))
        })
        .collect();
    versions.sort_by(|a, b| b.cmp(a));
    versions.into_iter().map(|(_, dir)| dir).collect()
}

/// Whether this is a folder, or a program, that not just anybody can change.
fn is_safe(path: &Path, folder: bool) -> bool {
    fs::metadata(path).is_ok_and(|meta| {
        let mode = meta.permissions().mode();
        let fits = if folder { meta.is_dir() } else { meta.is_file() && mode & 0o111 != 0 };
        fits && mode & 0o002 == 0
    })
}

fn is_stand_in(dir: &Path) -> bool {
    cfg!(target_os = "macos")
        && dir == Path::new("/usr/bin")
        && !DEVELOPER_DIRS.iter().any(|dir| Path::new(dir).exists())
}

/// The line that most likely says what went wrong. Tools may print warnings
/// before it and hints after it.
fn reason(output: &str) -> Option<String> {
    let lines = || output.lines().map(str::trim).filter(|line| !line.is_empty());
    let line = lines().find(|line| line.to_lowercase().contains("error")).or(lines().next())?;
    Some(format!(": {}", line.chars().take(200).collect::<String>()))
}

enum Pipe {
    Out,
    Err,
}

/// A started program whose output is being collected.
struct Running {
    child: Child,
    own_group: bool,
    chunks: Receiver<(Pipe, Vec<u8>)>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    truncated: bool,
}

impl Running {
    fn new(mut child: Child, own_group: bool) -> Self {
        let (sender, chunks) = mpsc::channel();
        if let Some(pipe) = child.stdout.take() {
            forward(pipe, || Pipe::Out, sender.clone());
        }
        if let Some(pipe) = child.stderr.take() {
            forward(pipe, || Pipe::Err, sender);
        }
        let (stdout, stderr) = (Vec::new(), Vec::new());
        Self { child, own_group, chunks, stdout, stderr, truncated: false }
    }

    /// Waits for the end, or enforces it. Also says whether time ran out.
    fn wait(&mut self, timeout: Duration) -> io::Result<(ExitStatus, bool)> {
        let started = Instant::now();
        if let Some(status) = self.wait_until(started.checked_add(timeout))? {
            return Ok((status, false));
        }
        self.signal(Signal::TERM);
        if let Some(status) = self.wait_until(Instant::now().checked_add(GRACE))? {
            // What it started may not have listened.
            if self.own_group {
                self.signal(Signal::KILL);
            }
            return Ok((status, true));
        }
        self.signal(Signal::KILL);
        Ok((self.child.wait()?, true))
    }

    fn wait_until(&mut self, deadline: Option<Instant>) -> io::Result<Option<ExitStatus>> {
        loop {
            if self.receive() {
                // Both pipes are closed; it is ending or has nothing to say.
                thread::sleep(POLL);
            }
            if let Some(status) = self.child.try_wait()? {
                // Something it left running may keep the pipes open for good.
                let patience = Instant::now() + Duration::from_secs(1);
                while !self.receive() {
                    if Instant::now() >= patience {
                        self.truncated = true;
                        break;
                    }
                }
                return Ok(Some(status));
            }
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Ok(None);
            }
        }
    }

    /// Takes the next piece of output. Returns `true` once there is no more.
    fn receive(&mut self) -> bool {
        match self.chunks.recv_timeout(POLL) {
            Ok((pipe, chunk)) => {
                let kept = match pipe {
                    Pipe::Out => &mut self.stdout,
                    Pipe::Err => &mut self.stderr,
                };
                let room = MAX_OUTPUT - kept.len();
                kept.extend(&chunk[..chunk.len().min(room)]);
                self.truncated |= chunk.len() > room;
                false
            }
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => true,
        }
    }

    #[allow(clippy::disallowed_methods)]
    fn signal(&self, signal: Signal) {
        // It may have ended just now, so failing is fine.
        let pid = Pid::from_child(&self.child);
        let _ = if self.own_group {
            kill_process_group(pid, signal)
        } else {
            kill_process(pid, signal)
        };
    }
}

fn forward(
    mut pipe: impl Read + Send + 'static,
    label: impl Fn() -> Pipe + Send + 'static,
    to: Sender<(Pipe, Vec<u8>)>,
) {
    thread::spawn(move || {
        let mut buffer = [0; 16 * 1024];
        loop {
            match pipe.read(&mut buffer) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if to.send((label(), buffer[..n].to_vec())).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn versions_are_found_in_what_tools_print() {
        for (output, expected) in [
            ("Homebrew 4.6.1-34-gabcdef\nHomebrew/core N/A", "4.6.1"),
            ("10.9.2\n", "10.9.2"),
            ("go version go1.27.5 darwin/arm64", "1.27.5"),
            ("pip 26.3.1 from /opt/homebrew/lib/python3.14/site-packages/pip", "26.3.1"),
            ("xcrun version 72.", "72"),
            ("29.0.0-rc.1", "29.0.0"),
        ] {
            assert_eq!(Version::find(output), Some((version(expected), expected)));
        }
        for output in ["", "command not found", "99999999999999999999999"] {
            assert_eq!(Version::find(output), None, "{output}");
        }
    }

    #[test]
    fn a_range_includes_its_start_but_not_its_end() {
        let range = VersionRange::parse(">=4.2, <8").unwrap();
        for (text, inside) in [
            ("4.1.9", false),
            ("4.2", true),
            ("4.2.0", true),
            ("4.10", true),
            ("7.99.99", true),
            ("8", false),
            ("8.0.0", false),
            ("10", false),
        ] {
            assert_eq!(range.contains(&version(text)), inside, "{text}");
        }
        assert!(VersionRange::parse(">=60").unwrap().contains(&version("1000")));
        for broken in
            ["", "4", ">4", ">=4 <8", ">=4, 8", ">=8, <4", ">=4, <4.0", ">=a", ">=4, <8, <9"]
        {
            assert_eq!(VersionRange::parse(broken), None, "{broken}");
        }
    }

    #[test]
    fn no_command_is_both_a_question_and_a_cleanup() {
        let argv = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for cleanup in CLEANUPS {
            assert!(is_cleanup(&argv(cleanup)) && !is_question(&argv(cleanup)));
            // Each needs a way to be recognised first.
            assert!(QUESTIONS.iter().any(|question| question[0] == cleanup[0]));
        }
        let tools = Tools::in_dirs(Path::new("/"), []);
        let sh = Path::new("/bin/sh");
        assert!(tools.ask(sh, &argv(CLEANUPS[0])).unwrap_err().contains("not a known question"));
        assert!(tools.clean(sh, &argv(QUESTIONS[0])).unwrap_err().contains("not a known cleanup"));
        assert!(tools.clean(sh, &argv(&["rm", "-rf", "/"])).is_err());
    }

    #[test]
    fn only_the_name_of_a_model_can_be_added_to_a_command() {
        let argv = |command: &[&str], name: &str| {
            command.iter().copied().chain([name]).map(String::from).collect::<Vec<_>>()
        };
        for name in [
            "llama3.2:latest",
            "qwen2.5-coder:7b-instruct-q4_K_M",
            "someone/their_model:v1.0",
            "hf.co/bartowski/Llama-3.2-GGUF:Q4_K_M",
            "localhost:5000/team/model:1",
            "bad:latest",
        ] {
            assert!(is_model_name(name), "{name}");
            let removal = argv(MODEL_REMOVAL, name);
            assert!(is_about_a_model(MODEL_REMOVAL, &removal));
            assert!(!is_about_a_model(MODEL_QUESTION, &removal));
            // A rule file cannot use it.
            assert!(!is_cleanup(&removal) && !is_question(&removal));
        }
        for name in [
            "",
            "llama3.2",
            "-f:latest",
            "--all",
            "a/-b:latest",
            "a:-b",
            "../../x:latest",
            "/etc/passwd:x",
            "a/b/c/d:latest",
            "a b:latest",
            "a:latest\n",
            "a:latest;ls",
            "$HOME:latest",
            "sha256-0123456789ab:latest",
            "0123456789abcdef:latest",
        ] {
            assert!(!is_model_name(name), "{name}");
        }
        assert!(!is_model_name(&format!("{}:latest", "a".repeat(600))));
        let tools = Tools::in_dirs(Path::new("/"), []);
        let sh = Path::new("/bin/sh");
        let mut two = argv(MODEL_REMOVAL, "a:latest");
        two.push("b:latest".into());
        for wrong in [two, argv(MODEL_REMOVAL, "-x"), argv(MODEL_QUESTION, "a:latest")] {
            assert!(tools.clean(sh, &wrong).unwrap_err().contains("not a known cleanup"));
        }
        assert!(tools.ask(sh, &argv(MODEL_REMOVAL, "a:latest")).is_err());
    }

    #[test]
    fn a_simulator_is_named_by_its_id_only() {
        assert!(is_device_id("74815C59-F2D8-41E2-BEEC-1E9FF785356A"));
        let tools = Tools::in_dirs(Path::new("/"), []);
        for name in ["", "all", "booted", "iPhone 17", "74815C59-F2D8-41E2-BEEC-1E9FF785356A\n"] {
            assert!(!is_device_id(name), "{name}");
            let error = tools.shut_down_simulator(Path::new("/bin/sh"), name).unwrap_err();
            assert!(error.contains("not the id of a simulator"), "{error}");
        }
        // No list has them, so no rule and no other module can use them.
        for command in [SIMULATOR_SHUTDOWN, DOCUMENTS_QUESTION] {
            let argv = with_name(command, "74815C59-F2D8-41E2-BEEC-1E9FF785356A");
            assert!(!is_cleanup(&argv) && !is_question(&argv));
        }
        let error = tools.ask_about_documents("com.example\" & x").unwrap_err();
        assert!(error.contains("not the id of an app"), "{error}");
    }

    #[test]
    fn only_these_commands_of_macos_can_go_through_sudo() {
        let all = [
            SystemCommand::FLUSH_DNS,
            SystemCommand::RELOAD_DNS,
            SystemCommand::PERIODIC,
            SystemCommand::REINDEX_SPOTLIGHT,
            SystemCommand::PURGE_MEMORY,
            SystemCommand::FORGET_GONE_APPS,
            SystemCommand::REGISTER_APPS,
            SystemCommand::RESET_QUICK_LOOK,
            SystemCommand::RESET_FONTS,
            SystemCommand::RESTART_DOCK,
        ];
        let shown: Vec<_> = all.iter().map(|command| command.argv().join(" ")).collect();
        assert_eq!(
            shown[..5],
            [
                "/usr/bin/sudo /usr/bin/dscacheutil -flushcache",
                "/usr/bin/sudo /usr/bin/killall -HUP mDNSResponder",
                "/usr/bin/sudo /usr/sbin/periodic daily weekly monthly",
                "/usr/bin/sudo /usr/bin/mdutil -E /",
                "/usr/bin/sudo /usr/sbin/purge",
            ]
        );
        for (command, shown) in all.iter().zip(&shown) {
            assert!(command.program().is_absolute() && !shown.contains("  "), "{shown}");
            assert_eq!(command.needs_sudo(), shown.starts_with(SUDO), "{shown}");
            // No rule can use it.
            assert!(!is_question(&command.argv()) && !is_cleanup(&command.argv()));
            assert!(!only_answers(&command.argv()), "no report can start it: {shown}");
        }
        assert!(all[5..].iter().all(|command| !command.needs_sudo()));
        if !cfg!(target_os = "macos") {
            let tools = Tools::in_dirs(Path::new("/"), []);
            assert!(tools.run_system_command(&all[1]).is_err(), "Linux has `killall` too");
        }
    }

    #[test]
    fn a_report_can_only_ask() {
        let argv = |command: &[&str]| command.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for domain in ["system", "gui/501", "user/0"] {
            assert!(is_launchd_question(&argv(&["launchctl", "print", domain])), "{domain}");
        }
        for odd in [
            &["launchctl", "print"][..],
            &["launchctl", "print", "gui/501/com.example"],
            &["launchctl", "print", "gui/"],
            &["launchctl", "print", "gui/-1"],
            &["launchctl", "print", "pid/1"],
            &["launchctl", "print", "system", "system"],
            &["launchctl", "bootout", "system"],
            &["launchctl", "unload", "system"],
        ] {
            assert!(!is_launchd_question(&argv(odd)), "{odd:?}");
        }

        let tools = Tools::in_dirs(Path::new("/"), []);
        let sh = Path::new("/bin/sh");
        let refused = |result: Result<Finished, String>| {
            result.unwrap_err().contains("a check or report may only look")
        };
        crate::read_only::only_ask(|| {
            // It starts, whatever a shell makes of it.
            assert!(!tools.ask(sh, &argv(QUESTIONS[0])).is_err_and(|e| e.contains("only look")));
            for cleanup in CLEANUPS {
                assert!(refused(tools.clean(sh, &argv(cleanup))), "{cleanup:?}");
            }
            let model = with_name(MODEL_REMOVAL, "a:latest");
            assert!(refused(tools.clean(sh, &model)));
            let device = "74815C59-F2D8-41E2-BEEC-1E9FF785356A";
            assert!(refused(tools.shut_down_simulator(sh, device)));
            assert!(refused(tools.ask_about_documents("com.example.app")));
        });
        let mut git = with_name(GIT_QUESTION.0, "/tmp");
        assert!(!only_answers(&git));
        git.push("clean".into());
        assert!(!only_answers(&git));
        git.pop();
        git.extend(argv(GIT_QUESTION.1));
        assert!(only_answers(&git));
        crate::read_only::read_only(|| assert!(refused(tools.ask(sh, &argv(QUESTIONS[0])))));
    }

    #[test]
    fn git_is_asked_about_plain_names_in_one_folder_only() {
        let tools = Tools::in_dirs(Path::new("/"), []);
        let ask = |folder: &str, names: &[&str]| {
            tools.ask_git(Path::new("/bin/sh"), Path::new(folder), names).unwrap_err()
        };
        assert!(ask("relative", &["build"]).contains("no usable name"));
        for names in [&[][..], &[""], &["*"], &["build", ":(top)x"], &["a/b"]] {
            assert!(ask("/tmp", names).contains("not names of folders"), "{names:?}");
        }
        // No rule can use it.
        let argv = with_name(GIT_QUESTION.0, "/tmp");
        assert!(!is_question(&argv) && !is_cleanup(&argv));
    }

    #[test]
    fn the_most_telling_line_explains_a_failure() {
        assert_eq!(reason("warning: x\n\n  npm error y\nhint"), Some(": npm error y".into()));
        assert_eq!(reason("\nfirst\nsecond"), Some(": first".into()));
        assert_eq!(reason(" \n"), None);
    }
}
