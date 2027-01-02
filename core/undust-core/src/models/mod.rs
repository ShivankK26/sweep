//! AI models on this Mac, one by one: how large they are, when they were last opened,
//! and removing the ones the user picks.
//!
//! The rules of the category "AI Models" say where models are. They are for review
//! only, so no cleanup ever takes one. Here the user picks single models instead, as
//! in Space Lens, and [`crate::Cleaner::plan_models`] checks each of them.
//!
//! * A downloaded folder goes to the Trash. That can be undone.
//! * Ollama's models share files, and only Ollama surely knows which. So
//!   `ollama rm` removes them. That deletes immediately and cannot be undone.
//!
//! Looking for models starts no programs. Unlike a scan it does read some files:
//! Ollama's own lists, which say what a model consists of.

mod folder;
mod ollama;
mod remove;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
};

use serde::Serialize;

use self::ollama::{Blobs, Lists};
pub use self::remove::{ModelError, ModelMove, RemovalPlan};
use crate::{
    Catalog, GuardedPath, InUse, InUseProbe, PathGuard, Rule, ScanError, ScanOptions, ScanReport,
    Tier,
    access::OffLimits,
    lens::{Kept, trash::Limits},
    measure::Meter,
    pattern::PathSet,
    rule::Category,
    scan,
    scan::{Finding, Item, unix_ms},
    tool::is_model_name,
    walk::WalkOptions,
};

const OLLAMA: &str = "ollama.models";
const LM_STUDIO: &str = "lm_studio.models";
const HUGGING_FACE: &str = "huggingface.hub";

/// How to recognise that a store's app is on this Mac: its rule, folders that it makes
/// in the home folder, and its programs. The last part is how ids of its models start.
const APPS: &[(&str, &[&str], &[&str], &str)] = &[
    (OLLAMA, &[".ollama"], &["ollama"], "ollama"),
    (LM_STUDIO, &[".lmstudio", ".cache/lm-studio"], &["lms"], "lm-studio"),
    (HUGGING_FACE, &[".cache/huggingface"], &["hf", "huggingface-cli"], "hugging-face"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    Model,
    /// Data to train or test models, downloaded by the same tools.
    Dataset,
    /// The program of a demo.
    Space,
}

impl ModelKind {
    pub fn label(self) -> &'static str {
        match self {
            ModelKind::Model => "model",
            ModelKind::Dataset => "dataset",
            ModelKind::Space => "space",
        }
    }
}

/// How a model is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Removal {
    /// Undoable until the Trash is emptied.
    Trash,
    /// By the owner tool. Deletes immediately, not undoable.
    Command,
}

/// All models that were found.
#[derive(Clone, Debug, Serialize)]
pub struct ModelLibrary {
    /// One per app that Undust knows, also those that are not on this Mac.
    pub stores: Vec<ModelStore>,
    /// Files that several downloads may use, and the folders of those that do.
    #[serde(skip)]
    shared: BTreeMap<PathBuf, SharedFile>,
    #[serde(skip)]
    off_limits: OffLimits,
}

