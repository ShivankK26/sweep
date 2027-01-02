//! \`undust update\`: puts the newest release of Undust in the place of the program that runs.
//!
//! * It goes online only when the user runs \`undust update\`, and only through \`network.rs\`.
//!   GitHub learns that some copy of Undust asked for its list of releases, not which version.
//! * Test builds (prereleases) count only if the user asks for them. An older version never
//!   replaces a newer one.
//! * Only what the release workflow publishes is used: the archive of a release and its SHA-256,
//!   from the address of its tag. The archive has to match that checksum.
//! * A copy that Homebrew installed is left to Homebrew, so this never decides.
//! * The new program goes next to the old one, starts once with \`--version\`, and then takes its
//!   place in one rename. Whoever starts \`undust\` gets the old or the new one, never a part.
//!   The path guard has to admit the place, as for everything else Undust changes.

use std::{
    cmp::Ordering,
    fmt,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

use flate2::read::GzDecoder;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{
    DenyReason, PathGuard, Tools,
    disk::NewProgram,
    network::{Fetch, FetchError},
};

/// Where Undust is published.
pub const REPOSITORY: &str = "ShivankK26/undust";
/// The archive of each release, see \`.github/workflows/release.yml\`.
pub const ASSET: &str = "undust-macos-universal.tar.gz";
const RELEASES: &str = "https://api.github.com/repos/ShivankK26/undust/releases?per_page=100";

/// GitHub's list of releases includes their notes.
const MAX_LIST: u64 = 16 << 20;
const MAX_CHECKSUM: u64 = 4 << 10;
/// About 25 MB today.
const MAX_ARCHIVE: u64 = 256 << 20;
/// About 75 MB today.
const MAX_PROGRAM: u64 = 512 << 20;
/// What the new copy is called until it takes the place of the old one.
pub(crate) const NEW_COPY_PREFIX: &str = ".undust-update-";

/// What a test build calls itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Alpha,
    Beta,
    Rc,
}

/// A version as the tags of Undust have it: \`0.1.0\`, \`0.1.0-alpha.5\`, \`0.1.0-rc\`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseVersion {
    numbers: [u64; 3],
    pre: Option<(Stage, u64)>,
}

impl ReleaseVersion {
    /// Takes the same as the release workflow, with or without the \`v\` of a tag.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.strip_prefix('v').unwrap_or(text);
        let (numbers, pre) = match text.split_once('-') {
            Some((numbers, pre)) => (numbers, Some(pre)),
            None => (text, None),
        };
        let number = |part: &str| {
            (!part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse::<u64>().ok())
                .flatten()
        };
        let parts: Vec<u64> = numbers.split('.').map(number).collect::<Option<_>>()?;
        let numbers: [u64; 3] = parts.try_into().ok()?;
        let pre = match pre {
            None => None,
            Some(pre) => {
                let (stage, n) = match pre.split_once('.') {
                    Some((stage, n)) => (stage, number(n)?),
                    None => (pre, 0),
                };
                let stage = match stage {
                    "alpha" => Stage::Alpha,
                    "beta" => Stage::Beta,
                    "rc" => Stage::Rc,
                    _ => return None,
                };
                Some((stage, n))
            }
        };
        Some(Self { numbers, pre })
    }

    /// A test build, such as \`0.1.0-alpha.5\`.
    pub fn is_pre(&self) -> bool {
        self.pre.is_some()
    }
}

impl Ord for ReleaseVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        self.numbers.cmp(&other.numbers).then_with(|| match (self.pre, other.pre) {
            (None, None) => Ordering::Equal,
            // \`0.1.0\` comes after all its test builds.
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => a.cmp(&b),
        })
    }
}

impl PartialOrd for ReleaseVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for ReleaseVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.numbers;
        write!(f, "{major}.{minor}.{patch}")?;
        match self.pre {
            None => Ok(()),
            Some((stage, n)) => {
                let stage = match stage {
                    Stage::Alpha => "alpha",
                    Stage::Beta => "beta",
                    Stage::Rc => "rc",
                };
                write!(f, "-{stage}.{n}")
            }
        }
    }
}

