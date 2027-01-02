//! The Space Lens screen's view of [`undust_core::lens`].

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use undust_core::{
    CancelToken, Catalog, InUseProbe, Journal, JournalError, LensError as CoreError, LensTrash,
    PathGuard, Progress, ScanError, SizeTree, SystemProbe, UnmeasuredReason, WalkOptions,
    access::OffLimits,
    full_disk_access,
    lens::{Forgotten, Node, NodeId, NodeKind, TrashPlan, ViewOptions},
    system_trash,
};

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum LensError {
    #[error("the scan was cancelled")]
    Cancelled,
    /// Undust does not move it, now or ever. Says why.
    #[error("{0}")]
    Refused(String),
    /// It was moved, or is not there any more. Another scan helps.
    #[error("{0}")]
    Gone(String),
    /// Another cleanup or undo runs right now. Trying again later helps.
    #[error("{0}")]
    Busy(String),
    /// The folder, the rules or the journal cannot be used.
    #[error("{0}")]
    Unavailable(String),
}

impl From<CoreError> for LensError {
    fn from(error: CoreError) -> Self {
        let text = error.to_string();
        match error {
            CoreError::Scan(ScanError::Cancelled) => Self::Cancelled,
            CoreError::Kept(_) | CoreError::Skipped(_) => Self::Refused(text),
            CoreError::NoSuchItem => Self::Gone(text),
            CoreError::Journal(JournalError::Busy) => Self::Busy(text),
            CoreError::Scan(_) | CoreError::Journal(_) => Self::Unavailable(text),
        }
    }
}

impl From<JournalError> for LensError {
    fn from(error: JournalError) -> Self {
        CoreError::from(error).into()
    }
}

/// Mirrors [`NodeKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LensKind {
    Folder,
    File,
    /// Links, sockets, devices.
    Special,
    /// Everything in a folder that is not listed by itself.
    Other,
}

