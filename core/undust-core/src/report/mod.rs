//! `undust report`: the whole Mac at a glance, in the categories of
//! `docs/reference/skill-categories.md`.
//!
//! It brings together what the scan, `undust purge`, the uninstaller and the browser
//! extensions know, adds what no rule can say, and puts everything into one ranking by
//! tier. The format is explained in `docs/REPORT.md`.
//!
//! **It only looks.** There is no cleaner, no Trash and no journal in here, and a test
//! keeps it that way. On top of that the whole report is made inside of [`only_ask`], where
//! everything that could change something refuses to work, and `tool.rs` starts only what it
//! knows to be a question. Those go through [`Ask`], so that tests can answer them.
//!
//! **Nothing private gets out.** No arguments of programs, no addresses, and nothing that a
//! browser remembers but the names of the hosts that store data on this Mac. What other
//! programs say when they fail is not repeated either.

mod activity;
mod agents;
mod ask;
mod browsers;
mod docker;
mod kept;
mod ledger;
mod leftovers;
mod media;
mod overview;
mod rules;
mod simulators;
mod snapshots;
mod startup;
#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests;
mod updaters;

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::SystemTime,
};

use serde::Serialize;

pub use self::{
    ask::{Ask, NoAnswer},
    overview::{Folder, Overview, SystemData},
};
use self::{ledger::Ledger, rules::Programs};
use crate::{
    Catalog, FullDiskAccess, InUse, InUseProbe, PathGuard, ProtectedArea, ScanError, ScanOptions,
    Tier, Tools, UnmeasuredReason, WalkOptions,
    access::OffLimits,
    audit::SignatureProbe,
    browsers::ProfileAccess,
    in_use::OpenFiles,
    kept::KeptPlaces,
    progress::{Phase, StepProgress},
    read_only::only_ask,
    scan::{scan, unknown},
    stats::DiskSpace,
    uninstall::AppRegistry,
};

/// Version of the JSON report. Goes up on incompatible changes.
pub const REPORT_VERSION: u32 = 1;

/// The categories, in the order of `docs/reference/skill-categories.md`. The last one there
/// is the report itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Measure,
    Snapshots,
    Browsers,
    Stores,
    Builds,
    Docker,
    Simulators,
    Updaters,
    Startup,
    Leftovers,
    Activity,
    Media,
    Agents,
}

impl Section {
    pub const ALL: [Self; 13] = [
        Self::Measure,
        Self::Snapshots,
        Self::Browsers,
        Self::Stores,
        Self::Builds,
        Self::Docker,
        Self::Simulators,
        Self::Updaters,
        Self::Startup,
        Self::Leftovers,
        Self::Activity,
        Self::Media,
        Self::Agents,
    ];

    /// The same as in the JSON report.
    pub fn id(self) -> &'static str {
        match self {
            Self::Measure => "measure",
            Self::Snapshots => "snapshots",
            Self::Browsers => "browsers",
            Self::Stores => "stores",
            Self::Builds => "builds",
            Self::Docker => "docker",
            Self::Simulators => "simulators",
            Self::Updaters => "updaters",
            Self::Startup => "startup",
            Self::Leftovers => "leftovers",
            Self::Activity => "activity",
            Self::Media => "media",
            Self::Agents => "agents",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Measure => "Disk, and files of apps",
            Self::Snapshots => "Snapshots",
            Self::Browsers => "Browsers",
            Self::Stores => "Package stores and developer tools",
            Self::Builds => "Build outputs",
            Self::Docker => "Docker and virtual machines",
            Self::Simulators => "Simulators",
            Self::Updaters => "Updaters",
            Self::Startup => "Startup items",
            Self::Leftovers => "App leftovers",
            Self::Activity => "In use",
            Self::Media => "Personal media and cloud",
            Self::Agents => "Agent tools and AI models",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.id() == id)
    }
}

/// How sure a size is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Accuracy {
    Exact,
    /// Parts could not be read, so it is larger.
    AtLeast,
    /// Whoever cleans it may leave a part of it.
    AtMost,
    /// Another program said so and rounded it, or it changes right now.
    About,
    Unknown,
}