/// One release on GitHub that has an archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Such as \`v0.1.0-alpha.5\`. Only letters, digits, dots and dashes, as the version allows.
    pub tag: String,
    pub version: ReleaseVersion,
    /// Marked as a prerelease on GitHub, or a test build by its version.
    pub prerelease: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("could not ask GitHub for its releases: {0}")]
    Offline(FetchError),
    #[error(
        "GitHub answers only 60 questions an hour from one internet address without a login, and \
         this one is used up. Try again in an hour"
    )]
    TooManyQuestions,
    #[error("GitHub's list of releases is not what Undust expects: {0}")]
    List(String),
    #[error("could not download {0}: {1}")]
    Download(String, FetchError),
    #[error("{0} does not hold a SHA-256")]
    NoChecksum(String),
    #[error("the download does not match its checksum: it should be {expected} and is {found}")]
    ChecksumWrong { expected: String, found: String },
    #[error("the download holds no program called 'undust'")]
    NoProgram,
    #[error("the download is not a program for macOS")]
    NotForMac,
    #[error("{0} may not be replaced: {1}")]
    Refused(PathBuf, DenyReason),
    #[error("{0} is not an ordinary file")]
    NotAFile(PathBuf),
    #[error("the new version does not start: {0}")]
    DoesNotStart(String),
    #[error("{0}")]
    Disk(#[from] io::Error),
}

#[derive(Deserialize)]
struct Listed {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ListedAsset>,
}

#[derive(Deserialize)]
struct ListedAsset {
    name: String,
}

/// The newest release that has an archive and its checksum. Test builds only if \`pre\`.
pub fn newest(fetch: &dyn Fetch, pre: bool) -> Result<Option<Release>, UpdateError> {
    let list = fetch.get(RELEASES, MAX_LIST).map_err(|e| match e {
        FetchError::Status(403 | 429) => UpdateError::TooManyQuestions,
        e => UpdateError::Offline(e),
    })?;
    let listed: Vec<Listed> =
        serde_json::from_slice(&list).map_err(|e| UpdateError::List(e.to_string()))?;
    let checksum = format!("{ASSET}.sha256");
    Ok(listed
        .into_iter()
        .filter(|release| !release.draft)
        .filter(|release| {
            let has = |name: &str| release.assets.iter().any(|asset| asset.name == name);
            has(ASSET) && has(&checksum)
        })
        .filter_map(|release| {
            let version = ReleaseVersion::parse(&release.tag_name)?;
            let tag_is_plain = release.tag_name.starts_with('v')
                && release
                    .tag_name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b));
            let prerelease = release.prerelease || version.is_pre();
            (tag_is_plain && (pre || !prerelease)).then_some(Release {
                tag: release.tag_name,
                version,
                prerelease,
            })
        })
        .max_by(|a, b| a.version.cmp(&b.version)))
}

/// Whether Homebrew installed the program at \`exe\`, a path without links. Homebrew keeps
/// each version in \`Cellar/undust/<version>\` and links to it.
pub fn installed_by_homebrew(exe: &Path) -> bool {
    let names: Vec<String> = exe
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    names.windows(2).any(|pair| pair[0] == "cellar" && pair[1] == "undust")
}

/// A checked program, ready to be installed.
pub struct Download {
    pub program: Vec<u8>,
    /// Of the archive, as the release says and as it was found.
    pub sha256: String,
}

