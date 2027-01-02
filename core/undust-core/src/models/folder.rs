//! Models that are folders of their own, as LM Studio and Hugging Face keep them.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use super::{HUGGING_FACE, LM_STUDIO, ModelKind};
use crate::{measure::list, scan::unix_ms};

/// Where newer clients of Hugging Face keep files for all downloads, next to those.
/// <https://huggingface.co/docs/huggingface_hub/guides/manage-cache>
const SHARED: &str = "blobs";

/// What the user calls the model in this folder.
pub(super) fn name(rule_id: &str, folder: &Path) -> (ModelKind, String) {
    let part = |path: Option<&Path>| {
        path.and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned()
    };
    let own = part(Some(folder));
    match rule_id {
        // models--someone--model. Names cannot contain "--" themselves.
        HUGGING_FACE => {
            for (start, kind) in [
                ("models--", ModelKind::Model),
                ("datasets--", ModelKind::Dataset),
                ("spaces--", ModelKind::Space),
            ] {
                if let Some(rest) = own.strip_prefix(start) {
                    return (kind, rest.replace("--", "/"));
                }
            }
            (ModelKind::Model, own)
        }
        LM_STUDIO => (ModelKind::Model, format!("{}/{own}", part(folder.parent()))),
        _ => (ModelKind::Model, own),
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Largest {
    bytes: u64,
    /// Only if that was after the last change: a new file has a time too.
    pub opened_unix_ms: Option<u64>,
    pub changed_unix_ms: Option<u64>,
}

impl Largest {
    pub fn of(file: &Path) -> Option<Self> {
        let meta = fs::symlink_metadata(file).ok().filter(fs::Metadata::is_file)?;
        let changed = meta.modified().ok();
        let opened = meta.accessed().ok().filter(|&opened| changed.is_none_or(|c| opened > c));
        Some(Self {
            bytes: meta.len(),
            opened_unix_ms: opened.and_then(unix_ms),
            changed_unix_ms: changed.and_then(unix_ms),
        })
    }
}

/// The largest of these files and those in `folder`. That is where the weights are, and
/// they are only read to run the model. Small files are read just to list it.
pub(super) fn largest(folder: Option<&Path>, files: Vec<PathBuf>) -> Option<Largest> {
    let mut largest = files.iter().filter_map(|file| Largest::of(file)).max_by_key(|f| f.bytes);
    let mut stack: Vec<PathBuf> = folder.map(Path::to_path_buf).into_iter().collect();
    while let Some(dir) = stack.pop() {
        // What cannot be read is reported by the scan.
        for path in list(&dir).unwrap_or_default() {
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() => stack.push(path),
                Ok(meta) if meta.is_file() && largest.is_none_or(|l| meta.len() > l.bytes) => {
                    largest = Largest::of(&path).or(largest);
                }
                _ => {}
            }
        }
    }
    largest
}

/// The shared files of a Hugging Face cache, with the downloads that link to each.
/// `None` if that is not certain. Then every one of them has to stay.
pub(super) fn shared_files(cache: &Path) -> Option<BTreeMap<PathBuf, BTreeSet<PathBuf>>> {
    let shared = cache.join(SHARED);
    let mut users: BTreeMap<PathBuf, BTreeSet<PathBuf>> = BTreeMap::new();
    match fs::symlink_metadata(&shared) {
        Ok(meta) if meta.is_dir() => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(users),
        _ => return None,
    }
    let real = fs::canonicalize(&shared).ok()?;
    for download in list(cache).ok()? {
        if download == shared {
            continue;
        }
        let mut stack = vec![download.clone()];
        while let Some(path) = stack.pop() {
            let meta = fs::symlink_metadata(&path).ok()?;
            if meta.is_dir() {
                stack.extend(list(&path).ok()?);
            } else if meta.is_symlink() {
                let target = match fs::canonicalize(&path) {
                    Ok(target) => target,
                    // The file was removed. Then nobody can use it.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(_) => return None,
                };
                // A download that was moved elsewhere cannot be searched.
                if target.is_dir() {
                    return None;
                }
                let Ok(inside) = target.strip_prefix(&real) else { continue };
                if !is_shared_name(inside) {
                    return None;
                }
                users.entry(shared.join(inside)).or_default().insert(download.clone());
            }
        }
    }
    Some(users)
}

/// `<prefix>/<checksum>`.
fn is_shared_name(path: &Path) -> bool {
    let parts: Option<Vec<&str>> = path.iter().map(|part| part.to_str()).collect();
    let is_hex = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit());
    matches!(parts.as_deref(), Some([prefix, sum]) if is_hex(prefix) && is_hex(sum) && sum.len() >= 32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_have_readable_names() {
        for (rule, path, expected) in [
            (HUGGING_FACE, "/h/models--org--Tiny-1.0", (ModelKind::Model, "org/Tiny-1.0")),
            (HUGGING_FACE, "/h/models--gpt2", (ModelKind::Model, "gpt2")),
            (HUGGING_FACE, "/h/datasets--org--words", (ModelKind::Dataset, "org/words")),
            (HUGGING_FACE, "/h/spaces--org--demo", (ModelKind::Space, "org/demo")),
            (LM_STUDIO, "/m/org/Example-GGUF", (ModelKind::Model, "org/Example-GGUF")),
            ("other.models", "/m/org/x", (ModelKind::Model, "x")),
        ] {
            let (kind, text) = name(rule, Path::new(path));
            assert_eq!((kind, text.as_str()), expected);
        }
    }

    #[test]
    fn only_checksums_are_shared_files() {
        let sum = "0123456789abcdef0123456789abcdef";
        assert!(is_shared_name(Path::new(&format!("01/{sum}"))));
        for wrong in ["", sum, "01/short", &format!("01/{sum}.refs"), &format!("a/b/{sum}")] {
            assert!(!is_shared_name(Path::new(wrong)), "{wrong}");
        }
    }
}
