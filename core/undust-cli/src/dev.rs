//! `undust dev`: caches of developer tools, and the commands with which some of those
//! tools clean up by themselves.

use std::{error::Error, fmt::Write};

use clap::Args;
use undust_core::{
    Catalog, Cleaner, DeveloperPreview, PathGuard, SmartScan, SystemProbe,
    developer::DeveloperTool, rule::Category, system_trash,
};

use crate::{
    CleanArgs, Output,
    table::{SPACE_NOTE, action, ago, columns, hedged_size, printable, size, skipped_areas},
};

#[derive(Args)]
pub struct DevArgs {
    /// List every item, not only totals per rule
    #[arg(long, conflicts_with_all = ["json", "yes", "dry_run"])]
    items: bool,
    #[command(flatten)]
    clean: CleanArgs,
}

pub fn run(args: DevArgs, guard: &PathGuard) -> Result<Output, Box<dyn Error>> {
    let clean = &args.clean;
    let is_cleanup =
        clean.yes || clean.dry_run || !clean.tiers.is_empty() || !clean.rules.is_empty();
    if is_cleanup {
        return crate::run_clean(args.clean, Some(Category::Developer), false);
    }
    let catalog = Catalog::embedded()?;
    let options = crate::scan_options(guard.home());
    let scan = SmartScan::run(&catalog, &options, &SystemProbe)?;
    let preview = scan.developer(&Cleaner {
        catalog: &catalog,
        guard,
        probe: &SystemProbe,
        trash: &*system_trash(guard.home()),
        tools: &options.tools,
    });
    Ok(if clean.json { crate::json(&preview)? } else { table(&preview, args.items) }.into())
}

fn table(preview: &DeveloperPreview, show_items: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Developer caches: {}\n", size(preview.reclaimable_bytes));
    if preview.groups.is_empty() {
        out.push_str("  Nothing found.\n");
    } else {
        let header = ["APP / RULE", "SIZE", "ITEMS", "TIER", "ACTION", "LAST CHANGED"];
        let mut rows = vec![header.map(String::from).to_vec()];
        for group in &preview.groups {
            rows.push(vec![
                group.app.clone(),
                size(group.reclaimable_bytes),
                group.items.to_string(),
            ]);
            for entry in &group.entries {
                let rule = &entry.rule;
                let bytes = rule.reclaimable_bytes.unwrap_or(0);
                let changed = rule.items.iter().filter_map(|item| item.changed_unix_ms).max();
                rows.push(vec![
                    format!("  {}", rule.rule_id),
                    hedged_size(bytes, rule.complete, rule.upper_bound),
                    rule.items.len().to_string(),
                    format!("{} {}", entry.tier.number(), entry.tier),
                    action(rule.action, entry.tier).into(),
                    changed.map_or_else(|| "unknown".into(), ago),
                ]);
                if show_items {
                    rows.extend(rule.items.iter().map(|item| {
                        vec![
                            format!("    {}", printable(&item.path)),
                            hedged_size(item.reclaimable_bytes, item.complete, false),
                            String::new(),
                            String::new(),
                            String::new(),
                            item.changed_unix_ms.map_or_else(|| "unknown".into(), ago),
                        ]
                    }));
                }
            }
        }
        columns(&mut out, &rows);
    }

    out.push_str(
        "\nCommands of installed tools. They delete immediately and are not undoable:\n\n",
    );
    let (installed, missing): (Vec<_>, Vec<_>) =
        preview.tools.iter().partition(|tool| tool.program.is_some());
    if installed.is_empty() {
        out.push_str("  None of the tools that Undust knows is installed.\n");
    } else {
        let mut rows = vec![["RULE", "SIZE", "RUNS"].map(String::from).to_vec()];
        rows.extend(installed.into_iter().map(|tool| {
            let command = tool.rule.command.as_deref().unwrap_or_default().join(" ");
            vec![tool.rule.rule_id.clone(), command_size(tool), command]
        }));
        columns(&mut out, &rows);
    }
    if !missing.is_empty() {
        let names: Vec<_> = missing.iter().map(|tool| tool.tool.as_str()).collect();
        let _ = writeln!(out, "  Not installed: {}", names.join(", "));
    }
    out.push('\n');
    out.push_str(&skipped_areas(&preview.skipped_areas));
    if preview.unmeasured_places > 0 {
        let _ = writeln!(
            out,
            "{} place(s) could not be measured, see 'undust scan'.",
            preview.unmeasured_places
        );
    }
    out.push_str("Nothing was changed. No tool was started.\n");
    out.push_str("Preview a cleanup with 'undust dev --dry-run --rule <id>'.\n");
    if !preview.groups.is_empty() {
        out.push_str(SPACE_NOTE);
    }
    out
}

fn command_size(tool: &DeveloperTool) -> String {
    match tool.rule.reclaimable_bytes {
        _ if !tool.worth_asking => "nothing to clean".into(),
        Some(bytes) => hedged_size(bytes, tool.rule.complete, tool.rule.upper_bound),
        None => "unknown".into(),
    }
}
