//! Embeds `rules/catalog/*.yaml` so the CLI and the app ship with the catalog
//! they were tested against.
#![allow(clippy::disallowed_methods)]

use std::{env, fmt::Write as _, fs, path::PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let catalog = manifest.join("../../rules/catalog");
    println!("cargo:rerun-if-changed={}", catalog.display());

    let mut files: Vec<PathBuf> = fs::read_dir(&catalog)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", catalog.display()))
        .map(|entry| entry.expect("readable catalog entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect();
    files.sort();

    let mut out = String::from("&[\n");
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        let file = file.canonicalize().expect("catalog file exists");
        let name = file.file_name().expect("has a name").to_string_lossy().into_owned();
        writeln!(out, "    ({name:?}, include_str!({file:?})),").expect("write to string");
    }
    out.push_str("]\n");

    let dest = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo")).join("catalog.rs");
    fs::write(dest, out).expect("write embedded catalog");
}
