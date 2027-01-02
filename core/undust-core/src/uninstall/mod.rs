//! Uninstalling apps together with the files they leave behind.
//!
//! Finding is read-only. Every leftover says how sure Undust is and why, see
//! [`Confidence`]. Nothing is preselected: a leftover moves only if the user names it, because
//! every match is a conclusion Undust drew, and other cleaners have deleted the wrong folder
//! that way. Exact matches that no other app uses are marked as recommended.
//!
//! [`Uninstaller::plan`] decides and changes nothing; it is also the preview.
//! [`Uninstaller::run`] moves the app first and its leftovers after it, each one
//! through the same checks, path guard and journal as a cleanup. If the app has to
//! stay, so does everything else. One uninstall is one run in the journal, so
//! [`crate::undo()`] can put all of it back at once.
//!
//! What needs administrator rights is listed and never touched.

pub(crate) mod apps;
pub(crate) mod matcher;
mod registry;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::Serialize;

pub(crate) use self::apps::find_apps;
use self::matcher::{Claim, Entry, claim, entries, maker};
pub use self::{
    apps::{App, Blocked, Gap},
    matcher::{Confidence, Location},
    registry::{AppRegistry, SystemRegistry},
};
use crate::{
    Catalog, FullDiskAccess, GuardedPath, InUse, InUseProbe, PathGuard, ScanError, SkipReason,
    Tier,
    access::OffLimits,
    audit::SignatureProbe,
    disk::ItemId,
    guard::{fold, path_key},
    in_use::Activity,
    journal::{Journal, JournalError},
    lens::{Kept, trash::Limits},
    measure::Meter,
    mover::{Mover, Order, Stop},
    pattern::PathSet,
    trash::Trash,
    undo,
    walk::WalkOptions,
};

/// What the journal says instead of a rule, followed by the bundle id.
pub const RULE_PREFIX: &str = "uninstall:";

/// The user picks every app, but may be wrong about its files.
const TIER: Tier = Tier::CheckFirst;

/// Where to look.
#[derive(Clone, Debug)]
pub struct Places {
    pub applications: Vec<PathBuf>,
    /// Only listed, never changed.
    pub system_library: PathBuf,
}

impl Places {
    pub fn new(home: &Path) -> Self {
        Self {
            applications: vec!["/Applications".into(), home.join("Applications")],
            system_library: "/Library".into(),
        }
    }
}

pub struct Uninstaller<'a> {
    pub places: &'a Places,
    /// Tier 4 rules protect places from uninstalls too.
    pub catalog: &'a Catalog,
    pub guard: &'a PathGuard,
    pub probe: &'a dyn InUseProbe,
    pub trash: &'a dyn Trash,
    pub signatures: &'a (dyn SignatureProbe + Sync),
    pub registry: &'a dyn AppRegistry,
    /// Without it, places that need it are skipped and reported, as in a scan.
    pub full_disk_access: FullDiskAccess,
}

#[derive(Debug, thiserror::Error)]
pub enum UninstallError {
    #[error("no installed app is called '{0}'")]
    NoSuchApp(String),
    #[error("several apps are called '{name}': {}. Use the path", paths.join(", "))]
    Ambiguous { name: String, paths: Vec<String> },
    #[error("{0} was not found as a leftover, so Undust does not remove it")]
    NotALeftover(String),
    #[error("{path} has to stay: {why}")]
    Kept { path: String, why: String },
    #[error("{0}")]
    Refused(Refusal),
    #[error("nothing is selected")]
    NothingSelected,
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error(transparent)]
    Journal(#[from] JournalError),
}

/// Why an app cannot be uninstalled now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum Refusal {
    #[error("{0}")]
    Blocked(Blocked),
    #[error("it is running ({0}). Quit it first")]
    Running(String),
    #[error("cannot tell whether it is running: {0}")]
    Unknown(String),
    #[error("the app itself cannot be moved: {0}")]
    App(String),
}

