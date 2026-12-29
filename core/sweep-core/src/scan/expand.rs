//! From the paths in rules to what really exists. `docs/RULES-CATALOG.md` explains it for
//! people who write rules.
//!
//! * A path is followed one folder at a time, from the home folder down. The first part
//!   that is missing ends it, so a rule for an app that is not installed costs one or two
//!   looks at the disk and no listing.
//! * Every beginning of a path is looked at once per scan, however many rules share it.
//!   The same goes for listing a folder.
//! * No folder is reached through a symbolic link, and none that is only in the cloud is
//!   listed. Both become gaps.

use std::{
    collections::HashMap,
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use regex::Regex;

use super::{
    UnmeasuredReason,
    version::{self, Kept},
};
use crate::{
    Rule, Tier,
    access::{OffLimits, skipped},
    measure::{is_cloud_placeholder, list, reason_for},
    pattern,
    rule::{Search, Target},
    walk::{CancelToken, lock},
};

type Gap = (PathBuf, UnmeasuredReason);

/// Filled by the first thread that needs it, while the others wait.
type Once<T> = Mutex<HashMap<PathBuf, Arc<OnceLock<T>>>>;

/// Remembers what it saw, so it is good for one scan only.
pub(crate) struct Expander<'a> {
    home: &'a Path,
    off_limits: &'a OffLimits,
    expanded: Once<Result<Arc<Expanded>, globset::Error>>,
    /// `None` if there is no such folder.
    listed: Once<Result<Arc<Vec<PathBuf>>, Option<UnmeasuredReason>>>,
    #[cfg(test)]
    pub looks: std::sync::atomic::AtomicUsize,
}

/// What a path with wildcards stands for.
#[derive(Clone, Debug, Default)]
pub(crate) struct Expanded {
    pub found: Vec<Found>,
    pub gaps: Vec<Gap>,
}

#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub path: PathBuf,
    /// Why nothing below it can be looked at.
    pub closed: Option<UnmeasuredReason>,
}

impl<'a> Expander<'a> {
    pub fn new(home: &'a Path, off_limits: &'a OffLimits) -> Self {
        Self {
            home,
            off_limits,
            expanded: Mutex::default(),
            listed: Mutex::default(),
            #[cfg(test)]
            looks: Default::default(),
        }
    }

    pub fn home(&self) -> &Path {
        self.home
    }

    /// Everything on the disk that `path` matches. The home folder in it is literal, even
    /// if its name has wildcards.
    pub fn expand(&self, path: &Path) -> Result<Arc<Expanded>, globset::Error> {
        let slot = Arc::clone(lock(&self.expanded).entry(path.into()).or_default());
        slot.get_or_init(|| self.expand_last(path).map(Arc::new)).clone()
    }

    /// Expands what comes before the last part of `path`, and then that part.
    fn expand_last(&self, path: &Path) -> Result<Expanded, globset::Error> {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            // Nothing else has no name, or the path is not one that a rule may have.
            let root = (path == Path::new("/")).then(|| Found { path: path.into(), closed: None });
            return Ok(Expanded { found: root.into_iter().collect(), gaps: Vec::new() });
        };
        if path == self.home {
            let home = Found { path: path.into(), closed: None };
            return Ok(Expanded { found: vec![home], gaps: Vec::new() });
        }
        let before = self.expand(parent)?;
        let name = name.to_string_lossy();
        let wildcard =
            pattern::is_glob(&name).then(|| pattern::component_glob(&name)).transpose()?;
        let mut out = Expanded { found: Vec::new(), gaps: before.gaps.clone() };
        for folder in &before.found {
            if let Some(why) = folder.closed {
                out.gaps.push((folder.path.clone(), why));
                continue;
            }
            let Some(wildcard) = &wildcard else {
                self.look(folder.path.join(&*name), &mut out);
                continue;
            };
            match self.list(&folder.path) {
                Ok(children) => {
                    let matches = |child: &&PathBuf| {
                        child.file_name().is_some_and(|name| wildcard.is_match(Path::new(name)))
                    };
                    for child in children.iter().filter(matches) {
                        self.look(child.clone(), &mut out);
                    }
                }
                Err(None) => {}
                Err(Some(why)) => out.gaps.push((folder.path.clone(), why)),
            }
        }
        Ok(out)
    }

    /// Adds `path` if there is something. Does not follow links.
    fn look(&self, path: PathBuf, out: &mut Expanded) {
        if let Some(place) = self.off_limits.covering(&path) {
            out.gaps.extend(skipped(place));
            return;
        }
        #[cfg(test)]
        self.looks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                let closed = if meta.is_symlink() {
                    Some(UnmeasuredReason::SymbolicLink)
                } else if is_cloud_placeholder(&meta) {
                    Some(UnmeasuredReason::CloudPlaceholder)
                } else {
                    None
                };
                out.found.push(Found { path, closed });
            }
            Err(e) if is_missing(&e) => {}
            Err(e) => out.gaps.push((path, reason_for(&e))),
        }
    }

    /// What is in a folder, by name. The error is `None` if there is no such folder.
    pub fn list(&self, folder: &Path) -> Result<Arc<Vec<PathBuf>>, Option<UnmeasuredReason>> {
        let slot = Arc::clone(lock(&self.listed).entry(folder.into()).or_default());
        slot.get_or_init(|| {
            list(folder)
                .map(Arc::new)
                .map_err(|e| if is_missing(&e) { None } else { Some(reason_for(&e)) })
        })
        .clone()
    }
}

