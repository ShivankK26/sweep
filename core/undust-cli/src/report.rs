//! `undust report`: the whole Mac at a glance, by tier.

use std::{
    env,
    error::Error,
    fmt::Write,
    io::{self, IsTerminal},
    path::PathBuf,
    time::SystemTime,
};

use clap::Args;
use undust_core::{
    Catalog, InUse, PathGuard, Report, Reporter, SystemProbe, SystemSignatures, Tier, Tools,
    UnmeasuredReason, WalkOptions, full_disk_access,
    kept::KeptPlaces,
    progress::StepProgress,
    report::{
        Accuracy, Finding, Folder, Overview, ReportPlaces, Section, SectionStatus, Suggestion,
    },
    stats::disk_space,
    uninstall::SystemRegistry,
};

use crate::{
    BrowserArgs,
    table::{columns, notes, printable, short, size, skipped_areas},
};

#[derive(Args)]
pub struct ReportArgs {
    /// Only this section, with everything in it (can be repeated)
    #[arg(long = "section", value_name = "NAME", value_parser = section)]
    sections: Vec<Section>,
    /// List everything, not only the largest of each tier
    #[arg(long, conflicts_with = "json")]
    all: bool,
    /// Print the full report as JSON, see docs/REPORT.md
    #[arg(long)]
    json: bool,
    /// Home folder to look at [default: $HOME]
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    #[command(flatten)]
    browsers: BrowserArgs,
}

fn section(text: &str) -> Result<Section, String> {
    Section::from_id(text).ok_or_else(|| {
        let known: Vec<&str> = Section::ALL.iter().map(|section| section.id()).collect();
        format!("there are these sections: {}", known.join(", "))
    })
}

pub fn run(args: ReportArgs, home: Option<PathBuf>) -> Result<String, Box<dyn Error>> {
    let root = args.root.or(home).ok_or("$HOME is not set, use --root")?;
    let guard =
        PathGuard::for_home(&root).map_err(|e| format!("cannot use {}: {e}", root.display()))?;
    let tools = Tools::system(guard.home());
    let access = full_disk_access(guard.home());
    let reporter = Reporter {
        guard: &guard,
        catalog: &Catalog::embedded()?,
        probe: &SystemProbe,
        signatures: &SystemSignatures,
        registry: &SystemRegistry,
        ask: &tools,
        tools: &tools,
        places: ReportPlaces::new(guard.home()),
        kept: KeptPlaces::new(guard.home(), access),
        disk: disk_space().ok(),
        full_disk_access: access,
        profiles: args.browsers.access(),
        walk: WalkOptions::default(),
        now: SystemTime::now(),
        progress: StepProgress::default(),
    };
    let report = crate::malware::show_progress(&reporter.progress, "Starting", || {
        reporter.run(&args.sections)
    })?;
    if args.json {
        return crate::json(&report);
    }
    let style = Style { colors: wants_colors(), all: args.all || !args.sections.is_empty() };
    Ok(text(&report, style))
}

/// Not in a file or a pipe, and not if the user does not want any: <https://no-color.org>.
fn wants_colors() -> bool {
    let is_set = |name: &str| env::var_os(name).is_some_and(|value| !value.is_empty());
    io::stdout().is_terminal()
        && !is_set("NO_COLOR")
        && env::var_os("TERM").is_none_or(|t| t != "dumb")
}

#[derive(Clone, Copy)]
struct Style {
    colors: bool,
    /// Every finding, with what it consists of.
    all: bool,
}

/// Findings of a tier in the short list.
const TOP: usize = 12;

impl Style {
    fn paint(self, code: &str, text: &str) -> String {
        if self.colors { format!("\x1b[{code}m{text}\x1b[0m") } else { text.into() }
    }

    fn heading(self, text: &str) -> String {
        self.paint("1", text)
    }

    fn tier(self, tier: Tier, text: &str) -> String {
        let color = match tier {
            Tier::Safest => "1;32",
            Tier::CheckFirst => "1;33",
            Tier::Personal => "1;35",
            Tier::Keep => "1;34",
        };
        self.paint(color, text)
    }
}

