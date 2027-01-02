//! What counts as a build artifact. The names started out as the list of Mole V1.42.0
//! (`lib/clean/purge_shared.sh`, MIT, see NOTICE). The files that have to be next to them
//! are stricter here.

use std::{io, path::Path};

use crate::{
    Tier,
    walk::{Entry, Folder, Kind as EntryKind, Lister, Walker, entry_at},
};

/// A folder that a build tool makes.
#[derive(Debug, PartialEq, Eq)]
pub struct Kind {
    /// Compared exactly. No tool writes `Build` for `build`.
    pub name: &'static str,
    /// One of these has to be next to it: it says which tool made the folder, and how to
    /// get it back. `*.x` means any name with that ending. Empty for the caches of Python
    /// tools, which are everywhere and whose names mean nothing else.
    pub markers: &'static [&'static str],
    /// People use this name for their own folders too. So it is an ordinary folder without
    /// a marker, and stays if git does not ignore it.
    pub is_generic: bool,
    /// One of these has to be in it. Otherwise it is an ordinary folder too.
    pub contents: &'static [&'static str],
    /// The tool keeps Git repositories in it. In every other kind, someone works on one.
    pub(super) has_checkouts: bool,
}

const JS: &[&str] = &["package.json"];
const GRADLE: &[&str] =
    &["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"];
const PYTHON: &[&str] =
    &["pyproject.toml", "requirements.txt", "setup.py", "setup.cfg", "Pipfile", "tox.ini"];
/// Python puts it into every environment.
const VENV: &[&str] = &["pyvenv.cfg"];
const XCODE: &[&str] = &["*.xcodeproj", "*.xcworkspace", "Package.swift", "Podfile"];
const DOTNET: &[&str] = &["*.csproj", "*.fsproj", "*.vbproj"];
const ZIG: &[&str] = &["build.zig"];

/// Any project whose tools write to `build`, `dist`, `out` or `coverage`.
const ANY: &[&str] = &[
    "package.json",
    "deno.json",
    "Cargo.toml",
    "go.mod",
    "pyproject.toml",
    "requirements.txt",
    "setup.py",
    "setup.cfg",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "Gemfile",
    "composer.json",
    "pubspec.yaml",
    "Package.swift",
    "Podfile",
    "CMakeLists.txt",
    "meson.build",
    "Makefile",
    "build.zig",
    "*.xcodeproj",
    "*.xcworkspace",
    "*.csproj",
    "*.fsproj",
    "*.vbproj",
];

/// These only say that several projects belong together.
const WORKSPACES: &[&str] =
    &["pnpm-workspace.yaml", "lerna.json", "nx.json", "rush.json", "turbo.json"];

const fn own(name: &'static str, markers: &'static [&'static str]) -> Kind {
    Kind { name, markers, is_generic: false, contents: &[], has_checkouts: false }
}

const fn generic(name: &'static str, markers: &'static [&'static str]) -> Kind {
    Kind { is_generic: true, ..own(name, markers) }
}

/// Everything that `undust purge` can move.
pub const KINDS: &[Kind] = &[
    own("node_modules", JS),
    own(".next", JS),
    own(".nuxt", JS),
    generic(".output", JS),
    own(".turbo", JS),
    own(".parcel-cache", JS),
    own(".svelte-kit", JS),
    own(".angular", JS),
    own(".astro", JS),
    own(".expo", JS),
    generic("target", &["Cargo.toml"]),
    generic("build", ANY),
    generic("dist", ANY),
    generic("out", ANY),
    generic("coverage", ANY),
    Kind { contents: VENV, ..own("venv", PYTHON) },
    Kind { contents: VENV, ..own(".venv", PYTHON) },
    own(".tox", PYTHON),
    own(".nox", &["noxfile.py", "pyproject.toml"]),
    own("__pycache__", &[]),
    own(".pytest_cache", &[]),
    own(".mypy_cache", &[]),
    own(".ruff_cache", &[]),
    own(".gradle", GRADLE),
    own(".cxx", GRADLE),
    own("Pods", &["Podfile"]),
    Kind { has_checkouts: true, ..own("DerivedData", XCODE) },
    Kind { has_checkouts: true, ..own(".build", &["Package.swift"]) },
    own(".dart_tool", &["pubspec.yaml"]),
    // Go, Ruby and many others keep code there that nothing brings back.
    Kind { contents: &["autoload.php"], ..generic("vendor", &["composer.json"]) },
    Kind { contents: &["Debug", "Release"], ..generic("bin", DOTNET) },
    generic("obj", DOTNET),
    own(".zig-cache", ZIG),
    own("zig-out", ZIG),
];

/// A folder that says itself that it is a cache, but not whose. People also use the file to
/// keep a folder out of their backups. So this is only shown.
pub const TAGGED: Kind = own("CACHEDIR.TAG", &[]);

/// See <https://bford.info/cachedir/>.
const SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

impl Kind {
    /// They come back, but that takes time and often a download.
    pub fn tier(&self) -> Tier {
        if *self == TAGGED { Tier::Personal } else { Tier::CheckFirst }
    }

    pub(super) fn named(name: &str) -> Option<&'static Self> {
        KINDS.iter().find(|kind| kind.name == name)
    }

    /// Whether the folder that contains an artifact of this kind has what it needs.
    pub(super) fn is_marked(&self, siblings: &[Entry]) -> bool {
        self.markers.is_empty() || has_any(siblings, self.markers)
    }

    /// Whether there is in it what has to be.
    pub(super) fn is_filled(&self, artifact: &Path) -> bool {
        self.contents.is_empty()
            || self.contents.iter().any(|name| artifact.join(name).symlink_metadata().is_ok())
    }
}

/// Whether one of the entries has one of these names. A link does not count.
fn has_any(entries: &[Entry], markers: &[&str]) -> bool {
    entries.iter().filter(|entry| entry.kind != EntryKind::Other).any(|entry| {
        let Some(name) = entry.name.to_str() else { return false };
        markers.iter().any(|marker| match marker.strip_prefix('*') {
            Some(ending) => name.len() > ending.len() && name.ends_with(ending),
            None => name == *marker && entry.kind == EntryKind::File,
        })
    })
}

/// What a folder says about the project it may be.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Signs {
    /// A tool or git works here.
    pub project: bool,
    /// Everything below certainly belongs to it.
    pub whole: bool,
}

impl Signs {
    pub fn of(entries: &[Entry]) -> Self {
        let whole =
            entries.iter().any(|entry| entry.name == ".git" && entry.kind != EntryKind::Other)
                || has_any(entries, WORKSPACES);
        let project = whole || has_any(entries, ANY) || has_any(entries, PYTHON);
        Self { project, whole }
    }
}

/// Whether this folder has a valid `CACHEDIR.TAG`.
pub(super) fn is_tagged(folder: &Path, entries: &[Entry]) -> bool {
    use std::io::Read;
    let is_there =
        entries.iter().any(|e| e.name == TAGGED.name && e.kind == EntryKind::File && !e.cloud_only);
    let mut start = [0; SIGNATURE.len()];
    is_there
        && crate::disk::open_file_to_read(&folder.join(TAGGED.name))
            .and_then(|mut file| file.read_exact(&mut start))
            .is_ok()
        && start == *SIGNATURE
}

/// What is directly in a folder, which must not be a link.
pub(super) fn list(folder: &Path) -> io::Result<Vec<Entry>> {
    let at = entry_at(folder)?;
    let folder = Folder { path: folder.into(), id: at.id, number: 0 };
    Ok(Lister::default().list(&folder, Walker::default())?.entries)
}
