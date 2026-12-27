//! The read-only scan: apply the catalog to a home folder and report sizes.
//!
//! Steps: match rules to paths, settle overlaps between rules, then measure.

use std::{
    cmp::Reverse,
    collections::HashMap,
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use regex::Regex;
use serde::Serialize;

use crate::{
    Catalog, FullDiskAccess, GuardedPath, InUse, InUseProbe, PathGuard, ProtectedArea, Rule, Tier,
    Tools,
    access::{OffLimits, skipped, skipped_areas},
    guard::path_key,
    measure::{Meter, is_cloud_placeholder, list, reason_for},
    pattern::{self, PathSet},
    progress::{Phase, StepProgress},
    rule::{ActionType, Category, RebuildCost, Search, SizeMethod, Target},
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
    pub progress: StepProgress,
}

impl ScanOptions {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            tools: Tools::system(&root),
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
    /// Space Sweep could not look at. Never counted as zero.
    pub unmeasured: Vec<Unmeasured>,
    pub full_disk_access: FullDiskAccess,
    /// What `unmeasured` lacks only because Full Disk Access is missing. Not empty
    /// means that this was a scan in partial mode.
    pub skipped_areas: Vec<ProtectedArea>,
}

/// How sizes were calculated, so readers know what they can rely on.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Accounting {
    pub method: &'static str,
    pub hard_links_counted_once: bool,
    /// `false`: some files may share storage as APFS clones without Sweep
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

#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub path: GuardedPath,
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
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// Tells a cleanup whether anything changed since the scan.
    #[serde(skip)]
    pub(crate) fingerprint: u64,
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

/// Scans `options.root`. Reads metadata only: it changes nothing, opens no file
/// contents and starts no programs.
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

    let mut withheld = Vec::new();
    let mut unmeasured = Vec::new();
    let mut candidates = Vec::new();
    options.progress.begin(Phase::Searching, catalog.rules().len());
    for (index, rule) in catalog.rules().iter().enumerate() {
        options.progress.next(&rule.app.name);
        let installed = |rule: &Rule| {
            rule.tool.as_ref().is_some_and(|tool| !options.tools.find(&tool.name).is_empty())
        };
        if rule.size.method == SizeMethod::Command && installed(rule) {
            unmeasured.push(Unmeasured {
                rule_id: rule.id.clone(),
                path: None,
                reason: UnmeasuredReason::NeedsCommand,
            });
        }
        let mut matcher = Matcher {
            guard: &guard,
            rule,
            off_limits: &off_limits,
            cancel: &options.walk.cancel,
            found: Vec::new(),
            gaps: Vec::new(),
        };
        for target in &rule.targets {
            matcher
                .run(target)
                .map_err(|message| ScanError::BadRule { rule: rule.id.clone(), message })?;
        }
        // The matcher just stops, so its result means nothing then.
        if options.walk.cancel.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        candidates.extend(matcher.found.into_iter().map(|(path, min_age)| Candidate {
            rule: index,
            tier: rule.effective_tier(),
            path,
            min_age,
        }));
        for (path, reason) in matcher.gaps {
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

    let candidates = settle_overlaps(candidates, catalog.rules(), &mut withheld);
    let processes = probe.running_processes();
    let mut meter = Meter::new(walk);
    let mut clones_detected = cfg!(target_os = "macos");
    let mut findings = Vec::new();

    options.progress.begin(Phase::Measuring, candidates.len());
    for (index, rule) in catalog.rules().iter().enumerate() {
        let bad = |e: globset::Error| ScanError::BadRule {
            rule: rule.id.clone(),
            message: e.to_string(),
        };
        let never_touch = PathSet::new(&rule.never_touch, guard.home()).map_err(bad)?;
        let mut items = Vec::new();
        for candidate in candidates.iter().filter(|c| c.rule == index) {
            let path = &candidate.path;
            options.progress.next(&rule.app.name);
            let mut withhold = |reason| {
                withheld.push(Withheld {
                    rule_id: rule.id.clone(),
                    path: path.display().to_string(),
                    reason,
                });
            };
            if never_touch.covers(path) {
                withhold(WithheldReason::NeverTouch(path.display().to_string()));
                continue;
            }
            let guarded = match guard.admit(path) {
                Ok(guarded) => guarded,
                Err(why) => {
                    withhold(WithheldReason::Guard(why.to_string()));
                    continue;
                }
            };
            let m = meter.measure(path, &never_touch)?;
            clones_detected &= m.clones_detected;
            if let Some(inner) = m.forbidden {
                withhold(WithheldReason::NeverTouch(inner.display().to_string()));
                continue;
            }
            let complete = m.gaps.is_empty();
            unmeasured.extend(m.gaps.into_iter().map(|(path, reason)| Unmeasured {
                rule_id: rule.id.clone(),
                path: Some(path.display().to_string()),
                reason,
            }));
            // Without the full content the newest file is unknown, so an age
            // limit cannot be met.
            let old = old_enough(m.newest, candidate.min_age, options.now);
            if candidate.min_age.is_some() && !(complete && old) {
                continue;
            }
            options.progress.add(m.reclaimable);
            items.push(Item {
                path: guarded,
                logical_bytes: m.logical,
                allocated_bytes: m.allocated,
                reclaimable_bytes: m.reclaimable,
                files: m.files,
                changed_unix_ms: m.newest.and_then(unix_ms),
                complete,
                fingerprint: m.fingerprint,
            });
        }
        if !items.is_empty() {
            let in_use = check_in_use(rule, &guard, &off_limits, &processes).map_err(bad)?;
            findings.push(finding(rule, in_use, items));
        }
    }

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
        for gap in &mut unmeasured {
            if gap.reason == UnmeasuredReason::NeedsFullDiskAccess {
                gap.reason = UnmeasuredReason::PermissionDenied;
            }
        }
    }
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
        skipped_areas: skipped_areas(guard.home(), &unmeasured),
        unmeasured,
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
    guard: &PathGuard,
    off_limits: &OffLimits,
    processes: &io::Result<Vec<String>>,
) -> Result<InUse, globset::Error> {
    let check = &rule.in_use;
    for pattern in &check.lock_files {
        let locks =
            expand_glob(&pattern::expand_home(pattern, guard.home()), guard.home(), off_limits)?;
        if let Some(lock) = locks.found.first() {
            return Ok(InUse::Yes { evidence: format!("{} exists", lock.display()) });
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
    let mut places = Vec::new();
    for rule in catalog.rules().iter().filter(|rule| rule.effective_tier() == tier) {
        let cancel = CancelToken::default();
        let mut matcher = Matcher {
            guard,
            rule,
            off_limits,
            cancel: &cancel,
            found: Vec::new(),
            gaps: Vec::new(),
        };
        for target in &rule.targets {
            matcher
                .run(target)
                .map_err(|message| ScanError::BadRule { rule: rule.id.clone(), message })?;
        }
        let found = matcher.found.into_iter().map(|(path, _)| path);
        let gaps = matcher.gaps.into_iter().map(|(path, _)| path);
        places.extend(found.chain(gaps).map(|path| (path, rule.app.name.clone())));
    }
    Ok(places)
}

/// Finds the paths one rule's targets match.
struct Matcher<'a> {
    guard: &'a PathGuard,
    rule: &'a Rule,
    off_limits: &'a OffLimits,
    cancel: &'a CancelToken,
    found: Vec<(PathBuf, Option<Duration>)>,
    gaps: Vec<(PathBuf, UnmeasuredReason)>,
}

impl Matcher<'_> {
    fn run(&mut self, target: &Target) -> Result<(), String> {
        let compile = |list: &[String]| {
            list.iter()
                .map(|r| Regex::new(r))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())
        };
        let filter =
            Filter { include: compile(&target.include)?, exclude: compile(&target.exclude)? };
        let min_age =
            target.min_age_days.map(|days| Duration::from_secs(u64::from(days) * 24 * 60 * 60));

        let paths = pattern::expand_braces(&target.path).ok_or("unbalanced braces")?;
        for path in paths {
            let full = pattern::expand_home(&path, self.guard.home());
            let expanded = expand_glob(&full, self.guard.home(), self.off_limits)
                .map_err(|e| e.to_string())?;
            self.gaps.extend(expanded.gaps);
            for base in expanded.found {
                match target.search {
                    Search::File | Search::Glob => {
                        let name = base.file_name().unwrap_or_default().to_string_lossy();
                        if filter.accepts(&name) {
                            self.add(base.clone(), min_age);
                        }
                    }
                    Search::Children => self.walk(&base, &filter, min_age, 1, 1, false),
                    Search::Walk => {
                        let (min, max) = (target.min_depth, target.max_depth);
                        self.walk(
                            &base,
                            &filter,
                            min_age,
                            min.unwrap_or(1),
                            max.unwrap_or(usize::MAX),
                            true,
                        );
                    }
                }
            }
        }
        Ok(())
    }

    /// Adds entries `min..=max` levels below `base`; files only if `files_only`.
    fn walk(
        &mut self,
        base: &Path,
        filter: &Filter,
        min_age: Option<Duration>,
        min: usize,
        max: usize,
        files_only: bool,
    ) {
        let device = fs::symlink_metadata(base).map(|meta| meta.dev()).ok();
        let mut stack = vec![(base.to_path_buf(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            if self.cancel.is_cancelled() {
                return;
            }
            let Some(children) = self.open(&dir) else { continue };
            for child in children {
                let is_dir = match fs::symlink_metadata(&child) {
                    Ok(meta) if Some(meta.dev()) != device => {
                        self.gaps.push((child, UnmeasuredReason::OtherVolume));
                        continue;
                    }
                    Ok(meta) => meta.is_dir(),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(e) => {
                        self.gaps.push((child, reason_for(&e)));
                        continue;
                    }
                };
                let depth = depth + 1;
                if is_dir && files_only {
                    if depth < max && !self.skip(&child) {
                        stack.push((child, depth));
                    }
                    continue;
                }
                let relative = child.strip_prefix(base).unwrap_or(&child).to_string_lossy();
                if depth >= min && filter.accepts(&relative) {
                    self.add(child.clone(), min_age);
                }
            }
        }
    }

    /// Lists a folder, or records why it cannot.
    fn open(&mut self, dir: &Path) -> Option<Vec<PathBuf>> {
        let result = fs::symlink_metadata(dir).and_then(|meta| {
            if meta.is_symlink() {
                return Ok(Err(UnmeasuredReason::SymbolicLink));
            }
            if is_cloud_placeholder(&meta) {
                return Ok(Err(UnmeasuredReason::CloudPlaceholder));
            }
            if !meta.is_dir() { Ok(Ok(Vec::new())) } else { list(dir).map(Ok) }
        });
        match result {
            Ok(Ok(children)) => Some(children),
            Ok(Err(reason)) => {
                self.gaps.push((dir.to_path_buf(), reason));
                None
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => {
                self.gaps.push((dir.to_path_buf(), reason_for(&e)));
                None
            }
        }
    }

    /// Whether `path` needs Full Disk Access, which is missing. Records that.
    fn skip(&mut self, path: &Path) -> bool {
        let place = self.off_limits.covering(path);
        self.gaps.extend(place.and_then(skipped));
        place.is_some()
    }

    fn add(&mut self, path: PathBuf, min_age: Option<Duration>) {
        if self.skip(&path) {
            return;
        }
        // A link's own size is next to nothing and what it points to may not
        // be ours, so say so instead of reporting a tiny number.
        let is_link = fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_symlink());
        if is_link && self.rule.effective_tier() != Tier::Keep {
            self.gaps.push((path, UnmeasuredReason::SymbolicLink));
        } else {
            self.found.push((path, min_age));
        }
    }
}

struct Filter {
    include: Vec<Regex>,
    exclude: Vec<Regex>,
}

impl Filter {
    fn accepts(&self, name: &str) -> bool {
        (self.include.is_empty() || self.include.iter().any(|r| r.is_match(name)))
            && !self.exclude.iter().any(|r| r.is_match(name))
    }
}

#[derive(Default)]
struct Expanded {
    found: Vec<PathBuf>,
    gaps: Vec<(PathBuf, UnmeasuredReason)>,
}

/// Expands wildcards in `path` against the disk and keeps what exists. Symlinked
/// folders on the way are not followed. `home` itself is always literal. Nothing in
/// `off_limits` is looked at.
fn expand_glob(
    path: &Path,
    home: &Path,
    off_limits: &OffLimits,
) -> Result<Expanded, globset::Error> {
    let (start, rest) = match path.strip_prefix(home) {
        Ok(rest) => (home.to_path_buf(), rest),
        Err(_) => (PathBuf::from("/"), path.strip_prefix("/").unwrap_or(path)),
    };
    let mut out = Expanded { found: vec![start.clone()], ..Default::default() };
    for part in rest.components() {
        let part = part.as_os_str().to_string_lossy();
        let matcher =
            pattern::is_glob(&part).then(|| pattern::component_glob(&part)).transpose()?;
        let mut next = Vec::new();
        for dir in std::mem::take(&mut out.found) {
            if dir != start && fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_symlink()) {
                out.gaps.push((dir, UnmeasuredReason::SymbolicLink));
                continue;
            }
            let Some(matcher) = &matcher else {
                next.push(dir.join(&*part));
                continue;
            };
            match list(&dir) {
                Ok(children) => next.extend(children.into_iter().filter(|child| {
                    child.file_name().is_some_and(|name| matcher.is_match(Path::new(name)))
                })),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) => {}
                Err(e) => out.gaps.push((dir, reason_for(&e))),
            }
        }
        for candidate in next {
            if let Some(place) = off_limits.covering(&candidate) {
                out.gaps.extend(skipped(place));
                continue;
            }
            match fs::symlink_metadata(&candidate) {
                Ok(_) => out.found.push(candidate),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) => {}
                Err(e) => out.gaps.push((candidate, reason_for(&e))),
            }
        }
    }
    Ok(out)
}
