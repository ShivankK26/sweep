//! `undust coverage`: how much of what Undust should find it does find.
//!
//! The map is `docs/COVERAGE.md`, a document for people. The tests below keep it true.

use std::{collections::BTreeMap, error::Error, fmt::Write};

use clap::Args;
use serde::{Serialize, Serializer};
use undust_core::Tier;

use crate::table::columns;

/// The map that belongs to this build.
const MAP: &str = include_str!("../../../docs/COVERAGE.md");

/// The first line of every table that counts. All others are only text.
const MOLE_TABLE: &str = "| Mole target | Undust | Tier | Note |";
const AUDIT_TABLE: &str = "| Requirement | Undust | Tier | Note |";
/// Rules without a counterpart. They are listed so that no rule is missing from the map.
const EXTRA_TABLE: &str = "| Only in Undust | Undust | Tier | Note |";

#[derive(Args)]
pub struct CoverageArgs {
    /// Also list what is missing, completely or in part
    #[arg(long)]
    gaps: bool,
    /// Print the numbers as JSON; with --gaps, also what is missing
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum List {
    /// What Mole V1.42.0 cleans.
    Mole,
    /// `docs/reference/skill-categories.md`.
    Audit,
    OnlyInUndust,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Mapped,
    /// The note says what is missing.
    Partly,
    Gap,
    /// Undust refuses it on purpose, and the note says why. Never a tier 1 to 3.
    LeftOut,
}

/// What finds or cleans something.
#[derive(Clone, Debug, PartialEq, Eq)]
enum By {
    Rule(String),
    /// Without `undust`, and only the name: "uninstall".
    Command(String),
}

impl Serialize for By {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Rule(id) => s.serialize_str(id),
            Self::Command(name) => s.collect_str(&format_args!("undust {name}")),
        }
    }
}

#[derive(Debug, Serialize)]
struct Row {
    /// In `docs/COVERAGE.md`.
    #[serde(skip)]
    #[cfg_attr(not(test), expect(dead_code, reason = "for the messages of the tests"))]
    line: usize,
    target: String,
    status: Status,
    by: Vec<By>,
    /// For a gap, the tier it should get.
    tier: Option<Tier>,
    note: String,
}

#[derive(Debug)]
struct Section {
    list: List,
    name: String,
    rows: Vec<Row>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
struct Counts {
    mapped: usize,
    partly: usize,
    gap: usize,
    left_out: usize,
    total: usize,
}

impl Counts {
    fn of<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Self {
        let mut counts = Self::default();
        for row in rows {
            counts.total += 1;
            match row.status {
                Status::Mapped => counts.mapped += 1,
                Status::Partly => counts.partly += 1,
                Status::Gap => counts.gap += 1,
                Status::LeftOut => counts.left_out += 1,
            }
        }
        counts
    }
}

#[derive(Serialize)]
struct Report<'a> {
    lists: BTreeMap<List, ListReport<'a>>,
}

#[derive(Serialize)]
struct ListReport<'a> {
    #[serde(flatten)]
    counts: Counts,
    sections: Vec<SectionReport<'a>>,
}

#[derive(Serialize)]
struct SectionReport<'a> {
    name: &'a str,
    #[serde(flatten)]
    counts: Counts,
    /// Everything that is not mapped, or only partly, and what is left out on purpose.
    #[serde(skip_serializing_if = "Option::is_none")]
    gaps: Option<Vec<&'a Row>>,
}

impl<'a> Report<'a> {
    fn new(sections: &'a [Section], with_gaps: bool) -> Self {
        let mut lists = BTreeMap::new();
        for list in [List::Mole, List::Audit] {
            let of_list = || sections.iter().filter(move |section| section.list == list);
            let counts = Counts::of(of_list().flat_map(|section| &section.rows));
            let sections = of_list()
                .map(|section| SectionReport {
                    name: &section.name,
                    counts: Counts::of(&section.rows),
                    gaps: with_gaps.then(|| {
                        section.rows.iter().filter(|row| row.status != Status::Mapped).collect()
                    }),
                })
                .collect();
            lists.insert(list, ListReport { counts, sections });
        }
        Self { lists }
    }
}

