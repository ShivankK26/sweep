//! Which installed apps have a newer version.
//!
//! Undust only tells. It downloads and installs nothing; the user gets the page of the
//! app, its place in the App Store, or the command for Homebrew.
//!
//! [`report`] works offline, with the answers of the last check. [`check`] is the only
//! part that needs the network, and gets it passed in, so nothing here can go online by
//! itself. What leaves the Mac:
//!
//! * for apps from the App Store, their bundle id, to Apple,
//! * for apps with an update feed, a plain request for that feed, as the app itself
//!   makes it, to its developer,
//! * a request for Homebrew's list of all apps, which says nothing about this Mac.

mod appcast;
mod cask;
mod store;
pub(crate) mod version;

use std::{
    collections::BTreeMap,
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

use serde::{Deserialize, Serialize};

use self::{
    cask::{Cask, Casks},
    version::{is_newer, is_version},
};
use crate::{
    audit::plist::{MAX_CONFIG, read},
    disk,
    journal::{FOLDER, now_unix_ms},
    network::{Fetch, FetchError, is_public_https},
    uninstall::{AppList, Blocked, Gap, apps::info},
};

/// The answers of the last check, next to the journal.
const FILE: &str = "updates.json";
const CACHE_VERSION: u32 = 1;
const MAX_CACHE: u64 = 16 << 20;
/// Some feeds contain the notes of every version ever.
const MAX_ANSWER: u64 = 16 << 20;
const THREADS: usize = 8;

/// Where an app says that its updates come from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "channel", content = "feed", rename_all = "snake_case")]
pub enum Channel {
    /// Made by Apple, and not from the App Store.
    Apple,
    AppStore,
    /// Many apps update themselves with Sparkle and name the address of their feed.
    Sparkle(String),
    /// It names an address that Undust does not use, mostly one without encryption.
    UnusableFeed(String),
    /// Homebrew may know more.
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Installed {
    pub path: PathBuf,
    pub name: String,
    pub bundle_id: Option<String>,
    /// What people see.
    pub version: Option<String>,
    /// What update feeds compare.
    pub build: Option<String>,
    #[serde(flatten)]
    pub channel: Channel,
}

impl Installed {
    fn all(list: &AppList) -> Vec<Self> {
        list.apps
            .iter()
            .map(|app| {
                let info = info(&app.path).unwrap_or_default();
                let text = |key: &str| {
                    let text = info.get(key)?.as_string()?.trim();
                    (!text.is_empty()).then(|| text.to_string())
                };
                let channel = if app.path.join("Contents/_MASReceipt/receipt").exists() {
                    Channel::AppStore
                } else if app.blocked == Some(Blocked::Apple) {
                    Channel::Apple
                } else {
                    match text("SUFeedURL") {
                        Some(feed) if is_public_https(&feed) => Channel::Sparkle(feed),
                        Some(feed) => Channel::UnusableFeed(feed),
                        None => Channel::Unknown,
                    }
                };
                Self {
                    path: app.path.clone(),
                    name: app.name.clone(),
                    bundle_id: app.bundle_id.clone(),
                    version: app.version.clone(),
                    build: text("CFBundleVersion"),
                    channel,
                }
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    AppStore,
    Sparkle,
    Homebrew,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::AppStore => "App Store",
            Self::Sparkle => "the app's own feed",
            Self::Homebrew => "Homebrew",
        }
    }
}

/// The newest version that somebody offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Latest {
    pub source: Source,
    pub version: String,
    /// Compared instead of `version` if both sides have one.
    pub build: Option<String>,
    /// A page about the app, always `https`. Not a download.
    pub page: Option<String>,
    /// Its number in the App Store.
    pub store_id: Option<u64>,
    /// Updates it. Only if Homebrew installed the app. Undust does not run it.
    pub command: Option<String>,
}

impl Latest {
    /// `None` if there is nothing to compare.
    fn is_newer_than(&self, app: &Installed) -> Option<bool> {
        if let (Some(new), Some(old)) = (&self.build, &app.build) {
            return Some(is_newer(new, old));
        }
        Some(is_newer(&self.version, app.version.as_ref()?))
    }

    /// As people should see it next to the installed one: "1.2" is not newer than "1.2".
    fn told_apart_from(mut self, app: &Installed) -> Self {
        if let Some(build) = &self.build
            && Some(&self.version) == app.version.as_ref()
        {
            self.version = format!("{} ({build})", self.version);
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", content = "detail", rename_all = "snake_case")]
pub enum Status {
    Available(Latest),
    UpToDate(Latest),
    /// Nobody could say, and why.
    Unknown(String),
    /// Since it was installed, nobody asked.
    NotChecked,
    /// It comes with macOS or from Apple, which updates it. Not from the App Store.
    MadeByApple,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AppUpdate {
    #[serde(flatten)]
    pub app: Installed,
    #[serde(flatten)]
    pub status: Status,
}

#[derive(Clone, Debug, Serialize)]
pub struct UpdateReport {
    /// `None` if Undust never went online.
    pub checked_at_unix_ms: Option<u64>,
    /// By name.
    pub apps: Vec<AppUpdate>,
    /// Problems that are about more than one app.
    pub problems: Vec<String>,
    /// Places where apps may be that Undust could not look into.
    pub gaps: Vec<Gap>,
}

impl UpdateReport {
    pub fn available(&self) -> impl Iterator<Item = (&Installed, &Latest)> {
        self.apps.iter().filter_map(|update| match &update.status {
            Status::Available(latest) => Some((&update.app, latest)),
            _ => None,
        })
    }
}

/// Where to look. Tests use folders of their own.
#[derive(Clone, Debug)]
pub struct UpdatePlaces {
    /// Free of symbolic links, like [`crate::PathGuard::home`].
    pub home: PathBuf,
    /// Holds `System`.
    pub system: PathBuf,
    pub caskrooms: Vec<PathBuf>,
}

impl UpdatePlaces {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.into(),
            system: "/".into(),
            caskrooms: cask::CASKROOMS.map(PathBuf::from).to_vec(),
        }
    }

    /// The version of macOS, like `26.1`.
    fn macos(&self) -> Option<String> {
        let file = self.system.join("System/Library/CoreServices/SystemVersion.plist");
        let info = read(&file, MAX_CONFIG).ok()?;
        let version = info.as_dictionary()?.get("ProductVersion")?.as_string()?;
        is_version(version).then(|| version.to_string())
    }
}

/// What a check found out about one app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Answer {
    Latest(Latest),
    Unknown(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Cached {
    /// Another app may have taken the place of this one.
    bundle_id: Option<String>,
    answer: Answer,
}

/// The versions are compared again each time, so an app that was updated since is up to
/// date without another check.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Cache {
    v: u32,
    checked_at_unix_ms: u64,
    /// By path.
    apps: BTreeMap<String, Cached>,
    problems: Vec<String>,
}

impl Cache {
    /// `None` if there is none that this version understands. It is only a copy, so that
    /// is no error.
    fn load(home: &Path) -> Option<Self> {
        let path = home.join(FOLDER).join(FILE);
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > MAX_CACHE {
            return None;
        }
        let mut cache: Self = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        for cached in cache.apps.values_mut() {
            // Goes to a browser or a shell, whoever wrote the file.
            if let Answer::Latest(latest) = &mut cached.answer {
                latest.page.take_if(|page| !appcast::is_page(page));
                latest.command.take_if(|command| {
                    !command.strip_prefix("brew upgrade --cask ").is_some_and(cask::is_token)
                });
            }
        }
        (cache.v == CACHE_VERSION).then_some(cache)
    }

    fn save(&self, home: &Path) -> io::Result<()> {
        // With sudo the folder would belong to root, and the journal could not use it.
        if fs::metadata(home)?.uid() != rustix::process::geteuid().as_raw() {
            return Err(io::Error::other("the home folder belongs to another user"));
        }
        disk::save_note(&home.join(FOLDER), FILE, &serde_json::to_vec(self)?)
    }
}

/// All apps with what the last check found. Does not go online.
pub fn report(places: &UpdatePlaces, list: &AppList) -> UpdateReport {
    combine(Installed::all(list), Cache::load(&places.home), list)
}

/// Asks for the newest versions and remembers the answers.
pub fn check(places: &UpdatePlaces, list: &AppList, network: &dyn Fetch) -> UpdateReport {
    let macos = places.macos();
    let macos = macos.as_deref();
    let installed = Installed::all(list);
    let asked: Vec<&Installed> =
        installed.iter().filter(|app| app.channel != Channel::Apple).collect();

    let mut problems = Vec::new();
    let others: Vec<&Installed> =
        asked.iter().copied().filter(|app| app.channel != Channel::AppStore).collect();
    let casks = if others.is_empty() {
        Casks::default()
    } else {
        let tokens = cask::installed_tokens(&places.caskrooms);
        let found = network.get(cask::LIST, cask::MAX_LIST).map_err(|e| e.to_string());
        let found = found.and_then(|list| {
            Casks::find(&list, &others, &tokens, macos)
                .map_err(|_| "it cannot be understood".to_string())
        });
        found.unwrap_or_else(|why| {
            problems.push(format!("Homebrew's list of apps is missing: {why}"));
            Casks::default()
        })
    };

    let next = AtomicUsize::new(0);
    let work = || {
        let mut answers = Vec::new();
        while let Some(app) = asked.get(next.fetch_add(1, Ordering::Relaxed)) {
            let answer = ask(app, casks.get(&app.path), network, macos);
            let cached = Cached { bundle_id: app.bundle_id.clone(), answer };
            answers.push((app.path.display().to_string(), cached));
        }
        answers
    };
    let apps = thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS.min(asked.len())).map(|_| scope.spawn(work)).collect();
        threads.into_iter().flat_map(|thread| thread.join().expect("no panic")).collect()
    });
    let mut cache = Cache { v: CACHE_VERSION, checked_at_unix_ms: now_unix_ms(), apps, problems };
    if let Err(e) = cache.save(&places.home) {
        // For this report only.
        cache.problems.push(format!("Undust could not save these answers for later: {e}"));
    }
    combine(installed, Some(cache), list)
}

fn combine(installed: Vec<Installed>, cache: Option<Cache>, list: &AppList) -> UpdateReport {
    let status = |app: &Installed| {
        if app.channel == Channel::Apple {
            return Status::MadeByApple;
        }
        let cached = cache.as_ref().and_then(|c| c.apps.get(&app.path.display().to_string()));
        match cached.filter(|cached| cached.bundle_id == app.bundle_id).map(|c| &c.answer) {
            None => Status::NotChecked,
            Some(Answer::Unknown(why)) => Status::Unknown(why.clone()),
            Some(Answer::Latest(latest)) => match latest.is_newer_than(app) {
                Some(true) => Status::Available(latest.clone().told_apart_from(app)),
                Some(false) => Status::UpToDate(latest.clone()),
                None => Status::Unknown("the app does not say which version it is".into()),
            },
        }
    };
    UpdateReport {
        apps: installed.into_iter().map(|app| AppUpdate { status: status(&app), app }).collect(),
        checked_at_unix_ms: cache.as_ref().map(|cache| cache.checked_at_unix_ms),
        problems: cache.map(|cache| cache.problems).unwrap_or_default(),
        gaps: list.gaps.clone(),
    }
}

/// Asks about one app, wherever its updates come from.
fn ask(app: &Installed, cask: Option<&Cask>, network: &dyn Fetch, macos: Option<&str>) -> Answer {
    let by_cask = |cask: &Cask| {
        Answer::Latest(Latest {
            source: Source::Homebrew,
            version: cask.version.clone(),
            build: None,
            page: cask.homepage.clone(),
            store_id: None,
            command: cask.upgrade_command(),
        })
    };
    // What Homebrew installed, Homebrew should update. Otherwise it loses track.
    if let Some(cask) = cask.filter(|cask| cask.is_managed) {
        return by_cask(cask);
    }
    let problem = match &app.channel {
        Channel::AppStore => return ask_store(app, network, macos),
        Channel::Sparkle(feed) => match ask_feed(feed, network, macos) {
            Ok(release) => {
                return Answer::Latest(Latest {
                    source: Source::Sparkle,
                    version: release.version.unwrap_or_else(|| release.build.clone()),
                    build: Some(release.build),
                    page: release.page.or_else(|| cask?.homepage.clone()),
                    store_id: None,
                    command: None,
                });
            }
            Err(why) => why,
        },
        Channel::UnusableFeed(_) => {
            "the address of its update feed is not encrypted or not public".into()
        }
        Channel::Apple | Channel::Unknown => {
            "it does not say where its updates are, and Homebrew does not know it".into()
        }
    };
    cask.map_or(Answer::Unknown(problem), by_cask)
}

fn ask_feed(
    feed: &str,
    network: &dyn Fetch,
    macos: Option<&str>,
) -> Result<appcast::Release, String> {
    let answer = network.get(feed, MAX_ANSWER);
    let answer = answer.map_err(|e: FetchError| format!("its update feed is missing: {e}"))?;
    appcast::newest(&answer, macos).map_err(|e| e.to_string())
}

fn ask_store(app: &Installed, network: &dyn Fetch, macos: Option<&str>) -> Answer {
    let id = app.bundle_id.as_deref().unwrap_or_default();
    let Some(question) = store::question(id) else {
        return Answer::Unknown("it has no proper bundle id to look it up with".into());
    };
    let answer = network.get(&question, MAX_ANSWER);
    let answer = answer.map_err(|e| format!("the App Store could not be asked: {e}"));
    match answer.and_then(|answer| store::read(&answer, id).map_err(|e| e.to_string())) {
        Err(why) => Answer::Unknown(why),
        Ok(found) => match (found.needs_macos, macos) {
            (Some(needs), Some(mac)) if is_newer(&needs, mac) => Answer::Unknown(format!(
                "the version in the App Store, {}, needs macOS {needs}",
                found.version
            )),
            _ => Answer::Latest(Latest {
                source: Source::AppStore,
                version: found.version,
                build: None,
                page: Some(format!("https://apps.apple.com/app/id{}", found.id)),
                store_id: Some(found.id),
                command: None,
            }),
        },
    }
}
