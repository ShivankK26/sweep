//! Removing the models that the user picked.
//!
//! [`Cleaner::plan_models`] decides and changes nothing. [`Cleaner::remove_models`]
//! checks everything again. Folders go to the Trash like in every cleanup. For Ollama's
//! models the checks are those of `command.rs`: it has to be a known version, it has to
//! run, and it has to name a file of this model in the folder that Undust looked at.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::{
    Model, ModelLibrary, ModelStore, OLLAMA, Source, folder,
    ollama::{self, BLOBS, Blobs, Lists},
};
use crate::{
    Cleaner, Commands, GuardedPath, InUse, Rule, SkipReason, Tier,
    access::OffLimits,
    action::SpaceReturns,
    clean::{CleanReport, Skipped},
    command::{CommandOrder, PlannedCommand, Ran},
    guard::path_key,
    in_use::Activity,
    journal::{Journal, JournalError},
    lens::{Kept, trash::Limits},
    mover::Stop,
    rule::{Tool, ToolCheck},
    scan::Item,
    tool::{MODEL_QUESTION, MODEL_REMOVAL},
    undo,
};

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("nothing is selected")]
    NothingSelected,
    /// Then the whole request is refused.
    #[error("there is no model '{0}'")]
    NoSuchModel(String),
}

/// A checked list of removals. Only [`Cleaner::plan_models`] can make one.
#[derive(Clone, Debug, Serialize)]
pub struct RemovalPlan {
    /// Where the folders would go.
    pub trash_folder: String,
    moves: Vec<ModelMove>,
    commands: Vec<PlannedCommand>,
    pub skipped: Vec<Skipped>,
    #[serde(skip)]
    off_limits: OffLimits,
    /// What Ollama's models consist of, by name.
    #[serde(skip)]
    blobs: BTreeMap<String, Blobs>,
}

/// Something that would go to the Trash.
#[derive(Clone, Debug, Serialize)]
pub struct ModelMove {
    pub rule_id: String,
    pub tier: Tier,
    /// The name of the model. `None` for a file that only the picked ones share.
    pub model: Option<String>,
    #[serde(flatten)]
    item: Item,
}

impl ModelMove {
    pub fn path(&self) -> &GuardedPath {
        &self.item.path
    }

    pub fn reclaimable_bytes(&self) -> u64 {
        self.item.reclaimable_bytes
    }

    fn skipped(&self, reason: SkipReason) -> Skipped {
        Skipped {
            rule_id: self.rule_id.clone(),
            tier: self.tier,
            path: Some(self.item.path.to_string()),
            reclaimable_bytes: Some(self.item.reclaimable_bytes),
            reason,
        }
    }
}

impl RemovalPlan {
    pub fn moves(&self) -> &[ModelMove] {
        &self.moves
    }

    /// Each removes one model of Ollama.
    pub fn commands(&self) -> &[PlannedCommand] {
        &self.commands
    }

    pub fn is_empty(&self) -> bool {
        self.moves.is_empty() && self.commands.is_empty()
    }
}

impl From<Kept> for SkipReason {
    fn from(kept: Kept) -> Self {
        match kept {
            Kept::Guard(why) => SkipReason::Guard(why),
            Kept::Rule(app) => SkipReason::NeverTouch(app),
            Kept::NeedsAdmin => SkipReason::NeedsAdmin,
            Kept::Incomplete => SkipReason::Incomplete,
            other => SkipReason::Guard(other.to_string()),
        }
    }
}

/// How Undust recognises an Ollama that it can work with. Asked anything else, `ollama`
/// would start the app if it does not run.
fn ollama_tool() -> Tool {
    let version_command = ["ollama", "--version"].map(String::from).to_vec();
    Tool {
        name: "ollama".into(),
        version_command: version_command.clone(),
        versions: ">=0.1, <1".into(),
        locations: Vec::new(),
        checks: vec![ToolCheck {
            command: version_command,
            pattern: "^ollama version is ".into(),
            otherwise: "Ollama is not running, and only it can remove its models. Open it and \
                        try again"
                .into(),
        }],
    }
}