pub fn run(args: &CoverageArgs) -> Result<String, Box<dyn Error>> {
    let sections = parse(MAP)?;
    let report = Report::new(&sections, args.gaps);
    if args.json { crate::json(&report) } else { Ok(text(&report, args.gaps)) }
}

fn text(report: &Report, with_gaps: bool) -> String {
    let mut out = String::new();
    for (list, part) in &report.lists {
        let (title, column) = match list {
            List::Mole => ("What Mole V1.42.0 cleans, and whether Undust finds it", "SECTION"),
            _ => ("What an audit of a Mac should look at", "CATEGORY"),
        };
        let row = |name: &str, counts: Counts| {
            let numbers = [counts.mapped, counts.partly, counts.gap, counts.left_out, counts.total];
            [name.to_string()].into_iter().chain(numbers.map(|n| format!("{n:>6}"))).collect()
        };
        let head = [column, "MAPPED", "PARTLY", "   GAP", "LEFT OUT", " TOTAL"];
        let mut rows: Vec<Vec<String>> = vec![head.map(String::from).to_vec()];
        rows.extend(part.sections.iter().map(|section| row(section.name, section.counts)));
        rows.push(row("Total", part.counts));
        let _ = writeln!(out, "{title}\n");
        columns(&mut out, &rows);
        out.push('\n');
        for section in &part.sections {
            let Some(gaps) = section.gaps.as_deref().filter(|gaps| !gaps.is_empty()) else {
                continue;
            };
            let _ = writeln!(out, "{}: missing or left out", section.name);
            gaps.iter().for_each(|gap| one(&mut out, gap));
            out.push('\n');
        }
    }
    if !with_gaps {
        out.push_str("See what is missing with 'undust coverage --gaps'.\n");
    }
    out.push_str(
        "Mapped means that Undust knows the place or has a command for it, not that it cleans it. \
         Left out means that Undust refuses it on purpose, for the reason in the map.\n",
    );
    out
}

fn one(out: &mut String, row: &Row) {
    let tier = row.tier.map_or("     -".into(), |tier| format!("tier {}", tier.number()));
    let partly = match row.status {
        Status::Partly => "  (in part)",
        Status::LeftOut => "  (left out on purpose)",
        _ => "",
    };
    let _ = writeln!(out, "  {tier}  {}{partly}", row.target);
    if !row.note.is_empty() {
        let _ = writeln!(out, "          {}", row.note);
    }
}

/// Reads the tables. A row that cannot be understood is an error, not a gap.
fn parse(map: &str) -> Result<Vec<Section>, String> {
    let mut sections: Vec<Section> = Vec::new();
    let mut heading = "";
    let mut list = None;
    for (line, text) in (1..).zip(map.lines()) {
        let text = text.trim_end();
        if let Some(name) = text.strip_prefix("## ") {
            heading = name.trim();
        }
        if !text.starts_with('|') {
            list = None;
            continue;
        }
        let table = match text {
            MOLE_TABLE => Some(List::Mole),
            AUDIT_TABLE => Some(List::Audit),
            EXTRA_TABLE => Some(List::OnlyInUndust),
            _ => None,
        };
        if let Some(table) = table {
            list = Some(table);
            sections.push(Section { list: table, name: heading.into(), rows: Vec::new() });
            continue;
        }
        let is_ruler = text.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '));
        if let (Some(_), Some(section), false) = (list, sections.last_mut(), is_ruler) {
            let row = row(line, text)
                .map_err(|why| format!("docs/COVERAGE.md, line {line}: {why}: {text}"))?;
            section.rows.push(row);
        }
    }
    Ok(sections)
}

