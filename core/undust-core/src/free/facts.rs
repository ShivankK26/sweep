//! What has to be known before a process may end, besides the list of processes. Only
//! asks. An error is never an answer.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use plist::{Dictionary, Value};

use super::{
    simulators::{self, Device},
    sockets::{self, TcpSocket},
};
use crate::{
    audit::{
        SignatureProbe, SystemSignatures, launchd,
        plist::{MAX_CONFIG, ReadError, read},
    },
    tool::Tools,
    uninstall::apps::{bundle_id, info},
};

/// What an app says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppFacts {
    pub bundle_id: String,
    /// Only when Apple vouches for it.
    pub team_id: Option<String>,
    /// The name of its main program.
    pub program: Option<String>,
    /// It leaves its documents to macOS, which then knows about unsaved changes.
    pub has_documents: bool,
    /// It opens web pages. What is typed into those is not part of any document.
    pub is_browser: bool,
}

/// The answer of an app about its documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Documents {
    pub open: usize,
    pub unsaved: usize,
}

/// A trait so tests can make up a Mac.
pub trait Facts {
    /// The user that Undust runs as.
    fn user(&self) -> u32;

    /// The process that Undust is.
    fn own_pid(&self) -> i32;

    /// All TCP sockets of a process.
    fn sockets(&self, pid: i32) -> io::Result<Vec<TcpSocket>>;

    /// `None` if the app does not say who it is.
    fn app(&self, bundle: &Path) -> Option<AppFacts>;

    /// The developer of a program or bundle, if Apple vouches for it.
    fn team_id(&self, path: &Path) -> Option<String>;

    /// Whether macOS is set up to start something inside this app by itself.
    fn starts_by_itself(&self, bundle: &Path) -> Result<bool, String>;

    /// Asks a running app. macOS may first ask the user whether Undust may do that.
    fn documents(&self, bundle_id: &str) -> Result<Documents, String>;

    /// Asks Xcode's `simctl`.
    fn booted_simulators(&self) -> Result<Vec<Device>, String>;
}

/// Asks this Mac.
#[derive(Clone, Debug)]
pub struct SystemFacts {
    home: PathBuf,
    tools: Tools,
}

impl SystemFacts {
    pub fn new(home: &Path, tools: Tools) -> Self {
        Self { home: home.into(), tools }
    }
}

impl Facts for SystemFacts {
    fn user(&self) -> u32 {
        rustix::process::geteuid().as_raw()
    }

    fn own_pid(&self) -> i32 {
        std::process::id() as i32
    }

    fn sockets(&self, pid: i32) -> io::Result<Vec<TcpSocket>> {
        sockets::of_process(pid)
    }

    fn app(&self, bundle: &Path) -> Option<AppFacts> {
        let info = info(bundle)?;
        Some(AppFacts { team_id: self.team_id(bundle), ..app_facts(&info)? })
    }

    fn team_id(&self, path: &Path) -> Option<String> {
        SystemSignatures.check(path).team_id
    }

    fn starts_by_itself(&self, bundle: &Path) -> Result<bool, String> {
        starts_by_itself(
            bundle,
            &[self.home.join("Library/LaunchAgents"), "/Library/LaunchAgents".into()],
        )
    }

    fn documents(&self, bundle_id: &str) -> Result<Documents, String> {
        if !cfg!(target_os = "macos") {
            return Err("only macOS can ask apps".into());
        }
        parse_documents(&self.tools.ask_about_documents(bundle_id)?.stdout)
    }

    fn booted_simulators(&self) -> Result<Vec<Device>, String> {
        simulators::booted(&self.tools)
    }
}

fn app_facts(info: &Dictionary) -> Option<AppFacts> {
    let list = |key: &str| info.get(key).and_then(Value::as_array).into_iter().flatten();
    let schemes = list("CFBundleURLTypes")
        .filter_map(|kind| kind.as_dictionary()?.get("CFBundleURLSchemes")?.as_array())
        .flatten()
        .filter_map(Value::as_string);
    Some(AppFacts {
        bundle_id: bundle_id(info)?,
        team_id: None,
        program: info.get("CFBundleExecutable").and_then(Value::as_string).map(String::from),
        has_documents: list("CFBundleDocumentTypes").any(|kind| {
            let class = kind.as_dictionary().and_then(|kind| kind.get("NSDocumentClass"));
            class.and_then(Value::as_string).is_some_and(|class| !class.is_empty())
        }),
        is_browser: schemes
            .into_iter()
            .any(|scheme| ["http", "https"].iter().any(|web| scheme.eq_ignore_ascii_case(web))),
    })
}

/// "3 1": three documents, one with unsaved changes.
fn parse_documents(answer: &str) -> Result<Documents, String> {
    let numbers: Option<Vec<usize>> =
        answer.split_whitespace().map(|word| word.parse().ok()).collect();
    match numbers.as_deref() {
        Some(&[open, unsaved]) if unsaved <= open => Ok(Documents { open, unsaved }),
        _ => Err("it gave no clear answer".into()),
    }
}

