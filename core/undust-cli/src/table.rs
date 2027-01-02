//! Plain-text output for people. Scripts should use `--json`.

use std::{
    fmt::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::style::{Cell, Column, Style, Table, gb, hedged_gb};

use undust_core::{
    Catalog, CleanReport, History, InUse, MemorySnapshot, Plan, PlannedCommand, Preview,
    ProtectedArea, ScanReport, SkipReason, Tier, UndoOutcome, UnmeasuredReason,
    clean::Skipped,
    journal::Event,
    memory::{Pressure, SuspectKind, SystemMemory, format_memory},
    rule::{ActionType, Category},
    scan::{Finding, UnknownFolders, Unmatched, WithheldReason},
    smart_scan::RuleGroup,
    undo::{PastCommand, UndoableItem, Undone},
};

pub const SPACE_NOTE: &str = "It waits 7 days in Undust's quarantine, then goes on to the Trash.\n\
    The space returns once you empty the Trash. Sooner: undust quarantine --release\n";

/// For when macOS did not let Undust look or move something.
pub const TRASH_ACCESS_NOTE: &str = "\nmacOS may be keeping Undust out of the Trash. Allow Full \
     Disk Access for your terminal in System Settings, or drag the item out of the Trash in \
     Finder.\n";

const MAX_NOTES: usize = 10;

/// Lines of a tool's own dry run in the preview.
const MAX_DRY_RUN: usize = 5;

/// Decimal units, like Finder.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "kB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    // 999.95 would print as "1000.0".
    while value >= if unit == 0 { 1000.0 } else { 999.95 } && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} bytes") } else { format!("{value:.1} {}", UNITS[unit]) }
}

/// "up to" if the action may free less, "at least" if parts were unreadable.
fn finding_size(finding: &Finding) -> String {
    let complete = finding.items.iter().all(|item| item.complete);
    hedged_gb(finding.shown_bytes(), complete, finding.upper_bound && finding.tier.is_actionable())
}

pub fn hedged_size(bytes: u64, complete: bool, upper_bound: bool) -> String {
    let size = size(bytes);
    match (complete, upper_bound) {
        (true, false) => size,
        (true, true) => format!("≤ {size}"),
        (false, false) => format!("≥ {size}"),
        (false, true) => format!("~ {size}"),
    }
}

pub fn action(action: ActionType, tier: Tier) -> &'static str {
    match action {
        ActionType::Trash => "Trash (undoable)",
        ActionType::NativeCommand => "command (not undoable)",
        ActionType::ReviewOnly if tier == Tier::Keep => "none, keep",
        ActionType::ReviewOnly => "review only",
        ActionType::OpenUi => "open the app",
    }
}

fn in_use(state: &InUse) -> String {
    match state {
        InUse::NotApplicable => "-".into(),
        InUse::No => "no".into(),
        InUse::Yes { evidence } => format!("YES: {evidence}"),
        InUse::Unknown { .. } => "unknown".into(),
    }
}

