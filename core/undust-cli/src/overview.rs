//! `undust scan` without options: a summary block, one section per tier with a row per rule,
//! and a short footer. Paths only with `--items`.

use std::fmt::Write;

use undust_core::{
    InUse, Preview, ScanReport, Tier, rule::ActionType, scan::Finding, stats::DiskSpace,
};

use crate::{
    style::{Cell, Column, Style, Table, fit, gb, hedged_gb},
    table::{count, printable},
};

/// Rules listed per tier.
const ROWS: usize = 6;

/// Cells of a bar in the summary block.
const BAR: usize = 16;

/// What the summary shows, so that it can be drawn without a real scan.
#[derive(Clone, Debug, Default)]
pub struct Overview {
    pub root: String,
    pub disk: Option<DiskSpace>,
    pub tiers: Vec<TierView>,
    /// Bytes and number of large folders no rule knows.
    pub unknown: Option<(u64, usize)>,
    /// Areas that need Full Disk Access.
    pub partial_areas: usize,
    /// What `undust clean` selects, and what `--tier 2` would add. `None` if only some rules ran.
    pub selection: Option<Selection>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Selection {
    pub items: usize,
    pub bytes: u64,
    pub tier_2_items: usize,
    pub tier_2_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct TierView {
    pub tier: Tier,
    pub label: &'static str,
    pub bytes: u64,
    pub items: usize,
    /// The largest first.
    pub rules: Vec<RuleRow>,
}

#[derive(Clone, Debug)]
pub struct RuleRow {
    pub name: String,
    pub bytes: u64,
    pub complete: bool,
    pub upper_bound: bool,
    pub items: usize,
    pub action: ActionType,
    pub in_use: bool,
}

/// "T3 Code cache" instead of `t3code.cache`: the app, and what of it.
pub fn readable_name(rule_id: &str, app: &str) -> String {
    let what = rule_id.rsplit('.').next().unwrap_or(rule_id).replace('_', " ");
    let (app_lower, what_lower) = (app.to_lowercase(), what.to_lowercase());
    let capitalized = |text: &str| {
        let mut chars = text.chars();
        chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
    };
    if app.trim().is_empty() || what_lower.contains(&app_lower) {
        capitalized(&what)
    } else if app_lower.contains(&what_lower) {
        app.to_string()
    } else {
        format!("{app} {what}")
    }
}

impl Overview {
    pub fn new(report: &ScanReport, preview: Option<&Preview>, disk: Option<DiskSpace>) -> Self {
        let tiers = report
            .tiers
            .iter()
            .map(|total| {
                let mut rules: Vec<RuleRow> = report
                    .findings
                    .iter()
                    .filter(|f| f.tier == total.tier && f.shown_bytes() > 0)
                    .map(row)
                    .filter(|row| row.items > 0)
                    .collect();
                rules.sort_by_key(|row| std::cmp::Reverse(row.bytes));
                TierView {
                    tier: total.tier,
                    label: total.label,
                    bytes: total.shown_bytes(),
                    items: rules.iter().map(|row| row.items).sum(),
                    rules,
                }
            })
            .collect();
        let unknown = report.unknown.as_ref().filter(|u| !u.folders.is_empty()).map(|u| {
            (u.folders.iter().map(|folder| folder.allocated_bytes).sum(), u.folders.len())
        });
        let selection = preview.map(|preview| {
            let tier_2 = preview.tiers.iter().filter(|t| t.tier == Tier::CheckFirst);
            let rules = tier_2.flat_map(|t| &t.categories).flat_map(|c| &c.rules);
            let offered = rules.flat_map(|r| &r.items).filter(|i| i.selectable);
            let (tier_2_items, tier_2_bytes) =
                offered.fold((0, 0), |(n, b), i| (n + 1, b + i.reclaimable_bytes));
            Selection {
                items: preview.selected.items,
                bytes: preview.selected.reclaimable_bytes,
                tier_2_items,
                tier_2_bytes,
            }
        });
        Self {
            root: report.root.clone(),
            disk,
            tiers,
            unknown,
            partial_areas: report.skipped_areas.len(),
            selection,
        }
    }

    pub fn render(&self, style: Style) -> String {
        let mut out = String::new();
        let root = fit(&printable(&self.root), style.width.saturating_sub(25));
        let _ =
            writeln!(out, "{}  {root}  {}\n", style.bold("Undust scan"), style.dim("read-only"));
        self.summary(&mut out, style);
        let shown = self.tiers.iter().flat_map(|tier| tier.rules.iter().take(ROWS));
        let names = shown.map(|rule| rule.name.chars().count()).max().unwrap_or(0);
        // The longest "… 12 more rules".
        let names = names.max(16);
        for tier in &self.tiers {
            section(&mut out, tier, style, names);
        }
        self.footer(&mut out, style);
        out
    }

    fn tier_bytes(&self, wanted: &[Tier]) -> u64 {
        self.tiers.iter().filter(|t| wanted.contains(&t.tier)).map(|t| t.bytes).sum()
    }

    fn summary(&self, out: &mut String, style: Style) {
        let mut table = Table::new(vec![
            Column::left(""),
            Column::right(""),
            Column::left(""),
            Column::flexible(""),
        ]);
        table.header = false;
        if let Some(disk) = &self.disk {
            let used = disk.total_bytes.saturating_sub(disk.free_bytes);
            let percent = (used * 100).checked_div(disk.total_bytes).unwrap_or(0);
            table.row(vec![
                "Disk free".into(),
                gb(disk.free_bytes).into(),
                style.bar(used, disk.total_bytes, BAR, "36").into(),
                format!("of {}, {percent}% used", gb(disk.total_bytes)).into(),
            ]);
        }
        let rows = [
            ("Clean now", self.tier_bytes(&[Tier::Safest]), "32", "tier 1, safest".to_string()),
            ("To review", self.tier_bytes(&[Tier::CheckFirst]), "33", "tier 2, check first".into()),
            (
                "Not cleaned",
                self.tier_bytes(&[Tier::Personal, Tier::Keep]),
                "35",
                "tiers 3 and 4, personal and keep".into(),
            ),
        ];
        let unknown = self.unknown.map(|(bytes, folders)| {
            let what = if folders == 1 { "1 folder".into() } else { format!("{folders} folders") };
            ("Unknown", bytes, "2", format!("{what} no rule knows"))
        });
        let rows: Vec<_> = rows.into_iter().chain(unknown).collect();
        let largest = rows.iter().map(|row| row.1).max().unwrap_or(0);
        for (label, bytes, color, note) in rows {
            table.row(vec![
                label.into(),
                gb(bytes).into(),
                style.bar(bytes, largest, BAR, color).into(),
                note.into(),
            ]);
        }
        out.push_str(&table.render(style));
        if self.partial_areas > 0 {
            let areas = if self.partial_areas == 1 {
                "1 area".into()
            } else {
                format!("{} areas", self.partial_areas)
            };
            let line =
                format!("  Partial mode: {areas} need Full Disk Access, see 'undust doctor'.");
            let _ = writeln!(out, "{}", style.warn(&fit(&line, style.width)));
        }
        out.push('\n');
    }

    fn footer(&self, out: &mut String, style: Style) {
        let first = match &self.selection {
            Some(s) if s.tier_2_items > 0 => format!(
                "undust clean: {} ({}) of tier 1. With --tier 2: {} ({}) more.",
                count(s.items),
                gb(s.bytes),
                count(s.tier_2_items),
                gb(s.tier_2_bytes)
            ),
            Some(s) => {
                format!(
                    "undust clean: {} ({}) of tier 1 to the Trash.",
                    count(s.items),
                    gb(s.bytes)
                )
            }
            None => "Only some rules ran: 'undust clean' shows its own preview.".into(),
        };
        let fitted = |text: &str| fit(text, style.width);
        let _ = writeln!(out, "{}", fitted(&first));
        let items = "Every item and path: undust scan --items. What found nothing: --all.";
        let _ = writeln!(out, "{}", style.dim(&fitted(items)));
        let pick = "To pick what goes: undust. Nothing was changed.";
        let _ = writeln!(out, "{}", style.dim(&fitted(pick)));
    }
}

fn row(finding: &Finding) -> RuleRow {
    let items: Vec<_> =
        finding.items.iter().filter(|item| item.shown_bytes(finding.tier) > 0).collect();
    RuleRow {
        name: readable_name(&finding.rule_id, &finding.app),
        bytes: finding.shown_bytes(),
        complete: items.iter().all(|item| item.complete),
        upper_bound: finding.upper_bound && finding.tier.is_actionable(),
        items: items.len(),
        action: finding.action,
        in_use: matches!(finding.in_use, InUse::Yes { .. })
            || items.iter().any(|item| matches!(item.in_use, InUse::Yes { .. })),
    }
}

/// What a row of tier 1 or 2 does, as short as it gets.
fn action(action: ActionType) -> Cell {
    match action {
        ActionType::Trash => Cell::painted("Trash", "32"),
        ActionType::NativeCommand => Cell::painted("command, not undoable", "33"),
        ActionType::ReviewOnly => Cell::painted("review only", "2"),
        ActionType::OpenUi => Cell::painted("open the app", "2"),
    }
}

fn section(out: &mut String, tier: &TierView, style: Style, names: usize) {
    let marker = style.tier(tier.tier, "●");
    let title = style.bold(&format!("Tier {}  {}", tier.tier.number(), tier.label));
    if tier.rules.is_empty() {
        let _ = writeln!(out, "{marker} {title}  {}\n", style.dim("nothing found"));
        return;
    }
    let rules =
        if tier.rules.len() == 1 { "1 rule".into() } else { format!("{} rules", tier.rules.len()) };
    let never = if tier.tier.is_actionable() { "" } else { ", never cleaned" };
    let _ = writeln!(
        out,
        "{marker} {title}  {}  {}",
        style.tier(tier.tier, &gb(tier.bytes)),
        style.dim(&format!("{} · {rules}{never}", count(tier.items)))
    );
    let actionable = tier.tier.is_actionable();
    let mut columns = vec![Column::flexible("NAME"), Column::right("SIZE"), Column::right("ITEMS")];
    if actionable {
        columns.push(Column::left("ACTION"));
    }
    columns.push(Column::left(""));
    let mut table = Table::new(columns);
    table.min_widths = vec![names, "≤ 000.00 GB".chars().count().min(9)];
    for rule in tier.rules.iter().take(ROWS) {
        let mut cells: Vec<Cell> = vec![
            rule.name.clone().into(),
            hedged_gb(rule.bytes, rule.complete, rule.upper_bound).into(),
            rule.items.to_string().into(),
        ];
        if actionable {
            cells.push(action(rule.action));
        }
        cells.push(if rule.in_use { Cell::painted("in use", "33") } else { Cell::default() });
        table.row(cells);
    }
    let rest = tier.rules.get(ROWS..).unwrap_or_default();
    if !rest.is_empty() {
        let bytes = rest.iter().map(|rule| rule.bytes).sum();
        let more = if rest.len() == 1 {
            "… 1 more rule".into()
        } else {
            format!("… {} more rules", rest.len())
        };
        table.row(vec![
            Cell::painted(more, "2"),
            Cell::painted(gb(bytes), "2"),
            Cell::painted(rest.iter().map(|rule| rule.items).sum::<usize>().to_string(), "2"),
        ]);
    }
    out.push_str(&table.render(style));
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{snapshot, visible_width};

    const GB: u64 = 1_000_000_000;

    fn rule(name: &str, bytes: u64, items: usize, action: ActionType, in_use: bool) -> RuleRow {
        RuleRow {
            name: name.into(),
            bytes,
            complete: true,
            upper_bound: false,
            items,
            action,
            in_use,
        }
    }

    /// Generic, made up, and nobody's real folders.
    fn example() -> Overview {
        use ActionType::{NativeCommand, ReviewOnly, Trash};
        let tier = |tier: Tier, label, rules: Vec<RuleRow>| TierView {
            tier,
            label,
            bytes: rules.iter().map(|r| r.bytes).sum(),
            items: rules.iter().map(|r| r.items).sum(),
            rules,
        };
        Overview {
            root: "/Users/example".into(),
            disk: Some(DiskSpace {
                total_bytes: 494_384_000_000,
                free_bytes: 120_100_000_000,
                purgeable_bytes: None,
            }),
            tiers: vec![
                tier(Tier::Safest, "Safest", vec![]),
                tier(
                    Tier::CheckFirst,
                    "Check first",
                    vec![
                        rule("Example Editor cache", 800_300_000, 1, Trash, true),
                        rule("Example Browser old versions", 785_900_000, 3, ReviewOnly, false),
                        rule("Bun cache", 745_800_000, 1, Trash, false),
                        rule("Cargo registry", 697_800_000, 2, Trash, false),
                        rule("Homebrew cache", 504_500_000, 12, NativeCommand, false),
                        rule("Uv cache", 304_500_000, 1, Trash, false),
                        rule(
                            "A rule with a really very long name that has to give way",
                            GB / 10,
                            4,
                            Trash,
                            false,
                        ),
                        rule("npm npx", 3_000_000, 1, Trash, false),
                    ],
                ),
                tier(
                    Tier::Personal,
                    "Personal (review only)",
                    vec![
                        rule("Example Desktop work", 7 * GB, 1, ReviewOnly, false),
                        rule("Rustup toolchains", 1_700_000_000, 2, ReviewOnly, false),
                    ],
                ),
                tier(
                    Tier::Keep,
                    "Keep",
                    vec![rule("Docker VM disk", 8_500_000_000, 1, ReviewOnly, true)],
                ),
            ],
            unknown: Some((34_900_000_000, 30)),
            partial_areas: 8,
            selection: Some(Selection {
                items: 0,
                bytes: 0,
                tier_2_items: 463,
                tier_2_bytes: 5 * GB,
            }),
        }
    }

    #[test]
    fn the_summary_fits_80_and_120_columns() {
        for width in [80, 120] {
            let text = example().render(Style::plain(width));
            for line in text.lines() {
                assert!(visible_width(line) <= width, "{width}: {line:?}");
            }
            snapshot(&format!("scan-{width}"), &text);
        }
    }

    #[test]
    fn colours_only_change_the_colours() {
        let overview = example();
        let colored = overview.render(Style { colors: true, width: 80 });
        assert!(colored.contains("\x1b[32m") && colored.contains("\x1b[0m"));
        for line in colored.lines() {
            assert!(visible_width(line) <= 80, "{line:?}");
        }
        let stripped: String = {
            let mut out = String::new();
            let mut escape = false;
            for c in colored.chars() {
                match (escape, c) {
                    (false, '\x1b') => escape = true,
                    (true, 'm') => escape = false,
                    (true, _) => {}
                    (false, c) => out.push(c),
                }
            }
            out
        };
        let plain = overview.render(Style::plain(80));
        // Only the empty part of a bar looks different without colours.
        assert_eq!(stripped.replace('░', "·"), plain);
        snapshot("scan-no-color", &plain);
    }

    #[test]
    fn names_are_for_people() {
        assert_eq!(readable_name("t3code.cache", "T3 Code"), "T3 Code cache");
        assert_eq!(
            readable_name("browser.chrome.old_versions", "Google Chrome"),
            "Google Chrome old versions"
        );
        assert_eq!(readable_name("user.app_caches", "App caches"), "App caches");
        assert_eq!(readable_name("user.old_logs", "Logs"), "Old logs");
        assert_eq!(readable_name("npm.npx", "npm"), "npm npx");
        assert_eq!(readable_name("x.y", ""), "Y");
    }
}
