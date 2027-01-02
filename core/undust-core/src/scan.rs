//! The read-only scan: find out what of the catalog exists in a home folder, and report
//! it with its size, its owner and whether anybody uses it.
//!
//! 1. `scan/expand.rs` turns the paths of all rules into what is on the disk, several
//!    rules at a time.
//! 2. Overlaps between rules are settled, and the path guard and `never_touch` checked.
//! 3. What is left is measured, several items at a time.
//! 4. If asked to, `scan/unknown.rs` lists large folders that no rule knows.

pub(crate) mod expand;
pub mod owner;
pub mod unknown;
mod version;

use std::{
    cmp::Reverse,
    collections::HashMap,
    fs, io,
    path::PathBuf,
    time::{Duration, SystemTime},
};

use serde::Serialize;

use self::expand::{Expander, Matches, matches};
pub use self::{
    owner::{KnownBy, Owner},
    unknown::{UnknownFolder, UnknownFolders},
};
use crate::{
    Catalog, FullDiskAccess, GuardedPath, InUse, InUseProbe, PathGuard, ProtectedArea, Rule, Tier,
    Tools,
    access::{OffLimits, skipped_areas},
    guard::path_key,
    in_use::OpenFiles,
    measure::{Measurement, Meter},
    pattern::{self, PathSet},
    pool,
    progress::{Phase, StepProgress},
    rule::{ActionType, Category, RebuildCost, SizeMethod},
    walk::{CancelToken, Cancelled, WalkOptions},
};

/// Version of the JSON report. Goes up on incompatible changes.
pub const REPORT_VERSION: u32 = 1;

#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// The home folder to scan; `~` in rules means this.
    pub root: PathBuf,
    /// "Now" for age limits.
    pub now: SystemTime,
    /// Without it, places that need it are skipped and reported. Programs pass on
    /// what [`crate::full_disk_access()`] says; tests make something up.
    pub full_disk_access: FullDiskAccess,
    /// How to measure what the rules find. The scan sets `off_limits` itself.
    pub walk: WalkOptions,
    /// Where to look for owner tools. A scan does not start them.
    pub tools: Tools,
    /// Also list folders of at least this size that no rule knows. That reads much more
    /// of the disk. Needs the whole catalog, or what the other rules know is listed too.
    pub unknown_min_bytes: Option<u64>,
    /// Where apps are, to name the owners of those folders.
    pub applications: Vec<PathBuf>,
    pub progress: StepProgress,
}

impl ScanOptions {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            tools: Tools::system(&root),
            unknown_min_bytes: None,
            applications: vec![
                "/Applications".into(),
                "/System/Applications".into(),
                root.join("Applications"),
            ],
            root,
            now: SystemTime::now(),
            full_disk_access: FullDiskAccess::default(),
            walk: WalkOptions::default(),
            progress: StepProgress::default(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("cannot scan {}: {source}", root.display())]
    Root { root: PathBuf, source: io::Error },
    /// Only reachable with rules that skipped validation.
    #[error("rule {rule}: {message}")]
    BadRule { rule: String, message: String },
    #[error("the scan was cancelled")]
    Cancelled,
}