/// Lays out rows in columns; the second column is right-aligned.
pub fn columns(out: &mut String, rows: &[Vec<String>]) {
    let count = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |c: usize| {
        rows.iter().filter_map(|r| r.get(c)).map(|s| s.chars().count()).max().unwrap_or(0)
    };
    let widths: Vec<usize> = (0..count).map(width).collect();
    for row in rows {
        let mut line = String::from(" ");
        for (c, cell) in row.iter().enumerate() {
            let w = widths[c];
            let _ =
                if c == 1 { write!(line, " {cell:>w$} ") } else { write!(line, " {cell:<w$} ") };
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
}

/// Control characters in file names must not reach the terminal, nor those that
/// change the direction of text and can make a name look like another one.
pub fn printable(path: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    };
    path.chars().map(|c| if hidden(c) { '\u{FFFD}' } else { c }).collect()
}

/// How much of what a rule found is selected.
fn selected(rule: &RuleGroup) -> String {
    if rule.kept_because == Some(SkipReason::TierNeverCleaned) {
        return "never".into();
    }
    let selected = rule.items.iter().filter(|item| item.selected).count();
    if rule.command_selected || (selected > 0 && selected == rule.items.len()) {
        "yes".into()
    } else if selected > 0 {
        format!("{selected} of {}", rule.items.len())
    } else {
        "no".into()
    }
}

/// Items of a rule in the short list.
const TOP_ITEMS: usize = 3;

/// `~/…` instead of the whole path.
pub fn short(path: &str, home: &str) -> String {
    let inside = path.strip_prefix(home).filter(|rest| rest.starts_with('/'));
    printable(&inside.map_or_else(|| path.into(), |rest| format!("~{rest}")))
}

fn last_used(at: Option<u64>) -> String {
    at.map_or_else(|| "unknown".into(), |at| format!("used {}", ago(at)))
}

/// Why `du` says more: what a scan shows is what removing it gives back.
fn shared(out: &mut String, finding: &Finding) {
    if let Some(shared) = finding.shared_bytes() {
        let _ = writeln!(
            out,
            "  {} on the disk. Hard links or clones elsewhere, such as in projects, share {} of \
             it, which stays.",
            gb(finding.allocated_bytes),
            gb(shared)
        );
    }
}

/// The items of a rule, the largest first.
fn items(out: &mut String, finding: &Finding, home: &str, limit: usize) {
    let mut rows: Vec<_> = finding
        .items
        .iter()
        .take(limit)
        .map(|item| {
            // The table above shows it if the app runs.
            let used = match &item.in_use {
                InUse::Yes { evidence } if finding.in_use.is_clear() => {
                    format!("IN USE: {}", printable(evidence))
                }
                _ => String::new(),
            };
            vec![
                String::new(),
                hedged_gb(item.shown_bytes(finding.tier), item.complete, false),
                short(&item.path.to_string(), home),
                last_used(item.last_used_unix_ms),
                used,
            ]
        })
        .collect();
    let rest = finding.items.get(limit..).unwrap_or_default();
    if !rest.is_empty() {
        let bytes = rest.iter().map(|item| item.shown_bytes(finding.tier)).sum();
        let more = format!("… and {} more, see --items", rest.len());
        rows.push(vec![String::new(), gb(bytes), more]);
    }
    columns(out, &rows);
}

/// Large folders that no rule knows.
fn unknown_folders(out: &mut String, unknown: &UnknownFolders, home: &str) {
    let min = size(unknown.min_bytes);
    if unknown.folders.is_empty() {
        let _ = writeln!(out, "Unknown folders of {min} or more: none found\n");
        return;
    }
    let total = unknown.folders.iter().map(|folder| folder.allocated_bytes).sum();
    let _ = writeln!(
        out,
        "Tier 2  Check first, unknown: {}\n  Folders of {min} or more that no rule knows. \
         Only to look at, Undust does not clean them.",
        gb(total)
    );
    let mut rows = vec![["", "SIZE", "FOLDER", "OWNER", "LAST USE", ""].map(String::from).to_vec()];
    rows.extend(unknown.folders.iter().map(|folder| {
        let owner = folder.owner.as_ref();
        let owner = owner.and_then(|owner| owner.name.as_ref().or(owner.bundle_id.as_ref()));
        let mut notes = Vec::new();
        if let InUse::Yes { evidence } = &folder.in_use {
            notes.push(format!("IN USE: {}", printable(evidence)));
        }
        if folder.partly_known {
            notes.push("without what is listed above".into());
        }
        vec![
            String::new(),
            hedged_gb(folder.allocated_bytes, folder.complete, false),
            short(&folder.path, home),
            owner.map_or_else(|| "unknown".into(), |owner| printable(owner)),
            last_used(folder.last_used_unix_ms),
            notes.join(", "),
        ]
    }));
    columns(out, &rows);
    out.push('\n');
}

fn unmatched(out: &mut String, rules: &[Unmatched]) {
    let _ = writeln!(out, "Rules that found nothing ({}):", rules.len());
    let mut rows = vec![["RULE", "TIER", "WHY", "LOOKED AT"].map(String::from).to_vec()];
    for rule in rules {
        let mut places = rule.looked_at.iter();
        rows.push(vec![
            rule.rule_id.clone(),
            rule.tier.number().to_string(),
            rule.reason.label().into(),
            places.next().cloned().unwrap_or_else(|| "-".into()),
        ]);
        rows.extend(
            places.map(|place| vec![String::new(), String::new(), String::new(), place.clone()]),
        );
    }
    columns(out, &rows);
    out.push('\n');
}

/// What `undust clean` selects by itself, and what `--tier 2` would add, so that the two do not
/// seem to disagree.
fn selection(preview: &Preview) -> String {
    let mut out = format!(
        "'undust clean' selects tier 1 only: {}, {}.",
        count(preview.selected.items),
        gb(preview.selected.reclaimable_bytes)
    );
    let tier_2 = preview.tiers.iter().filter(|t| t.tier == Tier::CheckFirst);
    let rules = tier_2.flat_map(|t| &t.categories).flat_map(|c| &c.rules);
    let offered = rules.flat_map(|r| &r.items).filter(|i| i.selectable);
    let (items, bytes) = offered.fold((0, 0), |(n, b), i| (n + 1, b + i.reclaimable_bytes));
    if items > 0 {
        let _ = write!(
            out,
            " 'undust clean --tier 2' selects {}, {} of tier 2.",
            count(items),
            gb(bytes)
        );
    }
    out.push('\n');
    out
}

/// `preview` is there if every rule ran.
pub fn report(
    report: &ScanReport,
    preview: Option<&Preview>,
    show_items: bool,
    show_unmatched: bool,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Undust looked at {} (read-only)\n", printable(&report.root));

    for total in &report.tiers {
        let _ = write!(out, "Tier {}  {}", total.tier.number(), total.label);
        if total.items == 0 {
            out.push_str(": nothing found\n\n");
            continue;
        }
        let _ = writeln!(out, ": {}", gb(total.shown_bytes()));
        let mut rows = vec![
            ["RULE", "SIZE", "ITEMS", "ACTION", "IN USE", "SELECTED"].map(String::from).to_vec(),
        ];
        if preview.is_none() {
            rows[0].pop();
        }
        let findings = || report.findings.iter().filter(|f| f.tier == total.tier);
        let mut category = None;
        for f in findings() {
            if category.replace(f.category) != Some(f.category) {
                let same = || findings().filter(|other| other.category == f.category);
                rows.push(vec![
                    f.category.label().into(),
                    gb(same().map(Finding::shown_bytes).sum()),
                    same().map(|f| f.items.len()).sum::<usize>().to_string(),
                ]);
            }
            rows.push(vec![
                format!("  {}", f.rule_id),
                finding_size(f),
                f.items.len().to_string(),
                action(f.action, f.tier).into(),
                in_use(&f.in_use),
            ]);
            let rule = preview.and_then(|p| p.rules().find(|rule| rule.rule_id == f.rule_id));
            rows.last_mut().into_iter().for_each(|row| row.extend(rule.map(selected)));
        }
        columns(&mut out, &rows);
        for f in findings() {
            if show_items {
                let _ = writeln!(out, "\n  {}: {}", f.rule_id, f.explanation);
                shared(&mut out, f);
                if let Some(warning) = &f.warning {
                    let _ = writeln!(out, "  Note: {warning}");
                }
                items(&mut out, f, &report.root, usize::MAX);
            } else {
                let _ = writeln!(out, "\n  {}", f.rule_id);
                shared(&mut out, f);
                items(&mut out, f, &report.root, TOP_ITEMS);
            }
        }
        out.push('\n');
    }
    if let Some(unknown) = &report.unknown {
        unknown_folders(&mut out, unknown, &report.root);
        out.push_str(
            "Messages, Mail and what macOS keeps for itself are not in this list, see \
             'undust kept'.\n\n",
        );
    }
    if show_unmatched {
        unmatched(&mut out, &report.unmatched);
    }

    let needs_access = UnmeasuredReason::NeedsFullDiskAccess;
    let gaps = report.unmeasured.iter().map(|u| {
        let what = u.path.as_deref().map_or_else(|| u.rule_id.clone(), printable);
        (what, u.reason)
    });
    let others = report.unknown.iter().flat_map(|unknown| &unknown.unmeasured);
    let mut lines: Vec<String> = Vec::new();
    for (what, reason) in gaps.chain(others.map(|gap| (printable(&gap.path), gap.reason))) {
        let line = format!("{what}: {}", reason.label());
        if reason != needs_access && !lines.contains(&line) {
            lines.push(line);
        }
    }
    notes(&mut out, "Unmeasured, so not in the totals", lines.into_iter());
    let skipped = skipped_areas(&report.skipped_areas);
    if !skipped.is_empty() {
        out.push_str(&skipped);
        out.push('\n');
    }
    // "Handled by" a rule that could not look there, such as into a folder that macOS locks,
    // would claim too much: nobody handled it. The JSON report keeps the line.
    let looked = |rule_id: &str, path: &str| {
        let path = Path::new(path);
        report.findings.iter().filter(|f| f.rule_id == rule_id).flat_map(|f| &f.items).any(|item| {
            let place = item.path.as_path();
            path.starts_with(place) || place.starts_with(path)
        })
    };
    let offered = report.withheld.iter().filter(|w| match &w.reason {
        WithheldReason::CoveredByRule(rule) => looked(rule, &w.path),
        _ => true,
    });
    let lines: Vec<String> = offered
        .map(|w| {
            let why = match &w.reason {
                WithheldReason::Guard(why) => why.clone(),
                WithheldReason::NeverTouch(path) => {
                    format!("contains protected {}", printable(path))
                }
                WithheldReason::CoveredByRule(rule) => format!("handled by {rule}"),
                WithheldReason::KeptVersion(why) => why.clone(),
            };
            format!("{}: {why}", printable(&w.path))
        })
        .collect();
    notes(&mut out, "Found but not offered", lines.into_iter());

    if let Some(preview) = preview {
        out.push_str(&selection(preview));
    }
    if report.findings.iter().any(|f| f.tier != f.declared_tier) {
        out.push_str(
            "Rules nobody has measured on a real Mac yet are listed as \"Check first\".\n",
        );
    }
    if report.findings.iter().any(|f| f.undoable == Some(true)) {
        out.push_str(
            "Moved items wait 7 days in Undust's quarantine, then go on to the Trash.\n\
             Their space returns only once you empty the Trash.\n",
        );
    }
    let shared: u64 = report
        .tiers
        .iter()
        .filter(|t| t.tier.is_actionable())
        .map(|t| t.allocated_bytes.saturating_sub(t.reclaimable_bytes))
        .sum();
    if shared > 0 {
        let _ = writeln!(
            out,
            "Sizes of tiers 1 and 2 are what you would get back. Another {} is shared with other \
             files and may stay. Those of tiers 3 and 4 are the space on the disk, as in 'undust \
             report'.",
            gb(shared)
        );
    }
    if !report.accounting.apfs_clones_detected {
        out.push_str("APFS clones could not be detected, so some sizes may be too high.\n");
    }
    out.push_str("Nothing was changed.\n");
    out
}

/// What a scan in partial mode left out. Empty if it left out nothing.
pub fn skipped_areas(areas: &[ProtectedArea]) -> String {
    let names: Vec<_> = areas.iter().map(|area| printable(&area.name)).collect();
    if names.is_empty() {
        return String::new();
    }
    format!(
        "Partial mode: skipped {} area(s) that need Full Disk Access, see 'undust doctor':\n  {}\n",
        names.len(),
        names.join("\n  ")
    )
}

pub fn notes(out: &mut String, title: &str, lines: impl ExactSizeIterator<Item = String>) {
    let total = lines.len();
    if total == 0 {
        return;
    }
    let _ = writeln!(out, "{title} ({total}):");
    for line in lines.take(MAX_NOTES) {
        let _ = writeln!(out, "  {line}");
    }
    if total > MAX_NOTES {
        let _ = writeln!(out, "  … and {} more, see --json", total - MAX_NOTES);
    }
    out.push('\n');
}

pub fn count(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{n} items") }
}

pub fn commands(n: usize) -> String {
    if n == 1 { "1 command".into() } else { format!("{n} commands") }
}

pub fn planned_command(out: &mut String, planned: &PlannedCommand) {
    let size = match (planned.reclaimable_bytes, planned.upper_bound) {
        (None, _) => "size unknown".into(),
        (Some(bytes), false) => gb(bytes),
        (Some(bytes), true) => format!("≤ {}", gb(bytes)),
    };
    let _ = writeln!(
        out,
        "\n  {} (tier {}, {})  {size}",
        planned.rule_id,
        planned.tier.number(),
        planned.tier
    );
    let _ =
        writeln!(out, "    runs {}, not undoable, deletes immediately", planned.command.join(" "));
    let program = printable(&planned.program.to_string_lossy());
    let _ = writeln!(out, "    {program}, version {}", printable(&planned.version));
    for path in &planned.paths {
        let _ = writeln!(out, "    works in {}", printable(&path.to_string()));
    }
    let _ = writeln!(out, "    afterwards: {}", planned.rebuild_notes);
    if let Some(warning) = &planned.warning {
        let _ = writeln!(out, "    note: {warning}");
    }
    let Some(dry_run) = &planned.dry_run else {
        out.push_str("    this tool cannot say in advance what exactly it will delete\n");
        return;
    };
    let _ = writeln!(out, "    {} says:", dry_run.command.join(" "));
    if dry_run.lines.is_empty() {
        out.push_str("      (nothing)\n");
    }
    for line in dry_run.lines.iter().take(MAX_DRY_RUN) {
        let _ = writeln!(out, "      {}", printable(line));
    }
    let more = dry_run.lines.len().saturating_sub(MAX_DRY_RUN) + dry_run.more_lines;
    if more > 0 {
        let _ = writeln!(out, "      … and {more} more lines");
    }
}

/// Puts items of one category together and otherwise keeps their order.
fn by_category<T>(
    items: &[T],
    category: impl Fn(&T) -> Category + Copy,
) -> impl Iterator<Item = &T> {
    Category::ALL.into_iter().flat_map(move |c| items.iter().filter(move |i| category(i) == c))
}

/// The tiers that can be cleaned, and what is selected in them.
fn choices(out: &mut String, preview: &Preview, style: Style) {
    for tier in preview.tiers.iter().filter(|tier| tier.actionable && !tier.categories.is_empty()) {
        let marker = style.tier(tier.tier, "●");
        let title = style.bold(&format!("Tier {}  {}", tier.tier.number(), tier.label));
        let total = style.tier(tier.tier, &gb(tier.reclaimable_bytes));
        let _ = writeln!(out, "{marker} {title}  {total}");
        let mut table = Table::new(vec![
            Column::left("RULE"),
            Column::right("SIZE"),
            Column::left("SELECTED"),
            Column::flexible("ACTION"),
        ]);
        for category in &tier.categories {
            table.row(vec![
                Cell::painted(category.label, "1"),
                Cell::painted(gb(category.reclaimable_bytes), "1"),
            ]);
            for rule in &category.rules {
                let action = match &rule.command {
                    Some(command) => format!("runs {}, not undoable", command.join(" ")),
                    None => action(rule.action, tier.tier).into(),
                };
                let chosen = selected(rule);
                let color = if chosen == "no" || chosen == "never" { "2" } else { "32" };
                table.row(vec![
                    format!("  {}", rule.rule_id).into(),
                    match rule.reclaimable_bytes {
                        Some(bytes) => hedged_gb(bytes, rule.complete, rule.upper_bound),
                        None => "unknown".into(),
                    }
                    .into(),
                    Cell::painted(chosen, color),
                    action.into(),
                ]);
            }
        }
        out.push_str(&table.render(style));
        out.push('\n');
    }
}

/// The preview of `undust clean`. Lists every single move and command.
pub fn plan(plan: &Plan, preview: &Preview, detail: Detail) -> String {
    let style = detail.style;
    let mut out = String::from("Preview: nothing was changed.\n\n");
    choices(&mut out, preview, style);
    let moves = plan.moves();
    let total: u64 = moves.iter().map(|m| m.reclaimable_bytes()).sum();
    if moves.is_empty() {
        out.push_str("Nothing would be moved.\n\n");
    } else {
        let folder = printable(&plan.trash_folder);
        let what = format!("Would move {} ({}) to the Trash:", count(moves.len()), gb(total));
        let _ = writeln!(out, "{}", style.bold(&what));
        let mut category = None;
        let mut rule = "";
        let mut table: Option<Table> = None;
        let columns = || {
            let mut columns = vec![Column::right("SIZE"), Column::flexible("PATH")];
            if detail.items {
                columns.push(Column::left("IN THE TRASH"));
            }
            let mut table = Table::new(columns);
            table.indent = 4;
            table.header = false;
            table
        };
        for m in by_category(moves, |m| m.category) {
            let new_category = category.replace(m.category) != Some(m.category);
            if (new_category || m.rule_id != rule)
                && let Some(done) = table.take()
            {
                out.push_str(&done.render(style));
            }
            if new_category {
                let _ = writeln!(out, "\n{}", m.category.label());
            }
            if m.rule_id != rule {
                rule = &m.rule_id;
                let tier = style.dim(&format!("(tier {}, {})", m.tier.number(), m.tier));
                let _ = writeln!(out, "\n  {rule} {tier}");
            }
            let path = m.path().as_path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let mut row: Vec<Cell> = vec![
                gb(m.reclaimable_bytes()).into(),
                short(&path.to_string_lossy(), detail.home).into(),
            ];
            if detail.items {
                row.push(Cell::painted(format!("{folder}/{}", printable(&name)), "2"));
            }
            table.get_or_insert_with(columns).row(row);
        }
        if let Some(done) = table {
            out.push_str(&done.render(style));
        }
        out.push('\n');
    }
    let planned = plan.commands();
    if !planned.is_empty() {
        let _ = writeln!(out, "Would run {} of other tools:", commands(planned.len()));
        let mut category = None;
        for command in by_category(planned, |c| c.category) {
            if category.replace(command.category) != Some(command.category) {
                let _ = writeln!(out, "\n{}", command.category.label());
            }
            planned_command(&mut out, command);
        }
        out.push('\n');
    }
    // The table above shows what is not selected.
    let others = plan.skipped.iter().filter(|s| s.reason != SkipReason::NotSelected);
    let chosen_but_kept = others.clone().count() > 0;
    staying(&mut out, others, Some(detail.home));
    if moves.is_empty() && planned.is_empty() {
        out.push_str(if chosen_but_kept {
            "Nothing of what you chose can go right now, for the reasons above.\n"
        } else {
            "Choose what to clean with --tier 1, --tier 2 or --rule <id>.\n"
        });
    }
    if !moves.is_empty() {
        out.push_str("If a name is taken in the Trash, the item gets a slightly different one.\n");
        out.push_str(SPACE_NOTE);
        out.push_str("Add --yes to move the items. 'undust undo last' puts them back.\n");
    }
    if !planned.is_empty() {
        out.push_str(
            "Add --yes --allow-commands to also run the commands. Nothing can undo those.\n",
        );
    }
    out
}

pub fn skipped<'a>(out: &mut String, skipped: impl IntoIterator<Item = &'a Skipped>) {
    staying(out, skipped, None);
}