/// Downloads the archive of \`release\` and its checksum, compares them, and takes the program
/// out. Changes nothing.
pub fn download(fetch: &dyn Fetch, release: &Release) -> Result<Download, UpdateError> {
    let base = format!("https://github.com/{REPOSITORY}/releases/download/{}", release.tag);
    let checksum_url = format!("{base}/{ASSET}.sha256");
    let sums = fetch
        .get(&checksum_url, MAX_CHECKSUM)
        .map_err(|e| UpdateError::Download(format!("{ASSET}.sha256"), e))?;
    // Only the checksum is used, so the file cannot name another file.
    let expected = String::from_utf8_lossy(&sums)
        .split_whitespace()
        .next()
        .map(str::to_ascii_lowercase)
        .filter(|sum| sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| UpdateError::NoChecksum(format!("{ASSET}.sha256")))?;
    let archive = fetch
        .get(&format!("{base}/{ASSET}"), MAX_ARCHIVE)
        .map_err(|e| UpdateError::Download(ASSET.into(), e))?;
    let found = hex(&Sha256::digest(&archive));
    if found != expected {
        return Err(UpdateError::ChecksumWrong { expected, found });
    }
    let program = program_in(&archive)?;
    if !is_mach_o(&program) {
        return Err(UpdateError::NotForMac);
    }
    Ok(Download { program, sha256: found })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A program for both kinds of Mac starts with the mark of a universal file, one for one
/// kind with that of a 64-bit Mach-O file.
fn is_mach_o(program: &[u8]) -> bool {
    matches!(program.get(..4), Some([0xca, 0xfe, 0xba, 0xbe] | [0xcf, 0xfa, 0xed, 0xfe]))
}

/// The file \`undust\` in a gzipped tar archive. Only an ordinary file counts, not a link.
fn program_in(archive: &[u8]) -> Result<Vec<u8>, UpdateError> {
    let mut tar = GzDecoder::new(archive);
    let mut next_name: Option<String> = None;
    loop {
        let mut header = [0u8; 512];
        tar.read_exact(&mut header).map_err(|_| UpdateError::NoProgram)?;
        if header.iter().all(|&b| b == 0) {
            return Err(UpdateError::NoProgram);
        }
        let size = octal(&header[124..136]).ok_or(UpdateError::NoProgram)?;
        let text = |field: &[u8]| {
            let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
            String::from_utf8_lossy(&field[..end]).into_owned()
        };
        let mut name = text(&header[..100]);
        if &header[257..262] == b"ustar" {
            let prefix = text(&header[345..500]);
            if !prefix.is_empty() {
                name = format!("{prefix}/{name}");
            }
        }
        let name = next_name.take().unwrap_or(name);
        let padded = size.div_ceil(512) * 512;
        match header[156] {
            // Extended headers of the entry that follows: a long name, or more about it.
            b'x' | b'L' => {
                if size > MAX_CHECKSUM * 16 {
                    return Err(UpdateError::NoProgram);
                }
                let mut data =
                    vec![0; usize::try_from(padded).map_err(|_| UpdateError::NoProgram)?];
                tar.read_exact(&mut data).map_err(|_| UpdateError::NoProgram)?;
                data.truncate(size as usize);
                next_name = if header[156] == b'L' { Some(text(&data)) } else { pax_path(&data) };
            }
            b'0' | 0 if name.trim_start_matches("./") == "undust" => {
                if size > MAX_PROGRAM {
                    return Err(UpdateError::NoProgram);
                }
                let mut program = vec![0; size as usize];
                tar.read_exact(&mut program).map_err(|_| UpdateError::NoProgram)?;
                return Ok(program);
            }
            _ if name.trim_start_matches("./") == "undust" => return Err(UpdateError::NoProgram),
            _ => {
                io::copy(&mut (&mut tar).take(padded), &mut io::sink())
                    .map_err(|_| UpdateError::NoProgram)?;
            }
        }
    }
}

fn octal(field: &[u8]) -> Option<u64> {
    let digits: Vec<u8> = field.iter().copied().filter(|&b| b != 0 && b != b' ').collect();
    if digits.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(std::str::from_utf8(&digits).ok()?, 8).ok()
}

/// The \`path\` record of a pax header: lines of \`<length> path=<name>\`.
fn pax_path(data: &[u8]) -> Option<String> {
    String::from_utf8_lossy(data).lines().find_map(|line| {
        let (_, record) = line.split_once(' ')?;
        record.strip_prefix("path=").map(String::from)
    })
}

/// Puts \`program\` in the place of \`exe\`, which must be the program that runs, a path without
/// links. The new copy has to say that it is \`undust <version>\` first.
pub fn install(
    exe: &Path,
    guard: &PathGuard,
    tools: &Tools,
    program: &[u8],
    version: &ReleaseVersion,
) -> Result<(), UpdateError> {
    guard.admit(exe).map_err(|why| UpdateError::Refused(exe.into(), why))?;
    let meta = std::fs::symlink_metadata(exe)?;
    if !meta.is_file() {
        return Err(UpdateError::NotAFile(exe.into()));
    }
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name().and_then(|name| name.to_str()))
    else {
        return Err(UpdateError::NotAFile(exe.into()));
    };
    let copy = format!("{NEW_COPY_PREFIX}{}", std::process::id());
    // Removed again unless it took the place of the old one.
    let new = NewProgram::write(dir, &copy, program)?;
    let started = tools.ask_new_undust(&dir.join(&copy)).map_err(UpdateError::DoesNotStart)?;
    if let Some(problem) = started.problem {
        return Err(UpdateError::DoesNotStart(problem));
    }
    let said = started.stdout.trim();
    if said != format!("undust {version}") {
        return Err(UpdateError::DoesNotStart(format!("it says '{said}', not 'undust {version}'")));
    }
    new.replace(name)?;
    Ok(())
}

#[cfg(test)]
mod tests;
