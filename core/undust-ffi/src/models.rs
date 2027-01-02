//! The AI Models screen's view of [`undust_core::models`].

use std::{path::PathBuf, sync::Arc};

use undust_core::{
    CancelToken, Catalog, Cleaner, Commands, InUseProbe, Journal, JournalError,
    ModelError as CoreError, ModelLibrary as CoreLibrary, PathGuard, RemovalPlan, ScanError,
    SystemProbe, Tools,
    models::{Model, ModelKind, ModelStore, Removal},
    system_trash,
};

use crate::{EngineError, scan_options, smart_scan::StayedItem};

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum ModelsError {
    #[error("the search was cancelled")]
    Cancelled,
    /// Another cleanup or undo runs right now. Trying again later helps.
    #[error("{0}")]
    Busy(String),
    /// Nothing was removed, because something in the request makes no sense.
    #[error("{0}")]
    Refused(String),
    /// The home folder, the rules or the journal cannot be used.
    #[error("{0}")]
    Unavailable(String),
}

impl From<ScanError> for ModelsError {
    fn from(error: ScanError) -> Self {
        match error {
            ScanError::Cancelled => Self::Cancelled,
            _ => Self::Unavailable(error.to_string()),
        }
    }
}

impl From<CoreError> for ModelsError {
    fn from(error: CoreError) -> Self {
        Self::Refused(error.to_string())
    }
}

impl From<JournalError> for ModelsError {
    fn from(error: JournalError) -> Self {
        match error {
            JournalError::Busy => Self::Busy(error.to_string()),
            _ => Self::Unavailable(error.to_string()),
        }
    }
}

impl From<EngineError> for ModelsError {
    fn from(error: EngineError) -> Self {
        Self::Unavailable(error.to_string())
    }
}