/// What stays, with paths in the home folder as \`~/…\`.
fn staying<'a>(
    out: &mut String,
    skipped: impl IntoIterator<Item = &'a Skipped>,
    home: Option<&str>,
) {
    let mut skipped: Vec<_> = skipped.into_iter().collect();
    // Only the first lines are printed. What nobody asked for must not hide why something
    // that was asked for stays.
    skipped.sort_by_key(|s| not_chosen(&s.reason));
    notes(
        out,
        "Staying where it is",
        skipped.into_iter().map(|s| {
            let what = match (s.path.as_deref(), home) {
                (Some(path), Some(home)) => short(path, home),
                (Some(path), None) => printable(path),
                (None, _) => s.rule_id.clone(),
            };
            let size = s.reclaimable_bytes.map_or_else(|| "size unknown".into(), gb);
            format!("{what} ({size}): {}", printable(&s.reason.to_string()))
        }),
    );
}

/// Stays only because nobody chose it, as opposed to Undust being careful about it.
fn not_chosen(reason: &SkipReason) -> bool {
    use SkipReason::{NotSelected, ReviewOnly, TierNeverCleaned};
    matches!(reason, NotSelected | ReviewOnly | TierNeverCleaned)
}

/// How much \`cleaned\` shows.
#[derive(Clone, Copy, Debug)]
pub struct Detail<'a> {
    /// Ids, where items went in the Trash, and every rule that was not chosen.
    pub items: bool,
    /// The user named the rules, so the others are not worth a word.
    pub rules_chosen: bool,
    pub home: &'a str,
    pub style: Style,
}