impl From<Cancelled> for ScanError {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ScanReport {
    pub report_version: u32,
    pub root: String,
    pub rules_checked: usize,
    pub accounting: Accounting,
    /// Always all four tiers, in order.
    pub tiers: Vec<TierTotal>,
    /// Always all categories, in order.
    pub categories: Vec<CategoryTotal>,
    /// Rules that found something, by tier and then category. The largest comes
    /// first in both.
    pub findings: Vec<Finding>,
    /// Matched, but not offered. See [`WithheldReason`].
    pub withheld: Vec<Withheld>,
    /// Space Undust could not look at. Never counted as zero.
    pub unmeasured: Vec<Unmeasured>,
    pub full_disk_access: FullDiskAccess,
    /// What `unmeasured` lacks only because Full Disk Access is missing. Not empty
    /// means that this was a scan in partial mode.
    pub skipped_areas: Vec<ProtectedArea>,
    /// Rules without a finding, by id.
    #[serde(skip)]
    pub unmatched: Vec<Unmatched>,
    /// Large folders that no rule knows. In no total and never cleaned. `None` if nobody
    /// asked, see [`ScanOptions::unknown_min_bytes`].
    pub unknown: Option<UnknownFolders>,
}

/// How sizes were calculated, so readers know what they can rely on.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Accounting {
    pub method: &'static str,
    pub hard_links_counted_once: bool,
    /// `false`: some files may share storage as APFS clones without Undust
    /// knowing, so sizes can be too high.
    pub apfs_clones_detected: bool,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct TierTotal {
    pub tier: Tier,
    pub label: &'static str,
    pub items: usize,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    pub reclaimable_bytes: u64,
}

/// Split by tier, because space that has to stay is not space to gain.
#[derive(Clone, Debug, Serialize)]
pub struct CategoryTotal {
    pub category: Category,
    pub label: &'static str,
    /// Always all four tiers, in order.
    pub tiers: Vec<TierTotal>,
}

/// Everything one rule found.
#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    pub rule_id: String,
    pub app: String,
    pub category: Category,
    pub tier: Tier,
    /// What the rule asks for. Differs from `tier` until the rule is verified.
    pub declared_tier: Tier,
    pub verified: bool,
    pub action: ActionType,
    /// `None` when there is no action to undo.
    pub undoable: Option<bool>,
    /// What to run, and how to preview it.
    #[serde(skip)]
    pub(crate) command: Option<(Vec<String>, Option<Vec<String>>)>,
    pub rebuild_cost: RebuildCost,
    pub rebuild_notes: String,
    pub explanation: String,
    pub warning: Option<String>,
    pub in_use: InUse,
    /// Whether the UI may tick this before the user does.
    pub preselected: bool,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    pub reclaimable_bytes: u64,
    /// The action may free less than `reclaimable_bytes`.
    pub upper_bound: bool,
    pub items: Vec<Item>,
}

/// Something that is on the disk. What is not has no item.
#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub path: GuardedPath,
    pub owner: Option<Owner>,
    /// Length of all files, like Finder's "Size". Hard links count once.
    pub logical_bytes: u64,
    /// Blocks in use, like `du`. Data shared between clones counts once.
    pub allocated_bytes: u64,
    /// What removing the item gives back: `allocated_bytes` without data that
    /// hard links or APFS clones elsewhere, or snapshots, may keep.
    pub reclaimable_bytes: u64,
    pub files: u64,
    /// When anything in it was last written to. `None` if unknown.
    pub changed_unix_ms: Option<u64>,
    /// When a file in it was last read or written to, as far as the disk knows. A backup
    /// or a virus scanner reads files too, and macOS does not note every use.
    pub last_used_unix_ms: Option<u64>,
    /// Whether the app that owns it runs, or any program has something in it open, at the
    /// time of the scan. A cleanup checks again.
    pub in_use: InUse,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// Tells a cleanup whether anything changed since the scan.
    #[serde(skip)]
    pub(crate) fingerprint: u64,
}

/// What `undust scan` and `undust report` both show as the size of something: for tiers 1 and 2
/// what removing it gives back, for tiers 3 and 4, which stay, the space it takes up.
pub fn shown_bytes(tier: Tier, reclaimable: u64, allocated: u64) -> u64 {
    if tier.is_actionable() { reclaimable } else { allocated }
}

/// Data on the disk that removing something would not give back, because hard links or
/// clones elsewhere share it, is only worth a word if it is this much.
pub const SHARED_WORTH_A_WORD: u64 = 50_000_000;

impl Item {
    pub fn shown_bytes(&self, tier: Tier) -> u64 {
        shown_bytes(tier, self.reclaimable_bytes, self.allocated_bytes)
    }
}

impl Finding {
    pub fn shown_bytes(&self) -> u64 {
        shown_bytes(self.tier, self.reclaimable_bytes, self.allocated_bytes)
    }

    /// The space on the disk that removing it would not give back, if that is much.
    pub fn shared_bytes(&self) -> Option<u64> {
        let shared = self.allocated_bytes.saturating_sub(self.reclaimable_bytes);
        (self.tier.is_actionable() && shared >= SHARED_WORTH_A_WORD).then_some(shared)
    }
}

