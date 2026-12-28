//! Measures what the sections find, and makes sure that no byte counts twice.
//!
//! What a rule found is known already. If one of those places is inside of something that a
//! section measures, it is left out there. If it is the other way round, the finding of the
//! section says so in [`super::Finding::part_of`].

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use super::{Accuracy, Finding, Part, Unmeasured};
use crate::{
    FullDiskAccess, InUse, ProtectedArea, ScanReport, UnmeasuredReason, WalkOptions,
    access::{skipped, skipped_areas},
    guard::path_key,
    in_use::OpenFiles,
    measure::Meter,
    pattern::PathSet,
    scan,
    walk::Excluded,
};

/// Gaps that are listed. A folder of another user can have thousands.
const MAX_GAPS: usize = 200;

struct Known {
    path: PathBuf,
    key: Vec<String>,
    /// Of a rule, or the id of a finding.
    id: String,
}

pub struct Ledger<'a> {
    home: PathBuf,
    walk: WalkOptions,
    open: &'a OpenFiles,
    meter: Meter,
    known: Vec<Known>,
    gaps: Vec<(PathBuf, UnmeasuredReason)>,
}

/// What was measured.
#[derive(Clone, Copy, Debug, Default)]
pub struct Size {
    /// Space on the disk. `None` if nothing in there could be looked at.
    pub bytes: Option<u64>,
    /// How long the files are. Much more than `bytes` if they are only in the cloud.
    pub logical: u64,
    pub complete: bool,
    /// Folders and files that are only in the cloud.
    pub in_cloud: usize,
}

impl Size {
    pub fn accuracy(&self) -> Accuracy {
        if self.complete { Accuracy::Exact } else { Accuracy::AtLeast }
    }

    fn sum(sizes: impl IntoIterator<Item = Size>) -> Option<Size> {
        sizes.into_iter().reduce(|a, b| Size {
            bytes: match (a.bytes, b.bytes) {
                (Some(a), Some(b)) => Some(a + b),
                (a, b) => a.or(b),
            },
            logical: a.logical + b.logical,
            complete: a.complete && b.complete,
            in_cloud: a.in_cloud + b.in_cloud,
        })
    }
}

impl<'a> Ledger<'a> {
    pub fn new(home: &Path, walk: WalkOptions, open: &'a OpenFiles, found: &ScanReport) -> Self {
        let mut ledger = Self {
            home: home.into(),
            meter: Meter::new(walk.clone()),
            walk,
            open,
            known: Vec::new(),
            gaps: Vec::new(),
        };
        for finding in &found.findings {
            for item in &finding.items {
                ledger.remember(item.path.as_path(), &finding.rule_id);
            }
        }
        ledger
    }

    pub fn walk(&self) -> &WalkOptions {
        &self.walk
    }

    /// From now on, `path` counts for `id`.
    pub fn remember(&mut self, path: &Path, id: &str) {
        // A path that is not text is in no rule and no report.
        if let Ok(key) = path_key(path) {
            self.known.push(Known { path: path.into(), key, id: id.into() });
        }
    }

    pub fn release(&mut self, id: &str) {
        self.known.retain(|known| known.id != id);
    }

    /// Which rule or finding counts this place already.
    pub fn owner(&self, path: &Path) -> Option<&str> {
        let key = path_key(path).ok()?;
        self.known.iter().find(|known| key.starts_with(&known.key)).map(|known| known.id.as_str())
    }

    /// Whether anybody uses one of these.
    pub fn in_use(&self, paths: &[PathBuf]) -> InUse {
        let busy = paths.iter().map(|path| self.open.check(path)).find(|state| !state.is_clear());
        busy.unwrap_or(InUse::No)
    }

    /// Measures everything of this that is there. `None` if nothing is.
    pub fn measure(&mut self, paths: &[PathBuf]) -> Option<Size> {
        let sizes: Vec<Size> = paths.iter().filter_map(|path| self.measure_one(path)).collect();
        Size::sum(sizes)
    }

