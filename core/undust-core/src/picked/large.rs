//! Large files, and files that were not used for a long time. Reads metadata only.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

use super::find::{FindError, FoundFile, Places, list_files, unix_ms};
use crate::{
    Catalog, PathGuard, ScanError,
    lens::trash::Limits,
    walk::{Entry, WalkOptions},
};

#[derive(Clone, Debug)]
pub struct LargeOptions {
    pub folders: Vec<PathBuf>,
    pub min_bytes: u64,
    /// Only files that were not used for this long.
    pub unused_for: Option<Duration>,
    /// List at most this many. The report says how many there are.
    pub limit: usize,
    pub walk: WalkOptions,
}

#[derive(Clone, Debug, Serialize)]
pub struct LargeReport {
    #[serde(flatten)]
    pub places: Places,
    pub unused_for_days: Option<u64>,
    /// Files that match, also those over the limit, and their size on the disk.
    pub matching_files: u64,
    pub matching_bytes: u64,
    /// The largest first.
    pub files: Vec<LargeFile>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LargeFile {
    #[serde(flatten)]
    pub file: FoundFile,
    /// The latest sign of use. `None` if the file has no usable times.
    pub last_used_unix_ms: Option<u64>,
    pub used_basis: UsedBasis,
}

/// Where the time of the last use comes from. macOS does not note every use, so Undust
/// takes the latest of all the times that a file has and says which one that was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsedBasis {
    /// The user opened it, says macOS.
    Opened,
    /// Some program read it. That can also be a backup.
    Read,
    /// Nothing newer than when it was saved or downloaded here.
    Added,
    /// Nothing newer than the last change of its content.
    Changed,
}

/// Finds large files. Only reads.
///
/// `catalog` has to be the whole one: its tier 4 rules say what has to stay.
pub fn find_large(
    guard: &PathGuard,
    catalog: &Catalog,
    options: &LargeOptions,
) -> Result<LargeReport, FindError> {
    let (places, files) = list_files(guard, &options.folders, options.min_bytes, &options.walk)?;
    // A period from before 1970 on means "any time".
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let before = options
        .unused_for
        .map(|period| u64::try_from(now.saturating_sub(period).as_millis()).unwrap_or(u64::MAX));

    let mut matching = Vec::new();
    for (path, entry) in files {
        if options.walk.cancel.is_cancelled() {
            return Err(ScanError::Cancelled.into());
        }
        let used = last_used(&path, &entry);
        // A file without a time could have been used just now.
        let is_old = |before| used.is_some_and(|(at, _)| at < before);
        if before.is_none_or(is_old) {
            matching.push((path, entry, used));
        }
    }
    matching.sort_by(|a, b| b.1.allocated.cmp(&a.1.allocated).then_with(|| a.0.cmp(&b.0)));

    let limits = Limits::new(guard, catalog, &options.walk.off_limits)?;
    Ok(LargeReport {
        places,
        unused_for_days: options.unused_for.map(|period| period.as_secs() / 86_400),
        matching_files: matching.len() as u64,
        matching_bytes: matching.iter().map(|(_, entry, _)| entry.allocated).sum(),
        files: matching
            .into_iter()
            .take(options.limit)
            .map(|(path, entry, used)| LargeFile {
                file: FoundFile::new(path, entry, &limits),
                last_used_unix_ms: used.map(|(at, _)| at),
                used_basis: used.map_or(UsedBasis::Changed, |(_, basis)| basis),
            })
            .collect(),
    })
}

/// The latest of all times that say something about the use of a file. Of two equal
/// ones, the one that claims less.
pub(crate) fn last_used(path: &Path, entry: &Entry) -> Option<(u64, UsedBasis)> {
    let meta = fs::symlink_metadata(path).ok();
    let ms = |time: std::io::Result<SystemTime>| {
        u64::try_from(time.ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
    };
    let times = [
        (opened(path), UsedBasis::Opened),
        (meta.as_ref().and_then(|meta| ms(meta.accessed())), UsedBasis::Read),
        (meta.as_ref().and_then(|meta| ms(meta.created())), UsedBasis::Added),
        (unix_ms(entry.modified), UsedBasis::Changed),
    ];
    times.into_iter().filter_map(|(at, basis)| Some((at?, basis))).max()
}

/// When the user last opened a file, which macOS keeps in an attribute of the file. That
/// is not documented, so anything unexpected counts as unknown.
#[cfg(target_os = "macos")]
pub(crate) fn opened(path: &Path) -> Option<u64> {
    let mut value = [0u8; 16];
    let length = rustix::fs::lgetxattr(path, "com.apple.lastuseddate#PS", &mut value[..]).ok()?;
    parse_opened(value.get(..length)?)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn opened(_: &Path) -> Option<u64> {
    None
}

/// Seconds and nanoseconds since 1970, with 8 bytes each.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_opened(value: &[u8]) -> Option<u64> {
    let (seconds, nanos) = value.split_first_chunk::<8>()?;
    let nanos = i64::from_le_bytes(nanos.try_into().ok()?);
    unix_ms((i64::from_le_bytes(*seconds), nanos)).filter(|_| (0..1_000_000_000).contains(&nanos))
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    fn entry(path: &Path) -> Entry {
        crate::walk::entry_at(path).unwrap()
    }

    fn set_times(path: &Path, accessed: u64, modified: u64) {
        let at = |secs| UNIX_EPOCH + Duration::from_secs(secs);
        let times = fs::FileTimes::new().set_accessed(at(accessed)).set_modified(at(modified));
        fs::File::options().write(true).open(path).unwrap().set_times(times).unwrap();
    }

    #[test]
    fn the_latest_time_counts_and_says_what_it_is() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a");
        fs::write(&path, "x").unwrap();
        // Later than its creation, and not too late for APFS, which ends in 2262.
        let (soon, later) = (5_000_000_000, 6_000_000_000);
        set_times(&path, later, soon);
        assert_eq!(last_used(&path, &entry(&path)), Some((later * 1000, UsedBasis::Read)));
        set_times(&path, soon, later);
        assert_eq!(last_used(&path, &entry(&path)), Some((later * 1000, UsedBasis::Changed)));
        set_times(&path, later, later);
        assert_eq!(last_used(&path, &entry(&path)), Some((later * 1000, UsedBasis::Changed)));
    }

    #[test]
    fn the_attribute_of_macos_is_read_carefully() {
        let value =
            |seconds: i64, nanos: i64| [seconds.to_le_bytes(), nanos.to_le_bytes()].concat();
        assert_eq!(parse_opened(&value(1_700_000_000, 5_000_000)), Some(1_700_000_000_005));
        for bad in [value(-1, 0), value(1, -1), value(1, 1_000_000_000), value(i64::MAX, 0)] {
            assert_eq!(parse_opened(&bad), None);
        }
        assert_eq!(parse_opened(&[1; 8]), None);
        assert_eq!(parse_opened(&[]), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_says_when_a_file_was_opened() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a");
        fs::write(&path, "x").unwrap();
        assert_ne!(last_used(&path, &entry(&path)).unwrap().1, UsedBasis::Opened);
        let status = std::process::Command::new("xattr")
            .args([
                "-wx",
                "com.apple.lastuseddate#PS",
                "00 1A 71 18 02 00 00 00 00 00 00 00 00 00 00 00",
            ])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(last_used(&path, &entry(&path)), Some((9_000_000_000_000, UsedBasis::Opened)));
    }
}
