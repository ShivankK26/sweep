//! Where to look for projects: the usual folders, and those that the user added.

use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::kinds::{Signs, list};
use crate::{
    DenyReason, PathGuard, disk,
    guard::path_key,
    journal::FOLDER,
    walk::{FileId, Kind, entry_at},
};

/// Below the home folder. Only those that exist are used.
pub const DEFAULT_ROOTS: &[&str] =
    &["code", "Projects", "Developer", "src", "work", "dev", "GitHub"];

/// Goes up on incompatible changes.
const FORMAT: u32 = 1;
/// Next to the journal, like the schedule.
const SETTINGS: &str = "purge.json";
/// Enough to see whether a folder holds projects.
const MAX_LOOKED_AT: usize = 200;

/// A folder to look into, with its real path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Root {
    pub path: PathBuf,
    /// Whether the user added it.
    pub added: bool,
}

/// A root that is not looked into, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnusedRoot {
    pub path: PathBuf,
    #[serde(flatten)]
    pub why: RootProblem,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum RootProblem {
    #[error("it is not there, or not a folder")]
    Missing,
    #[error("it is a symbolic link. Add the folder it leads to if you want that")]
    SymbolicLink,
    #[error("{0}")]
    Refused(String),
}

#[derive(Debug, thiserror::Error)]
pub enum RootsError {
    #[error("cannot look into {}: {why}", path.display())]
    Unusable { path: PathBuf, why: RootProblem },
    #[error("{} is not one of the folders you added", .0.display())]
    NotAdded(PathBuf),
    #[error("{} cannot be used: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{} cannot be read: {problem}. Delete it to start over", path.display())]
    Damaged { path: PathBuf, problem: String },
    #[error("the list of folders was made by a newer version of Undust (format {0})")]
    NewerVersion(u32),
    #[error("{} belongs to another user. Run Undust as that user, without sudo", .0.display())]
    OtherUser(PathBuf),
}

/// What [`Roots::resolve`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ResolvedRoots {
    pub used: Vec<Root>,
    pub unused: Vec<UnusedRoot>,
}

#[derive(Default, Serialize, Deserialize)]
struct Settings {
    format: u32,
    roots: Vec<PathBuf>,
}

/// The roots of a home folder.
#[derive(Clone, Copy, Debug)]
pub struct Roots<'a> {
    guard: &'a PathGuard,
}

impl<'a> Roots<'a> {
    pub fn new(guard: &'a PathGuard) -> Self {
        Self { guard }
    }