/// What the user can do about a finding. A report does none of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "action", content = "command", rename_all = "snake_case")]
pub enum Suggestion {
    /// Look at it with this command. It shows a preview or a list and moves nothing.
    Run(String),
    /// Only the user can decide, and Undust does not remove it.
    ReviewOnly,
    Keep,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Owner {
    pub name: Option<String>,
    pub bundle_id: Option<String>,
}

/// What a finding consists of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Part {
    pub name: String,
    /// `None` if it is not known.
    pub bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// Unique in a report, and the same in the next one.
    pub id: String,
    pub section: Section,
    pub title: String,
    /// `None` if it is in several places, or no file at all.
    pub path: Option<String>,
    pub items: u64,
    /// Space on the disk. For tiers 1 and 2, what removing it gives back.
    pub bytes: Option<u64>,
    /// Anything but [`Accuracy::Exact`].
    pub estimate: bool,
    pub accuracy: Accuracy,
    pub tier: Tier,
    /// What it would be once somebody has measured it on a real Mac, see
    /// [`crate::Rule::effective_tier`].
    pub declared_tier: Tier,
    pub owner: Option<Owner>,
    pub in_use: InUse,
    /// One line.
    pub reason: String,
    pub suggestion: Suggestion,
    /// The finding that already counts these bytes. They are in no total again.
    pub part_of: Option<String>,
    /// The largest ones.
    pub parts: Vec<Part>,
    /// How many more parts there are.
    pub more_parts: usize,
    /// Everything it is about.
    #[serde(skip)]
    pub(crate) paths: Vec<PathBuf>,
}

/// How the ids of folders that no rule knows begin.
const UNKNOWN_FOLDER: &str = "measure:unknown:";

/// Parts of a finding that are listed.
const MAX_PARTS: usize = 10;

impl Finding {
    fn new(section: Section, id: impl Into<String>, title: impl Into<String>, tier: Tier) -> Self {
        Self {
            id: format!("{}:{}", section.id(), id.into()),
            section,
            title: title.into(),
            path: None,
            items: 1,
            bytes: None,
            estimate: true,
            accuracy: Accuracy::Unknown,
            tier,
            declared_tier: tier,
            owner: None,
            in_use: InUse::NotApplicable,
            reason: String::new(),
            suggestion: if tier == Tier::Keep { Suggestion::Keep } else { Suggestion::ReviewOnly },
            part_of: None,
            parts: Vec::new(),
            more_parts: 0,
            paths: Vec::new(),
        }
    }

    fn because(mut self, reason: impl Into<String>) -> Self {
        self.reason = reason.into();
        self
    }

    fn owned_by(mut self, name: Option<&str>, bundle_id: Option<&str>) -> Self {
        if name.is_some() || bundle_id.is_some() {
            let own = |text: Option<&str>| text.map(String::from);
            self.owner = Some(Owner { name: own(name), bundle_id: own(bundle_id) });
        }
        self
    }

    fn sized(mut self, bytes: Option<u64>, accuracy: Accuracy) -> Self {
        self.accuracy = if bytes.is_none() { Accuracy::Unknown } else { accuracy };
        self.bytes = bytes;
        self.estimate = self.accuracy != Accuracy::Exact;
        self
    }

    /// The largest first, and only those.
    fn with_parts(mut self, mut parts: Vec<Part>) -> Self {
        parts.sort_by(|a, b| (Reverse(a.bytes), &a.name).cmp(&(Reverse(b.bytes), &b.name)));
        self.more_parts = parts.len().saturating_sub(MAX_PARTS);
        parts.truncate(MAX_PARTS);
        self.parts = parts;
        self
    }

    fn at(mut self, paths: Vec<PathBuf>) -> Self {
        self.items = paths.len() as u64;
        self.path = match paths.as_slice() {
            [one] => Some(one.display().to_string()),
            _ => None,
        };
        self.paths = paths;
        self
    }

    /// A large folder that no rule knows. It is only to look at.
    pub fn is_unknown_folder(&self) -> bool {
        self.id.starts_with(UNKNOWN_FOLDER)
    }

    /// Whether Undust can clean it, and it does not count for something else.
    pub fn is_cleanable(&self) -> bool {
        self.tier.is_actionable()
            && matches!(self.suggestion, Suggestion::Run(_))
            && self.part_of.is_none()
    }
}

