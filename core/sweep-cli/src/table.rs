//! Plain-text output for people. Scripts should use `--json`.

use std::{
    fmt::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use sweep_core::{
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

pub const SPACE_NOTE: &str = "The space returns once you empty the Trash, not before.\n";

/// For when macOS did not let Sweep look or move something.
pub const TRASH_ACCESS_NOTE: &str = "\nmacOS may be keeping Sweep out of the Trash. Allow Full \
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
    hedged_size(
        finding.shown_bytes(),
        complete,
        finding.upper_bound && finding.tier.is_actionable(),
    )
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
            size(finding.allocated_bytes),
            size(shared)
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
                hedged_size(item.shown_bytes(finding.tier), item.complete, false),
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
        rows.push(vec![String::new(), size(bytes), more]);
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
         Only to look at, Sweep does not clean them.",
        size(total)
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
            hedged_size(folder.allocated_bytes, folder.complete, false),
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

/// Items listed per tier by `sweep scan` without options.
const SUMMARY_ITEMS: usize = 5;

/// `sweep scan` without options: one line per tier and its largest items. Nothing of 0 bytes,
/// and the long lists only with `--all` or `--items`.
pub fn summary(report: &ScanReport, preview: Option<&Preview>) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Sweep looked at {} (read-only)\n", printable(&report.root));
    let width = report.tiers.iter().map(|t| t.label.chars().count()).max().unwrap_or(0);
    for total in &report.tiers {
        let name = format!("Tier {}  {:<width$}", total.tier.number(), total.label);
        let findings: Vec<&Finding> = report
            .findings
            .iter()
            .filter(|f| f.tier == total.tier && f.shown_bytes() > 0)
            .collect();
        let mut items: Vec<_> = findings
            .iter()
            .flat_map(|f| f.items.iter().map(move |item| (*f, item)))
            .filter(|(f, item)| item.shown_bytes(f.tier) > 0)
            .collect();
        if items.is_empty() {
            let _ = writeln!(out, "{name}  nothing found");
            continue;
        }
        items.sort_by_key(|(f, item)| std::cmp::Reverse(item.shown_bytes(f.tier)));
        let rules =
            if findings.len() == 1 { "1 rule".into() } else { format!("{} rules", findings.len()) };
        let _ = writeln!(
            out,
            "{name}  {:>9}  {} from {rules}",
            size(total.shown_bytes()),
            count(items.len())
        );
        let mut rows = Vec::new();
        for (finding, item) in items.iter().take(SUMMARY_ITEMS) {
            let mut what = finding.rule_id.clone();
            if finding.action == ActionType::ReviewOnly {
                what.push_str(", review only");
            }
            if let InUse::Yes { .. } = &item.in_use {
                what.push_str(", in use");
            }
            rows.push(vec![
                "   ".into(),
                hedged_size(item.shown_bytes(finding.tier), item.complete, false),
                short(&item.path.to_string(), &report.root),
                what,
            ]);
        }
        columns(&mut out, &rows);
        let rest = items.len().saturating_sub(SUMMARY_ITEMS);
        if rest > 0 {
            let _ = writeln!(out, "    … and {rest} more, see 'sweep scan --items'");
        }
    }
    out.push('\n');
    if let Some(unknown) = &report.unknown
        && !unknown.folders.is_empty()
    {
        let total = unknown.folders.iter().map(|folder| folder.allocated_bytes).sum();
        let _ = writeln!(
            out,
            "Also {} in {} large folder(s) that no rule knows. Sweep does not clean them.",
            size(total),
            unknown.folders.len()
        );
    }
    if !report.skipped_areas.is_empty() {
        let _ = writeln!(
            out,
            "Partial mode: {} area(s) need Full Disk Access to be looked at, see 'sweep doctor'.",
            report.skipped_areas.len()
        );
    }
    out.push_str(
        "Tiers count what the rules found. Build folders in projects are not in them, see \
         'sweep purge'.\n",
    );
    if let Some(preview) = preview {
        out.push_str(&selection(preview));
    }
    out.push_str(
        "Every item: sweep scan --items. Also the rules that found nothing: sweep scan --all.\n\
         To choose what goes: sweep\n\
         Nothing was changed.\n",
    );
    out
}

/// What `sweep clean` selects by itself, and what `--tier 2` would add, so that the two do not
/// seem to disagree.
fn selection(preview: &Preview) -> String {
    let mut out = format!(
        "'sweep clean' selects tier 1 only: {}, {}.",
        count(preview.selected.items),
        size(preview.selected.reclaimable_bytes)
    );
    let tier_2 = preview.tiers.iter().filter(|t| t.tier == Tier::CheckFirst);
    let rules = tier_2.flat_map(|t| &t.categories).flat_map(|c| &c.rules);
    let offered = rules.flat_map(|r| &r.items).filter(|i| i.selectable);
    let (items, bytes) = offered.fold((0, 0), |(n, b), i| (n + 1, b + i.reclaimable_bytes));
    if items > 0 {
        let _ = write!(
            out,
            " 'sweep clean --tier 2' selects {}, {} of tier 2.",
            count(items),
            size(bytes)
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
    let _ = writeln!(out, "Sweep looked at {} (read-only)\n", printable(&report.root));

    for total in &report.tiers {
        let _ = write!(out, "Tier {}  {}", total.tier.number(), total.label);
        if total.items == 0 {
            out.push_str(": nothing found\n\n");
            continue;
        }
        let _ = writeln!(out, ": {}", size(total.shown_bytes()));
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
                    size(same().map(Finding::shown_bytes).sum()),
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
             'sweep kept'.\n\n",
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
            "Space from items moved to the Trash returns only once you empty the Trash.\n",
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
             files and may stay. Those of tiers 3 and 4 are the space on the disk, as in 'sweep \
             report'.",
            size(shared)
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
        "Partial mode: skipped {} area(s) that need Full Disk Access, see 'sweep doctor':\n  {}\n",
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
        (Some(bytes), false) => size(bytes),
        (Some(bytes), true) => format!("≤ {}", size(bytes)),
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
fn choices(out: &mut String, preview: &Preview) {
    for tier in preview.tiers.iter().filter(|tier| tier.actionable && !tier.categories.is_empty()) {
        let _ = writeln!(
            out,
            "Tier {}  {}: {}",
            tier.tier.number(),
            tier.label,
            size(tier.reclaimable_bytes)
        );
        let mut rows = vec![["RULE", "SIZE", "SELECTED", "ACTION"].map(String::from).to_vec()];
        for category in &tier.categories {
            rows.push(vec![category.label.into(), size(category.reclaimable_bytes)]);
            for rule in &category.rules {
                let action = match &rule.command {
                    Some(command) => format!("runs {}, not undoable", command.join(" ")),
                    None => action(rule.action, tier.tier).into(),
                };
                rows.push(vec![
                    format!("  {}", rule.rule_id),
                    match rule.reclaimable_bytes {
                        Some(bytes) => hedged_size(bytes, rule.complete, rule.upper_bound),
                        None => "unknown".into(),
                    },
                    selected(rule),
                    action,
                ]);
            }
        }
        columns(out, &rows);
        out.push('\n');
    }
}

/// The preview of `sweep clean`. Lists every single move and command.
pub fn plan(plan: &Plan, preview: &Preview) -> String {
    let mut out = String::from("Preview: nothing was changed.\n\n");
    choices(&mut out, preview);
    let moves = plan.moves();
    let total: u64 = moves.iter().map(|m| m.reclaimable_bytes()).sum();
    if moves.is_empty() {
        out.push_str("Nothing would be moved.\n\n");
    } else {
        let folder = printable(&plan.trash_folder);
        let _ = writeln!(out, "Would move {} ({}) to the Trash:", count(moves.len()), size(total));
        let mut category = None;
        let mut rule = "";
        for m in by_category(moves, |m| m.category) {
            if category.replace(m.category) != Some(m.category) {
                let _ = writeln!(out, "\n{}", m.category.label());
            }
            if m.rule_id != rule {
                rule = &m.rule_id;
                let _ = writeln!(out, "\n  {rule} (tier {}, {})", m.tier.number(), m.tier);
            }
            let path = m.path().as_path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let _ = writeln!(out, "    {}", printable(&path.to_string_lossy()));
            let _ = writeln!(
                out,
                "      -> {folder}/{}  {}",
                printable(&name),
                size(m.reclaimable_bytes())
            );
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
    skipped(&mut out, others);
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
        out.push_str("Add --yes to move the items. 'sweep undo last' puts them back.\n");
    }
    if !planned.is_empty() {
        out.push_str(
            "Add --yes --allow-commands to also run the commands. Nothing can undo those.\n",
        );
    }
    out
}

pub fn skipped<'a>(out: &mut String, skipped: impl IntoIterator<Item = &'a Skipped>) {
    let mut skipped: Vec<_> = skipped.into_iter().collect();
    // Only the first lines are printed. What nobody asked for must not hide why something
    // that was asked for stays.
    skipped.sort_by_key(|s| {
        use SkipReason::{NotSelected, ReviewOnly, TierNeverCleaned};
        matches!(s.reason, NotSelected | ReviewOnly | TierNeverCleaned)
    });
    notes(
        out,
        "Staying where it is",
        skipped.into_iter().map(|s| {
            let what = s.path.as_deref().map_or_else(|| s.rule_id.clone(), printable);
            let size = s.reclaimable_bytes.map_or_else(|| "size unknown".into(), size);
            format!("{what} ({size}): {}", printable(&s.reason.to_string()))
        }),
    );
}

pub fn cleaned(report: &CleanReport) -> String {
    let mut out = String::new();
    let total = report.moved_bytes();
    if report.moved.is_empty() {
        out.push_str("Nothing was moved.\n\n");
    } else {
        let _ =
            writeln!(out, "Moved {} ({}) to the Trash:\n", count(report.moved.len()), size(total));
        for m in &report.moved {
            let _ = writeln!(
                out,
                "  {}  {}\n            -> {}",
                m.id,
                printable(&m.original_path),
                printable(&m.trashed_path)
            );
        }
        out.push('\n');
    }
    if !report.ran.is_empty() {
        let _ = writeln!(out, "Ran {} (not undoable):\n", commands(report.ran.len()));
        for ran in &report.ran {
            let _ = writeln!(
                out,
                "  {}  {}  {}",
                ran.id,
                ran.command.join(" "),
                outcome(ran.freed_bytes, ran.error.as_deref())
            );
        }
        out.push('\n');
    }
    skipped(&mut out, &report.skipped);
    if let Some(why) = &report.stopped {
        let _ = writeln!(out, "Stopped early: {}.\n", printable(why));
    }
    if !report.moved.is_empty() {
        out.push_str(SPACE_NOTE);
        let _ = writeln!(out, "Put these items back with: sweep undo {}", report.run_id);
    }
    out
}

pub fn outcome(freed_bytes: Option<u64>, error: Option<&str>) -> String {
    let freed = match freed_bytes {
        Some(bytes) => format!("freed {}", size(bytes)),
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

pub fn undone(items: &[Undone]) -> String {
    let mut out = String::new();
    let back = items.iter().filter(|i| i.outcome.is_back()).count();
    let _ = writeln!(out, "Put back {back} of {}:\n", count(items.len()));
    for item in items {
        let _ = writeln!(
            out,
            "  {}: {}",
            printable(&item.original_path),
            printable(&item.outcome.to_string())
        );
        if matches!(item.outcome, UndoOutcome::PlaceTaken | UndoOutcome::FolderMissing) {
            let _ = writeln!(out, "    still at {}", printable(&item.trashed_path));
        }
    }
    if cfg!(target_os = "macos")
        && items.iter().any(|i| matches!(i.outcome, UndoOutcome::Failed(_)))
    {
        out.push_str(TRASH_ACCESS_NOTE);
    }
    out
}

/// The preview of `sweep undo`.
pub fn undo_preview(items: &[Undone]) -> String {
    let mut out = String::from("Preview: nothing was changed.\n\n");
    let ready = items.iter().filter(|i| i.outcome == UndoOutcome::Ready).count();
    let _ = writeln!(out, "Would put back {ready} of {}:\n", count(items.len()));
    for item in items {
        let _ = writeln!(
            out,
            "  {}  {:>10}  {}\n    {}",
            printable(&item.id),
            size(item.allocated_bytes),
            printable(&item.original_path),
            printable(&item.outcome.to_string())
        );
    }
    out
}

pub fn undoable(items: &[UndoableItem]) -> String {
    if items.is_empty() {
        return "There is nothing to undo.\n".into();
    }
    let mut out = String::new();
    let mut run = "";
    // Newest first, like 'undo last'.
    for item in items.iter().rev() {
        if item.run_id != run {
            run = &item.run_id;
            let _ = writeln!(out, "Cleanup {run}, {}", ago(item.at_unix_ms));
        }
        let missing = if item.in_trash { "" } else { "  (no longer in the Trash)" };
        let _ = writeln!(
            out,
            "  {}  {:>10}  {}{missing}",
            printable(&item.id),
            size(item.allocated_bytes),
            printable(&item.original_path)
        );
    }
    out.push_str("\nPut something back with: sweep undo <id>\n");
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
                "\nNote: Sweep was interrupted while moving {}. Look for it in the Trash.",
                printable(original_path)
            ),
            Event::CommandIntent { command, .. } => writeln!(
                out,
                "\nNote: Sweep was interrupted while '{}' ran. It may have deleted something.",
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
        out.push_str("Growing apps and idle servers only show over time: sweep mem --watch\n");
    }
    out.push_str("Nothing was changed.\n");
    out
}

pub fn rules(catalog: &Catalog) -> String {
    let mut out = String::new();
    let mut rows = vec![["RULE", "TIER", "CATEGORY", "STATUS", "APP"].map(String::from).to_vec()];
    for rule in catalog.rules() {
        let status = match (&rule.verified, rule.effective_tier() == rule.tier) {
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