/// Settings that no launch agent could use start nothing. Everything else that cannot
/// be read is an error.
fn starts_by_itself(bundle: &Path, agents: &[PathBuf]) -> Result<bool, String> {
    let own =
        ["LaunchAgents", "LaunchDaemons"].map(|dir| bundle.join("Contents/Library").join(dir));
    for folder in own {
        if !settings_files(&folder)?.is_empty() {
            return Ok(true);
        }
    }
    for folder in agents {
        for file in settings_files(folder)? {
            let config = match read(&file, MAX_CONFIG) {
                Ok(value) => launchd::parse(&value),
                Err(ReadError::Missing | ReadError::Malformed(_)) => None,
                Err(e) => return Err(format!("{}: {e}", file.display())),
            };
            let Some(config) = config else { continue };
            // An argument can start it too, as in `open /Applications/Chat.app`.
            let mut words = config.program.iter().chain(&config.arguments);
            let bundle_text = bundle.to_string_lossy();
            if words.any(|word| {
                word.contains(&*bundle_text)
                    || fs::canonicalize(word).is_ok_and(|real| real.starts_with(bundle))
            }) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// A folder that does not exist has none.
fn settings_files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let problem = |e: io::Error| format!("{}: {e}", folder.display());
    let entries = match fs::read_dir(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(problem)?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.map_err(problem)?.path();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("plist")) {
            files.push(path);
        }
    }
    Ok(files)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    fn facts(body: &str) -> Option<AppFacts> {
        let xml = format!("<plist version=\"1.0\"><dict>{body}</dict></plist>");
        app_facts(crate::audit::plist::parse(xml.as_bytes()).unwrap().as_dictionary().unwrap())
    }

    #[test]
    fn an_app_says_who_it_is_and_whether_macos_knows_its_documents() {
        let id = "<key>CFBundleIdentifier</key><string>com.example.editor</string>\
                  <key>CFBundleExecutable</key><string>Editor</string>";
        let types = |inside: &str| {
            format!("{id}<key>CFBundleDocumentTypes</key><array><dict>{inside}</dict></array>")
        };
        let plain = facts(id).unwrap();
        assert_eq!(plain.bundle_id, "com.example.editor");
        assert_eq!(plain.program.as_deref(), Some("Editor"));
        assert!(!plain.has_documents && !plain.is_browser);
        // It opens files, but keeps track of them by itself.
        let other = "<key>CFBundleTypeName</key><string>Text</string>";
        assert!(!facts(&types(other)).unwrap().has_documents);
        let class = "<key>NSDocumentClass</key><string>Document</string>";
        assert!(facts(&types(class)).unwrap().has_documents);
        let schemes = "<key>CFBundleURLTypes</key><array><dict><key>CFBundleURLSchemes</key>\
                       <array><string>HTTPS</string></array></dict></array>";
        assert!(facts(&format!("{id}{schemes}")).unwrap().is_browser);
        assert_eq!(facts("<key>CFBundleIdentifier</key><string>com</string>"), None);
        assert_eq!(facts(""), None);
    }

    #[test]
    fn only_two_numbers_are_an_answer() {
        assert_eq!(parse_documents("3 1\n"), Ok(Documents { open: 3, unsaved: 1 }));
        for odd in ["", "3", "not running", "1 3", "3 1 0", "a 0", "missing value 0"] {
            assert!(parse_documents(odd).is_err(), "{odd}");
        }
    }

    #[test]
    fn an_app_that_macos_starts_is_recognised() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (app, agents) = (root.join("Chat.app"), root.join("LaunchAgents"));
        let helper = app.join("Contents/Helpers/agent");
        fs::create_dir_all(helper.parent().unwrap()).unwrap();
        fs::write(&helper, "").unwrap();
        let check = || starts_by_itself(&app, std::slice::from_ref(&agents));
        assert_eq!(check(), Ok(false), "without any agents");

        fs::create_dir_all(&agents).unwrap();
        let write = |program: &Path| {
            let xml = format!(
                "<plist version=\"1.0\"><dict><key>ProgramArguments</key><array>\
                 <string>/usr/bin/env</string><string>{}</string></array></dict></plist>",
                program.display()
            );
            fs::write(agents.join("a.plist"), xml).unwrap();
        };
        write(Path::new("/opt/other"));
        fs::write(agents.join("broken.plist"), "nothing").unwrap();
        assert_eq!(check(), Ok(false));
        write(&helper);
        assert_eq!(check(), Ok(true));
        let link = root.join("link");
        std::os::unix::fs::symlink(&helper, &link).unwrap();
        write(&link);
        assert_eq!(check(), Ok(true), "through a link");

        // Not a file, so what it says is not known.
        write(Path::new("/opt/other"));
        fs::create_dir_all(agents.join("c.plist")).unwrap();
        assert!(check().is_err());
        fs::remove_dir(agents.join("c.plist")).unwrap();

        let own = app.join("Contents/Library/LaunchAgents");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("b.plist"), "").unwrap();
        assert_eq!(check(), Ok(true), "one of its own");
    }
}