fn command(start: &[&str], name: &str) -> Vec<String> {
    start.iter().copied().chain([name]).map(String::from).collect()
}

impl Cleaner<'_> {
    /// Checks the picked models. Changes nothing, but asks Ollama about its models.
    ///
    /// The catalog of this cleaner has to be the whole one.
    pub fn plan_models(
        &self,
        library: &ModelLibrary,
        ids: &[String],
    ) -> Result<RemovalPlan, ModelError> {
        let ids: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
        if ids.is_empty() {
            return Err(ModelError::NothingSelected);
        }
        let mut picked: Vec<(&ModelStore, &Model)> = Vec::new();
        for id in ids {
            let model = library.models().find(|(_, model)| model.id == id);
            picked.push(model.ok_or_else(|| ModelError::NoSuchModel(id.into()))?);
        }

        let mut plan = RemovalPlan {
            trash_folder: self.trash.folder().display().to_string(),
            moves: Vec::new(),
            commands: Vec::new(),
            skipped: Vec::new(),
            off_limits: library.off_limits.clone(),
            blobs: BTreeMap::new(),
        };
        let mut activity = Activity::new(self.probe);
        for (store, model) in picked {
            let Some(rule) = self.catalog.get(&store.rule_id) else { continue };
            let result = match &model.source {
                Source::Folder(item) => {
                    let planned = ModelMove {
                        rule_id: rule.id.clone(),
                        tier: rule.effective_tier(),
                        model: Some(model.name.clone()),
                        item: item.clone(),
                    };
                    self.check_folder(rule, item, &plan.off_limits, &mut activity)
                        .map(|()| plan.moves.push(planned))
                }
                Source::Ollama { store, blobs } => self
                    .plan_ollama(rule, model, store, blobs, &plan.off_limits, &mut activity)
                    .map(|planned| {
                        plan.blobs.insert(model.name.clone(), blobs.clone());
                        plan.commands.push(planned);
                    }),
            };
            if let Err(reason) = result {
                plan.skipped.push(Skipped {
                    rule_id: rule.id.clone(),
                    tier: rule.effective_tier(),
                    path: Some(match &model.source {
                        Source::Folder(item) => item.path.to_string(),
                        Source::Ollama { .. } => model.name.clone(),
                    }),
                    reclaimable_bytes: Some(model.reclaimable_bytes),
                    reason,
                });
            }
        }
        self.plan_shared(library, &mut plan, &mut activity);
        Ok(plan)
    }

    /// Files that nothing but the planned folders links to.
    fn plan_shared(&self, library: &ModelLibrary, plan: &mut RemovalPlan, activity: &mut Activity) {
        let going: BTreeSet<PathBuf> =
            plan.moves.iter().map(|planned| planned.item.path.as_path().into()).collect();
        for shared in library.shared.values() {
            if !shared.users.is_subset(&going) {
                continue;
            }
            let user = |planned: &&ModelMove| shared.users.contains(planned.item.path.as_path());
            let Some(user) = plan.moves.iter().find(user) else { continue };
            let Some(rule) = self.catalog.get(&user.rule_id) else { continue };
            let planned = ModelMove { model: None, item: shared.item.clone(), ..user.clone() };
            match self.check_folder(rule, &shared.item, &plan.off_limits, activity) {
                Ok(()) => plan.moves.push(planned),
                Err(reason) => plan.skipped.push(planned.skipped(reason)),
            }
        }
    }

    fn check_folder(
        &self,
        rule: &Rule,
        item: &Item,
        off_limits: &OffLimits,
        activity: &mut Activity,
    ) -> Result<(), SkipReason> {
        self.check_limits(item.path.as_path(), off_limits)?;
        if !item.complete {
            return Err(SkipReason::Incomplete);
        }
        self.check_idle(rule, &[&item.path], activity)
    }

    /// The path guard, what tier 4 rules keep, and the user's rights.
    fn check_limits(&self, path: &Path, off_limits: &OffLimits) -> Result<GuardedPath, SkipReason> {
        let limits = Limits::new(self.guard, self.catalog, off_limits)
            .map_err(|e| SkipReason::Failed(e.to_string()))?;
        Ok(limits.check(path)?)
    }

    fn plan_ollama(
        &self,
        rule: &Rule,
        model: &Model,
        store: &GuardedPath,
        blobs: &Blobs,
        off_limits: &OffLimits,
        activity: &mut Activity,
    ) -> Result<PlannedCommand, SkipReason> {
        if let Some(why) = &model.kept_because {
            return Err(SkipReason::ToolCheck(why.clone()));
        }
        let (program, version) =
            self.check_ollama(&model.name, store, blobs, off_limits, activity)?;
        Ok(PlannedCommand {
            rule_id: rule.id.clone(),
            category: rule.category,
            tier: rule.effective_tier(),
            command: command(MODEL_REMOVAL, &model.name),
            undoable: false,
            space_returns: SpaceReturns::Immediately,
            program,
            version,
            paths: vec![store.clone()],
            reclaimable_bytes: Some(model.reclaimable_bytes),
            upper_bound: model.upper_bound,
            dry_run: None,
            rebuild_notes: rule.rebuild.notes.clone(),
            warning: rule.warning.clone(),
        })
    }

    /// Whether Ollama runs, does not use the model, and means the same one as Undust.
    fn check_ollama(
        &self,
        name: &str,
        store: &GuardedPath,
        blobs: &Blobs,
        off_limits: &OffLimits,
        activity: &mut Activity,
    ) -> Result<(PathBuf, String), SkipReason> {
        self.check_limits(store.as_path(), off_limits)?;
        let (program, version) = self.check_tool(&ollama_tool())?;
        let ask = |question: Vec<String>| {
            self.tools.ask(&program, &question).map_err(SkipReason::ToolCheck)
        };
        let loaded = ask(vec!["ollama".into(), "ps".into()])?;
        if ollama::is_loaded(&loaded.stdout, name) {
            return Err(SkipReason::InUse(format!(
                "Ollama has it loaded. 'ollama stop {name}' unloads it"
            )));
        }

        // Ollama may be set up to keep its models somewhere else.
        let shown = ask(command(MODEL_QUESTION, name))?;
        let file = ollama::model_file(&shown.stdout).ok_or_else(|| {
            SkipReason::ToolCheck(format!(
                "Ollama does not say where this model is. 'ollama rm {name}' removes it"
            ))
        })?;
        let folder = store.as_path().join(BLOBS);
        let is_here = match (file.parent().map(path_key), path_key(&folder)) {
            (Some(Ok(theirs)), Ok(ours)) => theirs == ours,
            _ => false,
        };
        let known = file
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| ollama::blob_name(name).is_some_and(|name| blobs.contains(&name)));
        if !is_here || !known {
            return Err(SkipReason::ToolCheck(format!(
                "Ollama uses {} for it, which is not the model that Undust found",
                file.display()
            )));
        }
        self.guard.admit(&file).map_err(|why| SkipReason::Guard(why.to_string()))?;

        let paths: Vec<PathBuf> = blobs.iter().map(|blob| folder.join(blob)).collect();
        match activity.check_open(&paths.iter().map(PathBuf::as_path).collect::<Vec<_>>()) {
            InUse::No | InUse::NotApplicable => Ok((program, version)),
            InUse::Yes { evidence } => Err(SkipReason::InUse(evidence)),
            InUse::Unknown { reason } => Err(SkipReason::InUseUnknown(reason)),
        }
    }

    /// Moves the planned folders to the Trash, then runs the planned commands if that
    /// is allowed. They delete immediately. What no longer passes every check stays.
    ///
    /// Finishes the records of an interrupted cleanup first.
    pub fn remove_models(
        &self,
        plan: &RemovalPlan,
        journal: &mut Journal,
        commands: Commands,
    ) -> Result<CleanReport, JournalError> {
        undo::recover(self.trash, journal)?;
        let mut report = CleanReport {
            run_id: journal.new_run(),
            moved: Vec::new(),
            ran: Vec::new(),
            skipped: plan.skipped.clone(),
            stopped: None,
        };
        let mut activity = Activity::new(self.probe);
        // Shared files come last: by then their downloads have to be gone.
        for planned in &plan.moves {
            match self.move_model(planned, &plan.off_limits, &report.run_id, journal, &mut activity)
            {
                Ok(moved) => report.moved.push(moved),
                Err(Stop::Item(reason)) => report.skipped.push(planned.skipped(reason)),
                Err(Stop::Everything(e)) => {
                    report.stopped = Some(format!(
                        "{e}. If an item was being moved, the next cleanup or undo finds it again"
                    ));
                    return Ok(report);
                }
            }
        }
        for planned in &plan.commands {
            let result = match commands {
                Commands::Allowed => {
                    self.run_ollama(planned, plan, &report.run_id, journal, &mut activity)
                }
                Commands::Forbidden => {
                    Err(SkipReason::CommandNotAllowed(planned.command.join(" ")).into())
                }
            };
            match result {
                Ok(ran) => report.ran.push(ran),
                Err(Stop::Item(reason)) => report.skipped.push(Skipped {
                    path: planned.command.last().cloned(),
                    ..planned.skipped(reason)
                }),
                Err(Stop::Everything(e)) => {
                    report.stopped =
                        Some(format!("{e}. '{}' may have run", planned.command.join(" ")));
                    return Ok(report);
                }
            }
        }
        Ok(report)
    }

    fn move_model(
        &self,
        planned: &ModelMove,
        off_limits: &OffLimits,
        run_id: &str,
        journal: &mut Journal,
        activity: &mut Activity,
    ) -> Result<crate::clean::Moved, Stop> {
        let path = planned.item.path.as_path();
        let rule = self.catalog.get(&planned.rule_id).ok_or(SkipReason::ReviewOnly)?;
        self.check_limits(path, off_limits)?;
        if planned.model.is_none() {
            // `blobs/<prefix>/<checksum>` in the cache.
            let users = path.ancestors().nth(3).and_then(folder::shared_files);
            if users.is_none_or(|users| users.contains_key(path)) {
                return Err(SkipReason::InUse("another download may need it".into()).into());
            }
        }
        self.move_item(rule, planned.tier, &planned.item, run_id, journal, activity)
    }

    fn run_ollama(
        &self,
        planned: &PlannedCommand,
        plan: &RemovalPlan,
        run_id: &str,
        journal: &mut Journal,
        activity: &mut Activity,
    ) -> Result<Ran, Stop> {
        let rule = self.catalog.get(OLLAMA).ok_or(SkipReason::ReviewOnly)?;
        let (Some(name), [store]) = (planned.command.last(), planned.paths.as_slice()) else {
            return Err(SkipReason::ReviewOnly.into());
        };
        let blobs = plan.blobs.get(name).ok_or(SkipReason::ReviewOnly)?;
        let now = || Lists::read(store.as_path()).models.remove(name);
        if now().and_then(|entry| entry.blobs).as_ref() != Some(blobs) {
            return Err(SkipReason::Changed.into());
        }
        let (program, version) =
            self.check_ollama(name, store, blobs, &plan.off_limits, activity)?;
        if (&program, &version) != (&planned.program, &planned.version) {
            return Err(
                SkipReason::ToolCheck("another version was installed just now".into()).into()
            );
        }
        let size = || self.folder_size(rule, std::slice::from_ref(store)).ok();
        let order = CommandOrder {
            rule_id: &planned.rule_id,
            tier: planned.tier,
            command: &planned.command,
            program: &program,
            version: &version,
            size_before: size(),
        };
        let mut ran = self.execute(&order, run_id, journal, size)?;
        if ran.error.is_none() && now().is_some() {
            ran.error = Some("Ollama says it is done, but the model is still there".into());
        }
        Ok(ran)
    }
}
