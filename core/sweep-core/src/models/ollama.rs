//! Ollama's lists of models: which files each of them consists of. Read only to show
//! sizes; what goes is up to `ollama rm`.
//!
//! `manifests/<host>/<namespace>/<model>/<tag>` is a JSON file that names files in
//! `blobs`. Newer versions also have `manifests-v2`, where that is a link to a blob,
//! and lists that name other lists.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;
use serde::Deserialize;

use crate::measure::list;

/// Newer versions look into the first one first.
const LISTS: [&str; 2] = ["manifests-v2", "manifests"];
pub(super) const BLOBS: &str = "blobs";

/// Both are names of the same place.
const PUBLIC_HOSTS: [&str; 2] = ["registry.ollama.ai", "ollama.com"];

/// Real ones have a few kB.
const MAX_LIST: u64 = 4 * 1024 * 1024;

/// A checksum, as a list or a file name has it. Nothing else may become a path.
static DIGEST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^sha256[:-]([0-9a-fA-F]{64})$").expect("valid regex"));

/// Names of files in `blobs`.
pub(super) type Blobs = BTreeSet<String>;

pub(super) struct Entry {
    /// The list, for showing it.
    pub path: PathBuf,
    /// `None` if the list cannot be read or understood.
    pub blobs: Option<Blobs>,
}

#[derive(Default)]
pub(super) struct Lists {
    /// By name, as Ollama shows it.
    pub models: BTreeMap<String, Entry>,
    /// What could not be looked into. Then it is not certain which files are shared.
    pub gaps: Vec<PathBuf>,
}

impl Lists {
    pub fn read(store: &Path) -> Self {
        let mut lists = Self::default();
        for root in LISTS {
            let mut level = vec![(store.join(root), Vec::<String>::new())];
            // The host, the namespace, the model and the tag.
            for _ in 0..4 {
                for (dir, names) in std::mem::take(&mut level) {
                    lists.open(&dir, &names, &mut level);
                }
            }
            for (path, names) in level {
                let [host, namespace, model, tag] = names.as_slice() else { continue };
                let name = name(host, namespace, model, tag);
                let blobs = read_entry(store, &path);
                if blobs.is_none() {
                    lists.gaps.push(path.clone());
                }
                lists.models.entry(name).or_insert(Entry { path, blobs });
            }
        }
        lists
    }

    fn open(&mut self, dir: &Path, names: &[String], next: &mut Vec<(PathBuf, Vec<String>)>) {
        let children = match fs::symlink_metadata(dir) {
            Ok(meta) if meta.is_dir() => list(dir),
            // Files such as .DS_Store. Ollama ignores them too.
            Ok(meta) if !meta.is_symlink() => return,
            Ok(_) => Err(io::ErrorKind::NotADirectory.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(e) => Err(e),
        };
        let Ok(children) = children else {
            self.gaps.push(dir.into());
            return;
        };
        for child in children {
            match child.file_name().and_then(|name| name.to_str()).map(String::from) {
                Some(name) if name.starts_with('.') => {}
                Some(name) => next.push((child, [names, &[name]].concat())),
                None => self.gaps.push(child),
            }
        }
    }
}

/// The short form that `ollama list` shows.
fn name(host: &str, namespace: &str, model: &str, tag: &str) -> String {
    // A file name cannot have a port in it.
    let host = host.replace("%3A", ":").replace("%3a", ":");
    if !PUBLIC_HOSTS.iter().any(|public| host.eq_ignore_ascii_case(public)) {
        format!("{host}/{namespace}/{model}:{tag}")
    } else if namespace.eq_ignore_ascii_case("library") {
        format!("{model}:{tag}")
    } else {
        format!("{namespace}/{model}:{tag}")
    }
}

/// The name of the file for a checksum.
pub(super) fn blob_name(digest: &str) -> Option<String> {
    let sum = DIGEST.captures(digest)?.get(1)?.as_str().to_ascii_lowercase();
    Some(format!("sha256-{sum}"))
}

/// Unknown fields are fine: newer versions add some.
#[derive(Deserialize)]
struct Manifest {
    digest: Option<String>,
    config: Option<Layer>,
    layers: Option<Vec<Layer>>,
    manifests: Option<Vec<Manifest>>,
}

#[derive(Deserialize)]
struct Layer {
    digest: Option<String>,
}

fn read_entry(store: &Path, path: &Path) -> Option<Blobs> {
    let mut blobs = Blobs::new();
    let meta = fs::symlink_metadata(path).ok()?;
    let manifest = if meta.is_symlink() {
        let target = fs::read_link(path).ok()?;
        let blob = blob_name(target.file_name()?.to_str()?)?;
        let manifest = read(&store.join(BLOBS).join(&blob))?;
        blobs.insert(blob);
        manifest
    } else {
        read(path)?
    };
    collect(&manifest, &mut blobs)?;
    for child in manifest.manifests.iter().flatten() {
        collect(child, &mut blobs)?;
        // It is either all here, or only the name of another list.
        let Some(digest) = child.digest.as_deref().filter(|digest| !digest.is_empty()) else {
            continue;
        };
        let blob = blob_name(digest)?;
        let list = store.join(BLOBS).join(&blob);
        // Ollama downloads only the variant that fits this Mac.
        if child.layers.is_none() && list.symlink_metadata().is_ok() {
            collect(&read(&list)?, &mut blobs)?;
        }
        blobs.insert(blob);
    }
    Some(blobs)
}

fn collect(manifest: &Manifest, blobs: &mut Blobs) -> Option<()> {
    let layers = manifest.layers.iter().flatten().chain(&manifest.config);
    for digest in layers.filter_map(|layer| layer.digest.as_deref()) {
        if !digest.is_empty() {
            blobs.insert(blob_name(digest)?);
        }
    }
    Some(())
}

fn read(path: &Path) -> Option<Manifest> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_LIST {
        return None;
    }
    let mut text = Vec::new();
    File::open(path).ok()?.take(MAX_LIST).read_to_end(&mut text).ok()?;
    serde_json::from_slice(&text).ok()
}

