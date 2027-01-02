//! What is known about one process, and how processes belong together.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

/// One process at one moment, as read from the system.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub pid: i32,
    pub parent: i32,
    /// Together with `pid` this names one process forever; a pid alone is reused.
    pub started: u64,
    pub age: Duration,
    pub name: String,
    pub path: Option<PathBuf>,
    /// `None` if the system does not show it, which is the case for processes of
    /// other users.
    pub usage: Option<Usage>,
    pub role: Role,
    /// The user it runs as. `None` if that is unknown, or if it was started by one
    /// user and runs with the rights of another.
    pub owner: Option<u32>,
    /// Whether it is what a terminal shows and sends the keys to: the prompt of a
    /// shell, or the command that was typed there last.
    pub foreground: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub footprint: u64,
    pub cpu: Duration,
}

/// What the arguments say about a process. Only this is kept: arguments can
/// contain passwords, so they never leave the function that reads them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Other,
    DevServer {
        tool: &'static str,
        folder: Option<PathBuf>,
    },
    /// The first process of a booted simulator.
    Simulator {
        device: String,
    },
}

/// Whether the arguments of this program are worth reading.
pub fn has_telling_arguments(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["node", "bun", "deno", "ruby", "php", "launchd_sim"].contains(&name.as_str())
        || name.starts_with("python")
}

/// Script names of servers that are meant for development, with the subcommands
/// that start them. No subcommands: any, unless it is in [`NOT_SERVING`].
const DEV_SERVERS: &[(&str, &[&str])] = &[
    ("vite", &[]),
    ("next", &["dev", "start"]),
    ("nuxt", &["dev", "preview"]),
    ("nuxi", &["dev", "preview"]),
    ("astro", &["dev", "preview"]),
    ("remix", &["dev"]),
    ("gatsby", &["develop", "serve"]),
    ("ng", &["serve"]),
    ("vue-cli-service", &["serve"]),
    ("webpack", &["serve"]),
    ("webpack-dev-server", &[]),
    ("react-scripts", &["start"]),
    ("parcel", &[]),
    ("storybook", &["dev"]),
    ("expo", &["start"]),
    ("http-server", &[]),
    ("live-server", &[]),
    ("serve", &[]),
    // Python
    ("http.server", &[]),
    ("manage.py", &["runserver"]),
    ("flask", &["run"]),
    ("uvicorn", &[]),
    // Ruby and PHP
    ("rails", &["server", "s"]),
    ("jekyll", &["serve"]),
    ("artisan", &["serve"]),
];

const NOT_SERVING: &[&str] = &["build", "optimize", "watch", "help", "--help", "--version"];

pub fn role(name: &str, args: &[String], folder: impl FnOnce() -> Option<PathBuf>) -> Role {
    if name == "launchd_sim" {
        let device = args.iter().find_map(|arg| {
            let rest = arg.split_once("/CoreSimulator/Devices/")?.1;
            Some(rest.split('/').next()?.to_string())
        });
        return Role::Simulator { device: device.unwrap_or_default() };
    }
    match dev_server(name, args) {
        Some(tool) => Role::DevServer { tool, folder: folder() },
        None => Role::Other,
    }
}

fn dev_server(name: &str, args: &[String]) -> Option<&'static str> {
    // These replace their arguments with a title.
    match args.first() {
        Some(title) if title.starts_with("next-server") => return Some("next"),
        Some(title) if title.starts_with("puma ") => return Some("puma"),
        _ => {}
    }
    let mut args = args.iter().skip(1).map(String::as_str);
    let script = loop {
        match args.next()? {
            "-S" if name == "php" => return Some("php"),
            // The value after these is code or a file to load first.
            "-r"
            | "--require"
            | "--import"
            | "--loader"
            | "--experimental-loader"
            | "-W"
            | "-X" => drop(args.next()),
            "-e" | "--eval" | "-p" | "--print" | "-c" => return None,
            "-m" => break args.next()?,
            // `bun run vite`
            "run" if name == "bun" => {}
            flag if flag.starts_with('-') => {}
            script => break script,
        }
    };
    let script = Path::new(script).file_name()?.to_str()?;
    let script = [".js", ".mjs", ".cjs"]
        .iter()
        .find_map(|extension| script.strip_suffix(extension))
        .unwrap_or(script);
    let (tool, subcommands) = DEV_SERVERS.iter().find(|(tool, _)| *tool == script)?;
    let rest: Vec<&str> = args.collect();
    let serves = if subcommands.is_empty() {
        !rest.iter().any(|arg| NOT_SERVING.contains(arg))
    } else {
        rest.iter().any(|arg| subcommands.contains(arg))
    };
    serves.then_some(tool)
}