impl<'a> Detail<'a> {
    /// For what the user picked one by one, such as a model or a trace.
    pub fn picked(home: &'a str) -> Self {
        Self { items: false, rules_chosen: true, home, style: Style::from_env() }
    }
}

pub fn cleaned(report: &CleanReport, detail: Detail) -> String {
    let style = detail.style;
    let mut out = String::new();
    let total = report.moved_bytes();
    if report.moved.is_empty() {
        out.push_str("Nothing was moved.\n\n");
    } else {
        let what = format!("Moved {} ({}) to the Trash", count(report.moved.len()), gb(total));
        let _ = writeln!(out, "{} {}\n", style.good("✓"), style.bold(&what));
        let mut columns = vec![Column::right("SIZE"), Column::flexible("PATH")];
        if detail.items {
            columns.insert(0, Column::left("ID"));
            columns.push(Column::left("IN THE TRASH"));
        }
        let mut table = Table::new(columns);
        for m in &report.moved {
            let mut row: Vec<Cell> =
                vec![gb(m.reclaimable_bytes).into(), short(&m.original_path, detail.home).into()];
            if detail.items {
                row.insert(0, Cell::painted(printable(&m.id), "2"));
                row.push(Cell::painted(short(&m.trashed_path, detail.home), "2"));
            }
            table.row(row);
        }
        out.push_str(&table.render(style));
        out.push('\n');
    }
    if !report.ran.is_empty() {
        let _ = writeln!(out, "Ran {} (not undoable):\n", commands(report.ran.len()));
        let mut table = Table::new(vec![Column::flexible("COMMAND"), Column::left("RESULT")]);
        for ran in &report.ran {
            let result = outcome(ran.freed_bytes, ran.error.as_deref());
            let color = if ran.error.is_some() { "31" } else { "32" };
            let mut command = printable(&ran.command.join(" "));
            if detail.items {
                command = format!("{}  {command}", printable(&ran.id));
            }
            table.row(vec![command.into(), Cell::painted(result, color)]);
        }
        out.push_str(&table.render(style));
        out.push('\n');
    }
    let (others, careful): (Vec<&Skipped>, Vec<&Skipped>) =
        report.skipped.iter().partition(|s| not_chosen(&s.reason));
    if detail.items {
        staying(&mut out, report.skipped.iter(), Some(detail.home));
    } else {
        staying(&mut out, careful, Some(detail.home));
        let mut rules: Vec<&str> = others.iter().map(|s| s.rule_id.as_str()).collect();
        rules.sort_unstable();
        rules.dedup();
        if !detail.rules_chosen && !rules.is_empty() {
            let line = match rules.len() {
                1 => "1 other rule not selected, see --items".to_string(),
                n => format!("{n} other rules not selected, see --items"),
            };
            let _ = writeln!(out, "{}\n", style.dim(&line));
        }
    }
    if let Some(why) = &report.stopped {
        let _ = writeln!(out, "Stopped early: {}.\n", printable(why));
    }
    if !report.moved.is_empty() {
        out.push_str(SPACE_NOTE);
        let undo = if detail.items { report.run_id.as_str() } else { "last" };
        let _ = writeln!(out, "Put them back with: undust undo {}", printable(undo));
    }
    out
}