/// The file that `ollama show --modelfile` names as the model. Later lines are text of
/// the model's author.
pub(super) fn model_file(modelfile: &str) -> Option<PathBuf> {
    let mut lines = modelfile.lines().map(str::trim);
    let first = lines.find(|line| !line.is_empty() && !line.starts_with('#'))?;
    let path = PathBuf::from(first.strip_prefix("FROM ")?.trim());
    path.is_absolute().then_some(path)
}

/// Whether `ollama ps` lists the model.
pub(super) fn is_loaded(output: &str, name: &str) -> bool {
    let names = output.lines().filter_map(|line| line.split_whitespace().next());
    names.into_iter().any(|loaded| loaded.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_short_like_in_ollama() {
        for (path, expected) in [
            (["registry.ollama.ai", "library", "llama3.2", "latest"], "llama3.2:latest"),
            (["ollama.com", "library", "llama3.2", "1b"], "llama3.2:1b"),
            (["registry.ollama.ai", "someone", "x", "latest"], "someone/x:latest"),
            (["hf.co", "org", "x-GGUF", "Q4"], "hf.co/org/x-GGUF:Q4"),
            (["localhost%3A5000", "library", "x", "1"], "localhost:5000/library/x:1"),
        ] {
            let [host, namespace, model, tag] = path;
            assert_eq!(name(host, namespace, model, tag), expected);
        }
    }

    #[test]
    fn only_a_checksum_becomes_a_file_name() {
        let sum = "Ab".repeat(32);
        let expected = Some(format!("sha256-{}", "ab".repeat(32)));
        assert_eq!(blob_name(&format!("sha256:{sum}")), expected);
        assert_eq!(blob_name(&format!("sha256-{sum}")), expected);
        for wrong in ["", "sha256:abc", "../../../etc/passwd", &sum, &format!("sha256:{sum}/..")] {
            assert_eq!(blob_name(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn answers_of_ollama_are_understood() {
        let shown =
            "# Modelfile generated by \"ollama show\"\n# FROM x:latest\n\nFROM /m/blobs/a\n";
        assert_eq!(model_file(shown), Some("/m/blobs/a".into()));
        for unclear in ["", "# FROM /x", "FROM x:latest", "TEMPLATE \"\"\"\nFROM /x\n\"\"\""] {
            assert_eq!(model_file(unclear), None, "{unclear}");
        }
        let loaded = "NAME           ID    SIZE\nllama3.2:latest    a80c    2 GB\n";
        assert!(is_loaded(loaded, "llama3.2:latest"));
        assert!(!is_loaded(loaded, "llama3.2:1b") && !is_loaded("", "x:latest"));
    }
}