fn row(line: usize, text: &str) -> Result<Row, String> {
    let cells: Vec<&str> = text
        .strip_prefix('|')
        .and_then(|text| text.strip_suffix('|'))
        .ok_or("a row has to start and end with '|'")?
        .split('|')
        .map(str::trim)
        .collect();
    let [target, undust, tier, note] = cells[..] else {
        return Err(format!("{} cells instead of 4", cells.len()));
    };
    let (status, by) = match (undust, undust.strip_prefix("partly ")) {
        ("gap", _) => (Status::Gap, Vec::new()),
        ("left out", _) => (Status::LeftOut, Vec::new()),
        (_, Some(list)) => (Status::Partly, references(list)?),
        _ => (Status::Mapped, references(undust)?),
    };
    let tier = match tier {
        "-" => None,
        _ => Some(tier.parse::<u8>().map_err(|e| e.to_string()).and_then(Tier::try_from)?),
    };
    Ok(Row { line, target: target.replace('`', ""), status, by, tier, note: note.into() })
}

/// Rule ids and commands, each in backticks: "`npm.cache`, `undust dev`".
fn references(cell: &str) -> Result<Vec<By>, String> {
    cell.split(',')
        .map(|part| {
            let name = part.trim().strip_prefix('`').and_then(|part| part.strip_suffix('`'));
            let name = name.filter(|name| !name.is_empty() && !name.contains('`'));
            let name =
                name.ok_or("expected 'gap', 'left out', or rules and commands in backticks")?;
            Ok(match name.strip_prefix("undust ") {
                Some(command) => By::Command(command.into()),
                None => By::Rule(name.into()),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use clap::CommandFactory;
    use undust_core::Catalog;

    use super::*;

    fn map() -> Vec<Section> {
        parse(MAP).unwrap()
    }

    /// Fails with every problem at once.
    #[track_caller]
    fn expect_none(problems: &[String]) {
        assert!(problems.is_empty(), "docs/COVERAGE.md:\n  {}", problems.join("\n  "));
    }

    #[test]
    fn every_reference_in_the_map_exists() {
        let catalog = Catalog::embedded().unwrap();
        let commands = crate::Cli::command();
        let mut problems = Vec::new();
        for row in map().iter().flat_map(|section| &section.rows) {
            for by in &row.by {
                match by {
                    By::Rule(id) => match catalog.get(id) {
                        None => problems.push(format!("line {}: no rule '{id}'", row.line)),
                        Some(rule) if row.tier != Some(rule.tier) => problems.push(format!(
                            "line {}: '{id}' is tier {}",
                            row.line,
                            rule.tier.number()
                        )),
                        Some(_) => {}
                    },
                    By::Command(name) => {
                        if commands.find_subcommand(name).is_none() {
                            problems.push(format!("line {}: no command 'undust {name}'", row.line));
                        }
                    }
                }
            }
        }
        expect_none(&problems);
    }

    #[test]
    fn every_rule_is_in_the_map() {
        let sections = map();
        let known: BTreeSet<&str> = sections
            .iter()
            .flat_map(|section| &section.rows)
            .flat_map(|row| &row.by)
            .filter_map(|by| if let By::Rule(id) = by { Some(id.as_str()) } else { None })
            .collect();
        let catalog = Catalog::embedded().unwrap();
        let missing = catalog.rules().iter().filter(|rule| !known.contains(rule.id.as_str()));
        expect_none(&missing.map(|rule| format!("no row has '{}'", rule.id)).collect::<Vec<_>>());
    }

    #[test]
    fn the_map_is_complete_and_has_nothing_twice() {
        let sections = map();
        // A typing error in the head of a table would hide all of it.
        let of_mole: Vec<_> =
            sections.iter().filter(|s| s.list == List::Mole).map(|s| s.name.as_str()).collect();
        assert_eq!(
            of_mole,
            [
                "App caches",
                "Developer",
                "User",
                "System",
                "Browsers",
                "Purge",
                "Installers",
                "Optimize"
            ]
        );
        assert_eq!(sections.iter().filter(|s| s.list == List::Audit).count(), 14);
        assert_eq!(sections.iter().filter(|s| s.list == List::OnlyInUndust).count(), 1);

        let mut seen = BTreeSet::new();
        let mut problems = Vec::new();
        for section in &sections {
            if section.rows.is_empty() {
                problems.push(format!("'{}' is empty", section.name));
            }
            for row in &section.rows {
                if !seen.insert((section.list, row.target.to_lowercase())) {
                    problems.push(format!("line {}: '{}' is there twice", row.line, row.target));
                }
                if row.status != Status::Mapped && row.note.is_empty() {
                    problems.push(format!("line {}: say what is missing", row.line));
                }
                if row.status == Status::LeftOut && row.tier.is_some_and(|t| t.is_actionable()) {
                    problems.push(format!("line {}: what is left out has tier 4 or -", row.line));
                }
            }
        }
        expect_none(&problems);
    }

    const SMALL: &str = "\
# Map

| Cell | Meaning |
|---|---|
| `gap` | nothing |

## Files

| Mole target | Undust | Tier | Note |
|---|---|---|---|
| `~/a/*` | `npm.cache` | 1 | |
| `~/b` | partly `pnpm.store`, `undust dev` | 2 | Missing: c |
| `~/d` | gap | 3 | Photos |
| `~/e` | left out | 4 | Settings of the user |

## 1. Measure

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Free space | gap | - | Not yet |
";

    #[test]
    fn counts_and_gaps_come_from_the_tables() {
        let sections = parse(SMALL).unwrap();
        let rows = &sections[0].rows;
        assert_eq!(rows[0].target, "~/a/*");
        assert_eq!(rows[0].by, [By::Rule("npm.cache".into())]);
        assert_eq!(rows[1].by, [By::Rule("pnpm.store".into()), By::Command("dev".into())]);
        assert_eq!((rows[2].status, rows[2].tier), (Status::Gap, Some(Tier::Personal)));

        let json = serde_json::to_value(Report::new(&sections, true)).unwrap();
        let mole = &json["lists"]["mole"];
        assert_eq!(
            (&mole["mapped"], &mole["partly"], &mole["gap"], &mole["left_out"], &mole["total"]),
            (&1.into(), &1.into(), &1.into(), &1.into(), &4.into())
        );
        let gaps = &mole["sections"][0]["gaps"];
        assert_eq!(gaps[0]["by"], serde_json::json!(["pnpm.store", "undust dev"]));
        assert_eq!((&gaps[1]["target"], &gaps[1]["tier"]), (&"~/d".into(), &3.into()));
        assert_eq!((&gaps[2]["target"], &gaps[2]["status"]), (&"~/e".into(), &"left_out".into()));
        assert_eq!(json["lists"]["audit"]["sections"][0]["name"], "1. Measure");
        let json = serde_json::to_value(Report::new(&sections, false)).unwrap();
        assert!(json["lists"]["mole"]["sections"][0].get("gaps").is_none());

        let text = text(&Report::new(&sections, true), true);
        for expected in [
            "  tier 2  ~/b  (in part)\n          Missing: c\n",
            "       -  Free space\n",
            "  tier 4  ~/e  (left out on purpose)\n",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        assert!(!text.contains("~/a/*"), "{text}");
    }

    #[test]
    fn a_row_that_makes_no_sense_is_an_error() {
        for (bad, message) in [
            ("| `~/a/*` | npm.cache | 1 | |", "in backticks"),
            ("| `~/a/*` | `npm.cache` `x` | 1 | |", "in backticks"),
            ("| `~/a/*` | Gap | 1 | |", "in backticks"),
            ("| `~/a/*` | `npm.cache` | 5 | |", "tier"),
            ("| `~/a/*` | `npm.cache` | | |", "empty"),
            ("| `~/a/*` | `npm.cache` | 1 |", "3 cells"),
            ("| `~/a/*` | `npm.cache` | 1 | x", "end with"),
        ] {
            let error = parse(&SMALL.replace("| `~/a/*` | `npm.cache` | 1 | |", bad)).unwrap_err();
            assert!(error.contains(message) && error.contains("line 11"), "{bad}: {error}");
        }
    }
}