pub fn outcome(freed_bytes: Option<u64>, error: Option<&str>) -> String {
    let freed = match freed_bytes {
        Some(bytes) => format!("freed {}", gb(bytes)),
        None => "freed space unknown".into(),
    };
    match error {
        Some(error) => format!("FAILED, {freed}: {}", printable(error)),
        None => freed,
    }
}

/// Reminds that commands ran which no undo brings back. Newest first.
pub fn past_commands(past: &[PastCommand]) -> String {
    let mut out = String::new();
    notes(
        &mut out,
        "\nCommands that ran, not undoable",
        past.iter().rev().map(|c| {
            let command = printable(&c.command.join(" "));
            let when = ago(c.at_unix_ms);
            format!("{command}, {when}, {}", outcome(c.freed_bytes, c.error.as_deref()))
        }),
    );
    out
}

pub fn undone(items: &[Undone], home: &str, style: Style) -> String {
    let mut out = String::new();
    let back = items.iter().filter(|i| i.outcome.is_back()).count();
    let mark = if back == items.len() { style.good("✓") } else { style.warn("!") };
    let what = format!("Put back {back} of {}", count(items.len()));
    let _ = writeln!(out, "{mark} {}\n", style.bold(&what));
    let mut table = Table::new(vec![
        Column::left(""),
        Column::right("SIZE"),
        Column::flexible("PATH"),
        Column::left(""),
    ]);
    table.header = false;
    for item in items {
        let (mark, note) = match &item.outcome {
            UndoOutcome::Restored => (Cell::painted("✓", "32"), Cell::default()),
            outcome if outcome.is_back() => {
                (Cell::painted("✓", "32"), Cell::painted(printable(&outcome.to_string()), "2"))
            }
            outcome => {
                (Cell::painted("✗", "31"), Cell::painted(printable(&outcome.to_string()), "31"))
            }
        };
        table.row(vec![
            mark,
            gb(item.allocated_bytes).into(),
            short(&item.original_path, home).into(),
            note,
        ]);
    }
    out.push_str(&table.render(style));
    for item in items {
        if matches!(item.outcome, UndoOutcome::PlaceTaken | UndoOutcome::FolderMissing) {
            let _ = writeln!(
                out,
                "  {} is still at {}",
                short(&item.original_path, home),
                short(&item.trashed_path, home)
            );
        }
    }
    if cfg!(target_os = "macos")
        && items.iter().any(|i| matches!(i.outcome, UndoOutcome::Failed(_)))
    {
        out.push_str(TRASH_ACCESS_NOTE);
    }
    out
}

