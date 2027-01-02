//! Looks for artifacts and decides which of them can go. Changes nothing.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use super::{
    Artifact, Gap, Project, PurgeReport, Purger, Root, Stays, TAGGED,
    git::Git,
    kinds::{Kind, Signs, is_tagged},
};
use crate::{
    InUse, ScanError, Tier, UnmeasuredReason,
    guard::{is_managed_name, path_key},
    in_use::Activity,
    lens::trash::Limits,
    measure::{Measurement, Meter, reason_for, system_time},
    pattern::PathSet,
    scan::{places_of_tier, unix_ms},
    walk::{Cancelled, Entry, Folder, Kind as EntryKind, Lister, entry_at},
};

/// Projects in these hidden folders are work trees, often made by coding agents.
const WORK_TREES: &[&str] = &[".claude", ".worktrees"];

/// Never entered, wherever they are. Unity projects have a `Library` too, and in `vendor` is
/// the code of others, which may come with a `dist` that nothing makes again.
const NEVER_ENTERED: &[&str] = &["Library", "Applications", "vendor"];

/// Finder writes these when the user only looks.
const NOT_USE: &str = ".DS_Store";

/// A folder that was looked into.
struct Seen {
    path: PathBuf,
    /// Index of the project it belongs to, if one is known.
    project: Option<usize>,
    /// Index of the folder right below the root, or the root itself.
    top: usize,
}

struct Found {
    path: PathBuf,
    kind: &'static Kind,
    /// Index of its folder.
    folder: usize,
    stays: Option<Stays>,
}

#[derive(Default)]
struct Walk {
    seen: Vec<Seen>,
    found: Vec<Found>,
    gaps: Vec<Gap>,
    /// When a file in a project last changed, by index of the folder of the project.
    used: HashMap<usize, (i64, i64)>,
    /// Projects in which something could not be looked into, so it may be newer.
    unclear: HashSet<usize>,
}

impl Walk {
    /// Index of the folder that stands for the project `folder` is in.
    fn project_of(&self, folder: usize) -> usize {
        self.seen[folder].project.unwrap_or(self.seen[folder].top)
    }

    /// Something in `folder` could not be looked into.
    fn gap(&mut self, path: &Path, reason: UnmeasuredReason, folder: Option<usize>) {
        self.gaps.push(Gap { path: path.into(), reason });
        if let Some(folder) = folder {
            self.unclear.insert(self.project_of(folder));
        }
    }
}

/// What has to be true for every artifact, whoever chose it.
pub(super) struct Checks<'a> {
    limits: Limits<'a>,
    /// What tier 3 rules are about.
    personal: Vec<(Vec<String>, String)>,
    no_repository: PathSet,
    git: Git<'a>,
    activity: Activity<'a>,
}

impl<'a> Checks<'a> {
    pub fn new(purger: &'a Purger<'a>) -> Result<Self, ScanError> {
        let (catalog, guard, off_limits) = (purger.catalog, purger.guard, &purger.walk.off_limits);
        let personal = places_of_tier(Tier::Personal, catalog, guard, off_limits)?;
        let no_repository = PathSet::new(&["**/.git".into()], guard.home())
            .map_err(|e| ScanError::BadRule { rule: "purge".into(), message: e.to_string() })?;
        Ok(Self {
            limits: Limits::new(guard, catalog, off_limits)?,
            personal: personal
                .into_iter()
                .filter_map(|(path, app)| Some((path_key(&path).ok()?, app)))
                .collect(),
            no_repository,
            git: Git::new(purger.tools),
            activity: Activity::new(purger.probe),
        })
    }

    pub fn measure(
        &self,
        meter: &mut Meter,
        path: &Path,
        kind: &Kind,
    ) -> Result<Measurement, Cancelled> {
        let anything = PathSet::default();
        meter.measure(path, if kind.has_checkouts { &anything } else { &self.no_repository })
    }

