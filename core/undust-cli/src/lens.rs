//! `undust lens`: what takes up space in a folder, as a tree.

use std::{error::Error, fmt::Write, path::PathBuf};

use clap::Args;
use serde::Serialize;
use undust_core::{
    Catalog, FullDiskAccess, PathGuard, ProtectedArea, SizeTree, UnmeasuredReason, WalkOptions,
    access::OffLimits,
    full_disk_access,
    lens::{Kept, Node, NodeKind, ViewOptions},
};

use crate::table::{notes, printable, size, skipped_areas};

#[derive(Args)]
pub struct LensArgs {
    /// Folder to look into [default: $HOME]
    path: Option<PathBuf>,
    /// Levels to show below the folder
    #[arg(long, value_name = "N", default_value_t = 2,
          value_parser = clap::value_parser!(u8).range(1..=64))]
    depth: u8,
    /// Largest things to show per folder. The rest is added up as "other"
    #[arg(long, value_name = "N", default_value_t = 10,
          value_parser = clap::value_parser!(u32).range(1..))]
    top: u32,
    /// Print the tree as JSON
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct Report {
    report_version: u32,
    /// `false`: some files may share storage as APFS clones without Undust knowing, so
    /// sizes can be too high.
    apfs_clones_detected: bool,
    full_disk_access: FullDiskAccess,
    /// What is missing only because Full Disk Access is.
    skipped_areas: Vec<ProtectedArea>,
    tree: Node,
    unmeasured: Vec<Unmeasured>,
}

#[derive(Serialize)]
struct Unmeasured {
    path: String,
    reason: UnmeasuredReason,
}

pub fn run(args: LensArgs, guard: &PathGuard) -> Result<String, Box<dyn Error>> {
    let folder = args.path.unwrap_or_else(|| guard.home().to_path_buf());
    let options = ViewOptions { depth: args.depth.into(), top: args.top as usize, min_share: 0.0 };
    let access = full_disk_access(guard.home());
    let off_limits = OffLimits::new(access, guard.home());
    let walk = WalkOptions { off_limits, ..Default::default() };
    let tree = SizeTree::scan(&folder, &walk)?;
    let report = Report {
        report_version: 1,
        apfs_clones_detected: tree.clones_detected(),
        full_disk_access: access,
        skipped_areas: tree.skipped_areas(guard.home()),
        tree: tree.view(0, &options, guard, &Catalog::embedded()?)?,
        unmeasured: tree
            .gaps()
            .iter()
            .map(|gap| Unmeasured { path: gap.path.display().to_string(), reason: gap.reason })
            .collect(),
    };
    if args.json { crate::json(&report) } else { Ok(text(&report)) }
}

fn text(report: &Report) -> String {
    let root = &report.tree;
    let mut out = format!(
        "{}\n  {} on the disk: {} files in {} folders\n\n",
        printable(root.path.as_deref().unwrap_or_default()),
        at_least(root),
        root.files,
        root.folders + 1,
    );
    if root.children.is_empty() {
        out.push_str("  Nothing in here.\n");
    }
    for child in &root.children {
        line(&mut out, child, root, 0);
    }
    out.push('\n');
    let skipped = skipped_areas(&report.skipped_areas);
    if !skipped.is_empty() {
        out.push_str(&skipped);
        out.push('\n');
    }
    let other: Vec<_> = report
        .unmeasured
        .iter()
        .filter(|gap| gap.reason != UnmeasuredReason::NeedsFullDiskAccess)
        .map(|gap| format!("{}: {}", printable(&gap.path), gap.reason.label()))
        .collect();
    notes(&mut out, "Not measured, so missing above", other.into_iter());
    out.push_str("'stays' marks what Undust never moves to the Trash. Nothing was changed.\n");
    out
}

fn line(out: &mut String, node: &Node, parent: &Node, level: usize) {
    let share = 100.0 * node.allocated_bytes as f64 / parent.allocated_bytes.max(1) as f64;
    let name = match node.kind {
        NodeKind::Folder => format!("{}/", printable(&node.name)),
        NodeKind::File | NodeKind::Special => printable(&node.name),
        NodeKind::Other => format!("({} other)", node.items),
    };
    let _ = write!(
        out,
        "{:>11}  {share:>4.0}%  {:indent$}{name}",
        at_least(node),
        "",
        indent = level * 2
    );
    // Once is enough for a folder and everything in it.
    if let Some(why) = node
        .kept_because
        .as_ref()
        .filter(|why| **why != Kept::SeveralItems && parent.kept_because.as_ref() != Some(why))
    {
        let _ = write!(out, "  [stays: {}]", printable(&why.to_string()));
    }
    out.push('\n');
    for child in &node.children {
        line(out, child, node, level + 1);
    }
}

fn at_least(node: &Node) -> String {
    let size = size(node.allocated_bytes);
    if node.complete { size } else { format!("≥ {size}") }
}