/// The preview of \`undust undo\`. Ids only with \`--items\`.
pub fn undo_preview(items: &[Undone], show_ids: bool, home: &str, style: Style) -> String {
    let mut out = String::from("Preview: nothing was changed.\n\n");
    let ready = items.iter().filter(|i| i.outcome == UndoOutcome::Ready).count();
    let _ = writeln!(out, "Would put back {ready} of {}:\n", count(items.len()));
    let mut columns = vec![Column::right("SIZE"), Column::flexible("PATH"), Column::left("")];
    if show_ids {
        columns.insert(0, Column::left("ID"));
    }
    let mut table = Table::new(columns);
    for item in items {
        let color =
            if item.outcome == UndoOutcome::Ready || item.outcome.is_back() { "2" } else { "31" };
        let mut row: Vec<Cell> = vec![
            gb(item.allocated_bytes).into(),
            short(&item.original_path, home).into(),
            Cell::painted(printable(&item.outcome.to_string()), color),
        ];
        if show_ids {
            row.insert(0, Cell::painted(printable(&item.id), "2"));
        }
        table.row(row);
    }
    out.push_str(&table.render(style));
    out
}

/// What \`undust undo --list\` shows. The ids stay: they are what one types.
pub fn undoable(items: &[UndoableItem], home: &str, style: Style) -> String {
    if items.is_empty() {
        return "There is nothing to undo.\n".into();
    }
    let mut out = String::new();
    let mut run = "";
    let mut table: Option<Table> = None;
    let columns = || {
        Table::new(vec![
            Column::left("ID"),
            Column::right("SIZE"),
            Column::flexible("PATH"),
            Column::left(""),
        ])
    };
    // Newest first, like 'undo last'.
    for item in items.iter().rev() {
        if item.run_id != run {
            if let Some(done) = table.take() {
                out.push_str(&done.render(style));
                out.push('\n');
            }
            run = &item.run_id;
            let title = format!("Cleanup {}", printable(run));
            let _ = writeln!(out, "{}  {}", style.bold(&title), style.dim(&ago(item.at_unix_ms)));
            table = Some(columns());
        }
        let missing = if item.in_trash {
            Cell::default()
        } else {
            Cell::painted("no longer in the Trash", "31")
        };
        if let Some(table) = table.as_mut() {
            table.row(vec![
                printable(&item.id).into(),
                gb(item.allocated_bytes).into(),
                short(&item.original_path, home).into(),
                missing,
            ]);
        }
    }
    if let Some(done) = table {
        out.push_str(&done.render(style));
    }
    out.push_str("\nPut something back with: undust undo <id>\n");
    out
}