impl TierTotal {
    pub fn shown_bytes(&self) -> u64 {
        shown_bytes(self.tier, self.reclaimable_bytes, self.allocated_bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Withheld {
    pub rule_id: String,
    pub path: String,
    #[serde(flatten)]
    pub reason: WithheldReason,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum WithheldReason {
    /// The path guard refused it.
    Guard(String),
    /// It is, or contains, something the rule must never touch.
    NeverTouch(String),
    /// Another rule covers the same place more carefully.
    CoveredByRule(String),
    /// The rule keeps the newest version, or the one in use. Says which.
    KeptVersion(String),
}

/// A rule that found nothing, and why. To find out whether a path in it is wrong.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unmatched {
    pub rule_id: String,
    pub app: String,
    pub tier: Tier,
    pub reason: UnmatchedReason,
    /// Where it looked, as the rule says it.
    pub looked_at: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnmatchedReason {
    /// None of its paths exist.
    NothingThere,
    /// Everything it found is newer than the rule allows.
    TooRecent,
    /// See `withheld` of the report.
    Withheld,
    /// Something may be there. See `unmeasured` of the report.
    Unmeasured,
    /// Only the owner tool knows, and there is none on this Mac.
    ToolNotInstalled,
}

impl UnmatchedReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::NothingThere => "nothing there",
            Self::TooRecent => "too recent",
            Self::Withheld => "found but not offered",
            Self::Unmeasured => "could not look here",
            Self::ToolNotInstalled => "tool not installed",
        }
    }
}

impl Unmatched {
    fn new(
        rule: &Rule,
        reason: UnmatchedReason,
        withheld: &[Withheld],
        unmeasured: &[Unmeasured],
    ) -> Self {
        let reason = if withheld.iter().any(|w| w.rule_id == rule.id) {
            UnmatchedReason::Withheld
        } else if unmeasured.iter().any(|gap| gap.rule_id == rule.id) {
            UnmatchedReason::Unmeasured
        } else {
            reason
        };
        Self {
            rule_id: rule.id.clone(),
            app: rule.app.name.clone(),
            tier: rule.effective_tier(),
            reason,
            looked_at: rule.targets.iter().map(|target| target.path.clone()).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unmeasured {
    pub rule_id: String,
    /// `None` when the size can only come from the owner tool.
    pub path: Option<String>,
    pub reason: UnmeasuredReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnmeasuredReason {
    /// macOS keeps this private until the user allows Full Disk Access.
    NeedsFullDiskAccess,
    /// Full Disk Access would not help.
    PermissionDenied,
    ReadError,
    OtherVolume,
    /// Links are not followed.
    SymbolicLink,
    /// In the cloud; looking inside would download it.
    CloudPlaceholder,
    /// Only the owner tool knows, and a scan does not start programs. Not
    /// reported if the tool is not installed.
    NeedsCommand,
}

impl UnmeasuredReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsFullDiskAccess => "needs Full Disk Access",
            Self::PermissionDenied => "permission denied",
            Self::ReadError => "could not be read",
            Self::OtherVolume => "on another volume",
            Self::SymbolicLink => "symbolic link, not followed",
            Self::CloudPlaceholder => "stored in the cloud",
            Self::NeedsCommand => "only the owner tool can tell",
        }
    }
}

impl ScanReport {
    pub fn tier(&self, tier: Tier) -> &TierTotal {
        &self.tiers[usize::from(tier.number()) - 1]
    }
}

/// Scans `options.root`. It changes nothing and starts no programs. It reads metadata and
/// no contents of files, except for two kinds of property list that name the owner of a
/// folder: `Info.plist` of installed apps, and what macOS notes about a container.
pub fn scan(
    catalog: &Catalog,
    options: &ScanOptions,
    probe: &dyn InUseProbe,
) -> Result<ScanReport, ScanError> {
    let root_error = |source| ScanError::Root { root: options.root.clone(), source };
    if !fs::metadata(&options.root).map_err(root_error)?.is_dir() {
        return Err(root_error(io::ErrorKind::NotADirectory.into()));
    }
    let guard = PathGuard::for_home(&options.root).map_err(root_error)?;

    let off_limits = OffLimits::new(options.full_disk_access, guard.home());
    let walk = WalkOptions { off_limits: off_limits.clone(), ..options.walk.clone() };
    let expander = Expander::new(guard.home(), &off_limits);
    let rules = catalog.rules();

    let mut unmeasured = Vec::new();
    let mut candidates = Vec::new();
    let mut unmatched = Vec::new();
    let mut kept_versions = Vec::new();
    options.progress.begin(Phase::Searching, rules.len());
    let searched = pool::map(rules, options.walk.threads, |rule| {
        options.progress.next(&rule.app.name);
        let installed =
            rule.tool.as_ref().is_some_and(|tool| !options.tools.find(&tool.name).is_empty());
        (matches(rule, &expander, &options.walk.cancel), installed)
    });
    // The matcher just stops, so its result means nothing then.
    if options.walk.cancel.is_cancelled() {
        return Err(ScanError::Cancelled);
    }
    for (index, (rule, (matches, installed))) in rules.iter().zip(searched).enumerate() {
        let Matches { found, gaps, kept } =
            matches.map_err(|message| ScanError::BadRule { rule: rule.id.clone(), message })?;
        kept_versions.extend(kept.into_iter().map(|(path, why)| Withheld {
            rule_id: rule.id.clone(),
            path: path.display().to_string(),
            reason: WithheldReason::KeptVersion(why.describe()),
        }));
        let only_the_tool_knows = rule.size.method == SizeMethod::Command;
        if only_the_tool_knows && installed {
            unmeasured.push(Unmeasured {
                rule_id: rule.id.clone(),
                path: None,
                reason: UnmeasuredReason::NeedsCommand,
            });
        }
        unmatched.push(if only_the_tool_knows && !installed {
            UnmatchedReason::ToolNotInstalled
        } else if found.is_empty() {
            UnmatchedReason::NothingThere
        } else {
            UnmatchedReason::TooRecent
        });
        candidates.extend(found.into_iter().map(|(path, min_age)| Candidate {
            rule: index,
            tier: rule.effective_tier(),
            path,
            min_age,
        }));
        for (path, reason) in gaps {
            let gap = Unmeasured {
                rule_id: rule.id.clone(),
                path: Some(path.display().to_string()),
                reason,
            };
            // Several targets can be in the same skipped place.
            if reason != UnmeasuredReason::NeedsFullDiskAccess || !unmeasured.contains(&gap) {
                unmeasured.push(gap);
            }
        }
    }

    // Whatever becomes of it, a rule knows it.
    let known: Vec<PathBuf> = match options.unknown_min_bytes {
        Some(_) => {
            let kept = kept_versions.iter().map(|kept| PathBuf::from(&kept.path));
            candidates.iter().map(|candidate| candidate.path.clone()).chain(kept).collect()
        }
        None => Vec::new(),
    };
    let mut withheld = kept_versions;
    let candidates = settle_overlaps(candidates, rules, &mut withheld);
    let bad = |rule: &Rule, e: globset::Error| ScanError::BadRule {
        rule: rule.id.clone(),
        message: e.to_string(),
    };
    let never_touch = rules
        .iter()
        .map(|rule| PathSet::new(&rule.never_touch, guard.home()).map_err(|e| bad(rule, e)))
        .collect::<Result<Vec<_>, _>>()?;

    let processes = probe.running_processes();
    let open = OpenFiles::take(probe);
    options.progress.begin(Phase::Measuring, candidates.len());
    let checked = pool::map(&candidates, options.walk.threads, |candidate| {
        let path = &candidate.path;
        if never_touch[candidate.rule].covers(path) {
            return Err(WithheldReason::NeverTouch(path.display().to_string()));
        }
        // What only shows may be anywhere the guard allows; what moves has to pass the
        // allowlist for folders of AI agents too.
        let rule = &rules[candidate.rule];
        let admitted = match rule.action.kind {
            ActionType::Trash | ActionType::NativeCommand => {
                guard.check_rule(&rule.id).and_then(|()| guard.admit_change(path))
            }
            _ => guard.admit(path),
        };
        admitted.map_err(|why| WithheldReason::Guard(why.to_string()))
    });
    let mut meter = Meter::new(walk.clone());
    let mut measured: Vec<Measurement> = Vec::new();
    let allowed: Vec<&Candidate> =
        candidates.iter().zip(&checked).filter(|(_, c)| c.is_ok()).map(|(c, _)| c).collect();
    meter.measure_all(
        &allowed,
        |candidate| (candidate.path.as_path(), &never_touch[candidate.rule]),
        |candidate, m| {
            options.progress.next(&rules[candidate.rule].app.name);
            options.progress.add(if m.forbidden.is_none() { m.reclaimable } else { 0 });
            measured.push(m);
        },
    )?;

    let mut clones_detected = cfg!(target_os = "macos");
    let mut measured = measured.into_iter();
    let mut items: Vec<Vec<Item>> = rules.iter().map(|_| Vec::new()).collect();
    for (candidate, checked) in candidates.iter().zip(checked) {
        let rule = &rules[candidate.rule];
        let path = &candidate.path;
        let mut withhold = |reason| {
            withheld.push(Withheld {
                rule_id: rule.id.clone(),
                path: path.display().to_string(),
                reason,
            });
        };
        let guarded = match checked {
            Ok(guarded) => guarded,
            Err(reason) => {
                withhold(reason);
                continue;
            }
        };
        let m = measured.next().expect("one for every allowed candidate");
        clones_detected &= m.clones_detected;
        if let Some(inner) = m.forbidden {
            withhold(WithheldReason::NeverTouch(inner.display().to_string()));
            continue;
        }
        let complete = m.gaps.is_empty();
        if complete && m.files + m.folders == 0 {
            // Its owner removed it in the meantime.
            continue;
        }
        unmeasured.extend(m.gaps.into_iter().map(|(path, reason)| Unmeasured {
            rule_id: rule.id.clone(),
            path: Some(path.display().to_string()),
            reason,
        }));
        // Not one file could be read, so there is no size to show, not even "at least
        // 0 bytes". The rule could not look here, and says so.
        if !complete && m.files == 0 {
            continue;
        }
        // Without the full content the newest file is unknown, so an age
        // limit cannot be met.
        let old = old_enough(m.newest, candidate.min_age, options.now);
        if candidate.min_age.is_some() && !(complete && old) {
            continue;
        }
        items[candidate.rule].push(Item {
            path: guarded,
            owner: Some(owner::of_rule(rule, path, guard.home())),
            logical_bytes: m.logical,
            allocated_bytes: m.allocated,
            reclaimable_bytes: m.reclaimable,
            files: m.files,
            changed_unix_ms: m.newest.and_then(unix_ms),
            last_used_unix_ms: m.last_used.and_then(unix_ms),
            in_use: InUse::NotApplicable,
            complete,
            fingerprint: m.fingerprint,
        });
    }

    let mut findings = Vec::new();
    let mut not_found = Vec::new();
    for ((rule, mut items), reason) in rules.iter().zip(items).zip(unmatched) {
        if items.is_empty() {
            not_found.push(Unmatched::new(rule, reason, &withheld, &unmeasured));
            continue;
        }
        let in_use = check_in_use(rule, &expander, &processes).map_err(|e| bad(rule, e))?;
        for item in &mut items {
            item.in_use =
                if in_use.is_clear() { open.check(item.path.as_path()) } else { in_use.clone() };
        }
        findings.push(finding(rule, in_use, items));
    }

    let mut unknown = match options.unknown_min_bytes {
        None => None,
        Some(min_bytes) => {
            let search = unknown::Search {
                guard: &guard,
                catalog,
                off_limits: &off_limits,
                expander: &expander,
                known: &known,
                open: &open,
                applications: &options.applications,
                min_bytes,
            };
            Some(search.run(&walk, &mut meter)?)
        }
    };

    let mut group_sizes: HashMap<(Tier, Category), u64> = HashMap::new();
    for f in &findings {
        *group_sizes.entry((f.tier, f.category)).or_default() += f.reclaimable_bytes;
    }
    findings.sort_by_cached_key(|f| {
        let group_size = group_sizes[&(f.tier, f.category)];
        (f.tier, Reverse(group_size), f.category, Reverse(f.reclaimable_bytes), f.rule_id.clone())
    });
    if options.full_disk_access == FullDiskAccess::Granted {
        // Then it is something nobody but macOS may read.
        let others = unknown.iter_mut().flat_map(|unknown| &mut unknown.unmeasured);
        let reasons =
            unmeasured.iter_mut().map(|gap| &mut gap.reason).chain(others.map(|g| &mut g.reason));
        for reason in reasons {
            if *reason == UnmeasuredReason::NeedsFullDiskAccess {
                *reason = UnmeasuredReason::PermissionDenied;
            }
        }
    }
    let mut gaps = unmeasured.clone();
    gaps.extend(unknown.iter().flat_map(|unknown| &unknown.unmeasured).map(|gap| Unmeasured {
        rule_id: String::new(),
        path: Some(gap.path.clone()),
        reason: gap.reason,
    }));
    let skipped_areas = skipped_areas(guard.home(), &gaps);
    Ok(ScanReport {
        report_version: REPORT_VERSION,
        root: guard.home().display().to_string(),
        rules_checked: catalog.rules().len(),
        accounting: Accounting {
            method: "allocated_blocks",
            hard_links_counted_once: true,
            apfs_clones_detected: clones_detected,
        },
        tiers: tier_totals(&findings, |_| true),
        categories: Category::ALL
            .map(|category| CategoryTotal {
                category,
                label: category.label(),
                tiers: tier_totals(&findings, |f| f.category == category),
            })
            .to_vec(),
        findings,
        withheld,
        full_disk_access: options.full_disk_access,
        skipped_areas,
        unmeasured,
        unmatched: not_found,
        unknown,
    })
}

fn tier_totals(findings: &[Finding], include: impl Fn(&Finding) -> bool) -> Vec<TierTotal> {
    Tier::ALL.map(|tier| total(tier, findings, &include)).to_vec()
}

fn total(tier: Tier, findings: &[Finding], include: &impl Fn(&Finding) -> bool) -> TierTotal {
    let of_tier = || findings.iter().filter(move |f| f.tier == tier && include(f));
    TierTotal {
        tier,
        label: tier.label(),
        items: of_tier().map(|f| f.items.len()).sum(),
        logical_bytes: of_tier().map(|f| f.logical_bytes).sum(),
        allocated_bytes: of_tier().map(|f| f.allocated_bytes).sum(),
        reclaimable_bytes: of_tier().map(|f| f.reclaimable_bytes).sum(),
    }
}

fn finding(rule: &Rule, in_use: InUse, mut items: Vec<Item>) -> Finding {
    items.sort_by(|a, b| {
        (b.reclaimable_bytes, b.allocated_bytes)
            .cmp(&(a.reclaimable_bytes, a.allocated_bytes))
            .then_with(|| a.path.as_path().cmp(b.path.as_path()))
    });
    let tier = rule.effective_tier();
    let complete = items.iter().all(|item| item.complete);
    Finding {
        rule_id: rule.id.clone(),
        app: rule.app.name.clone(),
        category: rule.category,
        tier,
        declared_tier: rule.tier,
        verified: rule.verified.is_some(),
        action: rule.action.kind,
        undoable: match rule.action.kind {
            ActionType::Trash => Some(true),
            ActionType::NativeCommand => Some(false),
            ActionType::ReviewOnly | ActionType::OpenUi => None,
        },
        command: rule.action.command.clone().map(|run| (run, rule.action.dry_run_command.clone())),
        rebuild_cost: rule.rebuild.cost,
        rebuild_notes: rule.rebuild.notes.clone(),
        explanation: rule.explanation.clone(),
        warning: rule.warning.clone(),
        // What cannot be undone is always the user's own choice.
        preselected: tier.may_preselect()
            && rule.action.kind == ActionType::Trash
            && in_use.is_clear()
            && !items.iter().any(|item| matches!(item.in_use, InUse::Yes { .. }))
            && complete,
        in_use,
        logical_bytes: items.iter().map(|item| item.logical_bytes).sum(),
        allocated_bytes: items.iter().map(|item| item.allocated_bytes).sum(),
        reclaimable_bytes: items.iter().map(|item| item.reclaimable_bytes).sum(),
        upper_bound: rule.size.upper_bound,
        items,
    }
}

/// `None` for times before 1970, which no real file has.
pub(crate) fn unix_ms(time: SystemTime) -> Option<u64> {
    let since = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

/// An unreadable age counts as "too new".
fn old_enough(newest: Option<SystemTime>, min_age: Option<Duration>, now: SystemTime) -> bool {
    let Some(min_age) = min_age else { return true };
    newest.and_then(|newest| now.duration_since(newest).ok()).is_some_and(|age| age >= min_age)
}

pub(crate) fn check_in_use(
    rule: &Rule,
    expander: &Expander,
    processes: &io::Result<Vec<String>>,
) -> Result<InUse, globset::Error> {
    let check = &rule.in_use;
    for pattern in &check.lock_files {
        let locks = expander.expand(&pattern::expand_home(pattern, expander.home()))?;
        if let Some(lock) = locks.found.first() {
            return Ok(InUse::Yes { evidence: format!("{} exists", lock.path.display()) });
        }
        if let Some((path, why)) = locks.gaps.first() {
            return Ok(InUse::Unknown { reason: format!("{}: {}", path.display(), why.label()) });
        }
    }
    if !check.processes.is_empty() {
        match processes {
            Ok(running) => {
                if let Some(name) = check.processes.iter().find(|name| running.contains(name)) {
                    return Ok(InUse::Yes { evidence: format!("{name} is running") });
                }
            }
            Err(e) => return Ok(InUse::Unknown { reason: e.to_string() }),
        }
    }
    if check.command.is_some() {
        return Ok(InUse::Unknown { reason: "needs a command, not supported yet".into() });
    }
    Ok(if check.processes.is_empty() && check.lock_files.is_empty() {
        InUse::NotApplicable
    } else {
        InUse::No
    })
}

/// A path some rule matched, before it is guarded and measured.
struct Candidate {
    rule: usize,
    tier: Tier,
    path: PathBuf,
    min_age: Option<Duration>,
}

/// Makes sure no place is offered, or counted, twice. Where two matches are the
/// same path or one contains the other, the more protective tier wins; between
/// equals the outer one wins, then the first rule by id.
fn settle_overlaps(
    mut candidates: Vec<Candidate>,
    rules: &[Rule],
    withheld: &mut Vec<Withheld>,
) -> Vec<Candidate> {
    // Case-folded like the guard. Paths without a key are left for the guard,
    // which refuses them.
    let keys: Vec<Option<Vec<String>>> =
        candidates.iter().map(|c| path_key(&c.path).ok()).collect();
    let mut winner: Vec<Option<usize>> = vec![None; candidates.len()];
    let mut by_key: HashMap<&[String], usize> = HashMap::new();
    for (i, key) in keys.iter().enumerate() {
        let Some(key) = key else { continue };
        match by_key.get(key.as_slice()).copied() {
            Some(other) if candidates[i].tier > candidates[other].tier => {
                winner[other] = Some(i);
                by_key.insert(key, i);
            }
            Some(other) => winner[i] = Some(other),
            None => {
                by_key.insert(key, i);
            }
        }
    }
    // In candidate order, not map order, so reports are the same every time.
    for (inner, key) in keys.iter().enumerate() {
        let Some(key) = key.as_deref().filter(|key| by_key.get(key) == Some(&inner)) else {
            continue;
        };
        for len in 0..key.len() {
            let Some(&outer) = by_key.get(&key[..len]) else { continue };
            if candidates[inner].tier > candidates[outer].tier {
                winner[outer].get_or_insert(inner);
            } else {
                winner[inner].get_or_insert(outer);
            }
        }
    }

    let by_rule: Vec<Option<usize>> =
        winner.iter().map(|w| w.map(|w| candidates[w].rule)).collect();
    let mut index = 0;
    candidates.retain(|candidate| {
        let covered_by = by_rule[index];
        index += 1;
        // Two targets of one rule overlapping is not worth reporting.
        if let Some(other) = covered_by.filter(|&other| other != candidate.rule) {
            withheld.push(Withheld {
                rule_id: rules[candidate.rule].id.clone(),
                path: candidate.path.display().to_string(),
                reason: WithheldReason::CoveredByRule(rules[other].id.clone()),
            });
        }
        covered_by.is_none()
    });
    candidates
}

/// What tier 4 rules keep, with the name of the app. For features that act on what
/// the user picks instead of on rules. Reads only, and measures nothing.
///
/// A place that a rule could not look into is included: something in there may have
/// to stay.
pub(crate) fn kept_places(
    catalog: &Catalog,
    guard: &PathGuard,
    off_limits: &OffLimits,
) -> Result<Vec<(PathBuf, String)>, ScanError> {
    places_of_tier(Tier::Keep, catalog, guard, off_limits)
}

/// What the rules of one tier are about, with the name of the app.
pub(crate) fn places_of_tier(
    tier: Tier,
    catalog: &Catalog,
    guard: &PathGuard,
    off_limits: &OffLimits,
) -> Result<Vec<(PathBuf, String)>, ScanError> {
    let expander = Expander::new(guard.home(), off_limits);
    let mut places = Vec::new();
    for rule in catalog.rules().iter().filter(|rule| rule.effective_tier() == tier) {
        let Matches { found, gaps, kept } = matches(rule, &expander, &CancelToken::default())
            .map_err(|message| ScanError::BadRule { rule: rule.id.clone(), message })?;
        let found = found.into_iter().map(|(path, _)| path).chain(kept.into_iter().map(|k| k.0));
        let gaps = gaps.into_iter().map(|(path, _)| path);
        places.extend(found.chain(gaps).map(|path| (path, rule.app.name.clone())));
    }
    Ok(places)
}