#[derive(Clone, Debug, Serialize)]
pub struct AppList {
    pub apps: Vec<App>,
    pub gaps: Vec<Gap>,
}

impl AppList {
    /// By path, bundle id or name.
    pub fn find(&self, query: &str) -> Result<&App, UninstallError> {
        let wanted = path_key(Path::new(query)).ok();
        let same = |text: &str| fold(text) == fold(query);
        let found: Vec<&App> = self
            .apps
            .iter()
            .filter(|app| match &wanted {
                Some(wanted) => path_key(&app.path).is_ok_and(|key| key == *wanted),
                None => {
                    same(&app.name)
                        || same(&format!("{}.app", app.name))
                        || app.bundle_id.as_deref().is_some_and(same)
                }
            })
            .collect();
        match found.as_slice() {
            [app] => Ok(app),
            [] => Err(UninstallError::NoSuchApp(query.into())),
            _ => Err(UninstallError::Ambiguous {
                name: query.into(),
                paths: found.iter().map(|app| app.path.display().to_string()).collect(),
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Size {
    /// Blocks in use, like `du`.
    pub allocated_bytes: u64,
    /// What removing it gives back once the Trash is emptied.
    pub reclaimable_bytes: u64,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// Tells a run whether anything changed since the plan.
    #[serde(skip)]
    fingerprint: u64,
}

/// A file or folder that belongs, or may belong, to an app.
#[derive(Clone, Debug, Serialize)]
pub struct Leftover {
    pub path: PathBuf,
    pub location: Location,
    pub confidence: Confidence,
    /// Why Undust thinks that it belongs to the app.
    pub reason: String,
    /// Other apps on this Mac that may use it too.
    pub shared_with: Vec<String>,
    /// Why it has to stay.
    pub blocked: Option<String>,
    /// An exact match that no other app uses and nothing blocks. Only a hint for the list:
    /// it still moves only if the user names it.
    pub recommended: bool,
    #[serde(flatten)]
    pub size: Size,
}

#[derive(Clone, Debug, Serialize)]
pub struct Leftovers {
    pub app: App,
    pub app_size: Size,
    /// By location, the best match first.
    pub items: Vec<Leftover>,
    /// Places that could not be looked into.
    pub gaps: Vec<Gap>,
}

/// Files with the bundle id of an app that is not installed.
#[derive(Clone, Debug, Serialize)]
pub struct Orphan {
    pub bundle_id: String,
    /// Never recommended.
    pub items: Vec<Leftover>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Orphans {
    /// The largest first.
    pub orphans: Vec<Orphan>,
    pub gaps: Vec<Gap>,
}

/// What to remove apart from the app itself.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    /// Leftovers that the user picked. Each one has to be a leftover that Undust found itself.
    pub paths: Vec<PathBuf>,
}

/// A checked list of moves. Only [`Uninstaller`] can make one.
#[derive(Clone, Debug, Serialize)]
pub struct UninstallPlan {
    /// `None` when it is about apps that are gone already.
    pub app: Option<App>,
    /// Set if [`Uninstaller::run`] would refuse this now.
    pub refusal: Option<Refusal>,
    /// Where the items would go.
    pub trash_folder: String,
    /// The app comes first.
    moves: Vec<PlannedMove>,
    /// Leftovers that stay: not selected, or not removable.
    pub kept: Vec<Leftover>,
    pub gaps: Vec<Gap>,
}

impl UninstallPlan {
    pub fn moves(&self) -> &[PlannedMove] {
        &self.moves
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PlannedMove {
    path: GuardedPath,
    /// `None` for the app itself.
    pub location: Option<Location>,
    #[serde(flatten)]
    pub size: Size,
    rule_id: String,
}

impl PlannedMove {
    pub fn path(&self) -> &GuardedPath {
        &self.path
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct UninstallReport {
    /// For undoing everything in this report.
    pub run_id: String,
    pub moved: Vec<MovedItem>,
    pub skipped: Vec<SkippedItem>,
    /// Why Undust stopped before the end of the plan.
    pub stopped: Option<String>,
}

impl UninstallReport {
    /// Whether everything that was planned is in the Trash.
    pub fn is_ok(&self) -> bool {
        self.stopped.is_none() && self.skipped.is_empty()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct MovedItem {
    /// For undoing only this.
    pub id: String,
    pub original_path: String,
    pub trashed_path: String,
    /// Comes back once the Trash is emptied, not now.
    pub reclaimable_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SkippedItem {
    pub path: String,
    #[serde(flatten)]
    pub reason: SkipReason,
}

/// All installed apps. Without sizes, because those take a while.
pub fn installed_apps(
    places: &Places,
    guard: &PathGuard,
    signatures: &(dyn SignatureProbe + Sync),
) -> AppList {
    let (apps, gaps) = apps::installed(&places.applications, guard, signatures);
    AppList { apps, gaps }
}

impl Uninstaller<'_> {
    /// See [`installed_apps`].
    pub fn apps(&self) -> AppList {
        installed_apps(self.places, self.guard, self.signatures)
    }

    /// Everything that belongs, or may belong, to `app`. Apple's apps have none,
    /// because Undust does not even look.
    pub fn leftovers(&self, all: &AppList, app: &App) -> Result<Leftovers, UninstallError> {
        let mut meter = self.meter();
        let app_size = measure(&mut meter, &app.path);
        if app.blocked == Some(Blocked::Apple) {
            let app = app.clone();
            return Ok(Leftovers { app, app_size, items: Vec::new(), gaps: Vec::new() });
        }
        let (entries, mut gaps) = self.entries();
        gaps.extend(all.gaps.iter().cloned());
        let limits = self.limits()?;
        let copies = self.elsewhere(all, app.bundle_id.as_deref());
        let mut items = Vec::new();
        for entry in &entries {
            let Some(claim) = claim(app, entry) else { continue };
            let Some(mut shared_with) = others(all, app, entry, &claim) else { continue };
            if claim.confidence < Confidence::NameOnly {
                shared_with.extend(copies.iter().map(|path| path.display().to_string()));
            }
            items.push(self.leftover(&mut meter, &limits, entry, claim, shared_with));
        }
        sort(&mut items);
        Ok(Leftovers { app: app.clone(), app_size, items, gaps })
    }

    /// Files of apps that are gone. Only by bundle id, never by name.
    pub fn orphans(&self, all: &AppList) -> Result<Orphans, UninstallError> {
        let (entries, mut gaps) = self.entries();
        gaps.extend(all.gaps.iter().cloned());
        let limits = self.limits()?;
        let mut meter = self.meter();
        let mut found: BTreeMap<String, Vec<Leftover>> = BTreeMap::new();
        for entry in &entries {
            let Some((id, confidence)) = entry.bundle_id() else { continue };
            let owned = all.apps.iter().any(|app| {
                claim(app, entry).is_some()
                    || app.bundle_id.as_deref().is_some_and(|theirs| matcher::is_below(theirs, id))
            });
            if owned || !self.registry.find(id).is_empty() {
                continue;
            }
            let mut reason = format!("No installed app has the bundle id {id}.");
            let relatives = relatives(all, id);
            if !relatives.is_empty() {
                reason += " Other apps of the same developer are installed and may use it.";
            }
            if confidence == Confidence::Related {
                reason += " Apps can share a group container.";
            }
            let claim = Claim::new(confidence, reason);
            let leftover = self.leftover(&mut meter, &limits, entry, claim, relatives);
            found
                .entry(id.to_ascii_lowercase())
                .or_default()
                .push(Leftover { recommended: false, ..leftover });
        }
        let mut orphans: Vec<Orphan> = found
            .into_iter()
            .map(|(bundle_id, mut items)| {
                sort(&mut items);
                Orphan { bundle_id, items }
            })
            .collect();
        let size = |o: &Orphan| o.items.iter().map(|i| i.size.reclaimable_bytes).sum::<u64>();
        orphans.sort_by_cached_key(|orphan| std::cmp::Reverse(size(orphan)));
        Ok(Orphans { orphans, gaps })
    }

    fn entries(&self) -> (Vec<Entry>, Vec<Gap>) {
        let library = self.guard.home().join("Library");
        entries(&library, &self.places.system_library, &self.off_limits())
    }

    fn off_limits(&self) -> OffLimits {
        OffLimits::new(self.full_disk_access, self.guard.home())
    }

    fn meter(&self) -> Meter {
        Meter::new(WalkOptions { off_limits: self.off_limits(), ..WalkOptions::default() })
    }

    /// Copies of an app that are not in `all`.
    fn elsewhere(&self, all: &AppList, id: Option<&str>) -> Vec<PathBuf> {
        let mut paths = id.map(|id| self.registry.find(id)).unwrap_or_default();
        paths.retain(|path| {
            let key = path_key(path).ok();
            !all.apps.iter().any(|app| path_key(&app.path).ok() == key)
        });
        paths
    }

    /// The same limits as for what the user picks in Space Lens.
    fn limits(&self) -> Result<Limits<'_>, UninstallError> {
        Ok(Limits::new(self.guard, self.catalog, &self.off_limits())?)
    }

    fn leftover(
        &self,
        meter: &mut Meter,
        limits: &Limits,
        entry: &Entry,
        claim: Claim,
        shared_with: Vec<String>,
    ) -> Leftover {
        let size = measure(meter, &entry.path);
        let blocked = why_kept(entry, limits, &size);
        Leftover {
            path: entry.path.clone(),
            location: entry.location,
            confidence: claim.confidence,
            recommended: claim.confidence == Confidence::Exact
                && shared_with.is_empty()
                && blocked.is_none(),
            reason: claim.reason,
            shared_with,
            blocked,
            size,
        }
    }

    /// Decides what would move. Reads only. Fails if a selected path is not a
    /// leftover of the app or has to stay.
    pub fn plan(
        &self,
        all: &AppList,
        app: &App,
        selection: &Selection,
    ) -> Result<UninstallPlan, UninstallError> {
        let found = self.leftovers(all, app)?;
        let rule_id = format!("{RULE_PREFIX}{}", app.bundle_id.as_ref().unwrap_or(&app.name));
        let mut plan = UninstallPlan {
            app: Some(found.app),
            refusal: self.refusal(app, &found.app_size),
            trash_folder: self.trash.folder().display().to_string(),
            moves: Vec::new(),
            kept: Vec::new(),
            gaps: found.gaps,
        };
        match self.guard.admit(&app.path) {
            Ok(path) => {
                let (size, rule_id) = (found.app_size, rule_id.clone());
                plan.moves.push(PlannedMove { path, location: None, size, rule_id });
            }
            // Its leftovers must not go without it.
            Err(why) => {
                plan.refusal.get_or_insert(Refusal::App(why.to_string()));
            }
        }
        let items = found.items.into_iter().map(|item| (rule_id.clone(), item));
        self.select(items, selection, plan)
    }

    /// Like [`Uninstaller::plan`], for files of apps that are gone.
    pub fn plan_orphans(
        &self,
        all: &AppList,
        paths: &[PathBuf],
    ) -> Result<UninstallPlan, UninstallError> {
        let found = self.orphans(all)?;
        let plan = UninstallPlan {
            app: None,
            refusal: None,
            trash_folder: self.trash.folder().display().to_string(),
            moves: Vec::new(),
            kept: Vec::new(),
            gaps: found.gaps,
        };
        let items = found.orphans.into_iter().flat_map(|orphan| {
            let rule_id = format!("{RULE_PREFIX}{}", orphan.bundle_id);
            orphan.items.into_iter().map(move |item| (rule_id.clone(), item))
        });
        self.select(items, &Selection { paths: paths.to_vec() }, plan)
    }

    fn select(
        &self,
        items: impl Iterator<Item = (String, Leftover)>,
        selection: &Selection,
        mut plan: UninstallPlan,
    ) -> Result<UninstallPlan, UninstallError> {
        let mut wanted: Vec<(Option<Vec<String>>, &PathBuf)> =
            selection.paths.iter().map(|path| (path_key(path).ok(), path)).collect();
        for (rule_id, item) in items {
            let key = path_key(&item.path).ok();
            let named = wanted.iter().any(|(wanted, _)| wanted.is_some() && *wanted == key);
            wanted.retain(|(wanted, _)| wanted.is_none() || *wanted != key);
            if !named {
                plan.kept.push(item);
                continue;
            }
            let kept = |why| UninstallError::Kept { path: item.path.display().to_string(), why };
            if let Some(why) = &item.blocked {
                return Err(kept(why.clone()));
            }
            let path = self.guard.admit(&item.path).map_err(|why| kept(why.to_string()))?;
            let location = Some(item.location);
            plan.moves.push(PlannedMove { path, location, size: item.size, rule_id });
        }
        match wanted.first() {
            Some((_, path)) => Err(UninstallError::NotALeftover(path.display().to_string())),
            None => Ok(plan),
        }
    }

    fn refusal(&self, app: &App, size: &Size) -> Option<Refusal> {
        if let Some(blocked) = &app.blocked {
            return Some(Refusal::Blocked(blocked.clone()));
        }
        if !size.complete {
            return Some(Refusal::App(SkipReason::Incomplete.to_string()));
        }
        self.check_not_running(app).err()
    }

    /// Not knowing counts as running. So does an app of the same name in another
    /// place: it may use the same files, and macOS starts downloaded apps from a
    /// temporary folder.
    fn check_not_running(&self, app: &App) -> Result<(), Refusal> {
        let programs =
            self.probe.running_programs().map_err(|e| Refusal::Unknown(e.to_string()))?;
        let bundle = app.path.file_name().map(|name| fold(&name.to_string_lossy()));
        let running = programs.iter().find(|program| {
            program.iter().any(|part| Some(fold(&part.to_string_lossy())) == bundle)
        });
        match running {
            Some(program) => Err(Refusal::Running(program.display().to_string())),
            None => Ok(()),
        }
    }

    /// Moves everything in the plan to the Trash, the app first. If the app cannot
    /// be moved, nothing is.
    ///
    /// Finishes the records of an interrupted cleanup first.
    pub fn run(
        &self,
        plan: &UninstallPlan,
        journal: &mut Journal,
    ) -> Result<UninstallReport, UninstallError> {
        if let Some(refusal) = &plan.refusal {
            return Err(UninstallError::Refused(refusal.clone()));
        }
        if plan.moves.is_empty() {
            return Err(UninstallError::NothingSelected);
        }
        undo::recover(self.trash, journal)?;
        let mut report = UninstallReport {
            run_id: journal.new_run(),
            moved: Vec::new(),
            skipped: Vec::new(),
            stopped: None,
        };
        let limits = self.limits()?;
        let mut activity = Activity::new(self.probe);
        for planned in &plan.moves {
            match self.move_one(plan, planned, &limits, &report.run_id, journal, &mut activity) {
                Ok(moved) => report.moved.push(moved),
                Err(Stop::Item(reason)) => {
                    if planned.location.is_none() {
                        report.stopped =
                            Some(format!("The app stays, and so do its files: {reason}"));
                    }
                    report.skipped.push(SkippedItem { path: planned.path.to_string(), reason });
                }
                // Without a journal there is no undo, so nothing else may move.
                Err(Stop::Everything(e)) => {
                    report.stopped = Some(format!(
                        "{e}. If an item was being moved, the next cleanup or undo finds it again"
                    ));
                }
            }
            if report.stopped.is_some() {
                break;
            }
        }
        Ok(report)
    }

    fn move_one(
        &self,
        plan: &UninstallPlan,
        planned: &PlannedMove,
        limits: &Limits,
        run_id: &str,
        journal: &mut Journal,
        activity: &mut Activity,
    ) -> Result<MovedItem, Stop> {
        let path = planned.path.as_path();
        limits.check(path).map_err(|kept| match kept {
            Kept::NeedsAdmin => SkipReason::NeedsAdmin,
            Kept::Rule(app) => SkipReason::NeverTouch(format!("data of {app}")),
            Kept::Guard(why) => SkipReason::Guard(why),
            other => SkipReason::Guard(other.to_string()),
        })?;
        // Taken before looking inside, so a swap during the look is noticed.
        let id = ItemId::at(path).map_err(|_| SkipReason::Changed)?;
        let now = measure(&mut self.meter(), path);
        if !now.complete {
            return Err(SkipReason::Incomplete.into());
        }
        if now.fingerprint != planned.size.fingerprint {
            return Err(SkipReason::Changed.into());
        }
        if let Some(app) = &plan.app {
            self.check_not_running(app).map_err(|why| SkipReason::InUse(why.to_string()))?;
        }
        match activity.check_open(&[path]) {
            InUse::No | InUse::NotApplicable => {}
            InUse::Yes { evidence } => return Err(SkipReason::InUse(evidence).into()),
            InUse::Unknown { reason } => return Err(SkipReason::InUseUnknown(reason).into()),
        }
        let mut mover = Mover { guard: self.guard, trash: self.trash, journal, run_id };
        let done = mover.run(&Order {
            path,
            pick: None,
            id,
            allocated_bytes: planned.size.allocated_bytes,
            rule_id: &planned.rule_id,
            tier: TIER,
        })?;
        Ok(MovedItem {
            id: done.id,
            original_path: done.original_path,
            trashed_path: done.trashed_path,
            reclaimable_bytes: planned.size.reclaimable_bytes,
        })
    }
}

fn why_kept(entry: &Entry, limits: &Limits, size: &Size) -> Option<String> {
    let because = |why: Kept| format!("Undust leaves it: {why}.");
    if entry.location.is_system_wide() {
        return Some(
            "It is for everyone who uses this Mac, so removing it needs administrator rights. \
             Undust only lists it."
                .into(),
        );
    }
    match limits.check(&entry.path) {
        Err(why) => Some(because(why)),
        Ok(_) => (!size.complete).then(|| because(Kept::Incomplete)),
    }
}

/// The other apps with an equal claim. `None` if one of them has a better one.
fn others(all: &AppList, app: &App, entry: &Entry, ours: &Claim) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for other in all.apps.iter().filter(|other| other.path != app.path) {
        let Some(theirs) = claim(other, entry) else { continue };
        if theirs.beats(ours) {
            return None;
        }
        if theirs.equals(ours) {
            names.push(if other.name == app.name {
                other.path.display().to_string()
            } else {
                other.name.clone()
            });
        }
    }
    Some(names)
}

/// Installed apps whose id begins like `id` does.
fn relatives(all: &AppList, id: &str) -> Vec<String> {
    let Some(ours) = maker(id) else { return Vec::new() };
    let same = |app: &&App| app.bundle_id.as_deref().and_then(maker).as_ref() == Some(&ours);
    all.apps.iter().filter(same).map(|app| app.name.clone()).collect()
}

fn sort(items: &mut [Leftover]) {
    items.sort_by(|a, b| {
        (a.location, a.confidence, &a.path).cmp(&(b.location, b.confidence, &b.path))
    });
}

/// What an app occupies, without its leftovers.
pub fn app_size(app: &Path) -> Size {
    measure(&mut Meter::default(), app)
}

fn measure(meter: &mut Meter, path: &Path) -> Size {
    let m = meter.measure(path, &PathSet::default()).expect("nobody has the token to cancel this");
    Size {
        allocated_bytes: m.allocated,
        reclaimable_bytes: m.reclaimable,
        complete: m.gaps.is_empty(),
        fingerprint: m.fingerprint,
    }
}
