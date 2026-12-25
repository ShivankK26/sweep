//! Plain-text output for people. Scripts should use `--json`.

use std::fmt::Write;

use sweep_core::{
    Catalog, InUse, ScanReport, Tier,
    rule::ActionType,
    scan::{Finding, WithheldReason},
};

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

/// Control characters in file names must not reach the terminal.
fn printable(path: &str) -> String {
    path.chars().map(|c| if c.is_control() { '\u{FFFD}' } else { c }).collect()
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
    out.push_str("APFS clones are not detected yet, so some sizes may be too high.\n");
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
    fn terminal_control_codes_in_names_are_replaced() {
        assert_eq!(printable("a\u{1b}[31mb\n"), "a\u{FFFD}[31mb\u{FFFD}");
    }
}
