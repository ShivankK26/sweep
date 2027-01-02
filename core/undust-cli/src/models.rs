//! `undust models`: AI models on this Mac, and removing single ones.

use std::{error::Error, fmt::Write};

use clap::{Args, Subcommand};
use undust_core::{
    Catalog, Cleaner, Commands, Journal, ModelLibrary, PathGuard, RemovalPlan, SystemProbe,
    models::{ModelStore, Removal},
    system_trash,
};

use crate::{
    CleanOutput, Output,
    table::{
        self, SPACE_NOTE, ago, columns, count, hedged_size, notes, planned_command, printable,
        size, skipped,
    },
};

#[derive(Args)]
pub struct ModelsArgs {
    /// Print the list as JSON
    #[arg(long)]
    json: bool,
    #[command(subcommand)]
    command: Option<ModelsCommand>,
}

#[derive(Subcommand)]
enum ModelsCommand {
    /// Remove single models. Only shows a preview unless you add --yes
    #[command(visible_alias = "rm")]
    Remove(RemoveArgs),
}

#[derive(Args)]
struct RemoveArgs {
    /// Ids or names, as 'undust models' lists them
    #[arg(required = true, value_name = "MODEL")]
    models: Vec<String>,
    /// Really remove them. Folders go to the Trash
    #[arg(long)]
    yes: bool,
    /// Together with --yes: also let Ollama delete its models. That happens immediately
    /// and cannot be undone
    #[arg(long)]
    allow_commands: bool,
    /// Only show what would happen. This is the default
    #[arg(long, conflicts_with = "yes")]
    dry_run: bool,
    /// Print the preview or the result as JSON
    #[arg(long)]
    json: bool,
}

pub fn run(args: ModelsArgs, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    let catalog = Catalog::embedded()?;
    let options = crate::scan_options(guard.home());
    let library = ModelLibrary::scan(&catalog, &options, &SystemProbe)?;
    let Some(ModelsCommand::Remove(remove)) = args.command else {
        return Ok(if args.json { crate::json(&library)? } else { list(&library) }.into());
    };

    let ids =
        remove.models.iter().map(|text| resolve(&library, text)).collect::<Result<Vec<_>, _>>()?;
    let trash = system_trash(guard.home());
    let cleaner = Cleaner {
        catalog: &catalog,
        guard,
        probe: &SystemProbe,
        trash: &*trash,
        tools: &options.tools,
    };
    let plan = cleaner.plan_models(&library, &ids)?;
    if !remove.yes {
        return Ok(if remove.json { crate::json(&plan)? } else { preview(&plan) }.into());
    }
    if !plan.commands().is_empty() && !remove.allow_commands {
        return Err(format!(
            "'{}' deletes immediately and is not undoable. Add --allow-commands if you want that. \
             Nothing was removed",
            plan.commands()[0].command.join(" ")
        )
        .into());
    }
    let mut journal = Journal::open(guard.home())?;
    let commands = if remove.allow_commands { Commands::Allowed } else { Commands::Forbidden };
    let result = cleaner.remove_models(&plan, &mut journal, commands)?;
    let text = if remove.json || args.json {
        crate::json(&CleanOutput::new(&result))?
    } else {
        table::cleaned(&result, table::Detail::picked(&guard.home().to_string_lossy()))
            + &table::journal_notes(&journal)
    };
    Ok(Output { text, ok: result.is_ok() })
}

/// An id, or a name that only one model has.
fn resolve(library: &ModelLibrary, text: &str) -> Result<String, String> {
    if library.models().any(|(_, model)| model.id == text) {
        return Ok(text.into());
    }
    let named: Vec<_> = library.models().filter(|(_, model)| model.name == text).collect();
    match named.as_slice() {
        [] => Err(format!("there is no model '{text}', see 'undust models'")),
        [(_, model)] => Ok(model.id.clone()),
        several => {
            let ids: Vec<_> = several.iter().map(|(_, model)| model.id.as_str()).collect();
            Err(format!("'{text}' can be any of these: {}", ids.join(", ")))
        }
    }
}

fn list(library: &ModelLibrary) -> String {
    let mut out = String::new();
    let (found, missing): (Vec<_>, Vec<_>) = library.stores.iter().partition(|store| store.found);
    for store in found {
        one_store(&mut out, store);
    }
    if !missing.is_empty() {
        let names: Vec<_> = missing.iter().map(|store| store.app.as_str()).collect();
        let _ = writeln!(out, "Not found on this Mac: {}\n", names.join(", "));
    }
    out.push_str("Nothing was changed. No program was started.\n");
    if library.models().next().is_some() {
        out.push_str("Preview removing one with 'undust models remove <id>'.\n");
        out.push_str(
            "FREES is what comes back if only that model goes: models can share files.\n\
             macOS does not note every use, so LAST OPENED can be too early.\n",
        );
    }
    out
}

fn one_store(out: &mut String, store: &ModelStore) {
    let how = match store.removal {
        Removal::Trash => "models go to the Trash (undoable)",
        Removal::Command => "its own command deletes models (not undoable)",
    };
    let _ = writeln!(out, "{}: {}, {how}\n", store.app, size(store.allocated_bytes));
    if store.models.is_empty() {
        out.push_str("  No models.\n");
    } else {
        let header = ["ID", "SIZE", "FREES", "LAST OPENED", "DOWNLOADED OR CHANGED", "NOTE"];
        let mut rows = vec![header.map(String::from).to_vec()];
        rows.extend(store.models.iter().map(|model| {
            let kept = model.kept_because.as_ref();
            vec![
                printable(&model.id),
                hedged_size(model.allocated_bytes, model.complete, false),
                hedged_size(model.reclaimable_bytes, model.complete, model.upper_bound),
                model.last_opened_unix_ms.map_or_else(|| "-".into(), ago),
                model.changed_unix_ms.map_or_else(|| "unknown".into(), ago),
                kept.map_or_else(String::new, |why| format!("stays: {}", printable(why))),
            ]
        }));
        columns(out, &rows);
    }
    out.push('\n');
    notes(out, "Not looked at", store.not_looked_at.iter().map(|gap| printable(gap)));
}

fn preview(plan: &RemovalPlan) -> String {
    let mut out = String::from("Preview: nothing was changed.\n\n");
    let moves = plan.moves();
    if !moves.is_empty() {
        let total: u64 = moves.iter().map(|planned| planned.reclaimable_bytes()).sum();
        let _ =
            writeln!(out, "Would move {} ({}) to the Trash:\n", count(moves.len()), size(total));
        for planned in moves {
            let what = planned
                .model
                .as_deref()
                .map_or_else(|| "a file that only these models use".into(), printable);
            let _ = writeln!(out, "  {what}  {}", size(planned.reclaimable_bytes()));
            let _ = writeln!(out, "    {}", printable(&planned.path().to_string()));
        }
        out.push('\n');
    }
    if !plan.commands().is_empty() {
        out.push_str("Would let the owner app delete for good:\n");
        for command in plan.commands() {
            planned_command(&mut out, command);
        }
        out.push('\n');
    }
    skipped(&mut out, &plan.skipped);
    if plan.is_empty() {
        out.push_str("Nothing would be removed.\n");
    }
    if !moves.is_empty() {
        out.push_str(SPACE_NOTE);
        out.push_str("Add --yes to move them. 'undust undo last' puts them back.\n");
    }
    if !plan.commands().is_empty() {
        out.push_str("Add --yes --allow-commands to delete. Nothing can undo that.\n");
    }
    out
}