fn now_unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// How long ago a moment in milliseconds since 1970 was.
pub fn ago(at_unix_ms: u64) -> String {
    age(now_unix_ms().saturating_sub(at_unix_ms))
}

fn age(ms: u64) -> String {
    match ms / 60_000 {
        0 => "just now".into(),
        m @ 1..60 => format!("{m} min ago"),
        m @ 60..2880 => format!("{} h ago", m / 60),
        m => format!("{} days ago", m / 1440),
    }
}

/// Problems with the journal that the user should know about.
pub fn journal_notes(history: &History) -> String {
    let mut out = String::new();
    if history.damaged_lines() > 0 {
        let _ = writeln!(
            out,
            "\nNote: {} damaged line(s) in the undo journal were skipped. What they recorded \
             cannot be undone here, but may still be in the Trash.",
            history.damaged_lines()
        );
    }
    for entry in history.open_intents() {
        let _ = match &entry.event {
            Event::TrashIntent { original_path, .. } => writeln!(
                out,
                "\nNote: Undust was interrupted while moving {}. Look for it in the Trash.",
                printable(original_path)
            ),
            Event::CommandIntent { command, .. } => writeln!(
                out,
                "\nNote: Undust was interrupted while '{}' ran. It may have deleted something.",
                printable(&command.join(" "))
            ),
            _ => Ok(()),
        };
    }
    out
}

const TOP_APPS: usize = 12;
const TOP_PROCESSES: usize = 8;

/// `watching` leaves out hints that make no sense on a screen that updates.
/// "high, 11% available"
pub fn pressure(system: &SystemMemory) -> String {
    let pressure = match system.pressure {
        Some(Pressure::Normal) => "normal",
        Some(Pressure::Warning) => "high",
        Some(Pressure::Critical) => "critical",
        None => "unknown",
    };
    let available = system.available_percent.map(|p| format!(", {p}% available"));
    pressure.to_string() + &available.unwrap_or_default()
}

pub fn memory(snapshot: &MemorySnapshot, watching: bool) -> String {
    let system = &snapshot.system;
    let mut out = String::new();
    let _ = writeln!(out, "Memory pressure: {}", pressure(system));
    let _ = writeln!(
        out,
        "Used: {} of {}",
        format_memory(system.used_bytes),
        format_memory(system.total_bytes)
    );
    let _ = writeln!(
        out,
        "Swap used: {}\n",
        system.swap.map_or_else(|| "unknown".into(), |swap| format_memory(swap.used_bytes))
    );

    let rows = [
        ("App memory", system.app_bytes, ""),
        ("Wired", system.wired_bytes, "cannot be moved out"),
        ("Compressed", system.compressed_bytes, ""),
        ("Cached files", system.cached_bytes, "given up when needed"),
        ("Free", system.free_bytes, ""),
        ("Other", system.other_bytes, "reserved or not accounted for"),
    ];
    columns(
        &mut out,
        &rows.map(|(name, n, note)| vec![name.into(), format_memory(n), note.into()]),
    );

    let cpu = |cpu: Option<f64>| cpu.map_or_else(|| "-".into(), |cpu| format!("{cpu:.1}%"));
    let mut rows = vec![["APP", "MEMORY", "CPU", "PROCESSES"].map(String::from).to_vec()];
    rows.extend(snapshot.apps.iter().take(TOP_APPS).map(|app| {
        vec![
            printable(&app.name),
            format_memory(app.footprint_bytes),
            cpu(app.cpu_percent),
            app.processes.to_string(),
        ]
    }));
    out.push('\n');
    columns(&mut out, &rows);

    let mut rows = vec![["PROCESS", "MEMORY", "CPU", "PID", "APP"].map(String::from).to_vec()];
    rows.extend(snapshot.processes.iter().take(TOP_PROCESSES).map(|process| {
        vec![
            printable(&process.name),
            format_memory(process.footprint_bytes),
            cpu(process.cpu_percent),
            process.pid.to_string(),
            printable(&process.app),
        ]
    }));
    out.push('\n');
    columns(&mut out, &rows);

    out.push_str("\nWorth a look:\n");
    if snapshot.suspects.is_empty() {
        out.push_str("  Nothing so far.\n");
    }
    for suspect in &snapshot.suspects {
        let kind = match suspect.kind {
            SuspectKind::Growing => "keeps growing",
            SuspectKind::OrphanedHelper => "left behind",
            SuspectKind::IdleDevServer => "idle server",
            SuspectKind::BootedSimulator => "booted simulator",
        };
        let _ = writeln!(
            out,
            "  {} (pid {}, {kind}): {}\n    {}",
            printable(&suspect.name),
            suspect.pid,
            format_memory(suspect.footprint_bytes),
            printable(&suspect.reason)
        );
    }
    out.push('\n');

    if snapshot.unreadable_processes > 0 {
        let _ = writeln!(
            out,
            "{} processes of the system and other users are not listed: macOS does not show \
             their memory.",
            snapshot.unreadable_processes
        );
    }
    if watching {
        let secs = snapshot.watched_secs;
        let _ = writeln!(out, "Watching for {} min {} s.", secs / 60, secs % 60);
    } else {
        out.push_str("Growing apps and idle servers only show over time: undust mem --watch\n");
    }
    out.push_str("Nothing was changed.\n");
    out
}