/// Mirrors [`ModelKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AiModelKind {
    Model,
    Dataset,
    Space,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AiModelStore {
    pub rule_id: String,
    pub app: String,
    /// Whether the app is, or was, on this Mac.
    pub found: bool,
    /// Whether removing one of its models can be undone. If not, its app deletes the
    /// model right away.
    pub undoable: bool,
    /// What it uses on the disk, with files that belong to no listed model.
    pub allocated_bytes: u64,
    pub rebuild_notes: String,
    pub warning: Option<String>,
    /// Places Undust could not look into, and why. Show this; never treat it as empty.
    pub not_looked_at: Vec<String>,
    /// The largest first.
    pub models: Vec<AiModel>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AiModel {
    /// For [`ModelLibrary::plan`].
    pub id: String,
    pub name: String,
    pub kind: AiModelKind,
    pub path: String,
    /// On the disk. Files that models share count for each of them.
    pub allocated_bytes: u64,
    /// What removing only this one gives back.
    pub reclaimable_bytes: u64,
    /// It may give back less than `reclaimable_bytes`.
    pub upper_bound: bool,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// macOS does not note every time, so it may have been later. `None` if not since
    /// the download.
    pub last_opened_unix_ms: Option<u64>,
    pub changed_unix_ms: Option<u64>,
    /// Why it cannot be removed, no matter when.
    pub kept_because: Option<String>,
}

impl From<&ModelStore> for AiModelStore {
    fn from(store: &ModelStore) -> Self {
        Self {
            rule_id: store.rule_id.clone(),
            app: store.app.clone(),
            found: store.found,
            undoable: store.removal == Removal::Trash,
            allocated_bytes: store.allocated_bytes,
            rebuild_notes: store.rebuild_notes.clone(),
            warning: store.warning.clone(),
            not_looked_at: store.not_looked_at.clone(),
            models: store.models.iter().map(Into::into).collect(),
        }
    }
}

impl From<&Model> for AiModel {
    fn from(model: &Model) -> Self {
        Self {
            id: model.id.clone(),
            name: model.name.clone(),
            kind: match model.kind {
                ModelKind::Model => AiModelKind::Model,
                ModelKind::Dataset => AiModelKind::Dataset,
                ModelKind::Space => AiModelKind::Space,
            },
            path: model.path.clone(),
            allocated_bytes: model.allocated_bytes,
            reclaimable_bytes: model.reclaimable_bytes,
            upper_bound: model.upper_bound,
            complete: model.complete,
            last_opened_unix_ms: model.last_opened_unix_ms,
            changed_unix_ms: model.changed_unix_ms,
            kept_because: model.kept_because.clone(),
        }
    }
}

type Probe = Arc<dyn InUseProbe + Send + Sync>;

/// Looks for AI models. Changes nothing and starts no programs.
#[derive(Debug, uniffi::Object)]
pub struct ModelSearch {
    home: PathBuf,
    cancel: CancelToken,
}

#[uniffi::export]
impl ModelSearch {
    #[uniffi::constructor]
    pub fn new(home: String) -> Self {
        Self { home: home.into(), cancel: CancelToken::default() }
    }

    /// Does the search. Call [`cancel`](Self::cancel) from another thread meanwhile.
    pub fn run(&self) -> Result<Arc<ModelLibrary>, ModelsError> {
        self.run_with(Arc::new(SystemProbe), None)
    }

    /// Makes [`run`](Self::run) fail soon with [`ModelsError::Cancelled`].
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl ModelSearch {
    /// Tests bring their own probe and tools.
    fn run_with(
        &self,
        probe: Probe,
        tools: Option<Tools>,
    ) -> Result<Arc<ModelLibrary>, ModelsError> {
        let guard = crate::guard(&self.home)?;
        let catalog = Catalog::embedded().map_err(EngineError::from)?;
        let mut options = scan_options(guard.home());
        options.walk.cancel = self.cancel.clone();
        if let Some(tools) = tools {
            options.tools = tools;
        }
        let library = CoreLibrary::scan(&catalog, &options, &*probe)?;
        Ok(Arc::new(ModelLibrary { library, guard, catalog, probe, tools: options.tools }))
    }
}

/// What a [`ModelSearch`] found.
#[derive(uniffi::Object)]
pub struct ModelLibrary {
    library: CoreLibrary,
    guard: PathGuard,
    catalog: Catalog,
    probe: Probe,
    tools: Tools,
}

/// A checked removal. Show it to the user, then pass it to [`ModelLibrary::remove`].
#[derive(Debug, uniffi::Object)]
pub struct ModelRemovalPlan(RemovalPlan);

/// Something that would go to the Trash.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ModelFolder {
    /// `None` for a file that only the picked models use.
    pub model: Option<String>,
    pub path: String,
    pub reclaimable_bytes: u64,
}

/// A model that its app would delete immediately and for good.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ModelCommand {
    /// E.g. `ollama rm llama3.2:latest`.
    pub command: String,
    pub tool_version: String,
    pub reclaimable_bytes: Option<u64>,
    /// The command may free less than `reclaimable_bytes`.
    pub upper_bound: bool,
}

#[uniffi::export]
impl ModelRemovalPlan {
    pub fn folders(&self) -> Vec<ModelFolder> {
        let moves = self.0.moves().iter();
        moves
            .map(|planned| ModelFolder {
                model: planned.model.clone(),
                path: planned.path().to_string(),
                reclaimable_bytes: planned.reclaimable_bytes(),
            })
            .collect()
    }

    /// If there are any, [`ModelLibrary::remove`] needs the user's agreement.
    pub fn commands(&self) -> Vec<ModelCommand> {
        let commands = self.0.commands().iter();
        commands
            .map(|planned| ModelCommand {
                command: planned.command.join(" "),
                tool_version: planned.version.clone(),
                reclaimable_bytes: planned.reclaimable_bytes,
                upper_bound: planned.upper_bound,
            })
            .collect()
    }