/// The models of one app.
#[derive(Clone, Debug, Serialize)]
pub struct ModelStore {
    pub rule_id: String,
    pub app: String,
    /// Whether the app is, or was, on this Mac.
    pub found: bool,
    pub removal: Removal,
    /// What it uses on the disk, with files that belong to no listed model.
    pub allocated_bytes: u64,
    /// What it takes to get a model back.
    pub rebuild_notes: String,
    pub warning: Option<String>,
    /// Places Undust could not look into, and why. Never treat them as empty.
    pub not_looked_at: Vec<String>,
    /// The largest first.
    pub models: Vec<Model>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Model {
    /// For [`crate::Cleaner::plan_models`]. Unique in the library.
    pub id: String,
    pub name: String,
    pub kind: ModelKind,
    /// The folder, or for Ollama its list of files.
    pub path: String,
    /// On the disk. Files that models share count for each of them.
    pub allocated_bytes: u64,
    /// What removing only this model gives back.
    pub reclaimable_bytes: u64,
    /// It may give back less than `reclaimable_bytes`.
    pub upper_bound: bool,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// When its largest file was last read. macOS does not note every time, so it may
    /// have been later. `None` if not since the download.
    pub last_opened_unix_ms: Option<u64>,
    /// When its largest file was last written to, usually by the download.
    pub changed_unix_ms: Option<u64>,
    /// Why it cannot be removed, no matter when.
    pub kept_because: Option<String>,
    #[serde(skip)]
    source: Source,
}

/// What a model consists of.
#[derive(Clone, Debug)]
enum Source {
    Folder(Item),
    Ollama { store: GuardedPath, blobs: Blobs },
}

/// A file that downloads refer to with links.
#[derive(Clone, Debug)]
struct SharedFile {
    item: Item,
    /// The folders of the downloads.
    users: BTreeSet<PathBuf>,
}

impl ModelLibrary {
    /// Looks for models. Reads only and starts no programs.
    ///
    /// `catalog` has to be the whole one, because some of its rules protect places.
    pub fn scan(
        catalog: &Catalog,
        options: &ScanOptions,
        probe: &dyn InUseProbe,
    ) -> Result<Self, ScanError> {
        // The other rules can only make a scan slower: these are of tier 3, and
        // nothing but a rule of tier 4 takes something away from them.
        let needed = |rule: &Rule| {
            rule.category == Category::AiModels || rule.effective_tier() == Tier::Keep
        };
        let report = scan(&catalog.clone().filtered(needed), options, probe)?;
        let guard = PathGuard::for_home(&options.root)
            .map_err(|source| ScanError::Root { root: options.root.clone(), source })?;
        let off_limits = OffLimits::new(options.full_disk_access, guard.home());
        let limits = Limits::new(&guard, catalog, &off_limits)?;

        let mut builder = Builder {
            guard: &guard,
            limits,
            report: &report,
            options,
            meter: Meter::new(WalkOptions {
                off_limits: off_limits.clone(),
                ..options.walk.clone()
            }),
            shared: BTreeMap::new(),
            ids: HashSet::new(),
        };
        let rules = catalog.rules().iter().filter(|rule| rule.category == Category::AiModels);
        let mut stores: Vec<ModelStore> =
            rules.map(|rule| builder.store(rule)).collect::<Result<_, _>>()?;
        stores.sort_by(|a, b| a.app.cmp(&b.app));
        Ok(Self { stores, shared: builder.shared, off_limits })
    }

    pub fn models(&self) -> impl Iterator<Item = (&ModelStore, &Model)> {
        self.stores.iter().flat_map(|store| store.models.iter().map(move |model| (store, model)))
    }
}

struct Builder<'a> {
    guard: &'a PathGuard,
    limits: Limits<'a>,
    report: &'a ScanReport,
    options: &'a ScanOptions,
    meter: Meter,
    shared: BTreeMap<PathBuf, SharedFile>,
    ids: HashSet<String>,
}

