//! Embeds `rules/catalog/*.yaml` and `rules/yara/*.yar` so the CLI and the app ship
//! with the rules they were tested against.
#![allow(clippy::disallowed_methods)]

use std::{
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

/// Must be the same as in `malware/rules.rs`.
const YARA_KEY: u8 = 0x5a;

fn main() {
    let rules =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo")).join("../../rules");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo"));

    let mut catalog = String::from("&[\n");
    for (name, file) in files(&rules.join("catalog"), "yaml") {
        writeln!(catalog, "    ({name:?}, include_str!({file:?})),").expect("write to string");
    }
    catalog.push_str("]\n");
    fs::write(out.join("catalog.rs"), catalog).expect("write embedded catalog");

    // The rules contain the very texts they look for. As plain text they would make
    // every scanner, Undust included, suspicious of Undust.
    let mut yara = String::from("&[\n");
    for (name, file) in files(&rules.join("yara"), "yar") {
        let mut bytes = fs::read(&file).expect("readable YARA rules");
        bytes.iter_mut().for_each(|byte| *byte ^= YARA_KEY);
        fs::write(out.join(format!("{name}.masked")), bytes).expect("write masked rules");
        writeln!(
            yara,
            "    ({name:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{name}.masked\"))),"
        )
        .expect("write to string");
    }
    yara.push_str("]\n");
    fs::write(out.join("yara.rs"), yara).expect("write embedded YARA rules");
}

/// Name and full path of each file with this extension, sorted.
fn files(folder: &Path, extension: &str) -> Vec<(String, PathBuf)> {
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut files: Vec<PathBuf> = fs::read_dir(folder)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", folder.display()))
        .map(|entry| entry.expect("readable entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == extension))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|file| {
            println!("cargo:rerun-if-changed={}", file.display());
            let file = file.canonicalize().expect("the file exists");
            let name = file.file_name().expect("has a name").to_string_lossy().into_owned();
            (name, file)
        })
        .collect()
}
