//! Looks for installers and decides which of them can go. Changes nothing.

use std::{
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    thread,
};

use super::{
    Gap, Installed, Installer, InstallerFinder, InstallerKind, InstallerReport, MountedImage,
    Stays,
    inspect::{Contents, inspect},
    installed::{OnThisMac, Origin},
};
use crate::{
    InUse, ScanError, Tier, UnmeasuredReason,
    guard::{is_managed_name, path_key},
    in_use::Activity,
    lens::trash::Limits,
    measure::{Measurement, Meter, reason_for},
    pattern::PathSet,
    picked::{
        duplicates::leave_no_trace,
        find::synced_by_icloud,
        large::{last_used, opened},
    },
    scan::{places_of_tier, unix_ms},
    walk::{CancelToken, Cancelled, Entry, Folder, Kind as EntryKind, Lister, entry_at},
};

/// Where people and their programs put downloads, below the home folder, and how many levels
/// of folders in there are looked into. Most of them are from Mole V1.42.0 (`bin/installer.sh`,
/// MIT, see NOTICE), which also looks into the folders in `~/Documents`. Those are somebody's
/// work.
pub const ROOTS: &[Root] = &[
    Root { base: Base::Home, path: "Downloads", depth: 1 },
    Root { base: Base::Home, path: "Downloads/Telegram Desktop", depth: 1 },
    Root { base: Base::Home, path: "Desktop", depth: 1 },
    Root { base: Base::Home, path: "Documents", depth: 0 },
    // Mail makes a folder for each message.
    Root {
        base: Base::Home,
        path: "Library/Containers/com.apple.mail/Data/Library/Mail Downloads",
        depth: 1,
    },
    Root { base: Base::Home, path: "Library/Mail Downloads", depth: 1 },
    // The path guards refuse these, so what is in them is only shown.
    Root { base: Base::Home, path: "Library/Downloads", depth: 1 },
    Root { base: Base::Home, path: "Library/Application Support/Telegram Desktop", depth: 1 },
    Root {
        base: Base::Home,
        path: "Library/Mobile Documents/com~apple~CloudDocs/Downloads",
        depth: 1,
    },
    // Others may use what is in these, so it is only shown.
    Root { base: Base::Shared, path: "Public", depth: 1 },
    Root { base: Base::Users, path: "", depth: 1 },
    Root { base: Base::Users, path: "Downloads", depth: 1 },
];

/// A folder that [`InstallerFinder::find`] looks into.
#[derive(Clone, Copy, Debug)]
pub struct Root {
    pub base: Base,
    pub path: &'static str,
    pub depth: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    /// The home folder.
    Home,
    /// In the home folder, but others in the network may use it.
    Shared,
    /// The folder that all users of this Mac share, `/Users/Shared`.
    Users,
}

impl Root {
    pub fn is_shared(&self) -> bool {
        self.base != Base::Home
    }
}

struct Candidate {
    path: PathBuf,
    entry: Entry,
    kind: InstallerKind,
    /// Others may use it.
    shared: bool,
}

#[derive(Default)]
struct Walk {
    folders: Vec<PathBuf>,
    found: Vec<Candidate>,
    gaps: Vec<Gap>,
}

/// What has to be true for every installer, whoever chose it.
pub(super) struct Checks<'a> {
    limits: Limits<'a>,
    /// What tier 3 rules are about.
    personal: Vec<(Vec<String>, String)>,
    activity: Activity<'a>,
    finder: &'a InstallerFinder<'a>,
}

impl<'a> Checks<'a> {
    pub fn new(finder: &'a InstallerFinder<'a>) -> Result<Self, ScanError> {
        let (catalog, guard, off_limits) = (finder.catalog, finder.guard, &finder.walk.off_limits);
        let personal = places_of_tier(Tier::Personal, catalog, guard, off_limits)?;
        Ok(Self {
            limits: Limits::new(guard, catalog, off_limits)?,
            personal: personal
                .into_iter()
                .filter_map(|(path, app)| Some((path_key(&path).ok()?, app)))
                .collect(),
            activity: Activity::new(finder.probe),
            finder,
        })
    }

