//! Space Lens: what takes up space in a folder, and moving a part of it to the
//! Trash.
//!
//! [`SizeTree::scan`] measures with the scanner of a cleanup and only reads.
//! [`SizeTree::view`] shows a part of the result: the largest things in a folder, the
//! rest folded into one node, and for each whether Undust may move it.
//!
//! Here the user picks what goes, not a rule. So [`LensTrash`] accepts only what is
//! in the tree, and it has to pass the path guard, must not be or contain anything
//! that a tier 4 rule keeps, and goes through the checks and the journal of every
//! other move.

#[cfg(test)]
mod tests;
pub(crate) mod trash;
mod tree;

use std::path::Path;

use serde::Serialize;

use self::{
    trash::Limits,
    tree::{Bytes, File},
};
pub use self::{
    trash::{LensTrash, Moved, TrashPlan},
    tree::{Forgotten, Gap, NodeId, SizeTree},
};
use crate::{
    Catalog, JournalError, PathGuard, ScanError, SkipReason, UnmeasuredReason,
    walk::{FolderId, Kind, Lister},
};

/// What the journal says instead of a rule.
pub const RULE_ID: &str = "space_lens";

#[derive(Debug, thiserror::Error)]
pub enum LensError {
    #[error(transparent)]
    Scan(#[from] ScanError),
    /// It has to stay. Nothing was moved.
    #[error(transparent)]
    Kept(#[from] Kept),
    /// Nothing was moved now. Later it may work.
    #[error(transparent)]
    Skipped(#[from] SkipReason),
    #[error("it is not there any more")]
    NoSuchItem,
    #[error(transparent)]
    Journal(#[from] JournalError),
}

/// Why Undust does not move something, even if the user picks it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum Kept {
    #[error("refused by the path guard: {0}")]
    Guard(String),
    /// A tier 4 rule is about it. Names the app.
    #[error("it is or contains something that Undust always keeps ({0})")]
    Rule(String),
    #[error("it is in the Trash already")]
    InTrash,
    #[error("it needs administrator rights")]
    NeedsAdmin,
    #[error("parts of it could not be read, so it cannot be checked")]
    Incomplete,
    #[error("it is the folder that was scanned")]
    Root,
    #[error("it stands for several items")]
    SeveralItems,
}

/// How much [`SizeTree::view`] shows.
#[derive(Clone, Copy, Debug)]
pub struct ViewOptions {
    /// Levels below the folder. With 0 there is only the folder.
    pub depth: usize,
    /// At most this many things per folder.
    pub top: usize,
    /// What is a smaller part of the shown folder than this, from 0 to 1, is folded
    /// into the rest too.
    pub min_share: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Folder,
    File,
    /// Links, sockets, devices.
    Special,
    /// Everything in a folder that is not shown by itself.
    Other,
}

#[derive(Clone, Debug, Serialize)]
pub struct Node {
    /// `None` for [`NodeKind::Other`].
    #[serde(skip)]
    pub id: Option<NodeId>,
    pub name: String,
    /// `None` for [`NodeKind::Other`].
    pub path: Option<String>,
    pub kind: NodeKind,
    /// Length of all files, like Finder's "Size".
    pub logical_bytes: u64,
    /// Blocks in use, like `du`. Shared data counts for one place only.
    pub allocated_bytes: u64,
    /// Files in it, at any depth. 1 for a file.
    pub files: u64,
    /// Folders in it, at any depth.
    pub folders: u64,
    /// What is directly in it. For [`NodeKind::Other`], how many things it stands for.
    pub items: u64,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
    /// Why nothing in this folder is known.
    pub unmeasured: Option<UnmeasuredReason>,
    /// Why Undust does not move it to the Trash. `None` if it may.
    pub kept_because: Option<Kept>,
    /// The largest first, then [`NodeKind::Other`]. Empty if there is more in it than
    /// the depth allows to show.
    pub children: Vec<Node>,
}

impl SizeTree {
    /// Shows a folder and the largest things in it. Lists the files of the folders it
    /// shows, and nothing else. Reads only.
    pub fn view(
        &self,
        folder: u32,
        options: &ViewOptions,
        guard: &PathGuard,
        catalog: &Catalog,
    ) -> Result<Node, LensError> {
        let limits = Limits::new(guard, catalog, self.off_limits())?;
        let path = self.path(&NodeId::folder(folder)).ok_or(LensError::NoSuchItem)?;
        let whole = self.get(folder).ok_or(LensError::NoSuchItem)?.bytes.allocated;
        let mut view = View {
            tree: self,
            limits,
            top: options.top,
            min_bytes: (whole as f64 * options.min_share.clamp(0.0, 1.0)) as u64,
            lister: Lister::default(),
        };
        view.folder(folder, &path, options.depth).ok_or(LensError::NoSuchItem)
    }
}

struct View<'a> {
    tree: &'a SizeTree,
    limits: Limits<'a>,
    top: usize,
    min_bytes: u64,
    lister: Lister,
}

impl View<'_> {
    fn folder(&mut self, id: FolderId, path: &Path, depth: usize) -> Option<Node> {
        let folder = self.tree.get(id)?;
        let kept_because = if id == NodeId::ROOT.folder {
            Some(Kept::Root)
        } else {
            // Of two reasons, the one that stays with Full Disk Access.
            let incomplete = (folder.gaps > 0).then_some(Kept::Incomplete);
            self.limits.check(path).err().or(incomplete)
        };
        let mut node = Node {
            name: self.tree.name(id).to_string_lossy().into_owned(),
            path: Some(path.display().to_string()),
            kind: NodeKind::Folder,
            logical_bytes: folder.bytes.logical,
            allocated_bytes: folder.bytes.allocated,
            files: folder.files,
            folders: folder.folders,
            items: 0,
            complete: folder.gaps == 0,
            unmeasured: folder.unreadable,
            kept_because,
            id: Some(NodeId::folder(id)),
            children: Vec::new(),
        };
        if depth == 0 {
            node.items = self.tree.subfolders(id).count() as u64 + folder.own_files;
        } else {
            let contents = self.tree.contents(id, &mut self.lister);
            node.items =
                contents.folders.len() as u64 + contents.files.len() as u64 + contents.unlisted.0;
            node.children = self.children(id, path, contents, depth - 1);
        }
        Some(node)
    }

    fn children(
        &mut self,
        parent: FolderId,
        path: &Path,
        contents: tree::Contents,
        depth: usize,
    ) -> Vec<Node> {
        enum Child {
            Folder(FolderId, Bytes),
            File(File),
        }
        let bytes = |child: &Child| match child {
            Child::Folder(_, bytes) => *bytes,
            Child::File(file) => file.bytes,
        };
        let (mut rest_items, mut rest) = contents.unlisted;
        let folders = contents.folders.into_iter().filter_map(|id| {
            let folder = self.tree.get(id)?;
            Some(Child::Folder(id, folder.bytes))
        });
        let mut all: Vec<Child> =
            folders.chain(contents.files.into_iter().map(Child::File)).collect();
        // Both parts are sorted by size and name already, and this keeps their order.
        all.sort_by_key(|child| std::cmp::Reverse(bytes(child).allocated));

        let mut nodes = Vec::new();
        for child in all {
            let size = bytes(&child);
            if nodes.len() >= self.top || size.allocated < self.min_bytes {
                rest_items += 1;
                rest.add(size);
                continue;
            }
            nodes.extend(match child {
                Child::Folder(id, _) => {
                    let name = self.tree.name(id);
                    self.folder(id, &path.join(name), depth)
                }
                Child::File(file) => Some(self.file(parent, path, file)),
            });
        }
        if rest_items > 0 {
            nodes.push(Node {
                id: None,
                name: "other".into(),
                path: None,
                kind: NodeKind::Other,
                logical_bytes: rest.logical,
                allocated_bytes: rest.allocated,
                files: 0,
                folders: 0,
                items: rest_items,
                complete: true,
                unmeasured: None,
                kept_because: Some(Kept::SeveralItems),
                children: Vec::new(),
            });
        }
        nodes
    }

    fn file(&self, folder: FolderId, parent: &Path, file: File) -> Node {
        let path = parent.join(&file.name);
        Node {
            name: file.name.to_string_lossy().into_owned(),
            path: Some(path.display().to_string()),
            kind: if file.kind == Kind::File { NodeKind::File } else { NodeKind::Special },
            logical_bytes: file.bytes.logical,
            allocated_bytes: file.bytes.allocated,
            files: 1,
            folders: 0,
            items: 0,
            complete: true,
            unmeasured: None,
            kept_because: self.limits.check(&path).err(),
            id: Some(NodeId { folder, file: Some(file.name) }),
            children: Vec::new(),
        }
    }
}
