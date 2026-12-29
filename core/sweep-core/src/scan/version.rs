//! Which of several versions in a folder stay: the newest, and any that a link leads to.
//!
//! A version is a name such as `120.0.6099.71`, `2.1.3-beta.2` or `v18.20.4`: numbers
//! with dots, compared as numbers, maybe followed by `-` or `+` and more. A version
//! with something after `-` comes before the same numbers without it, as in semver.
//! If one name in a folder is not a version, nothing in that folder is offered.

use std::{
    cmp::Ordering,
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Why a version stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kept {
    Newest,
    /// The link that leads to it, as found on disk.
    LinkedFrom(PathBuf),
    /// Some name in the same folder is no version, so the newest is unknown.
    NotAVersion(String),
}

impl Kept {
    pub fn describe(&self) -> String {
        match self {
            Kept::Newest => "the newest version, kept".into(),
            Kept::LinkedFrom(link) => format!("in use: {} leads to it", link.display()),
            Kept::NotAVersion(name) => {
                format!("'{name}' is no version, so the newest is unknown and all are kept")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Version {
    numbers: Vec<u64>,
    /// After `-`, split at dots. Empty for a release.
    pre: Vec<String>,
}

impl Version {
    pub fn parse(name: &str) -> Option<Version> {
        let name = name.strip_prefix(['v', 'V']).unwrap_or(name);
        // What comes after `+` does not change the order.
        let name = name.split_once('+').map_or(name, |(version, _)| version);
        let (numbers, pre) = match name.split_once('-') {
            Some((numbers, pre)) => (numbers, Some(pre)),
            None => (name, None),
        };
        let numbers = numbers
            .split('.')
            .map(|part| {
                let digits = !part.is_empty() && part.len() <= 19;
                if digits && part.bytes().all(|b| b.is_ascii_digit()) {
                    part.parse().ok()
                } else {
                    None
                }
            })
            .collect::<Option<Vec<u64>>>()?;
        let pre = match pre {
            None => Vec::new(),
            Some(pre) => {
                let parts: Vec<String> = pre.split('.').map(str::to_owned).collect();
                let fine = |part: &String| {
                    !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                };
                if !parts.iter().all(fine) {
                    return None;
                }
                parts
            }
        };
        Some(Version { numbers, pre })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let len = self.numbers.len().max(other.numbers.len());
        let number = |numbers: &[u64], i: usize| numbers.get(i).copied().unwrap_or(0);
        for i in 0..len {
            match number(&self.numbers, i).cmp(&number(&other.numbers, i)) {
                Ordering::Equal => {}
                unequal => return unequal,
            }
        }
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => compare_pre(&self.pre, &other.pre),
        }
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// As semver: numbers as numbers and before words, words by their bytes, and a shorter
/// list before a longer one that starts the same.
fn compare_pre(a: &[String], b: &[String]) -> Ordering {
    for (a, b) in a.iter().zip(b) {
        let order = match (a.parse::<u64>(), b.parse::<u64>()) {
            (Ok(a), Ok(b)) => a.cmp(&b),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => a.cmp(b),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

/// Of `items`, those that stay and why, in the order of `items`. Items are grouped by
/// the folder they are in. In each folder the newest stays, with every version equal to
/// it, and every item that a link in the same folder or in `links` leads to.
pub(crate) fn keep(items: &[PathBuf], links: &[PathBuf]) -> Vec<(usize, Kept)> {
    let mut folders: BTreeMap<&Path, Vec<usize>> = BTreeMap::new();
    for (i, item) in items.iter().enumerate() {
        folders.entry(item.parent().unwrap_or(Path::new(""))).or_default().push(i);
    }
    let real = |path: &Path| fs::canonicalize(path).ok();
    let mut kept = Vec::new();
    for (folder, members) in folders {
        let name = |i: usize| items[i].file_name().map(|n| n.to_string_lossy().into_owned());
        let versions: Vec<(usize, Option<Version>)> =
            members.iter().map(|&i| (i, name(i).as_deref().and_then(Version::parse))).collect();
        if let Some(&(i, _)) = versions.iter().find(|(_, version)| version.is_none()) {
            let why = Kept::NotAVersion(name(i).unwrap_or_default());
            kept.extend(members.iter().map(|&i| (i, why.clone())));
            continue;
        }
        let newest = versions.iter().filter_map(|(_, version)| version.as_ref()).max();
        let mut stays: BTreeMap<usize, Kept> = versions
            .iter()
            .filter(|(_, version)| version.as_ref() == newest)
            .map(|&(i, _)| (i, Kept::Newest))
            .collect();
        // Links in the folder itself, such as `Versions/Current`.
        let beside = fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|entry| {
            let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            is_link.then(|| entry.path())
        });
        let targets: Vec<(PathBuf, PathBuf)> = beside
            .chain(links.iter().cloned())
            .filter_map(|link| Some((real(&link)?, link)))
            .collect();
        for &i in &members {
            let Some(item) = real(&items[i]) else { continue };
            if let Some((_, link)) = targets.iter().find(|(target, _)| *target == item) {
                stays.entry(i).or_insert_with(|| Kept::LinkedFrom(link.clone()));
            }
        }
        kept.extend(stays);
    }
    kept.sort_by_key(|(i, _)| *i);
    kept
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn v(name: &str) -> Version {
        Version::parse(name).unwrap_or_else(|| panic!("{name}"))
    }

    #[test]
    fn versions_are_ordered_by_their_numbers() {
        let ordered = [
            "0.9",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.2",
            "1.10",
            "2.0.14",
            "120.0.6099.9",
            "120.0.6099.71",
            "120.0.6100.0",
            "121",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(v("1.2").cmp(&v("1.2.0")), Ordering::Equal);
        assert_eq!(v("v18.20.4"), v("18.20.4"));
        assert_eq!(v("1.0.0+build.5").cmp(&v("1.0.0")), Ordering::Equal);
        assert!(v("99999999999999999.1") > v("9.1"));
    }

    #[test]
    fn names_that_are_no_version() {
        for name in [
            "",
            "Current",
            "latest",
            "1..2",
            ".1",
            "1.",
            "1.2a",
            "1.2.3-",
            "1.2.3-beta..1",
            "1 2",
            "lts-iron",
            "-1",
            "18.x",
            "123456789012345678901234",
        ] {
            assert_eq!(Version::parse(name), None, "{name}");
        }
    }

    #[test]
    fn the_newest_and_what_links_lead_to_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let versions = tmp.path().join("Versions");
        for name in ["9.0.1", "10.0.0", "10.0.0-beta", "8.5"] {
            fs::create_dir_all(versions.join(name)).unwrap();
        }
        symlink("8.5", versions.join("Current")).unwrap();
        let other = tmp.path().join("other");
        fs::create_dir_all(other.join("1.0")).unwrap();
        fs::create_dir_all(other.join("2.0")).unwrap();
        let bin = tmp.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        symlink(other.join("1.0"), bin.join("tool")).unwrap();

        let items: Vec<PathBuf> = ["9.0.1", "10.0.0", "10.0.0-beta", "8.5"]
            .iter()
            .map(|name| versions.join(name))
            .chain([other.join("1.0"), other.join("2.0")])
            .collect();
        let kept = keep(&items, &[bin.join("tool"), tmp.path().join("missing")]);
        assert_eq!(
            kept,
            [
                (1, Kept::Newest),
                (3, Kept::LinkedFrom(versions.join("Current"))),
                (4, Kept::LinkedFrom(bin.join("tool"))),
                (5, Kept::Newest),
            ]
        );
    }

    #[test]
    fn a_folder_with_a_name_that_is_no_version_keeps_everything() {
        let tmp = tempfile::tempdir().unwrap();
        let items: Vec<PathBuf> =
            ["1.0", "2.0", "nightly"].iter().map(|n| tmp.path().join(n)).collect();
        let kept = keep(&items, &[]);
        let why = Kept::NotAVersion("nightly".into());
        assert_eq!(kept, [(0, why.clone()), (1, why.clone()), (2, why)]);
        assert!(keep(&[], &[]).is_empty());
    }
}
