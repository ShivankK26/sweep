//! What launchd starts for the user and for the system, and whether it is loaded.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use super::{Draft, Finding, Reporter, Section, Suggestion, rules::Programs};
use crate::{
    InUse, Tier,
    audit::{
        is_on_network, launchd,
        plist::{MAX_CONFIG, ReadError, read},
    },
    measure::list,
};

/// What launchd says about one of its domains. Everything else in its answer is thrown
/// away: it contains the environment of programs.
#[derive(Debug, Default, PartialEq, Eq)]
struct Domain {
    /// By label, with the number of the process if it runs.
    loaded: BTreeMap<String, Option<u32>>,
    disabled: BTreeSet<String>,
}

pub fn look(reporter: &Reporter, programs: &Programs, draft: &mut Draft) {
    let home = reporter.guard.home();
    // The owner of the home folder, not who runs this: that is root with sudo.
    let user = fs::metadata(home).map(|meta| meta.uid()).ok();
    let ask = |domain: String| {
        reporter
            .ask
            .ask(&["launchctl", "print", &domain])
            .ok()
            .and_then(|text| Domain::parse(&text))
    };
    let of_user: Vec<Domain> = user
        .into_iter()
        .flat_map(|user| [format!("gui/{user}"), format!("user/{user}")])
        .filter_map(ask)
        .collect();
    let of_system: Vec<Domain> = ask("system".into()).into_iter().collect();
    if of_user.is_empty() || of_system.is_empty() {
        draft.partly(
            Section::Startup,
            "macOS did not say for everything whether it is loaded. The files are listed all the \
             same",
        );
    }

    let library = reporter.places.system.join("Library");
    for (id, title, folder, domains) in [
        ("user", "launch agent of this user", home.join("Library/LaunchAgents"), &of_user),
        ("all_users", "launch agent of all users", library.join("LaunchAgents"), &of_user),
        ("daemon", "launch daemon", library.join("LaunchDaemons"), &of_system),
    ] {
        match definitions(&folder) {
            Ok(files) => {
                for file in files {
                    if let Some(finding) = one(id, title, file, domains, programs, draft) {
                        draft.findings.push(finding);
                    }
                }
            }
            Err(ReadError::Missing) => {}
            Err(_) => draft
                .partly(Section::Startup, format!("The folder of each {title} could not be read")),
        }
    }

    helpers(&library, programs, draft);

    let own = reporter.places.system.join("System/Library");
    let files: Vec<PathBuf> = ["LaunchAgents", "LaunchDaemons"]
        .iter()
        .flat_map(|name| definitions(&own.join(name)).unwrap_or_default())
        .collect();
    if !files.is_empty() {
        let loaded: usize =
            of_user.iter().chain(&of_system).map(|domain| domain.loaded.len()).sum();
        let mut finding = Finding::new(
            Section::Startup,
            "macos",
            "Launch agents and daemons of macOS",
            Tier::Keep,
        )
        .because(format!(
            "They are a part of macOS. In all, launchd has {loaded} services loaded right now."
        ));
        finding.items = files.len() as u64;
        draft.findings.push(finding);
    }
}

/// Not the names of helpers but of their settings and logs. From Mole V1.42.0
/// (`lib/clean/apps.sh`, MIT, see NOTICE).
const NOT_HELPERS: &[&str] = &[
    "json",
    "cfg",
    "conf",
    "me2me_enabled",
    "log",
    "dat",
    "db",
    "xml",
    "yml",
    "yaml",
    "ini",
    "txt",
    "pid",
    "sock",
    "lock",
];

/// Programs that apps installed to run as root. A helper that no app brings any more and
/// that no launch daemon starts is left behind. Only an administrator can remove it, so it
/// is only shown.
fn helpers(library: &Path, programs: &Programs, draft: &mut Draft) {
    let folder = library.join("PrivilegedHelperTools");
    let files = match list(&folder) {
        Ok(files) => files,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            draft.partly(Section::Startup, "The folder of privileged helpers could not be read");
            return;
        }
    };
    let started: Vec<PathBuf> = definitions(&library.join("LaunchDaemons"))
        .unwrap_or_default()
        .iter()
        .filter_map(|file| read(file, MAX_CONFIG).ok().and_then(|v| launchd::parse(&v)))
        .filter_map(|config| config.program.map(PathBuf::from))
        .collect();
    for file in files {
        let Some(name) = file.file_name().and_then(|name| name.to_str()).map(String::from) else {
            continue;
        };
        let end = file.extension().and_then(|end| end.to_str()).unwrap_or("");
        let is_file = file.symlink_metadata().is_ok_and(|meta| meta.is_file());
        if !is_file || name.starts_with("com.apple.") || NOT_HELPERS.contains(&end) {
            continue;
        }
        let app = programs.of_helper(name.trim_end_matches(".plist"));
        let is_started = started.contains(&file);
        let (tier, reason) = match (app, is_started) {
            (Some(app), _) => (
                Tier::Keep,
                format!("{} brings it and needs it to do its work as an administrator.", app.name),
            ),
            (None, true) => (
                Tier::Personal,
                "No installed app brings it, but a launch daemon still starts it. Removing the \
                 file only breaks the daemon, not the program behind it."
                    .into(),
            ),
            (None, false) => (
                Tier::CheckFirst,
                "No installed app brings it, and no launch daemon starts it, so it is probably \
                 left behind. Only an administrator can remove it."
                    .into(),
            ),
        };
        let finding = Finding::new(
            Section::Startup,
            format!("helper:{name}"),
            format!("{name} (privileged helper)"),
            tier,
        )
        .because(reason)
        .owned_by(app.map(|app| app.name.as_str()), app.and_then(|app| app.bundle_id.as_deref()));
        if let Some(finding) = draft.ledger.fill(finding, vec![file]) {
            finding.paths.iter().for_each(|path| draft.ledger.remember(path, &finding.id));
            draft.findings.push(finding);
        }
    }
}