    fn measure_one(&mut self, path: &Path) -> Option<Size> {
        if let Some(place) = self.walk.off_limits.covering(path) {
            self.gaps.push(skipped(place)?);
            return Some(Size::default());
        }
        if path.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            return None;
        }
        let key = path_key(path).ok()?;
        let inside = self
            .known
            .iter()
            .filter(|known| known.key.len() > key.len() && known.key.starts_with(&key))
            .map(|known| known.path.as_path());
        let excluded = Excluded::new(inside);
        self.meter.set_options(WalkOptions { excluded, ..self.walk.clone() });
        let Ok(m) = self.meter.measure(path, &PathSet::default()) else {
            return Some(Size::default());
        };
        let in_cloud =
            |(_, reason): &&(_, UnmeasuredReason)| *reason == UnmeasuredReason::CloudPlaceholder;
        let clouds = m.gaps.iter().filter(in_cloud).count();
        let size = Size {
            bytes: (m.files + m.folders > 0).then_some(m.allocated),
            logical: m.logical,
            // What is only in the cloud takes no space here.
            complete: m.gaps.len() == clouds,
            in_cloud: clouds,
        };
        self.gaps.extend(m.gaps.into_iter().filter(|gap| !in_cloud(&gap)));
        Some(size)
    }

    /// Fills in the size, the place and the use of a finding. `None` if nothing of it is
    /// there. If a rule or another finding has all of it already, this says so.
    pub fn fill(&mut self, finding: Finding, mut paths: Vec<PathBuf>) -> Option<Finding> {
        paths.retain(|path| self.may_be_there(path));
        let owner = paths.first().and_then(|path| self.owner(path)).map(String::from);
        if owner.is_some() && paths.iter().all(|path| self.owner(path) == owner.as_deref()) {
            let mut finding = self.fill_new(finding, paths)?;
            finding.part_of = owner;
            return Some(finding);
        }
        paths.retain(|path| self.owner(path).is_none());
        self.fill_new(finding, paths)
    }

    fn fill_new(&mut self, finding: Finding, paths: Vec<PathBuf>) -> Option<Finding> {
        let size = self.measure(&paths)?;
        let in_use = self.in_use(&paths);
        let mut finding = finding.at(paths).sized(size.bytes, size.accuracy());
        finding.in_use = in_use;
        Some(finding)
    }

    fn may_be_there(&self, path: &Path) -> bool {
        self.walk.off_limits.covering(path).is_some() || path.symlink_metadata().is_ok()
    }

    /// The same for something that has parts with names. Those that are not there, or that
    /// count somewhere else, are left out.
    pub fn fill_parts(
        &mut self,
        finding: Finding,
        parts: Vec<(String, Vec<PathBuf>)>,
    ) -> Option<Finding> {
        let mut sizes = Vec::new();
        let mut measured = Vec::new();
        let mut paths = Vec::new();
        for (name, mut places) in parts {
            places.retain(|path| self.may_be_there(path) && self.owner(path).is_none());
            let Some(size) = self.measure(&places) else { continue };
            sizes.push(size);
            measured.push(Part { name, bytes: size.bytes });
            paths.extend(places);
        }
        let size = Size::sum(sizes)?;
        let in_use = self.in_use(&paths);
        let mut finding = finding.at(paths).sized(size.bytes, size.accuracy()).with_parts(measured);
        finding.in_use = in_use;
        Some(finding)
    }

    pub fn note_gaps(&mut self, gaps: impl IntoIterator<Item = (PathBuf, UnmeasuredReason)>) {
        self.gaps.extend(gaps);
    }

    /// Everything that could not be measured, apart from what the scan found nothing in
    /// anyway: what is missing only for lack of Full Disk Access, and the rest.
    pub fn gaps(
        self,
        found: &ScanReport,
        access: FullDiskAccess,
    ) -> (Vec<ProtectedArea>, Vec<Unmeasured>) {
        let own = self.gaps.into_iter().map(|(path, reason)| scan::Unmeasured {
            rule_id: String::new(),
            path: Some(path.display().to_string()),
            reason,
        });
        let unknown = found.unknown.iter().flat_map(|unknown| &unknown.unmeasured).map(|gap| {
            scan::Unmeasured {
                rule_id: String::new(),
                path: Some(gap.path.clone()),
                reason: gap.reason,
            }
        });
        let mut all: Vec<scan::Unmeasured> =
            found.unmeasured.iter().cloned().chain(own).chain(unknown).collect();
        for gap in &mut all {
            // Then it is something nobody but macOS may read.
            if access == FullDiskAccess::Granted
                && gap.reason == UnmeasuredReason::NeedsFullDiskAccess
            {
                gap.reason = UnmeasuredReason::PermissionDenied;
            }
        }
        let areas = skipped_areas(&self.home, &all);
        let mut seen = HashSet::new();
        let mut rest: Vec<Unmeasured> = all
            .into_iter()
            .filter(|gap| gap.reason != UnmeasuredReason::NeedsFullDiskAccess)
            .filter_map(|gap| Some(Unmeasured { path: gap.path?, reason: gap.reason }))
            .filter(|gap| seen.insert(gap.path.clone()))
            .collect();
        rest.sort_by(|a, b| a.path.cmp(&b.path));
        rest.truncate(MAX_GAPS);
        (areas, rest)
    }
}