/// Whether a section saw everything it wanted to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionStatus {
    Checked,
    /// The notes say what is missing.
    Partly,
    /// Nothing was looked at. The notes say why.
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SectionReport {
    pub id: Section,
    pub title: &'static str,
    pub status: SectionStatus,
    pub notes: Vec<String>,
    pub findings: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TierTotal {
    pub tier: Tier,
    pub label: &'static str,
    pub findings: usize,
    /// Without sizes that are not known, without what counts for another finding, and without
    /// the folders that no rule knows.
    pub bytes: u64,
    /// Large folders that no rule knows, which are only to look at. Not in `findings`.
    pub unknown_folders: usize,
    pub unknown_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unmeasured {
    pub path: String,
    pub reason: UnmeasuredReason,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub report_version: u32,
    pub home: String,
    /// `None` if macOS does not say.
    pub disk: Option<DiskSpace>,
    pub main_finding: String,
    /// What Undust could clean if the user wants all of it.
    pub cleanable_bytes: u64,
    /// Always all four, in order.
    pub tiers: Vec<TierTotal>,
    /// By tier, then the largest first. Those without a size come last.
    pub findings: Vec<Finding>,
    /// Only with [`Section::Measure`].
    pub overview: Option<Overview>,
    /// Those that were asked for.
    pub sections: Vec<SectionReport>,
    pub full_disk_access: FullDiskAccess,
    /// What is missing only because Full Disk Access is.
    pub skipped_areas: Vec<ProtectedArea>,
    /// What else could not be measured.
    pub unmeasured: Vec<Unmeasured>,
    /// Whether the user let Undust look into browser profiles.
    pub browser_profiles_read: bool,
    /// Always `false`.
    pub changed_anything: bool,
}

/// Where to look outside of the home folder. Tests use folders of their own.
#[derive(Clone, Debug)]
pub struct ReportPlaces {
    /// Holds `Library`, `private/var` and so on.
    pub system: PathBuf,
    pub applications: Vec<PathBuf>,
}

impl ReportPlaces {
    pub fn new(home: &std::path::Path) -> Self {
        Self {
            system: "/".into(),
            applications: vec!["/Applications".into(), home.join("Applications")],
        }
    }
}

/// Makes a report. Everything it knows about this Mac comes from here.
pub struct Reporter<'a> {
    pub guard: &'a PathGuard,
    pub catalog: &'a Catalog,
    pub probe: &'a dyn InUseProbe,
    pub signatures: &'a (dyn SignatureProbe + Sync),
    pub registry: &'a dyn AppRegistry,
    /// Answers for other programs.
    pub ask: &'a dyn Ask,
    /// To ask git about projects, and to see which command line tools there are.
    pub tools: &'a Tools,
    pub places: ReportPlaces,
    /// Places that Undust never cleans, see `undust kept`.
    pub kept: KeptPlaces,
    pub disk: Option<DiskSpace>,
    pub full_disk_access: FullDiskAccess,
    /// The consent of the user to look into browser profiles.
    pub profiles: ProfileAccess,
    pub walk: WalkOptions,
    pub now: SystemTime,
    /// How far it is: first the scan, then the sections, by their title.
    pub progress: StepProgress,
}

#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error("cannot look for leftovers: {0}")]
    Leftovers(String),
}

/// What the sections write into.
struct Draft<'a> {
    findings: Vec<Finding>,
    notes: BTreeMap<Section, (SectionStatus, Vec<String>)>,
    ledger: Ledger<'a>,
    /// Rules whose findings another section explains better.
    replaced: BTreeSet<&'static str>,
}

impl Draft<'_> {
    fn partly(&mut self, section: Section, note: impl Into<String>) {
        let entry = self.notes.entry(section).or_insert((SectionStatus::Partly, Vec::new()));
        if entry.0 == SectionStatus::Checked {
            entry.0 = SectionStatus::Partly;
        }
        let note = note.into();
        if !entry.1.contains(&note) {
            entry.1.push(note);
        }
    }

    fn skipped(&mut self, section: Section, note: impl Into<String>) {
        self.partly(section, note);
        self.notes.entry(section).and_modify(|entry| entry.0 = SectionStatus::Skipped);
    }

    /// Something worth knowing that is no gap.
    fn remark(&mut self, section: Section, note: impl Into<String>) {
        self.notes
            .entry(section)
            .or_insert((SectionStatus::Checked, Vec::new()))
            .1
            .push(note.into());
    }

    /// Another rule's findings are left out, and their places are free again.
    fn replace_rule(&mut self, id: &'static str) {
        self.replaced.insert(id);
        self.ledger.release(id);
    }
}