    /// Whether Undust may ever move this, whatever it is used for right now.
    fn may_move(&self, path: &Path, is_folder: bool) -> Result<(), Stays> {
        if is_folder {
            self.limits.check(path)?;
        } else {
            self.limits.check_picked(path)?;
        }
        let key = path_key(path).map_err(|why| Stays::Protected(why.to_string()))?;
        let is_about = |place: &Vec<String>| place.starts_with(&key) || key.starts_with(place);
        match self.personal.iter().find(|(place, _)| is_about(place)) {
            Some((_, app)) => Err(Stays::Protected(format!("it is or contains data of {app}"))),
            None => Ok(()),
        }
    }

    /// Everything that has to be true right before a move as well. `now` is how the file is
    /// right now, and `mounted` which images are open right now.
    pub fn check(
        &mut self,
        path: &Path,
        kind: InstallerKind,
        now: &Measurement,
        mounted: &Result<Vec<MountedImage>, String>,
    ) -> Result<(), Stays> {
        self.may_move(path, now.folders > 0)?;
        if !now.gaps.is_empty() || now.files == 0 {
            return Err(Stays::Incomplete);
        }
        if kind == InstallerKind::PartialDownload || is_partial(path) {
            return Err(Stays::Downloading);
        }
        if matches!(kind, InstallerKind::DiskImage | InstallerKind::DiscImage) {
            let images = mounted.as_ref().map_err(|why| Stays::MountUnknown(why.clone()))?;
            let own = entry_at(path).map_err(|_| Stays::Changed)?.id;
            let is_this = |image: &&MountedImage| {
                path_key(&image.file) == path_key(path)
                    || image.file.metadata().is_ok_and(|meta| (meta.dev(), meta.ino()) == own)
            };
            if let Some(image) = images.iter().find(is_this) {
                let volumes: Vec<_> =
                    image.volumes.iter().map(|volume| volume.display().to_string()).collect();
                let at = if volumes.is_empty() {
                    String::new()
                } else {
                    format!(" at {}", volumes.join(", "))
                };
                return Err(Stays::Mounted(at));
            }
        }
        match self.activity.check_open(&[path]) {
            InUse::No | InUse::NotApplicable => Ok(()),
            InUse::Yes { evidence } => Err(Stays::InUse(evidence)),
            InUse::Unknown { reason } => Err(Stays::InUseUnknown(reason)),
        }
    }

    /// Asked only if there is a disk image to ask about.
    pub fn mounted(
        &self,
        mut kinds: impl Iterator<Item = InstallerKind>,
    ) -> Result<Vec<MountedImage>, String> {
        if kinds.any(|k| matches!(k, InstallerKind::DiskImage | InstallerKind::DiscImage)) {
            self.finder.images.mounted_images()
        } else {
            Ok(Vec::new())
        }
    }
}

/// Whether a download tool is still writing into this file: it is empty, or the tool keeps a
/// note next to it, such as `Tool.dmg.aria2`.
fn is_partial(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else { return false };
    let has_note = |end: &&str| path.with_file_name(format!("{name}.{end}")).symlink_metadata();
    super::PARTIAL.iter().any(|end| has_note(end).is_ok())
        || path.symlink_metadata().is_ok_and(|meta| meta.is_file() && meta.len() == 0)
}

pub(super) fn measure(meter: &mut Meter, path: &Path) -> Result<Measurement, Cancelled> {
    meter.measure(path, &PathSet::default())
}