/// Splits what `KERN_PROCARGS2` returns: the number of arguments, the path of the
/// program, padding, the arguments, and then the environment, which is ignored.
#[cfg(any(target_os = "macos", test))]
pub fn parse_procargs(buffer: &[u8]) -> Option<Vec<String>> {
    let (count, rest) = buffer.split_first_chunk::<4>()?;
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let path_end = rest.iter().position(|&b| b == 0)?;
    let rest = &rest[path_end..];
    let rest = &rest[rest.iter().position(|&b| b != 0)?..];
    Some(rest.split(|&b| b == 0).take(count).map(text).collect())
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The file name of a program, or the folder that says more: some tools, such as
/// Claude Code, install themselves as `claude/versions/2.1.3`.
pub fn program_name(path: &Path) -> Option<String> {
    let says_nothing = |name: &str| {
        name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_digit() || c == '.')
            || ["versions", "bin", "current"].contains(&name)
    };
    let names = || path.iter().rev().map(|part| part.to_string_lossy());
    let best = names().find(|name| !says_nothing(name)).filter(|name| name != "/");
    Some(best.or_else(|| names().next())?.into_owned())
}

/// The app a program is part of: the outermost `.app` folder around it.
///
/// Not when that is inside a framework. Python is a framework with an app in it,
/// but nobody thinks of a script as "the Python app".
pub fn bundle(path: &Path) -> Option<&Path> {
    let has = |path: &Path, wanted: &str| path.extension().is_some_and(|e| e == wanted);
    let folders: Vec<&Path> = path.ancestors().skip(1).collect();
    let app = folders.iter().rev().find(|p| has(p, "app") || has(p, "framework"))?;
    (has(app, "app") && path.starts_with(app.join("Contents"))).then_some(*app)
}

pub fn bundle_name(bundle: &Path) -> String {
    bundle.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// What a process is counted under.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum App {
    Bundle(PathBuf),
    Simulator(i32),
    Program(String),
}

impl App {
    pub fn name(&self) -> String {
        match self {
            App::Bundle(path) => bundle_name(path),
            App::Simulator(_) => "Simulated device".into(),
            App::Program(name) => name.clone(),
        }
    }
}

/// All processes of one sample, with their family relations.
pub struct Table<'a> {
    by_pid: HashMap<i32, &'a Reading>,
    children: HashMap<i32, Vec<i32>>,
}

impl<'a> Table<'a> {
    pub fn new(readings: &'a [Reading]) -> Self {
        let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
        for r in readings {
            children.entry(r.parent).or_default().push(r.pid);
        }
        Self { by_pid: readings.iter().map(|r| (r.pid, r)).collect(), children }
    }

    pub fn readings(&self) -> impl Iterator<Item = &'a Reading> {
        self.by_pid.values().copied()
    }

    /// The process that started this one, the one that started that, and so on.
    /// Stops before pid 1, which adopts every process whose parent is gone.
    pub fn ancestors(&self, reading: &Reading) -> impl Iterator<Item = &'a Reading> {
        let mut parent = reading.parent;
        // The list is not read in one go, so pids may even form a circle.
        let mut left = self.by_pid.len();
        std::iter::from_fn(move || {
            left = left.checked_sub(1)?;
            let next = *self.by_pid.get(&parent).filter(|r| r.pid > 1)?;
            parent = next.parent;
            Some(next)
        })
    }

    /// The process and everything it started that still runs.
    pub fn family(&self, reading: &'a Reading) -> Vec<&'a Reading> {
        let mut family = vec![reading];
        let mut seen = std::collections::HashSet::from([reading.pid]);
        let mut next = 0;
        while let Some(member) = family.get(next) {
            next += 1;
            for pid in self.children.get(&member.pid).into_iter().flatten() {
                if seen.insert(*pid) {
                    family.extend(self.by_pid.get(pid));
                }
            }
        }
        family
    }

    pub fn family_footprint(&self, reading: &'a Reading) -> u64 {
        self.family(reading).iter().filter_map(|r| r.usage).map(|u| u.footprint).sum()
    }

    /// Its own app, or else the app that started it: a build running in Terminal
    /// counts for Terminal.
    pub fn app(&self, reading: &'a Reading) -> App {
        let line = || std::iter::once(reading).chain(self.ancestors(reading));
        if let Some(sim) = line().find(|r| matches!(r.role, Role::Simulator { .. })) {
            return App::Simulator(sim.pid);
        }
        match line().find_map(|r| bundle(r.path.as_deref()?)) {
            Some(bundle) => App::Bundle(bundle.to_path_buf()),
            None => App::Program(reading.name.clone()),
        }
    }
}