impl Reporter<'_> {
    /// Looks at the wanted sections, or at all if there are none. Changes nothing.
    pub fn run(&self, wanted: &[Section]) -> Result<Report, ReportError> {
        only_ask(|| self.look(wanted))
    }

    fn look(&self, wanted: &[Section]) -> Result<Report, ReportError> {
        let wanted: BTreeSet<Section> =
            if wanted.is_empty() { Section::ALL.into() } else { wanted.iter().copied().collect() };
        // To say who uses what, the report has to know what there is.
        let all = wanted.contains(&Section::Activity);
        let wants = |section: Section| all || wanted.contains(&section);

        let off_limits = OffLimits::new(self.full_disk_access, self.guard.home());
        let walk = WalkOptions { off_limits: off_limits.clone(), ..self.walk.clone() };
        let open = OpenFiles::take(self.probe);

        let mut options = ScanOptions::new(self.guard.home());
        options.now = self.now;
        options.full_disk_access = self.full_disk_access;
        options.walk = self.walk.clone();
        options.tools = self.tools.clone();
        options.progress = self.progress.clone();
        options.applications = self.places.applications.clone();
        if wanted.contains(&Section::Measure) {
            options.unknown_min_bytes = Some(unknown::DEFAULT_MIN_BYTES);
        }
        // Always with every rule: what one of them knows, no other part may count again.
        let found = scan(self.catalog, &options, self.probe)?;

        let mut draft = Draft {
            findings: Vec::new(),
            notes: BTreeMap::new(),
            ledger: Ledger::new(self.guard.home(), walk, &open, &found),
            replaced: BTreeSet::new(),
        };
        let programs = Programs::installed(&self.places.applications);
        // Stores has nothing of its own: the rules are enough.
        let sections = Section::ALL.into_iter().filter(|s| *s != Section::Stores && wants(*s));
        self.progress.begin(Phase::Measuring, sections.count());
        let step = |section: Section| self.progress.next(section.title());

        // Before the others, because these know better than a rule what something is.
        if wants(Section::Simulators) {
            step(Section::Simulators);
            simulators::look(self, &mut draft);
        }
        if wants(Section::Agents) {
            step(Section::Agents);
            agents::versions(self, &found, &mut draft);
        }
        if wants(Section::Builds) || wants(Section::Agents) {
            step(Section::Builds);
            rules::projects(self, &mut draft)?;
        }
        if wants(Section::Agents) {
            agents::worktrees(self, &mut draft);
        }
        if wants(Section::Docker) {
            step(Section::Docker);
            docker::look(self, &found, &mut draft);
        }
        if wants(Section::Browsers) {
            step(Section::Browsers);
            browsers::look(self, &found, &mut draft);
        }
        if wants(Section::Updaters) {
            step(Section::Updaters);
            updaters::look(self, &programs, &mut draft);
        }
        if wants(Section::Media) {
            step(Section::Media);
            media::look(self, &mut draft);
        }
        if [Section::Media, Section::Measure, Section::Updaters].into_iter().any(wants) {
            kept::look(self, &mut draft);
        }
        if wants(Section::Snapshots) {
            step(Section::Snapshots);
            snapshots::look(self, &mut draft);
        }
        if wants(Section::Startup) {
            step(Section::Startup);
            startup::look(self, &programs, &mut draft);
        }
        if wants(Section::Leftovers) {
            step(Section::Leftovers);
            leftovers::look(self, &mut draft)?;
        }
        rules::look(self, &found, &mut draft);
        let overview = wanted.contains(&Section::Measure).then(|| {
            step(Section::Measure);
            rules::unknown(&found, &mut draft);
            overview::look(self, &mut draft)
        });
        if wanted.contains(&Section::Activity) {
            step(Section::Activity);
            activity::look(self, &mut draft);
        }

        let Draft { mut findings, mut notes, ledger, .. } = draft;
        findings.retain(|finding| wanted.contains(&finding.section));
        rank(&mut findings);
        make_unique(&mut findings);
        // Without the finding it is part of, it counts for itself.
        let ids: BTreeSet<String> = findings.iter().map(|finding| finding.id.clone()).collect();
        for finding in &mut findings {
            finding.part_of = finding.part_of.take().filter(|id| ids.contains(id));
        }

        let sections = wanted.iter().map(|&section| {
            let (status, notes) =
                notes.remove(&section).unwrap_or((SectionStatus::Checked, Vec::new()));
            SectionReport {
                id: section,
                title: section.title(),
                status,
                notes,
                findings: findings.iter().filter(|finding| finding.section == section).count(),
            }
        });
        let sections = sections.collect();
        let (skipped_areas, unmeasured) = ledger.gaps(&found, self.full_disk_access);
        let all = &findings;
        let tiers = Tier::ALL.map(|tier| {
            let of_tier = |unknown: bool| {
                all.iter().filter(move |f| f.tier == tier && f.is_unknown_folder() == unknown)
            };
            let bytes = |unknown| {
                of_tier(unknown).filter(|f| f.part_of.is_none()).filter_map(|f| f.bytes).sum()
            };
            TierTotal {
                tier,
                label: tier.label(),
                findings: of_tier(false).count(),
                bytes: bytes(false),
                unknown_folders: of_tier(true).count(),
                unknown_bytes: bytes(true),
            }
        });
        Ok(Report {
            report_version: REPORT_VERSION,
            home: self.guard.home().display().to_string(),
            disk: self.disk,
            main_finding: main_finding(self.disk, &findings),
            cleanable_bytes: cleanable(&findings),
            tiers: tiers.into(),
            findings,
            overview,
            sections,
            full_disk_access: self.full_disk_access,
            skipped_areas,
            unmeasured,
            browser_profiles_read: self.profiles == ProfileAccess::Allowed,
            changed_anything: false,
        })
    }
}