fn is_missing(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}

/// What the targets of one rule match.
#[derive(Debug, Default)]
pub(super) struct Matches {
    /// With the age limit of the target.
    pub found: Vec<(PathBuf, Option<Duration>)>,
    pub gaps: Vec<Gap>,
    /// Versions that `keep_newest` keeps, and why. Never in `found`.
    pub kept: Vec<(PathBuf, Kept)>,
}

/// Finds what `rule` matches. Stops early if cancelled, and then the result means nothing.
/// The error says what is wrong with a rule that nobody validated.
pub(super) fn matches(
    rule: &Rule,
    expander: &Expander,
    cancel: &CancelToken,
) -> Result<Matches, String> {
    let mut matcher = Matcher { expander, rule, cancel, out: Matches::default() };
    for target in &rule.targets {
        matcher.run(target)?;
    }
    Ok(matcher.out)
}

struct Matcher<'a> {
    expander: &'a Expander<'a>,
    rule: &'a Rule,
    cancel: &'a CancelToken,
    out: Matches,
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
        let first = self.out.found.len();
        for path in paths {
            let full = pattern::expand_home(&path, self.expander.home);
            let expanded = self.expander.expand(&full).map_err(|e| e.to_string())?;
            self.out.gaps.extend(expanded.gaps.iter().cloned());
            for base in &expanded.found {
                match target.search {
                    Search::File | Search::Glob => {
                        if filter.accepts(&file_name(&base.path)) {
                            self.add(base.path.clone(), min_age);
                        }
                    }
                    Search::Children => self.children(base, &filter, min_age),
                    Search::Walk => {
                        let min = target.min_depth.unwrap_or(1);
                        let max = target.max_depth.unwrap_or(usize::MAX);
                        self.files(base, &filter, min_age, min, max);
                    }
                }
            }
        }
        if target.keep_newest {
            self.keep_newest(first, target);
        }
        Ok(())
    }

    /// Moves the versions that stay from what this target found to `kept`.
    fn keep_newest(&mut self, first: usize, target: &Target) {
        let found = self.out.found.split_off(first);
        let paths: Vec<PathBuf> = found.iter().map(|(path, _)| path.clone()).collect();
        let links: Vec<PathBuf> = target
            .keep_linked_from
            .iter()
            .map(|link| pattern::expand_home(link, self.expander.home))
            .collect();
        let mut stays = version::keep(&paths, &links).into_iter().peekable();
        for (i, item) in found.into_iter().enumerate() {
            match stays.next_if(|(kept, _)| *kept == i) {
                Some((_, why)) => self.out.kept.push((item.0, why)),
                None => self.out.found.push(item),
            }
        }
    }

    /// Adds what is directly in `base`.
    fn children(&mut self, base: &Found, filter: &Filter, min_age: Option<Duration>) {
        let Some(children) = self.open(base) else { return };
        let device = device(&base.path);
        for child in children.iter().filter(|child| filter.accepts(&file_name(child))) {
            if self.skip(child) {
                continue;
            }
            match fs::symlink_metadata(child) {
                Ok(meta) if Some(meta.dev()) != device => {
                    self.out.gaps.push((child.clone(), UnmeasuredReason::OtherVolume));
                }
                Ok(_) => self.add(child.clone(), min_age),
                Err(e) if is_missing(&e) => {}
                Err(e) => self.out.gaps.push((child.clone(), reason_for(&e))),
            }
        }
    }

    /// Adds the files `min..=max` levels below `base`.
    fn files(
        &mut self,
        base: &Found,
        filter: &Filter,
        min_age: Option<Duration>,
        min: usize,
        max: usize,
    ) {
        let device = device(&base.path);
        let mut stack = vec![(base.clone(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            if self.cancel.is_cancelled() {
                return;
            }
            let Some(children) = self.open(&dir) else { continue };
            for child in children.iter() {
                let meta = match fs::symlink_metadata(child) {
                    Ok(meta) => meta,
                    Err(e) if is_missing(&e) => continue,
                    Err(e) => {
                        self.out.gaps.push((child.clone(), reason_for(&e)));
                        continue;
                    }
                };
                if Some(meta.dev()) != device {
                    self.out.gaps.push((child.clone(), UnmeasuredReason::OtherVolume));
                    continue;
                }
                let depth = depth + 1;
                if meta.is_dir() {
                    if depth < max && !self.skip(child) {
                        let cloud = is_cloud_placeholder(&meta);
                        let closed = cloud.then_some(UnmeasuredReason::CloudPlaceholder);
                        stack.push((Found { path: child.clone(), closed }, depth));
                    }
                    continue;
                }
                let relative = child.strip_prefix(&base.path).unwrap_or(child).to_string_lossy();
                if depth >= min && filter.accepts(&relative) {
                    self.add(child.clone(), min_age);
                }
            }
        }
    }

    /// Lists a folder, or records why it cannot. A file has nothing in it.
    fn open(&mut self, folder: &Found) -> Option<Arc<Vec<PathBuf>>> {
        let listing = match folder.closed {
            Some(why) => Err(Some(why)),
            None => self.expander.list(&folder.path),
        };
        match listing {
            Ok(children) => Some(children),
            Err(why) => {
                self.out.gaps.extend(why.map(|why| (folder.path.clone(), why)));
                None
            }
        }
    }

    /// Whether `path` needs Full Disk Access, which is missing. Records that.
    fn skip(&mut self, path: &Path) -> bool {
        let place = self.expander.off_limits.covering(path);
        self.out.gaps.extend(place.and_then(skipped));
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
            self.out.gaps.push((path, UnmeasuredReason::SymbolicLink));
        } else {
            self.out.found.push((path, min_age));
        }
    }
}

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

