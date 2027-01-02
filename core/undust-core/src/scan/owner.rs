//! Which app a file or folder belongs to. Goes by names, as macOS does: it calls the
//! folders of an app after the app's bundle id. For what a rule found, the rule knows.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{
    Rule,
    audit::{
        launchd,
        plist::{MAX_CONFIG, read},
    },
    pool,
    uninstall::{
        apps::{bundle_id, info, is_bundle_id, text},
        find_apps,
        matcher::{is_common_name, is_real_bundle_id, plain, without_group},
    },
    walk::WalkOptions,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Owner {
    /// `None` if only the bundle id is known, for example because the app is gone.
    pub name: Option<String>,
    pub bundle_id: Option<String>,
    pub known_by: KnownBy,
}

/// How sure this is, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KnownBy {
    /// The rule that found it names the app.
    Rule,
    /// It has the bundle id of the app, or a longer one that begins with it.
    BundleId,
    /// It only has the same name as an installed app.
    AppName,
    /// A launch agent of the user has its name, or starts a program in it. The agent may be
    /// left over from an app that is gone: `undust audit` says whether its program is there.
    LaunchAgent,
}

/// The owner of something that `rule` found.
pub(super) fn of_rule(rule: &Rule, path: &Path, home: &Path) -> Owner {
    let ids = &rule.app.bundle_ids;
    let has = |id: &&String| path.iter().any(|name| name.eq_ignore_ascii_case(id.as_str()));
    let bundle_id = ids.iter().find(has).cloned().or_else(|| id_in(path, home)).or_else(|| {
        // One of several would be a guess.
        if let [id] = ids.as_slice() { Some(id.clone()) } else { None }
    });
    Owner { name: Some(rule.app.name.clone()), bundle_id, known_by: KnownBy::Rule }
}

/// The bundle id after which macOS or an app named a folder in `~/Library`.
fn id_in(path: &Path, home: &Path) -> Option<String> {
    let mut names = path.strip_prefix(home).ok()?.iter().filter_map(|name| name.to_str());
    if names.next()? != "Library" {
        return None;
    }
    let (place, name) = (names.next()?, names.next()?);
    match place {
        // The name says nothing if it is a UUID.
        "Containers" if is_bundle_id(name) => Some(name.into()),
        "Containers" => container_id(&home.join("Library/Containers").join(name)),
        "Group Containers" => {
            Some(without_group(name).unwrap_or(name)).filter(|id| is_bundle_id(id)).map(Into::into)
        }
        "Application Support" | "Caches" | "HTTPStorages" | "Logs" | "WebKit" => {
            is_real_bundle_id(name).then(|| name.into())
        }
        _ => None,
    }
}

/// What macOS itself notes about a container.
fn container_id(container: &Path) -> Option<String> {
    let notes = container.join(".com.apple.containermanagerd.metadata.plist");
    let notes = read(&notes, MAX_CONFIG).ok()?;
    let id = notes.as_dictionary()?.get("MCMMetadataIdentifier")?.as_string()?;
    is_bundle_id(id).then(|| id.into())
}

/// The installed apps, by what their `Info.plist` says.
#[derive(Debug, Default)]
pub(super) struct Apps {
    /// Lower case bundle ids with the name of the app.
    ids: HashMap<String, String>,
    /// Names as [`plain`] writes them, with the app's name and bundle id.
    names: HashMap<String, (String, Option<String>)>,
    /// The launch agents of the user.
    agents: Vec<Agent>,
}

#[derive(Debug)]
struct Agent {
    label: String,
    /// What it starts, if that is a whole path.
    program: Option<PathBuf>,
}

impl Apps {
    pub fn read(folders: &[PathBuf], options: &WalkOptions) -> Self {
        // An app that cannot be read is one that is not recognised.
        let (bundles, _) = find_apps(folders);
        let read = pool::map(&bundles, options.threads, |bundle| {
            let name = bundle.file_stem()?.to_str()?.to_string();
            let info = info(bundle)?;
            let others = ["CFBundleName", "CFBundleDisplayName"].map(|key| text(&info, key));
            Some((name, others, bundle_id(&info)))
        });
        let mut apps = Self::default();
        for (name, others, id) in read.into_iter().flatten() {
            if let Some(id) = &id {
                apps.ids.entry(id.to_ascii_lowercase()).or_insert_with(|| name.clone());
            }
            for other in others.into_iter().flatten().chain([name.clone()]) {
                apps.names.entry(plain(&other)).or_insert_with(|| (name.clone(), id.clone()));
            }
        }
        apps
    }