fn text(report: &Report, style: Style) -> String {
    let mut out = format!("Report about {} (read-only)\n\n", printable(&report.home));
    match &report.disk {
        Some(disk) => {
            let _ = write!(
                out,
                "{}  {} of {}",
                style.heading("Free space:  "),
                size(disk.free_bytes),
                size(disk.total_bytes)
            );
            if let Some(purgeable) = disk.purgeable_bytes.filter(|bytes| *bytes > 0) {
                let _ = write!(out, ", and macOS could free {} more by itself", size(purgeable));
            }
            out.push('\n');
        }
        None => {
            let _ = writeln!(out, "{}  unknown", style.heading("Free space:  "));
        }
    }
    let main = printable(&report.main_finding);
    let _ = writeln!(out, "{}  {main}\n", style.heading("Main finding:"));

    if let Some(overview) = &report.overview {
        folders(&mut out, overview, &report.home, style);
    }
    for total in &report.tiers {
        let heading = format!("Tier {}  {}", total.tier.number(), total.label);
        let of_tier = |unknown: bool| -> Vec<&Finding> {
            let same = |f: &&Finding| {
                f.tier == total.tier && f.is_unknown_folder() == unknown && !is_repeated(f)
            };
            report.findings.iter().filter(same).collect()
        };
        let known = of_tier(false);
        if known.is_empty() {
            let _ = writeln!(out, "{}: nothing found\n", style.tier(total.tier, &heading));
        } else {
            let _ = writeln!(
                out,
                "{}: {}{}",
                style.tier(total.tier, &heading),
                size(total.bytes),
                included(&known)
            );
            findings(&mut out, &known, report, style);
            out.push('\n');
        }
        // Not a part of the tier's total: nobody knows yet what they are.
        if total.unknown_folders > 0 {
            let heading = format!("{heading}, unknown folders (review only)");
            let _ = writeln!(
                out,
                "{}: {}",
                style.tier(total.tier, &heading),
                size(total.unknown_bytes)
            );
            findings(&mut out, &of_tier(true), report, style);
            out.push('\n');
        }
    }

    let sections = report.sections.iter().flat_map(|section| {
        let missing = match section.status {
            SectionStatus::Checked => "",
            SectionStatus::Partly => " (in part)",
            SectionStatus::Skipped => " (not checked)",
        };
        let title = section.title;
        section.notes.iter().map(move |note| format!("{title}{missing}: {}", printable(note)))
    });
    let lines: Vec<String> = sections.collect();
    if !lines.is_empty() {
        let _ = writeln!(out, "{}", style.heading("About the sections"));
        for line in &lines {
            let _ = writeln!(out, "  {line}");
        }
        out.push('\n');
    }
    let skipped = skipped_areas(&report.skipped_areas);
    if !skipped.is_empty() {
        out.push_str(&skipped);
        out.push('\n');
    }
    let gaps: Vec<_> = report
        .unmeasured
        .iter()
        // Those are links and other disks on purpose. The JSON report has them.
        .filter(|gap| {
            !matches!(gap.reason, UnmeasuredReason::SymbolicLink | UnmeasuredReason::OtherVolume)
        })
        .map(|gap| format!("{}: {}", short(&gap.path, &report.home), gap.reason.label()))
        .collect();
    notes(&mut out, "Not measured, so missing above", gaps.into_iter());

    out.push_str(
        "Sizes: \"≥\" means at least, \"≤\" at most and \"~\" about. A line \"already counted in\" \
         another is in no total.\nA suggested command only shows something. Nothing changed.\n",
    );
    out
}

/// A line of "In use" about something that another tier lists already, which says so itself.
fn is_repeated(finding: &Finding) -> bool {
    finding.section == Section::Activity && finding.part_of.is_some()
}

/// What a total consists of, if it is more than one kind of thing.
fn included(findings: &[&Finding]) -> String {
    let counted = findings.iter().filter(|f| f.part_of.is_none());
    let bytes = |wanted: &dyn Fn(&Finding) -> bool| -> u64 {
        counted.clone().filter(|f| wanted(f)).filter_map(|f| f.bytes).sum()
    };
    let purge = bytes(&|f| matches!(&f.suggestion, Suggestion::Run(c) if c == "undust purge"));
    let review = bytes(&|f| f.tier.is_actionable() && !matches!(f.suggestion, Suggestion::Run(_)));
    let elsewhere = findings.iter().filter(|f| f.part_of.is_some()).count();
    let mut parts = Vec::new();
    if purge > 0 {
        parts.push(format!(
            "incl. {} of build folders in projects, see 'undust purge'",
            size(purge)
        ));
    }
    if review > 0 {
        parts.push(format!("incl. {} that is only to review", size(review)));
    }
    if elsewhere > 0 {
        let lines = if elsewhere == 1 { "1 line".into() } else { format!("{elsewhere} lines") };
        parts.push(format!("without {lines} already counted in another"));
    }
    if parts.is_empty() { String::new() } else { format!(" ({})", parts.join("; ")) }
}