fn device(path: &Path) -> Option<u64> {
    fs::symlink_metadata(path).map(|meta| meta.dev()).ok()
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

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::{os::unix::fs::symlink, sync::atomic::Ordering};

    use super::*;
    use crate::{Catalog, FullDiskAccess};

    fn home(files: &[&str]) -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        for file in files {
            fs::create_dir_all(home.join(file).parent().unwrap()).unwrap();
            fs::write(home.join(file), "x").unwrap();
        }
        (tmp, home)
    }

    /// Relative to home.
    fn found(home: &Path, expanded: &Expanded) -> Vec<String> {
        let relative = |f: &Found| f.path.strip_prefix(home).unwrap().display().to_string();
        expanded.found.iter().map(relative).collect()
    }

    #[test]
    fn paths_expand_to_what_exists() {
        let (_tmp, home) = home(&[
            "Library/Containers/com.a/Data/Library/Caches/x",
            "Library/Containers/com.b/Data/Library/Caches/x",
            "Library/Containers/com.c/Data/Documents/x",
            "Library/Containers/file",
            "Library/Group Containers/ABCDE12345.com.a/Library/Caches/x",
            "Library/Caches/JetBrains/IntelliJIdea2024.1/x",
            "Library/Caches/JetBrains/PyCharm2024.3/x",
            "Library/Caches/JetBrains/PyCharm2023.3/x",
            "Library/Caches/Google/Chrome/Default/Cache/x",
            "Library/Caches/Google/Chrome/Profile 12/Cache/x",
            "Library/Caches/Google/Chrome/System Profile/Cache/x",
        ]);
        let off_limits = OffLimits::default();
        let expander = Expander::new(&home, &off_limits);
        for (path, expected) in [
            (
                "Library/Containers/*/Data/Library/Caches",
                &[
                    "Library/Containers/com.a/Data/Library/Caches",
                    "Library/Containers/com.b/Data/Library/Caches",
                ][..],
            ),
            (
                "Library/Group Containers/*/Library/Caches",
                &["Library/Group Containers/ABCDE12345.com.a/Library/Caches"],
            ),
            (
                "Library/Caches/JetBrains/*2024*",
                &[
                    "Library/Caches/JetBrains/IntelliJIdea2024.1",
                    "Library/Caches/JetBrains/PyCharm2024.3",
                ],
            ),
            (
                "Library/Caches/Google/Chrome/Profile */Cache",
                &["Library/Caches/Google/Chrome/Profile 12/Cache"],
            ),
            // Wildcards ignore case, like the disk of a Mac.
            ("library/*", &[]),
            ("Library/caches*", &["Library/Caches"]),
            ("Library/*/nothing", &[]),
            ("missing/*/*/x", &[]),
            ("", &[""]),
        ] {
            let expanded = expander.expand(&home.join(path)).unwrap();
            let on_a_mac = cfg!(target_os = "macos") && path == "library/*";
            assert!(found(&home, &expanded) == expected || on_a_mac, "{path}: {expanded:?}");
            assert!(expanded.gaps.is_empty(), "{path}: {expanded:?}");
        }
    }

    #[test]
    fn links_are_found_but_nothing_below_them() {
        let (_tmp, home) = home(&["real/a/x", "outside/a/x"]);
        symlink(home.join("outside"), home.join("link")).unwrap();
        let off_limits = OffLimits::default();
        let expander = Expander::new(&home, &off_limits);
        let expand = |path: &str| expander.expand(&home.join(path)).unwrap();
        assert_eq!(found(&home, &expand("*")), ["link", "outside", "real"]);
        for path in ["*/a", "*/*", "*/a/x"] {
            let expanded = expand(path);
            assert!(found(&home, &expanded).iter().all(|p| !p.starts_with("link")), "{path}");
            let gap = (home.join("link"), UnmeasuredReason::SymbolicLink);
            assert_eq!(expanded.gaps, [gap], "{path}");
        }
    }

    #[test]
    fn places_without_access_are_not_even_looked_at() {
        let (_tmp, home) = home(&[
            "Library/Containers/com.apple.a/x",
            "Library/Containers/com.b/x",
            "Library/Caches/com.a/x",
        ]);
        let off_limits = OffLimits::new(FullDiskAccess::NotGranted, &home);
        let expander = Expander::new(&home, &off_limits);
        let expanded = expander.expand(&home.join("Library/Containers/*/x")).unwrap();
        // Apple's containers are tied to their app. One without the mark is not.
        assert_eq!(found(&home, &expanded), ["Library/Containers/com.b/x"]);
        let reason = UnmeasuredReason::NeedsFullDiskAccess;
        assert_eq!(expanded.gaps, [(home.join("Library/Containers/com.apple.a"), reason)]);
        let looks = expander.looks.load(Ordering::Relaxed);
        assert_eq!(looks, 4, "~/Library, its containers, com.b and com.b/x, never com.apple.a");
    }

    /// What is missing costs a look per part of the path that other rules did not need.
    /// Only the home folder itself is listed, once, for paths such as `~/.name*`.
    #[test]
    fn an_empty_home_costs_almost_nothing() {
        let (_tmp, home) = home(&[]);
        let off_limits = OffLimits::default();
        let expander = Expander::new(&home, &off_limits);
        // The others are about the disk of this computer.
        let in_home = |rule: &Rule| rule.targets.iter().all(|t| t.path.starts_with("~/"));
        let catalog = Catalog::embedded().unwrap().filtered(in_home);
        let all = |catalog: &Catalog| {
            for rule in catalog.rules() {
                let found = matches(rule, &expander, &CancelToken::default()).unwrap();
                assert!(found.found.is_empty() && found.gaps.is_empty(), "{}", rule.id);
            }
        };
        all(&catalog);
        let looks = expander.looks.load(Ordering::Relaxed);
        let targets = catalog.rules().iter().flat_map(|rule| &rule.targets);
        let paths: usize =
            targets.map(|target| pattern::expand_braces(&target.path).unwrap().len()).sum();
        assert!(looks <= paths, "{looks} looks for {paths} paths");
        assert!(lock(&expander.listed).keys().all(|folder| *folder == home));
        // Again, for free.
        all(&catalog);
        assert_eq!(expander.looks.load(Ordering::Relaxed), looks);
    }
}