    /// The folders that the user added.
    pub fn added(&self) -> Result<Vec<PathBuf>, RootsError> {
        #[derive(Deserialize)]
        struct Version {
            format: u32,
        }
        let path = self.file();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(RootsError::Io { path, source }),
        };
        if let Ok(Version { format }) = serde_json::from_slice(&bytes)
            && format > FORMAT
        {
            return Err(RootsError::NewerVersion(format));
        }
        serde_json::from_slice::<Settings>(&bytes)
            .map(|settings| settings.roots)
            .map_err(|e| RootsError::Damaged { path, problem: e.to_string() })
    }

    /// Remembers more folders. If one of them cannot be used, none is added.
    pub fn add(&self, folders: &[PathBuf]) -> Result<(), RootsError> {
        let before = self.added()?;
        let roots = self.with(before.clone(), folders)?;
        if roots.len() == before.len() { Ok(()) } else { self.save(roots) }
    }

    /// `roots` and the real paths of `folders`, each checked. Of a link that the user names,
    /// the folder it leads to counts.
    fn with(
        &self,
        mut roots: Vec<PathBuf>,
        folders: &[PathBuf],
    ) -> Result<Vec<PathBuf>, RootsError> {
        for folder in folders {
            let unusable = |why| RootsError::Unusable { path: folder.clone(), why };
            let real = fs::canonicalize(folder).map_err(|_| unusable(RootProblem::Missing))?;
            self.check(&real).map_err(unusable)?;
            if !roots.contains(&real) {
                roots.push(real);
            }
        }
        Ok(roots)
    }

    /// Forgets a folder that the user added. It may be gone already.
    pub fn forget(&self, folder: &Path) -> Result<(), RootsError> {
        let mut roots = self.added()?;
        let before = roots.len();
        let real = fs::canonicalize(folder).ok();
        roots.retain(|root| root != folder && Some(root) != real.as_ref());
        if roots.len() == before {
            return Err(RootsError::NotAdded(folder.into()));
        }
        self.save(roots)
    }

    /// The folders to look into now. One that is in another one is left out.
    pub fn resolve(&self) -> Result<ResolvedRoots, RootsError> {
        self.resolve_with(&[])
    }

    /// Like [`Self::resolve`], with `folders` as if they were added, but without
    /// remembering them. If one of them cannot be used, that is an error.
    pub fn resolve_with(&self, folders: &[PathBuf]) -> Result<ResolvedRoots, RootsError> {
        let home = self.guard.home();
        let defaults = DEFAULT_ROOTS.iter().map(|name| (home.join(name), false));
        let added = self.with(self.added()?, folders)?.into_iter().map(|path| (path, true));
        let mut resolved = ResolvedRoots::default();
        let mut found: Vec<(Root, FileId)> = Vec::new();
        for (path, added) in added.chain(defaults) {
            match self.usable(&path) {
                Ok((real, id)) => found.push((Root { path: real, added }, id)),
                // Nobody has all of the usual ones.
                Err(RootProblem::Missing) if !added => {}
                Err(why) => resolved.unused.push(UnusedRoot { path, why }),
            }
        }
        // By what they are, not by name: `~/code` and `~/Code` are often the same folder.
        for (i, (root, id)) in found.iter().enumerate() {
            let is_known = found[..i].iter().any(|(_, other)| other == id);
            let above: Vec<FileId> = root
                .path
                .ancestors()
                .skip(1)
                .filter_map(|path| Some(entry_at(path).ok()?.id))
                .collect();
            if !is_known && !found.iter().any(|(_, other)| above.contains(other)) {
                resolved.used.push(root.clone());
            }
        }
        resolved.used.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(resolved)
    }

    fn usable(&self, path: &Path) -> Result<(PathBuf, FileId), RootProblem> {
        let missing = |_| RootProblem::Missing;
        let entry = entry_at(path).map_err(missing)?;
        if entry.kind == Kind::Other {
            return Err(RootProblem::SymbolicLink);
        }
        let real = fs::canonicalize(path).map_err(missing)?;
        // A parent folder of an added one may be a link by now.
        let is_same = matches!((path_key(&real), path_key(path)), (Ok(a), Ok(b)) if a == b);
        if !is_same {
            return Err(RootProblem::SymbolicLink);
        }
        self.check(&real)?;
        Ok((real, entry.id))
    }

    /// Whether a folder may be looked into. `real` is its real path. Both guards have to
    /// agree: the general one refuses the home folder itself and documents, and the one for
    /// files that the user picks refuses what belongs to programs, everything hidden, and
    /// what is neither in the home folder nor on another disk.
    fn check(&self, real: &Path) -> Result<(), RootProblem> {
        if !entry_at(real).is_ok_and(|entry| entry.kind == Kind::Folder) {
            return Err(RootProblem::Missing);
        }
        let refused = |why: DenyReason| {
            RootProblem::Refused(match why {
                DenyReason::OutsideUserFiles => {
                    "projects have to be in your home folder or on another disk".into()
                }
                why => why.to_string(),
            })
        };
        self.guard.check(real).map_err(refused)?;
        self.guard.for_picks().check_root(real).map_err(refused)
    }

    /// Other folders right in the home folder that seem to hold projects. They are only
    /// mentioned, never looked through.
    pub fn suggest(&self, used: &[Root]) -> Vec<PathBuf> {
        let folders_in = |folder: &Path| -> Vec<PathBuf> {
            let entries = list(folder).unwrap_or_default();
            let folders = entries.iter().filter(|e| e.kind == Kind::Folder && !e.cloud_only);
            let names = folders.filter_map(|e| e.name.to_str()).filter(|n| !n.starts_with('.'));
            let mut paths: Vec<_> = names.map(|name| folder.join(name)).collect();
            paths.sort();
            paths
        };
        let is_project = |folder: &Path| list(folder).is_ok_and(|e| Signs::of(&e).project);
        folders_in(self.guard.home())
            .into_iter()
            .filter(|folder| {
                !used
                    .iter()
                    .any(|root| root.path.starts_with(folder) || folder.starts_with(&root.path))
            })
            .filter(|folder| self.check(folder).is_ok())
            .filter(|folder| {
                is_project(folder)
                    || folders_in(folder).iter().take(MAX_LOOKED_AT).any(|f| is_project(f))
            })
            .collect()
    }

    /// What [`Self::suggest`] finds, checked like an added folder, to look into once
    /// without remembering it.
    pub fn detected(&self, used: &[Root]) -> Vec<Root> {
        let usable = self.suggest(used).into_iter().filter_map(|path| self.usable(&path).ok());
        usable.map(|(path, _)| Root { path, added: false }).collect()
    }

    fn file(&self) -> PathBuf {
        self.guard.home().join(FOLDER).join(SETTINGS)
    }

    fn save(&self, roots: Vec<PathBuf>) -> Result<(), RootsError> {
        // With sudo the file would belong to root, and the user could not change it.
        let failed = |source| RootsError::Io { path: self.file(), source };
        let home = self.guard.home();
        if fs::metadata(home).map_err(failed)?.uid() != rustix::process::geteuid().as_raw() {
            return Err(RootsError::OtherUser(home.into()));
        }
        let mut text = serde_json::to_vec_pretty(&Settings { format: FORMAT, roots })
            .map_err(|e| failed(e.into()))?;
        text.push(b'\n');
        disk::save_note(&home.join(FOLDER), SETTINGS, &text).map_err(failed)
    }
}
