//! Traces of what the user did, and moving a single one of them to the Trash.

use std::{
    env,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{
    Catalog, CleanReport, Cleaner, InUseProbe, ScanError, ScanOptions, SkipReason,
    access::OffLimits,
    browsers::{self, BrowserPlaces, ProfileAccess},
    clean::Skipped,
    database,
    in_use::Activity,
    journal::{Journal, JournalError},
    lens::trash::Limits,
    measure::Meter,
    mover::Stop,
    pattern::PathSet,
    scan::{Finding, Item, scan},
    undo,
    walk::WalkOptions,
};

/// The rules for the traces that Undust can move, and whose they are. All are tier 3.
const RULES: [(&str, TraceKind, &str); 4] = [
    ("privacy.download_history", TraceKind::Downloads, "macOS"),
    ("privacy.zsh_history", TraceKind::ShellHistory, "zsh"),
    ("privacy.bash_history", TraceKind::ShellHistory, "bash"),
    ("privacy.fish_history", TraceKind::ShellHistory, "fish"),
];

const MACOS_KEEPS: &str = "macOS manages this folder itself";
const BROWSER_KEEPS: &str = "browser profiles are protected, and only the browser can remove this \
                             without damage";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceKind {
    Downloads,
    ShellHistory,
    Thumbnails,
    BrowserHistory,
    BrowserCookies,
}

impl TraceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Downloads => "Download history",
            Self::ShellHistory => "Shell history",
            Self::Thumbnails => "Quick Look thumbnails",
            Self::BrowserHistory => "Browser history",
            Self::BrowserCookies => "Browser cookies",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Trace {
    /// For [`Cleaner::plan_trace`]. The same in the next report.
    pub id: String,
    pub kind: TraceKind,
    /// What it belongs to, such as "zsh" or "Chrome, Work".
    pub name: String,
    pub path: PathBuf,
    pub explanation: String,
    pub warning: Option<String>,
    /// What is in it, if Undust can tell without showing it.
    pub contents: Option<String>,
    /// `None` when Undust could not or did not look.
    pub bytes: Option<u64>,
    /// Why there is no size.
    pub problem: Option<String>,
    /// Why Undust does not move it. `None` if it can, when the user asks for it.
    pub kept_because: Option<String>,
    /// How the user can remove it without Undust.
    pub instead: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TraceReport {
    pub traces: Vec<Trace>,
    /// `false` if the browsers are missing because the user did not agree.
    pub browsers_checked: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum TraceError {
    /// Also for the path of something: only ids from Undust's list count.
    #[error("there is no '{0}' in the list")]
    NoSuchTrace(String),
    #[error("Undust leaves it alone: {0}")]
    Kept(String),
    #[error(transparent)]
    Skipped(#[from] SkipReason),
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error(transparent)]
    Journal(#[from] JournalError),
}

/// One checked move. Only [`Cleaner::plan_trace`] can make one.
#[derive(Clone, Debug, Serialize)]
pub struct TracePlan {
    /// Where it would go.
    pub trash_folder: String,
    pub trace: Trace,
    rule_id: String,
    item: Item,
    #[serde(skip)]
    off_limits: OffLimits,
}

impl TracePlan {
    pub fn path(&self) -> &Path {
        self.item.path.as_path()
    }

    pub fn reclaimable_bytes(&self) -> u64 {
        self.item.reclaimable_bytes
    }
}

/// Finds traces. Reads only.
pub struct TraceScan<'a> {
    pub catalog: &'a Catalog,
    /// Its root is the home folder.
    pub options: &'a ScanOptions,
    pub probe: &'a dyn InUseProbe,
    pub browsers: ProfileAccess,
}

impl TraceScan<'_> {
    pub fn run(&self) -> Result<TraceReport, ScanError> {
        let mut traces: Vec<Trace> =
            by_rule(self.catalog, self.options, self.probe)?.into_iter().map(|t| t.0).collect();
        let home = std::fs::canonicalize(&self.options.root)
            .map_err(|source| ScanError::Root { root: self.options.root.clone(), source })?;
        traces.extend(self.thumbnails(&home));
        traces.extend(self.browsers(&home));
        traces.sort_by(|a, b| (a.kind, &a.name, &a.path).cmp(&(b.kind, &b.name, &b.path)));
        Ok(TraceReport { traces, browsers_checked: self.browsers == ProfileAccess::Allowed })
    }

    /// macOS deletes and creates these by itself.
    fn thumbnails(&self, home: &Path) -> Vec<Trace> {
        const NAME: &str = "com.apple.QuickLook.thumbnailcache";
        let off_limits = OffLimits::new(self.options.full_disk_access, home);
        let mut places = Vec::new();
        // `/var/folders/<...>/T` has the cache folder of the user next to it.
        let temporary = env::temp_dir();
        if temporary.file_name().is_some_and(|name| name == "T")
            && let Some(folder) = temporary.parent()
        {
            places.push(folder.join("C").join(NAME));
        }
        // Newer versions of macOS.
        places.push(
            home.join("Library/Containers/com.apple.quicklook.ThumbnailsAgent/Data/Library/Caches")
                .join(NAME),
        );
        let mut found = Vec::new();
        for (i, path) in places.into_iter().enumerate() {
            let private = off_limits.covering(&path).is_some();
            // Whether it exists behind a closed door is unknown, and there it is only worth
            // a line on a Mac.
            if (private && !cfg!(target_os = "macos"))
                || (!private && path.symlink_metadata().is_err())
            {
                continue;
            }
            let mut trace = Trace {
                id: format!("thumbnails:{i}"),
                kind: TraceKind::Thumbnails,
                name: "Quick Look".into(),
                explanation: "Small pictures of files you looked at in Finder. They can show what \
                              was in files that are gone, or on disks that are not connected."
                    .into(),
                warning: None,
                contents: None,
                bytes: None,
                problem: private.then(|| "needs Full Disk Access".into()),
                kept_because: Some(MACOS_KEEPS.into()),
                instead: Some("In Terminal, run: qlmanage -r cache".into()),
                path,
            };
            if !private {
                trace.measure(&off_limits);
            }
            found.push(trace);
        }
        found
    }

    fn browsers(&self, home: &Path) -> Vec<Trace> {
        // The apps matter only for the extensions of Safari.
        let places = BrowserPlaces::new(home, Vec::new(), self.options.full_disk_access);
        let found = browsers::traces(&places, self.browsers, self.probe);
        found
            .into_iter()
            .map(|trace| {
                let (kind, explanation) = match trace.kind {
                    browsers::TraceKind::History => (
                        TraceKind::BrowserHistory,
                        "The pages you opened. In Firefox, your bookmarks are in the same file.",
                    ),
                    browsers::TraceKind::Cookies => (
                        TraceKind::BrowserCookies,
                        "What websites use to recognise you. Without them you are signed out \
                         everywhere.",
                    ),
                };
                Trace {
                    id: format!("browser:{}", trace.path.display()),
                    kind,
                    name: match trace.profile {
                        Some(profile) => format!("{}, {profile}", trace.browser),
                        None => trace.browser.into(),
                    },
                    path: trace.path,
                    explanation: explanation.into(),
                    warning: None,
                    contents: None,
                    bytes: trace.bytes,
                    problem: trace.problem,
                    kept_because: Some(BROWSER_KEEPS.into()),
                    instead: Some(trace.instead),
                }
            })
            .collect()
    }
}

impl Trace {
    fn measure(&mut self, off_limits: &OffLimits) {
        let walk = WalkOptions { off_limits: off_limits.clone(), ..WalkOptions::default() };
        match Meter::new(walk).measure(&self.path, &PathSet::default()) {
            Ok(size) if size.gaps.is_empty() => self.bytes = Some(size.allocated),
            _ => self.problem = Some("parts of it could not be read".into()),
        }
    }
}

/// What the rules find, with the item for a move.
fn by_rule(
    catalog: &Catalog,
    options: &ScanOptions,
    probe: &dyn InUseProbe,
) -> Result<Vec<(Trace, String, Item)>, ScanError> {
    let catalog = catalog.clone().filtered(|rule| RULES.iter().any(|(id, ..)| *id == rule.id));
    let report = scan(&catalog, options, probe)?;
    let mut found = Vec::new();
    for finding in &report.findings {
        let Some((_, kind, name)) = RULES.iter().find(|(id, ..)| *id == finding.rule_id) else {
            continue;
        };
        for item in &finding.items {
            found.push((trace(finding, *kind, name, item), finding.rule_id.clone(), item.clone()));
        }
    }
    Ok(found)
}

fn trace(finding: &Finding, kind: TraceKind, name: &str, item: &Item) -> Trace {
    let path = item.path.as_path();
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    Trace {
        id: format!("{}:{file}", finding.rule_id),
        kind,
        name: name.into(),
        path: path.into(),
        explanation: finding.explanation.clone(),
        warning: finding.warning.clone(),
        contents: (kind == TraceKind::Downloads).then(|| downloads(path)).flatten(),
        bytes: Some(item.allocated_bytes),
        problem: (!item.complete).then(|| "parts of it could not be read".into()),
        kept_because: None,
        instead: None,
    }
}

/// How many downloads macOS remembers. Never which.
fn downloads(path: &Path) -> Option<String> {
    let database = database::open(path).ok()?;
    let count: i64 =
        database.query_row("SELECT count(*) FROM LSQuarantineEvent", [], |row| row.get(0)).ok()?;
    Some(if count == 1 { "1 download".into() } else { format!("{count} downloads") })
}

impl Cleaner<'_> {
    /// Checks the one trace that the user picked. Changes nothing. Looks for it again, so
    /// nothing but what Undust lists can be named.
    ///
    /// The catalog of this cleaner has to be the whole one.
    pub fn plan_trace(&self, id: &str, options: &ScanOptions) -> Result<TracePlan, TraceError> {
        let options = ScanOptions { root: self.guard.home().into(), ..options.clone() };
        let found = by_rule(self.catalog, &options, self.probe)?;
        let Some((trace, rule_id, item)) = found.into_iter().find(|(trace, ..)| trace.id == id)
        else {
            // Those are on the list, but not for this.
            return Err(match id.split_once(':') {
                Some(("browser", _)) => TraceError::Kept(BROWSER_KEEPS.into()),
                Some(("thumbnails", _)) => TraceError::Kept(MACOS_KEEPS.into()),
                _ => TraceError::NoSuchTrace(id.into()),
            });
        };
        let plan = TracePlan {
            trash_folder: self.trash.folder().display().to_string(),
            trace,
            rule_id,
            item,
            off_limits: OffLimits::new(options.full_disk_access, self.guard.home()),
        };
        self.check_trace(&plan, &mut Activity::new(self.probe))?;
        Ok(plan)
    }

    /// Moves the planned trace to the Trash, after checking everything again.
    ///
    /// Finishes the records of an interrupted cleanup first.
    pub fn trash_trace(
        &self,
        plan: &TracePlan,
        journal: &mut Journal,
    ) -> Result<CleanReport, JournalError> {
        undo::recover(self.trash, journal)?;
        let mut report = CleanReport {
            run_id: journal.new_run(),
            moved: Vec::new(),
            ran: Vec::new(),
            skipped: Vec::new(),
            stopped: None,
        };
        let mut activity = Activity::new(self.probe);
        let moved = self.check_trace(plan, &mut activity).map_err(Stop::Item).and_then(|rule| {
            let tier = rule.effective_tier();
            self.move_item(rule, tier, &plan.item, &report.run_id, journal, &mut activity)
        });
        match moved {
            Ok(moved) => report.moved.push(moved),
            Err(Stop::Item(reason)) => report.skipped.push(Skipped {
                rule_id: plan.rule_id.clone(),
                tier: crate::Tier::Personal,
                path: Some(plan.item.path.to_string()),
                reclaimable_bytes: Some(plan.item.reclaimable_bytes),
                reason,
            }),
            Err(Stop::Everything(e)) => {
                report.stopped = Some(format!(
                    "{e}. If it was being moved, the next cleanup or undo finds it again"
                ));
            }
        }
        Ok(report)
    }

    /// The path guard, what tier 4 rules keep, the user's rights, and that it is not in
    /// use. [`Cleaner::move_item`] checks the rest.
    fn check_trace(
        &self,
        plan: &TracePlan,
        activity: &mut Activity,
    ) -> Result<&crate::Rule, SkipReason> {
        let rule = self.catalog.get(&plan.rule_id).ok_or(SkipReason::ReviewOnly)?;
        let limits = Limits::new(self.guard, self.catalog, &plan.off_limits)
            .map_err(|e| SkipReason::Failed(e.to_string()))?;
        limits.check(plan.item.path.as_path())?;
        if !plan.item.complete {
            return Err(SkipReason::Incomplete);
        }
        self.check_idle(rule, &[&plan.item.path], activity)?;
        Ok(rule)
    }
}