/// By tier, then the largest first. What has no size comes last.
fn rank(findings: &mut [Finding]) {
    findings
        .sort_by(|a, b| (a.tier, Reverse(a.bytes), &a.id).cmp(&(b.tier, Reverse(b.bytes), &b.id)));
}

fn make_unique(findings: &mut [Finding]) {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for finding in findings {
        let count = seen.entry(finding.id.clone()).or_default();
        *count += 1;
        if *count > 1 {
            finding.id = format!("{}#{count}", finding.id);
        }
    }
}

fn cleanable(findings: &[Finding]) -> u64 {
    findings.iter().filter(|f| f.is_cleanable()).filter_map(|f| f.bytes).sum()
}

/// Less than this part of the disk is worth a warning.
const NEARLY_FULL: f64 = 0.1;

fn main_finding(disk: Option<DiskSpace>, findings: &[Finding]) -> String {
    let largest = |wanted: &dyn Fn(&&Finding) -> bool| {
        findings
            .iter()
            .filter(|f| f.part_of.is_none() && f.bytes.is_some_and(|bytes| bytes > 0))
            .filter(wanted)
            .max_by_key(|f| (f.bytes, Reverse(&f.id)))
    };
    let mut out = Vec::new();
    if let Some(disk) = disk.filter(|disk| disk.total_bytes > 0)
        && (disk.free_bytes as f64) < disk.total_bytes as f64 * NEARLY_FULL
    {
        out.push("The disk is nearly full.".to_string());
    }
    let size = |bytes: Option<u64>| gigabytes(bytes.unwrap_or(0));
    match largest(&|f| f.is_cleanable()) {
        Some(top) => {
            let is_purge = |f: &&Finding| f.suggestion == Suggestion::Run("undust purge".into());
            let purge: u64 = findings
                .iter()
                .filter(|f| f.is_cleanable())
                .filter(is_purge)
                .filter_map(|f| f.bytes)
                .sum();
            let rules = cleanable(findings) - purge;
            let parts: String = match (rules, purge) {
                (_, 0) => String::new(),
                (0, _) => ", all of it build folders in projects ('undust purge')".into(),
                (rules, purge) => format!(
                    ": {} with 'undust clean' and {} of build folders in projects with 'undust purge'",
                    gigabytes(rules),
                    gigabytes(purge)
                ),
            };
            out.push(format!(
                "Undust could clean up to {} if you want all of it{parts}. The largest part is {} ({}).",
                gigabytes(cleanable(findings)),
                top.title,
                size(top.bytes)
            ));
        }
        None => out.push("There is nothing here that Undust could clean.".into()),
    }
    if let Some(top) = largest(&|f| f.tier == Tier::Personal)
        && top.bytes.is_some_and(|bytes| bytes > cleanable(findings))
    {
        out.push(format!("Only you can decide about {}: {}.", top.title, size(top.bytes)));
    }
    out.join(" ")
}

/// Decimal units, like Finder.
pub(super) fn gigabytes(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        small if small < 0.95 => "less than 1 MB".into(),
        mb if mb < 999.5 => format!("{mb:.0} MB"),
        mb => format!("{:.1} GB", mb / 1000.0),
    }
}