fn folders(out: &mut String, overview: &Overview, home: &str, style: Style) {
    fn line(out: &mut String, folder: &Folder, home: &str, level: usize) {
        let size = marked(Some(folder.bytes), if folder.complete { "" } else { "≥ " });
        let path = short(&folder.path, home);
        // Below another folder, its own name is enough.
        let name = if level == 0 { &path } else { path.rsplit('/').next().unwrap_or(&path) };
        let _ = writeln!(out, "  {size:>11}  {:indent$}{name}", "", indent = level * 2);
        folder.folders.iter().for_each(|inside| line(out, inside, home, level + 1));
    }
    let _ = writeln!(out, "{}", style.heading("Largest folders"));
    overview.folders.iter().for_each(|folder| line(out, folder, home, 0));
    let system = &overview.system_data;
    let _ = writeln!(out, "\n  {}", system.explanation);
    let parts: Vec<String> = system
        .parts
        .iter()
        .take(4)
        .map(|part| format!("{} {}", short(&part.name, home), size(part.bytes.unwrap_or(0))))
        .collect();
    if !parts.is_empty() {
        let _ = writeln!(out, "  The largest parts that Undust knows: {}.", parts.join(", "));
    }
    out.push('\n');
}

fn marked(bytes: Option<u64>, mark: &str) -> String {
    bytes.map_or_else(|| "unknown".into(), |bytes| format!("{mark}{}", size(bytes)))
}

fn finding_size(finding: &Finding) -> String {
    marked(
        finding.bytes,
        match finding.accuracy {
            Accuracy::Exact | Accuracy::Unknown => "",
            Accuracy::AtLeast => "≥ ",
            Accuracy::AtMost => "≤ ",
            Accuracy::About => "~ ",
        },
    )
}

fn findings(out: &mut String, findings: &[&Finding], report: &Report, style: Style) {
    let shown = if style.all { findings.len() } else { TOP.min(findings.len()) };
    let mut rows = vec![["WHAT", "SIZE", "IN USE", "NEXT STEP"].map(String::from).to_vec()];
    rows.extend(findings[..shown].iter().map(|finding| {
        let in_use = match &finding.in_use {
            InUse::NotApplicable => "-",
            InUse::No => "no",
            InUse::Yes { .. } => "YES",
            InUse::Unknown { .. } => "unknown",
        };
        let next = match &finding.suggestion {
            Suggestion::Run(command) => command.as_str(),
            Suggestion::ReviewOnly => "review only",
            Suggestion::Keep => "keep",
        };
        vec![printable(&finding.title), finding_size(finding), in_use.into(), printable(next)]
    }));
    let mut table = String::new();
    columns(&mut table, &rows);
    let mut lines = table.lines();
    let _ = writeln!(out, "{}", lines.next().unwrap_or_default());
    for (line, finding) in lines.zip(findings) {
        let _ = writeln!(out, "{line}");
        details(out, finding, report, style);
    }
    let rest = &findings[shown..];
    if !rest.is_empty() {
        let bytes = rest.iter().filter(|f| f.part_of.is_none()).filter_map(|f| f.bytes).sum();
        let _ =
            writeln!(out, "  … and {} more, {}. Show them with --all.", rest.len(), size(bytes));
    }
}

fn details(out: &mut String, finding: &Finding, report: &Report, style: Style) {
    let home = report.home.as_str();
    let mut reason = printable(&finding.reason);
    if let Some(whole) = &finding.part_of {
        // By its title: the id is for programs.
        let title = report.findings.iter().find(|f| f.id == *whole).map(|f| f.title.as_str());
        let _ = write!(
            reason,
            " Already counted in \"{}\".",
            printable(title.unwrap_or("another line"))
        );
    }
    let _ = writeln!(out, "      {reason}");
    if let Some(path) = &finding.path {
        let _ = writeln!(out, "      {}", short(path, home));
    }
    if let InUse::Yes { evidence } = &finding.in_use {
        let _ = writeln!(out, "      In use: {}", printable(&evidence.replace(home, "~")));
    }
    if !style.all {
        return;
    }
    for part in &finding.parts {
        let name = short(&part.name, home);
        let _ = match part.bytes {
            Some(bytes) => writeln!(out, "      {:>9}  {name}", size(bytes)),
            None => writeln!(out, "      {name}"),
        };
    }
    if finding.more_parts > 0 {
        let _ = writeln!(out, "      … and {} more", finding.more_parts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_only_there_if_wanted() {
        for tier in Tier::ALL {
            let plain = Style { colors: false, all: false };
            assert_eq!(plain.tier(tier, "x"), "x");
            let colored = Style { colors: true, ..plain }.tier(tier, "x");
            assert!(colored.starts_with("\x1b[1;3") && colored.ends_with("x\x1b[0m"));
        }
    }

    #[test]
    fn an_unknown_section_names_the_known_ones() {
        assert_eq!(section("docker"), Ok(Section::Docker));
        assert!(section("Docker").unwrap_err().contains("docker, simulators, updaters"));
    }
}