impl Builder<'_> {
    fn store(&mut self, rule: &Rule) -> Result<ModelStore, ScanError> {
        let finding = self.report.findings.iter().find(|finding| finding.rule_id == rule.id);
        let app = APPS.iter().find(|(id, ..)| *id == rule.id);
        let is_here = |&(_, folders, programs, _): &(_, &[&str], &[&str], _)| {
            let home = self.guard.home();
            folders.iter().any(|folder| home.join(folder).symlink_metadata().is_ok())
                || programs.iter().any(|name| !self.options.tools.find(name).is_empty())
        };
        let mut store = ModelStore {
            rule_id: rule.id.clone(),
            app: rule.app.name.clone(),
            found: finding.is_some() || app.is_some_and(is_here),
            removal: if rule.id == OLLAMA { Removal::Command } else { Removal::Trash },
            allocated_bytes: finding.map_or(0, |finding| finding.allocated_bytes),
            rebuild_notes: rule.rebuild.notes.clone(),
            warning: rule.warning.clone(),
            not_looked_at: self.gaps(rule),
            models: Vec::new(),
        };
        let Some(finding) = finding else { return Ok(store) };
        let prefix = app.map_or(rule.id.as_str(), |(.., prefix)| prefix);
        if rule.id == OLLAMA {
            self.ollama(finding, prefix, &mut store)?;
        } else {
            if rule.id == HUGGING_FACE {
                self.find_shared(finding, &mut store)?;
            }
            self.folders(finding, prefix, &mut store);
        }
        store.models.sort_by(|a, b| {
            b.allocated_bytes.cmp(&a.allocated_bytes).then_with(|| a.id.cmp(&b.id))
        });
        Ok(store)
    }

    fn gaps(&self, rule: &Rule) -> Vec<String> {
        let unmeasured = self.report.unmeasured.iter().filter(|gap| gap.rule_id == rule.id);
        let unmeasured = unmeasured
            .filter_map(|gap| Some(format!("{}: {}", gap.path.as_ref()?, gap.reason.label())));
        let withheld = self.report.withheld.iter().filter(|withheld| withheld.rule_id == rule.id);
        let withheld = withheld.map(|withheld| format!("{}: has to stay", withheld.path));
        unmeasured.chain(withheld).collect()
    }

    /// Two places of one app may have a model of the same name.
    fn id(&mut self, prefix: &str, kind: ModelKind, name: &str) -> String {
        let id = match kind {
            ModelKind::Model => format!("{prefix}:{name}"),
            other => format!("{prefix}:{}s/{name}", other.label()),
        };
        let mut unique = id.clone();
        let mut number = 1;
        while !self.ids.insert(unique.clone()) {
            number += 1;
            unique = format!("{id}#{number}");
        }
        unique
    }

    /// One model per item of the rule.
    fn folders(&mut self, finding: &Finding, prefix: &str, store: &mut ModelStore) {
        let mut items: Vec<&Item> = finding.items.iter().collect();
        items.sort_by(|a, b| a.path.as_path().cmp(b.path.as_path()));
        for item in items {
            let path = item.path.as_path();
            let (kind, name) = folder::name(&finding.rule_id, path);
            let id = self.id(prefix, kind, &name);
            let used: Vec<&SharedFile> =
                self.shared.values().filter(|shared| shared.users.contains(path)).collect();
            let own = used.iter().filter(|shared| shared.users.len() == 1);
            let largest = folder::largest(
                Some(path),
                used.iter().map(|shared| shared.item.path.as_path().into()).collect(),
            );
            store.models.push(Model {
                id,
                name,
                kind,
                path: item.path.to_string(),
                allocated_bytes: item.allocated_bytes
                    + used.iter().map(|shared| shared.item.allocated_bytes).sum::<u64>(),
                reclaimable_bytes: item.reclaimable_bytes
                    + own.map(|shared| shared.item.reclaimable_bytes).sum::<u64>(),
                upper_bound: false,
                complete: item.complete,
                last_opened_unix_ms: largest.and_then(|file| file.opened_unix_ms),
                changed_unix_ms: match largest {
                    Some(file) => file.changed_unix_ms,
                    None => item.changed_unix_ms,
                },
                kept_because: match self.limits.check(path) {
                    Err(why) => Some(why.to_string()),
                    Ok(_) if !item.complete => Some(Kept::Incomplete.to_string()),
                    Ok(_) => None,
                },
                source: Source::Folder(item.clone()),
            });
        }
    }

    /// Newer clients keep the files of all downloads in one folder.
    fn find_shared(&mut self, finding: &Finding, store: &mut ModelStore) -> Result<(), ScanError> {
        let caches: BTreeSet<&Path> =
            finding.items.iter().filter_map(|item| item.path.as_path().parent()).collect();
        for cache in caches {
            let Some(files) = folder::shared_files(cache) else {
                store.not_looked_at.push(format!(
                    "{}: Undust cannot tell which downloads use which shared files, so those stay",
                    cache.display()
                ));
                continue;
            };
            for (path, users) in files {
                let Ok(guarded) = self.limits.check(&path) else { continue };
                let Some(item) = self.measure(guarded)? else { continue };
                store.allocated_bytes += item.allocated_bytes;
                self.shared.insert(path, SharedFile { item, users });
            }
        }
        Ok(())
    }

    fn ollama(
        &mut self,
        finding: &Finding,
        prefix: &str,
        store: &mut ModelStore,
    ) -> Result<(), ScanError> {
        for folder in &finding.items {
            let lists = Lists::read(folder.path.as_path());
            let unclear = |path: &PathBuf| format!("{}: could not be read", path.display());
            store.not_looked_at.extend(lists.gaps.iter().map(unclear));

            let blobs = folder.path.as_path().join(ollama::BLOBS);
            let mut users: HashMap<&str, usize> = HashMap::new();
            let mut sizes: HashMap<&str, (u64, u64)> = HashMap::new();
            for name in lists.models.values().filter_map(|entry| entry.blobs.as_ref()).flatten() {
                *users.entry(name).or_default() += 1;
                if sizes.contains_key(name.as_str()) {
                    continue;
                }
                // Not there if it is a model in the cloud, or for another kind of Mac.
                let Ok(guarded) = self.guard.admit(&blobs.join(name)) else { continue };
                if let Some(item) = self.measure(guarded)? {
                    sizes.insert(name, (item.allocated_bytes, item.reclaimable_bytes));
                }
            }

            let kept_store = self.limits.check(folder.path.as_path()).err();
            for (name, entry) in &lists.models {
                let own = entry.blobs.clone().unwrap_or_default();
                let sizes = || own.iter().filter_map(|b| Some((b, sizes.get(b.as_str())?)));
                let single = |blob: &str| users.get(blob) == Some(&1);
                let largest = folder::largest(None, own.iter().map(|b| blobs.join(b)).collect());
                store.models.push(Model {
                    id: self.id(prefix, ModelKind::Model, name),
                    name: name.clone(),
                    kind: ModelKind::Model,
                    path: entry.path.display().to_string(),
                    allocated_bytes: sizes().map(|(_, size)| size.0).sum(),
                    reclaimable_bytes: sizes().filter(|(b, _)| single(b)).map(|(_, s)| s.1).sum(),
                    // Another list may name the same files.
                    upper_bound: !lists.gaps.is_empty(),
                    complete: entry.blobs.is_some(),
                    last_opened_unix_ms: largest.and_then(|file| file.opened_unix_ms),
                    changed_unix_ms: largest.and_then(|file| file.changed_unix_ms),
                    kept_because: if let Some(why) = &kept_store {
                        Some(why.to_string())
                    } else if entry.blobs.is_none() {
                        Some("Undust cannot read which files it has".into())
                    } else if !is_model_name(name) {
                        Some("its name is unusual, so only you should remove it".into())
                    } else {
                        None
                    },
                    source: Source::Ollama { store: folder.path.clone(), blobs: own },
                });
            }
        }
        Ok(())
    }

    /// `None` if it is not a file.
    fn measure(&mut self, path: GuardedPath) -> Result<Option<Item>, ScanError> {
        if !path.as_path().symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            return Ok(None);
        }
        let now = self.meter.measure(path.as_path(), &PathSet::default())?;
        Ok(Some(Item {
            path,
            logical_bytes: now.logical,
            allocated_bytes: now.allocated,
            reclaimable_bytes: now.reclaimable,
            files: now.files,
            changed_unix_ms: now.newest.and_then(unix_ms),
            last_used_unix_ms: now.last_used.and_then(unix_ms),
            owner: None,
            in_use: InUse::Unknown { reason: "not checked yet".into() },
            complete: now.gaps.is_empty(),
            fingerprint: now.fingerprint,
        }))
    }
}
