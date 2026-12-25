//! Extensions that run as part of macOS.

use std::path::{Path, PathBuf};

use plist::{Dictionary, Value};

use super::{
    Kind, ReasonCode, Scope,
    assess::Subject,
    list,
    plist::{MAX_CONFIG, ReadError, read},
};

/// Reads the list that `systemextensionsctl list` prints, without running it.
pub fn system(database: &Path) -> (Vec<Subject>, Result<(), ReadError>) {
    let value = match read(database, MAX_CONFIG) {
        Ok(value) => value,
        // Created with the first extension.
        Err(ReadError::Missing) => return (Vec::new(), Ok(())),
        Err(e) => return (Vec::new(), Err(e)),
    };
    let Some(list) =
        value.as_dictionary().and_then(|d| d.get("extensions")).and_then(Value::as_array)
    else {
        return (Vec::new(), Err(ReadError::Malformed("no list of extensions".into())));
    };
    let mut subjects = Vec::new();
    let mut skipped = 0;
    for extension in list {
        match extension.as_dictionary().and_then(system_extension) {
            Some(subject) => subjects.push(subject),
            None => skipped += 1,
        }
    }
    let result = match skipped {
        0 => Ok(()),
        n => Err(ReadError::Malformed(format!("{n} entries make no sense"))),
    };
    (subjects, result)
}

fn system_extension(extension: &Dictionary) -> Option<Subject> {
    let text = |key: &str| extension.get(key).and_then(Value::as_string);
    let mut subject =
        Subject::new(Kind::SystemExtension, Scope::AllUsers, text("identifier")?.to_string());
    let state = text("state")?;
    subject.enabled = Some(state == "activated_enabled");
    // Where macOS keeps its copy, or else the app it came with.
    let copy = extension
        .get("stagedBundleURL")
        .and_then(Value::as_dictionary)
        .and_then(|url| url.get("relative"))
        .and_then(Value::as_string)
        .and_then(super::btm::file_url)
        .filter(|path| path.exists());
    subject.program = copy
        .or_else(|| text("originPath").map(PathBuf::from))
        .map(|path| path.display().to_string());
    if subject.program.is_none() {
        subject.reasons.review(
            ReasonCode::NotChecked,
            "macOS does not say where this extension is, so Sweep could not check it.",
        );
    }
    Some(subject)
}

/// Lists the bundles in `/Library/Extensions`. macOS's own are elsewhere.
pub fn kernel(folder: &Path) -> (Vec<Subject>, Result<(), ReadError>) {
    let paths = match list(folder) {
        Ok(paths) => paths,
        Err(ReadError::Missing) => return (Vec::new(), Ok(())),
        Err(e) => return (Vec::new(), Err(e)),
    };
    let bundles = paths.into_iter().filter(|p| p.extension().is_some_and(|e| e == "kext"));
    let subjects = bundles
        .map(|path| {
            let identifier = read(&path.join("Contents/Info.plist"), MAX_CONFIG)
                .ok()
                .and_then(|info| {
                    Some(info.as_dictionary()?.get("CFBundleIdentifier")?.as_string()?.to_string())
                })
                .unwrap_or_else(|| {
                    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
                });
            let mut subject = Subject::new(Kind::KernelExtension, Scope::AllUsers, identifier);
            subject.program = Some(path.display().to_string());
            subject
        })
        .collect();
    (subjects, Ok(()))
}