fn definitions(folder: &Path) -> Result<Vec<PathBuf>, ReadError> {
    let mut files = list(folder).map_err(ReadError::from)?;
    files.retain(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("plist")));
    Ok(files)
}

fn one(
    id: &str,
    title: &str,
    file: PathBuf,
    domains: &[Domain],
    programs: &Programs,
    draft: &mut Draft,
) -> Option<Finding> {
    let stem = file.file_stem()?.to_string_lossy().into_owned();
    // Without the arguments, which can contain passwords.
    let config = read(&file, MAX_CONFIG).ok().and_then(|value| launchd::parse(&value));
    let label = config.as_ref().and_then(|config| config.label.clone()).unwrap_or(stem);
    let program = config.as_ref().and_then(|config| config.program.clone()).map(PathBuf::from);
    let is_gone = program.as_ref().is_some_and(|program| {
        program.is_absolute()
            && !is_on_network(program)
            && fs::metadata(program).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    });

    let pid = domains.iter().find_map(|domain| domain.loaded.get(&label));
    let is_off = domains.iter().any(|domain| domain.disabled.contains(&label))
        || config.as_ref().is_some_and(|config| config.disabled);
    let state = match pid {
        _ if domains.is_empty() => "Nobody knows whether it is loaded.",
        Some(Some(_)) => "It is loaded and runs.",
        Some(None) => "It is loaded and starts when it is needed.",
        None if is_off => "It is turned off. That does not mean that nobody needs it.",
        None => "It is not loaded right now. That does not mean that nobody needs it.",
    };
    let app = program.as_ref().and_then(|program| programs.around(program));
    let starts = match (&app, &program) {
        (Some(app), _) => format!("It belongs to {}. ", app.name),
        (None, Some(program)) => {
            let name = program.file_name().unwrap_or(program.as_os_str()).to_string_lossy();
            format!("It starts '{name}'. ")
        }
        (None, None) => String::new(),
    };
    let (tier, reason) = if is_gone {
        (Tier::CheckFirst, format!("What it starts is gone, so it does nothing. {state}"))
    } else {
        (
            Tier::Personal,
            format!("{starts}{state} Removing this file only stops the start, not the program."),
        )
    };
    let finding =
        Finding::new(Section::Startup, format!("{id}:{label}"), format!("{label} ({title})"), tier)
            .because(reason)
            .owned_by(
                app.map(|app| app.name.as_str()),
                app.and_then(|app| app.bundle_id.as_deref()),
            );
    let mut finding = draft.ledger.fill(finding, vec![file])?;
    finding.paths.iter().for_each(|path| draft.ledger.remember(path, &finding.id));
    if is_gone && id == "user" {
        finding.suggestion = Suggestion::Run("undust uninstall --orphans".into());
    }
    finding.in_use = match pid {
        _ if domains.is_empty() => InUse::Unknown { reason: "launchd did not say".into() },
        Some(Some(_)) => InUse::Yes { evidence: "it runs right now".into() },
        _ => InUse::No,
    };
    Some(finding)
}

impl Domain {
    /// Reads `launchctl print`. Its format is made for people, so this takes only the two
    /// lists it knows, and nothing if they are not there.
    fn parse(text: &str) -> Option<Self> {
        let mut domain = Self::default();
        let mut list = None;
        let mut has_services = false;
        for line in text.lines().map(str::trim) {
            match (line, list) {
                ("services = {", _) => {
                    list = Some("services");
                    has_services = true;
                }
                ("disabled services = {", _) => list = Some("disabled"),
                ("}", _) => list = None,
                (line, Some("services")) => {
                    // "  612      -      com.example.agent", with 0 or "-" if it does not run.
                    let mut words = line.split_whitespace();
                    let (Some(pid), Some(_), Some(label), None) =
                        (words.next(), words.next(), words.next(), words.next())
                    else {
                        continue;
                    };
                    let pid = pid.parse().ok().filter(|pid| *pid > 0);
                    domain.loaded.insert(label.into(), pid);
                }
                (line, Some(_)) => {
                    // "com.example.agent" => disabled
                    let Some((label, state)) = line.split_once(" => ") else { continue };
                    if matches!(state, "disabled" | "true") {
                        domain.disabled.insert(label.trim_matches('"').into());
                    }
                }
                _ => {}
            }
        }
        has_services.then_some(domain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_labels_and_numbers_are_kept_of_what_launchd_says() {
        let text = "gui/501 = {\n\ttype = login\n\tenvironment = {\n\t\tTOKEN => secret\n\t}\n\n\
             \tservices = {\n\t\t       0      - \tcom.example.idle\n\
             \t\t     612      0 \tcom.example.runs\n\t}\n\n\
             \tunmanaged processes = {\n\t\tcom.other = {\n\t\t}\n\t}\n\
             \tdisabled services = {\n\t\t\"com.example.off\" => disabled\n\
             \t\t\"com.example.old\" => true\n\t\t\"com.example.on\" => enabled\n\t}\n}\n";
        let domain = Domain::parse(text).unwrap();
        assert_eq!(
            domain.loaded,
            [("com.example.idle".into(), None), ("com.example.runs".into(), Some(612))].into()
        );
        assert_eq!(domain.disabled, ["com.example.off".into(), "com.example.old".into()].into());
        for nothing in ["", "Could not find domain\n", "a = {\n}"] {
            assert_eq!(Domain::parse(nothing), None);
        }
    }
}