pub fn rules(catalog: &Catalog, off: &std::collections::BTreeSet<String>) -> String {
    let mut out = String::new();
    let mut rows = vec![["RULE", "TIER", "CATEGORY", "STATUS", "APP"].map(String::from).to_vec()];
    for rule in catalog.rules() {
        let status = match (&rule.verified, rule.effective_tier() == rule.tier) {
            _ if off.contains(&rule.id) => "turned off on this Mac".to_string(),
            _ if rule.disabled.is_some() => "disabled in this release".to_string(),
            (Some(_), _) => "verified".to_string(),
            (None, true) => "unverified".to_string(),
            (None, false) => format!("unverified, acts as tier {}", rule.effective_tier().number()),
        };
        rows.push(vec![
            rule.id.clone(),
            rule.tier.number().to_string(),
            rule.category.label().into(),
            status,
            rule.app.name.clone(),
        ]);
    }
    columns(&mut out, &rows);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{snapshot, visible_width};

    const HOME: &str = "/Users/example";

    /// Like a real \`undust clean --rule npm.logs --yes\`, with made up paths.
    fn npm_logs() -> CleanReport {
        let moved = |id: &str, name: &str, bytes| undust_core::clean::Moved {
            id: id.into(),
            rule_id: "npm.logs".into(),
            tier: Tier::Safest,
            original_path: format!("{HOME}/.npm/{name}"),
            trashed_path: format!("{HOME}/.Trash/{name}"),
            reclaimable_bytes: bytes,
        };
        let stays = |rule: &str, bytes, reason| Skipped {
            rule_id: rule.into(),
            tier: Tier::CheckFirst,
            path: None,
            reclaimable_bytes: Some(bytes),
            reason,
        };
        CleanReport {
            run_id: "rexample1".into(),
            moved: vec![
                moved("iexample1", "_prebuilds", 600_000),
                moved("iexample2", "_logs", 400_000),
            ],
            ran: Vec::new(),
            skipped: vec![
                stays("npm.npx", 1_300_000_000, SkipReason::NotSelected),
                stays("bun.cache", 745_800_000, SkipReason::NotSelected),
                stays("example.versions", 477_000_000, SkipReason::ReviewOnly),
                Skipped {
                    path: Some(format!("{HOME}/.npm/_cacache")),
                    ..stays("npm.cache", 52_000_000, SkipReason::InUse("npm is running".into()))
                },
            ],
            stopped: None,
        }
    }

    fn detail(items: bool, rules_chosen: bool) -> Detail<'static> {
        Detail { items, rules_chosen, home: HOME, style: Style::plain(80) }
    }

    #[test]
    fn a_clean_of_one_rule_says_nothing_about_the_others() {
        let report = npm_logs();
        let text = cleaned(&report, detail(false, true));
        for hidden in ["iexample", "rexample1", "npm.npx", "not selected", ".Trash"] {
            assert!(!text.contains(hidden), "'{hidden}' in:\n{text}");
        }
        assert!(text.contains("~/.npm/_cacache") && text.contains("npm is running"), "{text}");
        assert!(text.contains("undust undo last"), "{text}");
        snapshot("clean-rule", &text);

        let plain = cleaned(&report, detail(false, false));
        assert!(plain.contains("3 other rules not selected, see --items"), "{plain}");
        assert!(!plain.contains("npm.npx"), "{plain}");
        snapshot("clean", &plain);

        let items = cleaned(&report, detail(true, true));
        for shown in ["iexample1", "~/.Trash/_logs", "npm.npx", "undust undo rexample1"] {
            assert!(items.contains(shown), "'{shown}' not in:\n{items}");
        }
        snapshot("clean-items", &items);
        for text in [text, plain, items] {
            assert!(text.lines().all(|line| visible_width(line) <= 80), "{text}");
        }
    }

    #[test]
    fn undo_shows_what_came_back() {
        let item = |id: &str, name: &str, outcome| Undone {
            id: id.into(),
            original_path: format!("{HOME}/.npm/{name}"),
            trashed_path: format!("{HOME}/.Trash/{name}"),
            allocated_bytes: 400_000,
            outcome,
        };
        let items = [
            item("iexample1", "_logs", UndoOutcome::Restored),
            item("iexample2", "_prebuilds", UndoOutcome::PlaceTaken),
        ];
        let text = undone(&items, HOME, Style::plain(80));
        assert!(
            text.starts_with("! Put back 1 of 2 items") && !text.contains("iexample"),
            "{text}"
        );
        snapshot("undo", &text);
        let preview = undo_preview(&items, false, HOME, Style::plain(80));
        assert!(!preview.contains("iexample"), "{preview}");
        assert!(undo_preview(&items, true, HOME, Style::plain(80)).contains("iexample1"));
        snapshot("undo-preview", &preview);
    }

    #[test]
    fn sizes_use_decimal_units() {
        let cases = [
            (0, "0 bytes"),
            (999, "999 bytes"),
            (1000, "1.0 kB"),
            (999_949, "999.9 kB"),
            (999_950, "1.0 MB"),
            (12_345_678_901, "12.3 GB"),
        ];
        for (bytes, text) in cases {
            assert_eq!(size(bytes), text);
        }
    }

    #[test]
    fn ages_are_rounded_down() {
        let minute = 60_000;
        let ages = [0, 59 * minute, 60 * minute, 47 * 60 * minute, 48 * 60 * minute].map(age);
        assert_eq!(ages, ["just now", "59 min ago", "1 h ago", "47 h ago", "2 days ago"]);
    }

    #[test]
    fn terminal_control_codes_in_names_are_replaced() {
        assert_eq!(printable("a\u{1b}[31mb\n"), "a\u{FFFD}[31mb\u{FFFD}");
    }
}
