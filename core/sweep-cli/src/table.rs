//! Plain-text output for people. Scripts should use `--json`.

use std::{
    fmt::Write,
    time::{SystemTime, UNIX_EPOCH},
};

use sweep_core::{
    Catalog, CleanReport, History, InUse, Plan, ScanReport, Tier, UndoOutcome,
    clean::Skipped,
    rule::ActionType,
    scan::{Finding, WithheldReason},
    undo::{UndoableItem, Undone},
};

const SPACE_NOTE: &str = "The space returns once you empty the Trash, not before.\n";

const MAX_NOTES: usize = 10;

/// Decimal units, like Finder.
fn size(bytes: u64) -> String {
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
    let size = size(finding.reclaimable_bytes);
    match (complete, finding.upper_bound) {
        (true, false) => size,
        (true, true) => format!("≤ {size}"),
        (false, false) => format!("≥ {size}"),
        (false, true) => format!("~ {size}"),
    }
}

fn action(finding: &Finding) -> &'static str {
    match finding.action {
        ActionType::Trash => "Trash (undoable)",
        ActionType::NativeCommand => "command (not undoable)",
        ActionType::ReviewOnly if finding.tier == Tier::Keep => "none, keep",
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
fn columns(out: &mut String, rows: &[Vec<String>]) {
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

pub fn report(report: &ScanReport, show_items: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Sweep looked at {} (read-only)\n", printable(&report.root));

    for total in &report.tiers {
        let _ = write!(out, "Tier {}  {}", total.tier.number(), total.label);
        if total.items == 0 {
            out.push_str(": nothing found\n\n");
            continue;
        }
        let _ = writeln!(out, ": {}", size(total.reclaimable_bytes));
        let mut rows =
            vec![["RULE", "SIZE", "ITEMS", "ACTION", "IN USE"].map(String::from).to_vec()];
        let findings = || report.findings.iter().filter(|f| f.tier == total.tier);
        for f in findings() {
            rows.push(vec![
                f.rule_id.clone(),
                finding_size(f),
                f.items.len().to_string(),
                action(f).into(),
                in_use(&f.in_use),
            ]);
        }
        columns(&mut out, &rows);
        if show_items {
            for f in findings() {
                let _ = writeln!(out, "\n  {}: {}", f.rule_id, f.explanation);
                if let Some(warning) = &f.warning {
                    let _ = writeln!(out, "  Note: {warning}");
                }
                let rows: Vec<_> = f
                    .items
                    .iter()
                    .map(|i| {
                        vec![
                            String::new(),
                            size(i.reclaimable_bytes),
                            printable(&i.path.to_string()),
                        ]
                    })
                    .collect();
                columns(&mut out, &rows);
            }
        }
        out.push('\n');
    }

    notes(
        &mut out,
        "Unmeasured, so not in the totals",
        report.unmeasured.iter().map(|u| {
            let what = u.path.as_deref().map_or_else(|| u.rule_id.clone(), printable);
            format!("{what}: {}", u.reason.label())
        }),
    );
    notes(
        &mut out,
        "Found but not offered",
        report.withheld.iter().map(|w| {
            let why = match &w.reason {
                WithheldReason::Guard(why) => why.clone(),
                WithheldReason::NeverTouch(path) => {
                    format!("contains protected {}", printable(path))
                }
                WithheldReason::CoveredByRule(rule) => format!("handled by {rule}"),
            };
            format!("{}: {why}", printable(&w.path))
        }),
    );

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
    let shared: u64 =
        report.tiers.iter().map(|t| t.allocated_bytes.saturating_sub(t.reclaimable_bytes)).sum();
    if shared > 0 {
        let _ = writeln!(
            out,
            "Sizes are what you would get back. Another {} is shared with other files and may stay.",
            size(shared)
        );
    }
    if !report.accounting.apfs_clones_detected {
        out.push_str("APFS clones could not be detected, so some sizes may be too high.\n");
    }
    out.push_str("Nothing was changed.\n");
    out
}

fn notes(out: &mut String, title: &str, lines: impl ExactSizeIterator<Item = String>) {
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

fn count(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{n} items") }
}

/// The preview of `sweep clean`. Lists every single move.
pub fn plan(plan: &Plan) -> String {
    let mut out = String::from("Preview: nothing was changed.\n\n");
    let moves = plan.moves();
    let total: u64 = moves.iter().map(|m| m.reclaimable_bytes()).sum();
    if moves.is_empty() {
        out.push_str("Nothing would be moved.\n\n");
    } else {
        let folder = printable(&plan.trash_folder);
        let _ = writeln!(out, "Would move {} ({}) to the Trash:", count(moves.len()), size(total));
        let mut rule = "";
        for m in moves {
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
    skipped(&mut out, &plan.skipped);
    if moves.is_empty() {
        out.push_str("Choose what to clean with --tier 1, --tier 2 or --rule <id>.\n");
    } else {
        out.push_str("If a name is taken in the Trash, the item gets a slightly different one.\n");
        out.push_str(SPACE_NOTE);
        out.push_str("Add --yes to do it. 'sweep undo last' puts everything back.\n");
    }
    out
}

fn skipped(out: &mut String, skipped: &[Skipped]) {
    notes(
        out,
        "Staying where it is",
        skipped.iter().map(|s| {
            let what = s.path.as_deref().map_or_else(|| s.rule_id.clone(), printable);
            format!("{what} ({}): {}", size(s.reclaimable_bytes), printable(&s.reason.to_string()))
        }),
    );
}

pub fn cleaned(report: &CleanReport) -> String {
    let mut out = String::new();
    let total: u64 = report.moved.iter().map(|m| m.reclaimable_bytes).sum();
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
    skipped(&mut out, &report.skipped);
    if let Some(why) = &report.stopped {
        let _ = writeln!(out, "Stopped early: {}.\n", printable(why));
    }
    if !report.moved.is_empty() {
        out.push_str(SPACE_NOTE);
        let _ = writeln!(out, "Put everything back with: sweep undo {}", report.run_id);
    }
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
        out.push_str(
            "\nmacOS may be keeping Sweep out of the Trash. Allow Full Disk Access for your \
             terminal in System Settings, or drag the item out of the Trash in Finder.\n",
        );
    }
    out
}

pub fn undoable(items: &[UndoableItem]) -> String {
    if items.is_empty() {
        return "There is nothing to undo.\n".into();
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let mut out = String::new();
    let mut run = "";
    // Newest first, like 'undo last'.
    for item in items.iter().rev() {
        if item.run_id != run {
            run = &item.run_id;
            let _ = writeln!(out, "Cleanup {run}, {}", ago(now.saturating_sub(item.at_unix_ms)));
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

fn ago(ms: u64) -> String {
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
        if let sweep_core::journal::Event::TrashIntent { original_path, .. } = &entry.event {
            let _ = writeln!(
                out,
                "\nNote: Sweep was interrupted while moving {}. Look for it in the Trash.",
                printable(original_path)
            );
        }
    }
    out
}

pub fn rules(catalog: &Catalog) -> String {
    let mut out = String::new();
    let mut rows = vec![["RULE", "TIER", "STATUS", "APP"].map(String::from).to_vec()];
    for rule in catalog.rules() {
        let status = match (&rule.verified, rule.effective_tier() == rule.tier) {
            (Some(_), _) => "verified".to_string(),
            (None, true) => "unverified".to_string(),
            (None, false) => format!("unverified, acts as tier {}", rule.effective_tier().number()),
        };
        rows.push(vec![
            rule.id.clone(),
            rule.tier.number().to_string(),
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
        let ages = [0, 59 * minute, 60 * minute, 47 * 60 * minute, 48 * 60 * minute].map(ago);
        assert_eq!(ages, ["just now", "59 min ago", "1 h ago", "47 h ago", "2 days ago"]);
    }

    #[test]
    fn terminal_control_codes_in_names_are_replaced() {
        assert_eq!(printable("a\u{1b}[31mb\n"), "a\u{FFFD}[31mb\u{FFFD}");
    }
}
