//! Compares the ways to walk a folder tree.
//!
//! `cargo bench -p undust-core --bench scan` makes the same tree of small files
//! every time, in a temporary folder that it removes afterwards.
//!
//! `cargo bench -p undust-core --bench scan -- <folder>` measures a real folder
//! instead, and only reads it.
#![allow(clippy::disallowed_methods)]

use std::{
    env, fs,
    num::NonZeroUsize,
    path::Path,
    time::{Duration, Instant},
};

use undust_core::{
    WalkOptions, Walker,
    walk::{TreeSize, tree_size},
};

const FOLDERS: usize = 5_000;
const FILES_PER_FOLDER: usize = 20;
const RUNS: usize = 7;

/// 100,000 files of 0 to 12 kB, up to 4 levels deep, 1 in 50 a hard link.
fn make_tree(root: &Path) {
    let mut dirs = vec![root.to_path_buf()];
    for i in 0..FOLDERS {
        // Ten folders in each one, level by level.
        let dir = dirs[i / 10].join(format!("folder-{i}"));
        fs::create_dir(&dir).unwrap();
        for j in 0..FILES_PER_FOLDER {
            let file = dir.join(format!("some-file-{j}.dat"));
            if j == 0 && i % 5 != 0 {
                fs::write(&file, "").unwrap();
            } else if j == 1 {
                fs::hard_link(dir.join("some-file-0.dat"), &file).unwrap();
            } else {
                fs::write(&file, vec![b'x'; (i * 31 + j * 977) % 12_000]).unwrap();
            }
        }
        dirs.push(dir);
    }
}

/// Median time, after one run to fill the caches.
fn time(root: &Path, walker: Walker, threads: usize) -> (Duration, TreeSize) {
    let threads = NonZeroUsize::new(threads).unwrap();
    let options = WalkOptions { walker, threads, ..WalkOptions::default() };
    let size = tree_size(root, &options).unwrap();
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            tree_size(root, &options).unwrap();
            start.elapsed()
        })
        .collect();
    times.sort();
    (times[RUNS / 2], size)
}

fn main() {
    // Cargo adds `--bench`.
    let folder = env::args().skip(1).find(|arg| !arg.starts_with("--"));
    let tmp;
    let root = match &folder {
        Some(folder) => Path::new(folder),
        None => {
            tmp = tempfile::tempdir().unwrap();
            make_tree(tmp.path());
            tmp.path()
        }
    };

    let default = WalkOptions::default().threads.get();
    println!("{} on {}, {} threads by default", env::consts::ARCH, env::consts::OS, default);
    println!("median of {RUNS} runs with warm caches\n");
    println!("| Walker | Threads | Time | Files and folders per second |");
    println!("|---|---:|---:|---:|");
    let mut threads = vec![1, 2, 4, 8, default];
    threads.sort_unstable();
    threads.dedup();
    let mut last: Option<TreeSize> = None;
    // Elsewhere both are the same.
    let walkers = if cfg!(target_os = "macos") {
        &[Walker::Portable, Walker::Fast][..]
    } else {
        &[Walker::Portable]
    };
    for &walker in walkers {
        for &threads in &threads {
            let (time, size) = time(root, walker, threads);
            let rate = (size.files + size.folders) as f64 / time.as_secs_f64();
            println!("| {walker:?} | {threads} | {:.1} ms | {rate:.0} |", time.as_secs_f64() * 1e3);
            if let Some(last) = last.filter(|last| *last != size) {
                // A real folder may change in between.
                assert!(folder.is_some(), "the walkers disagree: {last:?} and {size:?}");
                eprintln!("the folder changed, or the walkers disagree: {last:?} and {size:?}");
            }
            last = Some(size);
        }
    }
    if let Some(size) = last {
        println!(
            "\n{} files, {} folders, {} bytes logical, {} allocated, {} reclaimable, {} gaps",
            size.files,
            size.folders,
            size.logical,
            size.allocated,
            size.reclaimable,
            size.gaps.len()
        );
    }
}