impl InstallerFinder<'_> {
    /// Lists the installers in [`ROOTS`].
    pub fn find(&self) -> Result<InstallerReport, ScanError> {
        let mut walk = Walk::default();
        let roots = self.roots();
        for (root, depth, shared) in &roots {
            self.walk(root, *depth, *shared, &roots, &mut walk)?;
        }
        let Walk { folders, found, mut gaps } = walk;

        // Before anything reads the files.
        let used: Vec<_> = found
            .iter()
            .map(|candidate| {
                if candidate.entry.kind == EntryKind::File {
                    last_used(&candidate.path, &candidate.entry).map(|(at, _)| at)
                } else {
                    opened(&candidate.path)
                }
            })
            .collect();
        let contents = read_all(&found, &self.walk.cancel);

        let mut checks = Checks::new(self)?;
        let mounted = checks.mounted(found.iter().map(|candidate| candidate.kind));
        let on_this_mac = OnThisMac::look(&self.installed);
        let mut meter = Meter::new(self.walk.clone());
        let mut installers = Vec::new();
        for ((candidate, used), contents) in found.into_iter().zip(used).zip(contents) {
            let Candidate { path, entry, kind, shared } = candidate;
            if self.walk.cancel.is_cancelled() {
                return Err(ScanError::Cancelled);
            }
            let contents = match contents {
                Ok(Contents::NotAnInstaller) => continue,
                Ok(contents) => contents,
                // A broken zip can be anything.
                Err(e) if kind == InstallerKind::Archive => {
                    if e.kind() == io::ErrorKind::PermissionDenied {
                        gaps.push(Gap { path, reason: reason_for(&e) });
                    }
                    continue;
                }
                Err(e) => Contents::Unclear(e.to_string()),
            };
            let m = measure(&mut meter, &path)?;
            let allowed = checks.may_move(&path, m.folders > 0);
            // Then what was read is not what was measured.
            let is_same =
                entry_at(&path).is_ok_and(|now| (now.id, now.changed) == (entry.id, entry.changed));
            let (tier, stays) = if kind == InstallerKind::PartialDownload || is_partial(&path) {
                (Tier::Keep, Some(Stays::Downloading))
            } else if shared {
                (Tier::Personal, Some(Stays::Shared))
            } else if let Err(why) = allowed {
                (Tier::Keep, Some(why))
            } else if entry.cloud_only {
                (Tier::CheckFirst, Some(Stays::OnlyInCloud))
            } else if contents == Contents::OwnImage {
                (Tier::Personal, Some(Stays::ReviewOnly))
            } else if !is_same {
                (Tier::CheckFirst, Some(Stays::Changed))
            } else {
                (Tier::CheckFirst, checks.check(&path, kind, &m, &mounted).err())
            };
            let installed = if kind == InstallerKind::PartialDownload {
                Installed::Unknown { reason: "the download is not complete".into() }
            } else {
                let meta = path.symlink_metadata().ok();
                let origin = Origin {
                    is_download: self.images.is_download(&path),
                    since: meta.map(|meta| since(&meta)),
                };
                on_this_mac.has(&contents, &origin)
            };
            let is_installed = matches!(installed, Installed::Yes { .. });
            gaps.extend(m.gaps.into_iter().map(|(path, reason)| Gap { path, reason }));
            installers.push(Installer {
                path,
                kind,
                tier: if tier == Tier::CheckFirst && is_installed { Tier::Safest } else { tier },
                logical_bytes: m.logical,
                allocated_bytes: m.allocated,
                reclaimable_bytes: m.reclaimable,
                last_used_unix_ms: used.max(m.last_used.and_then(unix_ms)),
                installed,
                stays,
                fingerprint: m.fingerprint,
            });
        }
        installers.sort_by(|a, b| {
            let key = |i: &Installer| (i.tier, std::cmp::Reverse(i.reclaimable_bytes));
            key(a).cmp(&key(b)).then_with(|| a.path.cmp(&b.path))
        });
        gaps.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(InstallerReport {
            synced_by_icloud: synced_by_icloud(self.guard.home(), &folders),
            folders,
            installers,
            unmeasured: gaps,
        })
    }

    /// Each of [`ROOTS`] on this Mac, with its depth and whether others may use it.
    fn roots(&self) -> Vec<(PathBuf, usize, bool)> {
        let at = |root: &Root| {
            let base = match root.base {
                Base::Home | Base::Shared => self.guard.home(),
                Base::Users => &self.users_shared,
            };
            let path = if root.path.is_empty() { base.to_path_buf() } else { base.join(root.path) };
            (path, root.depth, root.is_shared())
        };
        ROOTS.iter().map(at).collect()
    }

    fn walk(
        &self,
        root: &Path,
        depth: usize,
        shared: bool,
        roots: &[(PathBuf, usize, bool)],
        walk: &mut Walk,
    ) -> Result<(), ScanError> {
        if self.walk.off_limits.covering(root).is_some() {
            walk.gaps
                .push(Gap { path: root.into(), reason: UnmeasuredReason::NeedsFullDiskAccess });
            return Ok(());
        }
        let id = match entry_at(root) {
            // It can lead anywhere, also into somebody's documents.
            Ok(entry) if entry.kind != EntryKind::Folder => {
                if root.is_symlink() {
                    walk.gaps
                        .push(Gap { path: root.into(), reason: UnmeasuredReason::SymbolicLink });
                }
                return Ok(());
            }
            Ok(entry) => entry.id,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                walk.gaps.push(Gap { path: root.into(), reason: reason_for(&e) });
                return Ok(());
            }
        };
        let mut lister = Lister::default();
        let mut queue = vec![(Folder { path: root.into(), id, number: 0 }, depth)];
        while let Some((folder, depth)) = queue.pop() {
            if self.walk.cancel.is_cancelled() {
                return Err(ScanError::Cancelled);
            }
            let path = &folder.path;
            let mut gap = |path: &Path, reason| walk.gaps.push(Gap { path: path.into(), reason });
            let entries = match lister.list(&folder, self.walk.walker) {
                Ok(listing) => {
                    if !listing.is_complete() {
                        gap(path, UnmeasuredReason::ReadError);
                    }
                    listing.entries
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    gap(path, reason_for(&e));
                    continue;
                }
            };
            // Of a project, or of an app without the usual name.
            let has = |name: &str| entries.iter().any(|entry| entry.name == name);
            let is_own = path == root;
            if !is_own && (has(".git") || path.join("Contents/Info.plist").exists()) {
                continue;
            }
            if is_own {
                walk.folders.push(path.clone());
            }
            for entry in entries {
                // The guard refuses names that are not text.
                let Some(name) = entry.name.to_str().filter(|name| !name.starts_with('.')) else {
                    continue;
                };
                let path = path.join(name);
                let kind = InstallerKind::of(name);
                let is_folder = entry.kind == EntryKind::Folder;
                match kind {
                    // Safari downloads into a folder, and old packages are one.
                    Some(InstallerKind::PartialDownload | InstallerKind::Package) if is_folder => {}
                    Some(_) if entry.kind == EntryKind::File => {}
                    _ => {
                        let is_root = roots.iter().any(|(root, _, _)| path == *root);
                        if is_folder && depth > 0 && !is_root && !is_managed_name(name) {
                            if entry.covered || entry.id.0 != folder.id.0 {
                                gap(&path, UnmeasuredReason::OtherVolume);
                            } else if entry.cloud_only {
                                gap(&path, UnmeasuredReason::CloudPlaceholder);
                            } else {
                                queue.push((Folder { path, id: entry.id, number: 0 }, depth - 1));
                            }
                        }
                        continue;
                    }
                }
                let kind = kind.expect("checked above");
                walk.found.push(Candidate { path, entry, kind, shared });
            }
        }
        Ok(())
    }
}

/// Looks into the files, in a thread of its own: its way of reading leaves no trace, and that
/// is a setting of the thread.
fn read_all(found: &[Candidate], cancel: &CancelToken) -> Vec<io::Result<Contents>> {
    let read = |candidate: &Candidate| {
        if cancel.is_cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if candidate.entry.cloud_only {
            return Ok(Contents::Unclear("Undust does not download it to look".into()));
        }
        inspect(&candidate.path, candidate.kind)
    };
    thread::scope(|scope| {
        let reader = scope.spawn(|| {
            leave_no_trace();
            found.iter().map(read).collect()
        });
        reader.join().expect("no panic")
    })
}

/// When a file came to this disk. Its other times can come from where it was before.
fn since(meta: &std::fs::Metadata) -> (i64, i64) {
    let created = meta.created().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
    match created {
        Some(at) if !at.is_zero() => (at.as_secs() as i64, at.subsec_nanos().into()),
        // The change time is the latest of all, so then an app has to be even newer.
        _ => (meta.ctime(), meta.ctime_nsec()),
    }
}