    /// Also knows the launch agents in `~/Library/LaunchAgents`, which often outlive the app
    /// that put them there.
    pub fn with_launch_agents(mut self, home: &Path) -> Self {
        let files = crate::measure::list(&home.join("Library/LaunchAgents")).unwrap_or_default();
        let files = files.iter().filter(|file| file.extension().is_some_and(|ext| ext == "plist"));
        for file in files {
            let Some(config) = read(file, MAX_CONFIG).ok().and_then(|value| launchd::parse(&value))
            else {
                continue;
            };
            let Some(label) = config.label else { continue };
            let program = config.program.map(PathBuf::from).filter(|path| path.is_absolute());
            self.agents.push(Agent { label, program });
        }
        self.agents.sort_by(|a, b| a.label.cmp(&b.label));
        self
    }

    /// The owner of a folder that no rule knows.
    pub fn owner(&self, folder: &Path, home: &Path) -> Option<Owner> {
        if let Some(id) = id_in(folder, home) {
            return Some(Owner {
                name: self.by_id(&id),
                bundle_id: Some(id),
                known_by: KnownBy::BundleId,
            });
        }
        // `~/.cursor` belongs to Cursor.
        let name = plain(folder.file_name()?.to_str()?);
        if !is_common_name(&name)
            && let Some((name, bundle_id)) = self.names.get(&name).cloned()
        {
            return Some(Owner { name: Some(name), bundle_id, known_by: KnownBy::AppName });
        }
        self.agent_of(folder, &name).map(|agent| Owner {
            name: Some(agent.label.clone()),
            bundle_id: is_bundle_id(&agent.label).then(|| agent.label.clone()),
            known_by: KnownBy::LaunchAgent,
        })
    }

    /// A launch agent that starts a program in the folder, or else one named like it:
    /// `~/.recorder` and the agent `recorder`, or `com.example.recorder`.
    fn agent_of(&self, folder: &Path, name: &str) -> Option<&Agent> {
        let runs_from =
            |agent: &&Agent| agent.program.as_ref().is_some_and(|p| p.starts_with(folder));
        let named = |agent: &&Agent| {
            !is_common_name(name)
                && (plain(&agent.label) == name
                    || agent.label.rsplit('.').next().is_some_and(|last| plain(last) == name))
        };
        self.agents.iter().find(runs_from).or_else(|| self.agents.iter().find(named))
    }