/// Where something is in a [`LensTree`].
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LensId {
    pub folder: u32,
    /// Set for a file in that folder.
    pub file: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct LensNode {
    /// `None` for [`LensKind::Other`], and for files whose name is not text.
    pub id: Option<LensId>,
    /// Where the folder it is in is in the same list. `None` for the first.
    pub parent: Option<u32>,
    pub name: String,
    /// `None` for [`LensKind::Other`].
    pub path: Option<String>,
    pub kind: LensKind,
    pub logical_bytes: u64,
    /// On the disk. The parts of a folder add up to at most the folder.
    pub allocated_bytes: u64,
    /// At any depth.
    pub files: u64,
    /// Directly in it. For [`LensKind::Other`], how many things it stands for.
    pub items: u64,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// Why nothing in this folder is known.
    pub unmeasured: Option<String>,
    /// Why Undust does not move it to the Trash. `None` if it may.
    pub kept_because: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct LensCrumb {
    pub folder: u32,
    pub name: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct LensGap {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct LensProgress {
    /// Files and folders so far.
    pub items: u64,
    pub allocated_bytes: u64,
}

/// A scan of one folder. Read-only.
#[derive(Debug, uniffi::Object)]
pub struct LensScan {
    home: PathBuf,
    folder: PathBuf,
    cancel: CancelToken,
    progress: Progress,
}

#[uniffi::export]
impl LensScan {
    /// Prepares a scan of any folder. `home` is the user's home folder, for the path
    /// guard and the journal.
    #[uniffi::constructor]
    pub fn new(home: String, folder: String) -> Self {
        Self {
            home: home.into(),
            folder: folder.into(),
            cancel: CancelToken::default(),
            progress: Progress::default(),
        }
    }

    /// Does the scan. Call the other functions from another thread meanwhile.
    pub fn run(&self) -> Result<Arc<LensTree>, LensError> {
        self.run_with(Arc::new(SystemProbe))
    }

    pub fn progress(&self) -> LensProgress {
        LensProgress {
            items: self.progress.items(),
            allocated_bytes: self.progress.allocated_bytes(),
        }
    }

    /// Makes [`run`](Self::run) fail soon with [`LensError::Cancelled`].
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

type Probe = Arc<dyn InUseProbe + Send + Sync>;

impl LensScan {
    fn run_with(&self, probe: Probe) -> Result<Arc<LensTree>, LensError> {
        let guard = crate::guard(&self.home).map_err(|e| LensError::Unavailable(e.to_string()))?;
        let catalog = Catalog::embedded().map_err(|e| LensError::Unavailable(e.to_string()))?;
        let access = full_disk_access(guard.home());
        let off_limits = OffLimits::new(access, guard.home());
        let walk = WalkOptions { off_limits, ..Default::default() };
        let options = WalkOptions {
            cancel: self.cancel.clone(),
            progress: self.progress.clone(),
            ..walk.clone()
        };
        let tree = Mutex::new(SizeTree::scan(&self.folder, &options)?);
        Ok(Arc::new(LensTree { tree, guard, catalog, probe, walk }))
    }
}

/// The result of a [`LensScan`]. Folders and their sizes are as they were during the
/// scan, files are listed when they are shown.
#[derive(uniffi::Object)]
pub struct LensTree {
    tree: Mutex<SizeTree>,
    guard: PathGuard,
    catalog: Catalog,
    probe: Probe,
    walk: WalkOptions,
}

/// One checked move to the Trash. Show it to the user, then pass it to
/// [`LensTree::move_to_trash`].
#[derive(Debug, uniffi::Object)]
pub struct LensTrashPlan(TrashPlan);

#[uniffi::export]
impl LensTrashPlan {
    pub fn path(&self) -> String {
        self.0.path().to_string()
    }

    pub fn files(&self) -> u64 {
        self.0.files
    }

    pub fn allocated_bytes(&self) -> u64 {
        self.0.allocated_bytes
    }

    /// What comes back once the Trash is emptied. Less than `allocated_bytes` if
    /// something else uses the same data.
    pub fn reclaimable_bytes(&self) -> u64 {
        self.0.reclaimable_bytes
    }
}

/// Something that is in the Trash now.
#[derive(Debug, uniffi::Object)]
pub struct LensMoved {
    session_id: String,
    original_path: String,
    reclaimable_bytes: u64,
    /// Until it is back.
    forgotten: Mutex<Option<Forgotten>>,
}

#[uniffi::export]
impl LensMoved {
    /// For [`crate::history::restore_session`].
    pub fn session_id(&self) -> String {
        self.session_id.clone()
    }

    pub fn original_path(&self) -> String {
        self.original_path.clone()
    }

    pub fn reclaimable_bytes(&self) -> u64 {
        self.reclaimable_bytes
    }
}

#[uniffi::export]
impl LensTree {
    /// The path of the scanned folder.
    pub fn root(&self) -> String {
        self.lock().root().display().to_string()
    }

    /// Whether APFS clones could be told apart. If not, sizes can be too high.
    pub fn clones_detected(&self) -> bool {
        self.lock().clones_detected()
    }

    /// What was skipped because Full Disk Access is missing. Show this.
    pub fn skipped_areas(&self) -> Vec<String> {
        let areas = self.lock().skipped_areas(self.guard.home());
        areas.into_iter().map(|area| area.name).collect()
    }

    /// Places that are missing from the sizes for other reasons, by path. Show this
    /// too.
    pub fn gaps(&self) -> Vec<LensGap> {
        let tree = self.lock();
        let gaps = tree.gaps().iter();
        let other = gaps.filter(|gap| gap.reason != UnmeasuredReason::NeedsFullDiskAccess);
        other
            .map(|gap| LensGap {
                path: gap.path.display().to_string(),
                reason: gap.reason.label().into(),
            })
            .collect()
    }

    /// The folders from the scanned one to this one. Empty if it is gone.
    pub fn trail(&self, folder: u32) -> Vec<LensCrumb> {
        let trail = self.lock().trail(folder);
        trail.into_iter().map(|(folder, name)| LensCrumb { folder, name }).collect()
    }

    /// A folder and the largest things in it, `depth` levels deep. Folders come before
    /// what is in them. What is smaller than `min_share` of the folder (0 to 1), or
    /// not among the `top` largest, is folded into one node per folder.
    pub fn view(
        &self,
        folder: u32,
        depth: u32,
        top: u32,
        min_share: f64,
    ) -> Result<Vec<LensNode>, LensError> {
        let tree = self.lock();
        let options = ViewOptions { depth: depth as usize, top: top as usize, min_share };
        let mut nodes = Vec::new();
        flatten(tree.view(folder, &options, &self.guard, &self.catalog)?, None, &mut nodes);
        Ok(nodes)
    }

    /// Checks one item and measures it as it is now. Changes nothing. Fails with the
    /// reason if Undust would not move it.
    pub fn plan_trash(&self, id: LensId) -> Result<Arc<LensTrashPlan>, LensError> {
        let id = NodeId { folder: id.folder, file: id.file.map(Into::into) };
        let trash = system_trash(self.guard.home());
        let plan = self.mover(&*trash).plan(&self.lock(), &id)?;
        Ok(Arc::new(LensTrashPlan(plan)))
    }

    /// Moves what the user agreed to. Checks everything again before, and refuses if
    /// anything changed. History & Undo can put it back.
    pub fn move_to_trash(&self, plan: &LensTrashPlan) -> Result<Arc<LensMoved>, LensError> {
        let mut journal = Journal::open(self.guard.home())?;
        let trash = system_trash(self.guard.home());
        let moved = self.mover(&*trash).run(&mut self.lock(), &plan.0, &mut journal)?;
        Ok(Arc::new(LensMoved {
            session_id: moved.run_id,
            original_path: moved.original_path,
            reclaimable_bytes: moved.reclaimable_bytes,
            forgotten: Mutex::new(moved.forgotten),
        }))
    }

    /// Shows something again that was put back into its place.
    pub fn put_back(&self, moved: &LensMoved) {
        let mut forgotten = moved.forgotten.lock().unwrap_or_else(PoisonError::into_inner);
        if Path::new(&moved.original_path).symlink_metadata().is_ok()
            && let Some(forgotten) = forgotten.take()
        {
            self.lock().remember(&forgotten);
        }
    }
}

impl LensTree {
    fn lock(&self) -> MutexGuard<'_, SizeTree> {
        // After a panic only sizes on the screen can be wrong.
        self.tree.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn mover<'a>(&'a self, trash: &'a dyn undust_core::Trash) -> LensTrash<'a> {
        LensTrash {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &*self.probe,
            trash,
            walk: self.walk.clone(),
        }
    }
}

fn flatten(node: Node, parent: Option<u32>, nodes: &mut Vec<LensNode>) {
    let index = nodes.len() as u32;
    nodes.push(LensNode {
        id: node.id.and_then(|id| {
            // A name that is not text could be mistaken for another one. The path guard
            // refuses these anyway.
            let file = id.file.map(|name| name.into_string()).transpose().ok()?;
            Some(LensId { folder: id.folder, file })
        }),
        parent,
        name: node.name,
        path: node.path,
        kind: match node.kind {
            NodeKind::Folder => LensKind::Folder,
            NodeKind::File => LensKind::File,
            NodeKind::Special => LensKind::Special,
            NodeKind::Other => LensKind::Other,
        },
        logical_bytes: node.logical_bytes,
        allocated_bytes: node.allocated_bytes,
        files: node.files,
        items: node.items,
        complete: node.complete,
        unmeasured: node.unmeasured.map(|reason| reason.label().into()),
        kept_because: node.kept_because.map(|why| why.to_string()),
    });
    for child in node.children {
        flatten(child, Some(index), nodes);
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::{fs, io};

    use undust_core::OpenPath;

    use super::*;
    #[cfg(not(target_os = "macos"))]
    use crate::history::{HistoryItemStatus, history_session, restore_session};

    struct Idle;

    impl InUseProbe for Idle {
        fn running_processes(&self) -> io::Result<Vec<String>> {
            Ok(Vec::new())
        }

        fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
            Ok(Vec::new())
        }
    }

    fn home() -> (tempfile::TempDir, String) {
        let tmp = tempfile::tempdir().unwrap();
        for (file, size) in
            [("code/target/x", 300_000), ("code/main", 20_000), ("Documents/a", 90_000), ("b", 1)]
        {
            let path = tmp.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, vec![1; size]).unwrap();
            // Before that, macOS does not know the size on the disk.
            fs::File::open(path).unwrap().sync_all().unwrap();
        }
        let home = tmp.path().canonicalize().unwrap().display().to_string();
        (tmp, home)
    }

    fn find<'a>(nodes: &'a [LensNode], name: &str) -> &'a LensNode {
        nodes.iter().find(|node| node.name == name).unwrap()
    }

    #[test]
    fn a_view_is_a_list_with_parents() {
        let (_tmp, home) = home();
        let scan = LensScan::new(home.clone(), home.clone());
        let tree = scan.run().unwrap();
        assert!(scan.progress().items >= 7);
        assert_eq!((tree.root(), tree.gaps().len()), (home, 0));
        assert!(tree.skipped_areas().is_empty());

        let nodes = tree.view(0, 3, 10, 0.01).unwrap();
        for (i, node) in nodes.iter().enumerate() {
            assert_eq!(node.parent.is_none(), i == 0);
            assert!(node.parent.is_none_or(|parent| (parent as usize) < i));
        }
        let names: Vec<_> = nodes.iter().skip(1).map(|node| node.name.as_str()).collect();
        assert_eq!(names, ["code", "target", "x", "main", "Documents", "a", "other"]);
        assert_eq!(nodes[find(&nodes, "x").parent.unwrap() as usize].name, "target");
        assert_eq!(find(&nodes, "target").kept_because, None);
        let documents = find(&nodes, "Documents").kept_because.as_ref().unwrap();
        assert!(documents.contains("~/Documents is protected"), "{documents}");
        let other = nodes.last().unwrap();
        assert_eq!((other.kind, other.items, &other.id), (LensKind::Other, 1, &None));

        let code = find(&nodes, "code").id.as_ref().unwrap().folder;
        let trail: Vec<_> = tree.trail(code).into_iter().map(|crumb| crumb.folder).collect();
        assert_eq!(trail, [0, code]);
        assert!(matches!(tree.view(99, 1, 1, 0.0), Err(LensError::Gone(_))));
    }

    #[test]
    fn a_cancelled_scan_and_a_bad_folder_are_errors() {
        let (_tmp, home) = home();
        let scan = LensScan::new(home.clone(), home.clone());
        scan.cancel();
        assert!(matches!(scan.run(), Err(LensError::Cancelled)));
        let scan = LensScan::new(home, "/nonexistent".into());
        assert!(matches!(scan.run(), Err(LensError::Unavailable(_))));
    }

    #[test]
    fn protected_items_and_made_up_names_are_refused() {
        let (_tmp, home) = home();
        let tree = LensScan::new(home.clone(), home).run_with(Arc::new(Idle)).unwrap();
        let nodes = tree.view(0, 2, 10, 0.0).unwrap();
        let plan = |id: LensId| tree.plan_trash(id).map(|plan| plan.path());
        for name in ["Documents", "a"] {
            let id = find(&nodes, name).id.clone().unwrap();
            assert!(matches!(plan(id), Err(LensError::Refused(_))), "{name}");
        }
        assert!(matches!(plan(nodes[0].id.clone().unwrap()), Err(LensError::Refused(_))));
        for file in ["../b", "/etc/hosts", "..", ""] {
            let id = LensId { folder: 0, file: Some(file.into()) };
            assert!(matches!(plan(id), Err(LensError::Gone(_))), "{file}");
        }
    }

    /// Not on macOS, where this would fill the Trash of the person who runs the test.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_move_is_in_the_history_and_can_be_undone() {
        let (_tmp, home) = home();
        let scan = LensScan::new(home.clone(), home.clone());
        let tree = scan.run_with(Arc::new(Idle)).unwrap();
        let before = tree.view(0, 1, 10, 0.0).unwrap();
        let id = find(&tree.view(0, 2, 10, 0.0).unwrap(), "target").id.clone().unwrap();
        let plan = tree.plan_trash(id).unwrap();
        assert_eq!((plan.files(), plan.path()), (1, format!("{home}/code/target")));

        let other = Journal::open(home.as_ref()).unwrap();
        assert!(matches!(tree.move_to_trash(&plan), Err(LensError::Busy(_))));
        drop(other);
        let moved = tree.move_to_trash(&plan).unwrap();
        assert!(!Path::new(&plan.path()).exists());
        assert!(tree.view(0, 1, 10, 0.0).unwrap()[0].allocated_bytes < before[0].allocated_bytes);
        assert!(matches!(tree.move_to_trash(&plan), Err(LensError::Gone(_))));

        let session = history_session(home.clone(), moved.session_id()).unwrap();
        assert_eq!(session.session.apps, ["Space Lens"]);
        assert_eq!(session.items[0].status, HistoryItemStatus::InTrash);
        tree.put_back(&moved);
        assert!(tree.view(0, 1, 10, 0.0).unwrap()[0].allocated_bytes < before[0].allocated_bytes);
        assert!(restore_session(home, moved.session_id()).unwrap()[0].is_back);
        for _ in 0..2 {
            tree.put_back(&moved);
            let after = tree.view(0, 1, 10, 0.0).unwrap();
            assert_eq!(after[0].allocated_bytes, before[0].allocated_bytes);
        }
    }

    /// Linux cannot tell what is in use, and then nothing may move.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn not_knowing_what_is_in_use_means_no() {
        let (_tmp, home) = home();
        let tree = LensScan::new(home.clone(), home).run().unwrap();
        let id = find(&tree.view(0, 1, 10, 0.0).unwrap(), "code").id.clone().unwrap();
        assert!(matches!(tree.plan_trash(id), Err(LensError::Refused(_))));
    }
}