    /// Picked, but cannot be removed right now.
    pub fn staying(&self) -> Vec<StayedItem> {
        self.0.skipped.iter().map(StayedItem::from).collect()
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ModelRemovalResult {
    /// For [`crate::history::restore_session`]. `None` if nothing is in the Trash.
    pub session_id: Option<String>,
    pub moved_items: u64,
    /// Comes back once the Trash is emptied, not now.
    pub moved_bytes: u64,
    /// How many commands succeeded.
    pub deleted_models: u64,
    /// Free already. `None` if unknown.
    pub freed_bytes: Option<u64>,
    /// Picked, but still there, or not surely gone.
    pub stayed: Vec<StayedItem>,
    /// Why Undust stopped early.
    pub stopped: Option<String>,
}

#[uniffi::export]
impl ModelLibrary {
    /// One per app that Undust knows, also those that are not on this Mac.
    pub fn stores(&self) -> Vec<AiModelStore> {
        self.library.stores.iter().map(Into::into).collect()
    }

    /// Checks the models with these ids. Changes nothing, but starts Ollama's tool to
    /// ask it questions if one of its models is among them.
    pub fn plan(&self, ids: Vec<String>) -> Result<Arc<ModelRemovalPlan>, ModelsError> {
        let plan = self.with_cleaner(|cleaner| cleaner.plan_models(&self.library, &ids))?;
        Ok(Arc::new(ModelRemovalPlan(plan)))
    }

    /// Checks everything again and removes what is in the plan. Refuses to delete
    /// anything for good unless the user agreed to exactly that.
    pub fn remove(
        &self,
        plan: &ModelRemovalPlan,
        user_agreed_to_permanent_deletion: bool,
    ) -> Result<ModelRemovalResult, ModelsError> {
        let commands = match (user_agreed_to_permanent_deletion, plan.0.commands().is_empty()) {
            (true, _) => Commands::Allowed,
            (false, true) => Commands::Forbidden,
            (false, false) => {
                let why = "the user has to agree to a permanent deletion first";
                return Err(ModelsError::Refused(why.into()));
            }
        };
        let mut journal = Journal::open(self.guard.home())?;
        let report =
            self.with_cleaner(|cleaner| cleaner.remove_models(&plan.0, &mut journal, commands))?;
        let failed = report.ran.iter().filter_map(|ran| {
            Some(StayedItem {
                path: ran.command.last().cloned().unwrap_or_default(),
                reason: ran.error.clone()?,
                failed: true,
            })
        });
        let freed = report.ran.iter().map(|ran| ran.freed_bytes);
        Ok(ModelRemovalResult {
            moved_items: report.moved.len() as u64,
            moved_bytes: report.moved_bytes(),
            deleted_models: report.ran.iter().filter(|ran| ran.error.is_none()).count() as u64,
            freed_bytes: freed.sum(),
            stayed: report.skipped.iter().map(StayedItem::from).chain(failed).collect(),
            stopped: report.stopped,
            session_id: (!report.moved.is_empty()).then_some(report.run_id),
        })
    }
}

impl ModelLibrary {
    fn with_cleaner<T>(&self, work: impl FnOnce(&Cleaner) -> T) -> T {
        work(&Cleaner {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &*self.probe,
            trash: &*system_trash(self.guard.home()),
            tools: &self.tools,
        })
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::{fs, path::Path, process::Command};

    use super::*;
    use crate::{history::restore_session, smart_scan::tests::add, tests::Idle};

    const LIST: &str = ".ollama/models/manifests/registry.ollama.ai/library/tiny/latest";

    fn library(home: &Path) -> Arc<ModelLibrary> {
        let tools = Tools::in_dirs(home, [home.join("bin")]);
        let search = ModelSearch::new(home.display().to_string());
        search.run_with(Arc::new(Idle), Some(tools)).unwrap()
    }

    /// Adds a model of Ollama and a program that can delete it.
    fn add_ollama(home: &Path) -> PathBuf {
        let name = format!("sha256-{}", "a".repeat(64));
        let blob = home.join(".ollama/models/blobs").join(&name);
        for path in [&blob, &home.join(LIST), &home.join("bin/ollama")] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
        }
        fs::write(&blob, [1; 9000]).unwrap();
        let list = format!(r#"{{"layers": [{{"digest": "{}"}}]}}"#, name.replace('-', ":"));
        fs::write(home.join(LIST), list).unwrap();
        let script = format!(
            r#"#!/bin/sh
case "$*" in
  --version) echo ollama version is 0.40.26 ;;
  ps) echo NAME ;;
  "show --modelfile tiny:latest") echo "FROM $HOME/.ollama/models/blobs/{name}" ;;
  "rm tiny:latest") rm "$HOME/{LIST}" "$HOME/.ollama/models/blobs/{name}" ;;
  *) exit 2 ;;
esac
"#
        );
        // See `home_with_go`.
        let written = Command::new("sh")
            .args(["-c", r#"printf %s "$1" > "$2" && chmod 755 "$2""#, "sh", &script])
            .arg(home.join("bin/ollama"))
            .status();
        assert!(written.unwrap().success());
        blob
    }

    #[test]
    fn models_are_listed_removed_and_restored() {
        let home = tempfile::tempdir().unwrap();
        let folder = add(home.path(), ".lmstudio/models/org/Tiny");
        let library = library(home.path());
        let stores = library.stores();
        let apps: Vec<_> =
            stores.iter().map(|s| (s.app.as_str(), s.found, s.undoable, s.models.len())).collect();
        let expected = [
            ("Hugging Face", false, true, 0),
            ("LM Studio", true, true, 1),
            ("Ollama", false, false, 0),
        ];
        assert_eq!(apps, expected);
        let model = &stores[1].models[0];
        assert_eq!((model.name.as_str(), &model.path), ("org/Tiny", &folder));
        assert!(model.kind == AiModelKind::Model && model.reclaimable_bytes >= 9000);

        for wrong in [vec![], vec![model.id.clone(), "/etc/hosts".into()], vec![folder.clone()]] {
            assert!(matches!(library.plan(wrong), Err(ModelsError::Refused(_))));
        }
        let plan = library.plan(vec![model.id.clone()]).unwrap();
        assert_eq!((plan.commands().len(), plan.staying().len()), (0, 0));
        assert_eq!((plan.folders().len(), &plan.folders()[0].path), (1, &folder));
        let result = library.remove(&plan, false).unwrap();
        assert_eq!((result.moved_items, result.deleted_models), (1, 0));
        assert!(result.moved_bytes >= 9000 && result.stayed.is_empty());
        assert!(!Path::new(&folder).exists());

        let root = home.path().display().to_string();
        let restored = restore_session(root, result.session_id.unwrap()).unwrap();
        assert!(restored.iter().all(|item| item.is_back));
        assert!(Path::new(&folder).join("x").exists());
    }

    #[test]
    fn ollama_deletes_only_with_the_users_agreement() {
        let home = tempfile::tempdir().unwrap();
        let blob = add_ollama(home.path());
        let library = library(home.path());
        let plan = library.plan(vec!["ollama:tiny:latest".into()]).unwrap();
        let commands = plan.commands();
        assert_eq!(commands[0].command, "ollama rm tiny:latest");
        assert_eq!(commands[0].tool_version, "0.40.26");
        assert!(plan.folders().is_empty());

        let error = library.remove(&plan, false).unwrap_err();
        assert!(matches!(&error, ModelsError::Refused(why) if why.contains("agree")), "{error}");
        assert!(blob.exists());
        let result = library.remove(&plan, true).unwrap();
        assert_eq!((result.deleted_models, result.moved_items), (1, 0));
        assert_eq!((result.session_id, result.stopped), (None, None));
        assert!(result.freed_bytes.unwrap() >= 9000 && !blob.exists());
    }

    #[test]
    fn errors_say_what_is_wrong() {
        let nowhere = ModelSearch::new("/nonexistent".into()).run();
        assert!(matches!(nowhere, Err(ModelsError::Unavailable(_))));
        let home = tempfile::tempdir().unwrap();
        let search = ModelSearch::new(home.path().display().to_string());
        search.cancel();
        assert!(matches!(search.run(), Err(ModelsError::Cancelled)));

        add(home.path(), ".lmstudio/models/org/Tiny");
        let library = library(home.path());
        let plan = library.plan(vec!["lm-studio:org/Tiny".into()]).unwrap();
        let _other = Journal::open(&home.path().canonicalize().unwrap()).unwrap();
        assert!(matches!(library.remove(&plan, false), Err(ModelsError::Busy(_))));
    }
}