    /// Everything except for the age. `now` is how the artifact is right now.
    pub fn check(
        &mut self,
        path: &Path,
        kind: &Kind,
        project: &Path,
        now: &Measurement,
    ) -> Result<(), Stays> {
        if !kind.tier().is_actionable() {
            return Err(Stays::ReviewOnly);
        }
        self.limits.check(path)?;
        let key = path_key(path).map_err(|why| Stays::Protected(why.to_string()))?;
        let is_about = |place: &Vec<String>| place.starts_with(&key) || key.starts_with(place);
        if let Some((_, app)) = self.personal.iter().find(|(place, _)| is_about(place)) {
            return Err(Stays::Protected(format!("it is or contains data of {app}")));
        }
        if let Some(repository) = &now.forbidden {
            return Err(Stays::HasRepository(repository.display().to_string()));
        }
        // An empty folder counts as one. No folder at all means that it is gone.
        if !now.gaps.is_empty() || now.folders == 0 {
            return Err(Stays::Incomplete);
        }
        self.git.check(path, project, kind.is_generic)?;
        // The whole project, because a program that runs in it needs its artifacts.
        match self.activity.check_open(&[project, path]) {
            InUse::No | InUse::NotApplicable => Ok(()),
            InUse::Yes { evidence } => Err(Stays::InUse(evidence)),
            InUse::Unknown { reason } => Err(Stays::InUseUnknown(reason)),
        }
    }
}