    /// Also for `com.example.app.helper`.
    fn by_id(&self, id: &str) -> Option<String> {
        let id = id.to_ascii_lowercase();
        let mut id = id.as_str();
        loop {
            if let Some(name) = self.ids.get(id) {
                return Some(name.clone());
            }
            id = id.rsplit_once('.')?.0;
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::fs;

    use super::*;
    use crate::Catalog;

    fn plist(path: &Path, entries: &[(&str, &str)]) {
        let entries: String =
            entries.iter().map(|(k, v)| format!("<key>{k}</key><string>{v}</string>")).collect();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("<plist version=\"1.0\"><dict>{entries}</dict></plist>")).unwrap();
    }

    #[test]
    fn unknown_folders_are_matched_with_installed_apps() {
        let tmp = tempfile::tempdir().unwrap();
        let (apps, home) = (tmp.path().join("Applications"), tmp.path().join("home"));
        let app = |name: &str, entries: &[_]| {
            plist(&apps.join(format!("{name}.app/Contents/Info.plist")), entries);
        };
        app("Example", &[("CFBundleIdentifier", "com.example.app"), ("CFBundleName", "Ex Two")]);
        app("Cursor", &[("CFBundleIdentifier", "com.todesktop.230313mzl4w4u92")]);
        app("Data", &[("CFBundleIdentifier", "com.example.data")]);
        let uuid = "Library/Containers/0A1B2C3D-0000-0000-0000-000000000000";
        plist(
            &home.join(uuid).join(".com.apple.containermanagerd.metadata.plist"),
            &[("MCMMetadataIdentifier", "com.example.app.widget")],
        );
        let apps = Apps::read(&[apps], &WalkOptions::default());

        let owner = |path: &str| {
            let owner = apps.owner(&home.join(path), &home)?;
            Some((owner.name.unwrap_or_default(), owner.bundle_id.unwrap_or_default()))
        };
        let known = |name: &str, id: &str| Some((name.to_string(), id.to_string()));
        assert_eq!(owner("Library/Caches/com.example.App"), known("Example", "com.example.App"));
        let widget = known("Example", "com.example.app.widget");
        assert_eq!(owner("Library/Containers/com.example.app.widget"), widget);
        assert_eq!(owner(uuid), widget);
        assert_eq!(
            owner("Library/Group Containers/ABCDE12345.com.example.app"),
            known("Example", "com.example.app")
        );
        // The app is gone, but the id still says something.
        assert_eq!(owner("Library/Caches/org.gone.app"), known("", "org.gone.app"));
        assert_eq!(
            owner("Library/Application Support/ex-two"),
            known("Example", "com.example.app")
        );
        assert_eq!(owner(".cursor"), known("Cursor", "com.todesktop.230313mzl4w4u92"));
        for nobody in ["Library/Application Support/Data", ".local/share/thing", ".x"] {
            assert_eq!(owner(nobody), None, "{nobody}");
        }
    }

    #[test]
    fn a_launch_agent_names_the_owner_of_a_folder_whose_app_is_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let agents = home.join("Library/LaunchAgents");
        let agent = |file: &str, label: &str, program: &str| {
            fs::create_dir_all(&agents).unwrap();
            fs::write(
                agents.join(file),
                format!(
                    "<plist version=\"1.0\"><dict><key>Label</key><string>{label}</string>\
                     <key>ProgramArguments</key><array><string>{program}</string></array>\
                     </dict></plist>"
                ),
            )
            .unwrap();
        };
        agent("recorder.plist", "recorder", "/Applications/Recorder.app/Contents/MacOS/recorder");
        let runner = home.join(".runner/bin/run");
        agent("com.example.helper.plist", "com.example.helper", runner.to_str().unwrap());
        agent("org.example.sync.plist", "org.example.sync", "/usr/local/bin/sync");
        fs::write(agents.join("broken.plist"), "not a plist").unwrap();
        let apps = Apps::read(&[], &WalkOptions::default()).with_launch_agents(&home);

        let owner = |path: &str| {
            let owner = apps.owner(&home.join(path), &home)?;
            Some((owner.name.unwrap_or_default(), owner.bundle_id, owner.known_by))
        };
        assert_eq!(owner(".recorder"), Some(("recorder".into(), None, KnownBy::LaunchAgent)));
        let helper = Some("com.example.helper".to_string());
        assert_eq!(
            owner(".runner"),
            Some(("com.example.helper".into(), helper, KnownBy::LaunchAgent)),
            "it starts a program in there"
        );
        assert_eq!(owner(".sync"), None, "too common a name to say");
        assert_eq!(owner(".other"), None);
    }

    #[test]
    fn a_rule_with_several_apps_goes_by_the_path() {
        let catalog = Catalog::embedded().unwrap();
        let home = Path::new("/Users/alex");
        let id = |rule: &str, path: &str| {
            of_rule(catalog.get(rule).unwrap(), &home.join(path), home).bundle_id
        };
        let is = |id: &str| Some(id.to_string());
        assert_eq!(id("user.app_caches", "Library/Caches/notion.id"), is("notion.id"));
        let firefox = "Library/Caches/Firefox/Profiles/x/cache2";
        assert_eq!(id("browser.firefox.cache", firefox), None, "one of two");
        let derived = "Library/Developer/Xcode/DerivedData/App";
        assert_eq!(id("xcode.derived_data", derived), is("com.apple.dt.Xcode"));
        assert_eq!(id("npm.cache", ".npm/_cacache"), None);
    }
}
