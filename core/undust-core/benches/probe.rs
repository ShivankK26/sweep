//! How long it takes to find out what exists, with the whole built-in catalog.
//!
//! `cargo bench -p undust-core --bench probe` makes a home folder with everything from the
//! fixtures of the rules and 60,000 more files, and removes it afterwards.
//!
//! `cargo bench -p undust-core --bench probe -- <home>` looks at a real one, and only reads.
#![allow(clippy::disallowed_methods)]

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use undust_core::{Catalog, InUseProbe, OpenPath, ScanOptions, ScanReport, scan};

const RUNS: usize = 7;

struct Idle;

impl InUseProbe for Idle {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        Ok(Vec::new())
    }
}

fn add(home: &Path, file: &str, size: usize) {
    let path = home.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; size]).unwrap();
}

fn make_home(home: &Path) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules/fixtures");
    for entry in fs::read_dir(fixtures).unwrap() {
        let text = fs::read_to_string(entry.unwrap().path()).unwrap();
        let fixture: serde_json::Value = serde_yaml_ng::from_str(&text).unwrap();
        for file in fixture["files"].as_array().unwrap() {
            add(home, file["path"].as_str().unwrap(), 1000);
        }
    }
    for app in 0..500 {
        for file in 0..40 {
            let name = format!("com.example.app{app}/{}/{file}", file % 8);
            add(home, &format!("Library/Containers/{name}"), 500);
            add(home, &format!("Library/Caches/{name}"), 500);
            add(home, &format!("Library/Developer/Xcode/DerivedData/{name}"), 500);
        }
    }
}

/// Median time, after one run to fill the caches.
fn time(root: &Path, unknown_min_bytes: Option<u64>) -> (Duration, ScanReport) {
    let catalog = Catalog::embedded().unwrap();
    let run = || {
        let options = ScanOptions { unknown_min_bytes, ..ScanOptions::new(root) };
        let start = Instant::now();
        let report = scan(&catalog, &options, &Idle).unwrap();
        (start.elapsed(), report)
    };
    let (_, report) = run();
    let mut times: Vec<Duration> = (0..RUNS).map(|_| run().0).collect();
    times.sort();
    (times[RUNS / 2], report)
}

fn main() {
    // Cargo adds `--bench`.
    let real = env::args().skip(1).find(|arg| !arg.starts_with("--")).map(PathBuf::from);
    let tmp = tempfile::tempdir().unwrap();
    let empty = tmp.path().join("empty");
    let full = tmp.path().join("full");
    let mut homes = Vec::new();
    if let Some(real) = &real {
        homes.push(("Your home folder", real));
    } else {
        fs::create_dir(&empty).unwrap();
        make_home(&full);
        homes.extend([("Empty home folder", &empty), ("Full home folder", &full)]);
    }
    println!("\nmedian of {RUNS} scans with warm caches\n");
    println!("| Home | Looking for | Time | Items | Files in them |");
    println!("|---|---|---:|---:|---:|");
    for (name, home) in homes {
        for (what, unknown) in [("rules", None), ("rules and unknown folders", Some(200_000_000))] {
            let (time, report) = time(home, unknown);
            let items = || report.findings.iter().flat_map(|finding| &finding.items);
            println!(
                "| {name} | {what} | {:.1} ms | {} | {} |",
                time.as_secs_f64() * 1e3,
                items().count(),
                items().map(|item| item.files).sum::<u64>()
            );
        }
    }
}