impl Purger<'_> {
    /// Lists the artifacts in these folders. Everything in a project that was used less
    /// than `min_age` ago stays.
    pub fn find(
        &self,
        roots: &[Root],
        min_age: Duration,
        now: SystemTime,
    ) -> Result<PurgeReport, ScanError> {
        let mut walk = Walk::default();
        for root in roots {
            self.walk(root, &mut walk)?;
        }
        let Walk { seen, found, mut gaps, used, unclear } = walk;

        let mut checks = Checks::new(self)?;
        let mut meter = Meter::new(self.walk.clone());
        let mut projects: BTreeMap<usize, (Vec<Artifact>, Option<SystemTime>)> = BTreeMap::new();
        for Found { path, kind, folder, stays } in found {
            let index = seen[folder].project.unwrap_or(seen[folder].top);
            let project = &seen[index].path;
            let m = checks.measure(&mut meter, &path, kind)?;
            if self.walk.cancel.is_cancelled() {
                return Err(ScanError::Cancelled);
            }
            let stays = stays.or_else(|| checks.check(&path, kind, project, &m).err());
            gaps.extend(m.gaps.into_iter().map(|(path, reason)| Gap { path, reason }));
            let (artifacts, last_used) = projects.entry(index).or_insert_with(|| {
                (Vec::new(), used.get(&index).and_then(|&time| system_time(time)))
            });
            *last_used = (*last_used).max(m.newest);
            artifacts.push(Artifact {
                path,
                kind,
                tier: kind.tier(),
                logical_bytes: m.logical,
                allocated_bytes: m.allocated,
                reclaimable_bytes: m.reclaimable,
                files: m.files,
                changed_unix_ms: m.newest.and_then(unix_ms),
                stays,
                project: project.clone(),
                fingerprint: m.fingerprint,
            });
        }

        let min_age_days = min_age.as_secs() / 86_400;
        let mut projects: Vec<Project> = projects
            .into_iter()
            .map(|(index, (mut artifacts, last_used))| {
                let last_used = last_used.filter(|_| !unclear.contains(&index));
                let too_new = match last_used {
                    _ if min_age.is_zero() => None,
                    None => Some(Stays::AgeUnknown),
                    // A time in the future is no age either.
                    Some(last_used) => now
                        .duration_since(last_used)
                        .map_or(true, |age| age < min_age)
                        .then_some(Stays::UsedLately(min_age_days)),
                };
                for artifact in &mut artifacts {
                    // A recent project stays for its age. That says more than an
                    // unclear answer about the programs that use it.
                    let open = matches!(artifact.stays, None | Some(Stays::InUseUnknown(_)));
                    if open && too_new.is_some() {
                        artifact.stays.clone_from(&too_new);
                    }
                }
                artifacts.sort_by(|a, b| a.path.cmp(&b.path));
                let ready = artifacts.iter().filter(|artifact| artifact.stays.is_none());
                Project {
                    path: seen[index].path.clone(),
                    last_used_unix_ms: last_used.and_then(unix_ms),
                    reclaimable_bytes: ready.map(|artifact| artifact.reclaimable_bytes).sum(),
                    artifacts,
                }
            })
            .collect();
        projects.sort_by(|a, b| {
            let key = |p: &Project| p.last_used_unix_ms.unwrap_or(u64::MAX);
            key(a).cmp(&key(b)).then_with(|| a.path.cmp(&b.path))
        });
        gaps.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(PurgeReport { min_age_days, projects, unmeasured: gaps })
    }

    /// Goes through the folders of a root, without entering artifacts.
    fn walk(&self, root: &Root, walk: &mut Walk) -> Result<(), ScanError> {
        let gone = |source| ScanError::Root { root: root.path.clone(), source };
        let id = entry_at(&root.path).map_err(gone)?.id;
        let mut lister = Lister::default();
        // With the index of the folder it is in.
        let mut queue = vec![(Folder { path: root.path.clone(), id, number: 0 }, None::<usize>)];
        let first = walk.seen.len();
        while let Some((folder, parent)) = queue.pop() {
            if self.walk.cancel.is_cancelled() {
                return Err(ScanError::Cancelled);
            }
            let path = &folder.path;
            let entries = match lister.list(&folder, self.walk.walker) {
                Ok(listing) if listing.is_complete() => listing.entries,
                Ok(_) => {
                    // Something may be missing that says what this is.
                    walk.gap(path, UnmeasuredReason::ReadError, parent);
                    continue;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    walk.gap(path, reason_for(&e), parent);
                    continue;
                }
            };
            if is_program(path, &entries) {
                continue;
            }

            let index = walk.seen.len();
            let above = parent.map(|parent| &walk.seen[parent]);
            let signs = Signs::of(&entries);
            // One of the usual roots with a stray `package.json` is not one big project.
            let is_project = signs.whole || (signs.project && (parent.is_some() || root.added));
            let project = above.and_then(|above| above.project).or(is_project.then_some(index));
            let top = match (parent, above) {
                (Some(parent), Some(above)) if parent != first => above.top,
                _ => index,
            };
            let is_tagged = parent.is_some() && !signs.project && is_tagged(path, &entries);
            walk.seen.push(Seen { path: path.clone(), project, top });
            if is_tagged {
                let (path, folder) = (path.clone(), index);
                walk.found.push(Found { path, kind: &TAGGED, folder, stays: None });
                continue;
            }

            for entry in &entries {
                match entry.kind {
                    EntryKind::File if entry.name != NOT_USE => {
                        let used = walk.used.entry(project.unwrap_or(top)).or_insert((0, 0));
                        *used = entry.modified.max(*used);
                    }
                    EntryKind::Folder => {
                        // The guard refuses names that are not text.
                        let Some(name) = entry.name.to_str() else { continue };
                        let path = path.join(name);
                        let entry = if entry.covered {
                            // What is mounted there, instead of what is under it.
                            match entry_at(&path) {
                                Ok(on_top) => on_top,
                                Err(_) => continue,
                            }
                        } else {
                            entry.clone()
                        };
                        if entry.kind != EntryKind::Folder {
                            continue;
                        }
                        let kind = Kind::named(name).filter(|kind| kind.is_filled(&path));
                        let is_marked = kind.is_some_and(|kind| kind.is_marked(&entries));
                        // The others are ordinary folders.
                        let kind = kind.filter(|kind| is_marked || !kind.is_generic);
                        let is_hidden = name.starts_with('.') && !WORK_TREES.contains(&name);
                        if kind.is_none()
                            && (is_hidden || NEVER_ENTERED.contains(&name) || is_managed_name(name))
                        {
                            continue;
                        }
                        let mut gap = |reason| walk.gap(&path, reason, Some(index));
                        if self.walk.off_limits.covering(&path).is_some() {
                            gap(UnmeasuredReason::NeedsFullDiskAccess);
                        } else if entry.cloud_only {
                            gap(UnmeasuredReason::CloudPlaceholder);
                        } else if entry.id.0 != folder.id.0 {
                            gap(UnmeasuredReason::OtherVolume);
                        } else if let Some(kind) = kind {
                            let stays =
                                (!is_marked).then(|| Stays::NoMarker(kind.markers.join(" or ")));
                            walk.found.push(Found { path, kind, folder: index, stays });
                        } else {
                            let next = Folder { path, id: entry.id, number: 0 };
                            queue.push((next, Some(index)));
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

/// Whether this is an installed program and not a project: an app without the usual name,
/// or an environment of Python that does not have the usual name either.
fn is_program(folder: &Path, entries: &[Entry]) -> bool {
    let has = |name: &str| entries.iter().any(|entry| entry.name == name);
    has("pyvenv.cfg")
        || (has("Contents") && folder.join("Contents/Info.plist").symlink_metadata().is_ok())
}
