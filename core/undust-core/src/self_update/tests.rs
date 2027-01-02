#![allow(clippy::disallowed_methods)]

use std::{collections::HashMap, fs, io::Write, os::unix::fs::PermissionsExt};

use flate2::{Compression, write::GzEncoder};

use super::*;

const MACH_O: &[u8] = &[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2];

fn v(text: &str) -> ReleaseVersion {
    ReleaseVersion::parse(text).unwrap_or_else(|| panic!("{text}"))
}

#[test]
fn versions_are_those_of_the_tags_and_test_builds_come_first() {
    let ordered = [
        "0.0.1",
        "v0.1.0-alpha",
        "0.1.0-alpha.1",
        "v0.1.0-alpha.5",
        "0.1.0-alpha.10",
        "0.1.0-beta.1",
        "0.1.0-rc",
        "0.1.0-rc.2",
        "v0.1.0",
        "0.1.1",
        "0.2.0",
        "1.0.0",
    ];
    for pair in ordered.windows(2) {
        assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
    }
    assert_eq!(v("v0.1.0-alpha.5").to_string(), "0.1.0-alpha.5");
    assert_eq!(v("0.1.0").to_string(), "0.1.0");
    assert!(v("0.1.0-rc.1").is_pre() && !v("0.1.0").is_pre());
    for bad in [
        "",
        "v",
        "0.1",
        "0.1.0.0",
        "0.1.x",
        "0.1.0-",
        "0.1.0-dev",
        "0.1.0-alpha.",
        "+1.0.0",
        "0.1.0-alpha.x",
        "0.1.0 ",
        "1234567890.0.0",
        "vv0.1.0",
    ] {
        assert!(ReleaseVersion::parse(bad).is_none(), "{bad:?}");
    }
}

#[derive(Default)]
struct Recorded(HashMap<String, Result<Vec<u8>, FetchError>>);

impl Recorded {
    fn with(mut self, url: &str, answer: impl Into<Vec<u8>>) -> Self {
        self.0.insert(url.into(), Ok(answer.into()));
        self
    }
}

impl Fetch for Recorded {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, FetchError> {
        let answer = self.0.get(url).cloned().unwrap_or(Err(FetchError::Status(404)))?;
        if answer.len() as u64 > max { Err(FetchError::TooLarge) } else { Ok(answer) }
    }
}

fn release(tag: &str, prerelease: bool, assets: &[&str]) -> serde_json::Value {
    let assets: Vec<_> = assets.iter().map(|name| serde_json::json!({ "name": name })).collect();
    serde_json::json!({ "tag_name": tag, "prerelease": prerelease, "draft": false, "assets": assets })
}

#[test]
fn the_newest_release_with_an_archive_wins_and_test_builds_only_if_asked() {
    let both = [ASSET, "undust-macos-universal.tar.gz.sha256"];
    let mut draft = release("v9.0.0", false, &both);
    draft["draft"] = true.into();
    let list = serde_json::json!([
        release("v0.1.0-alpha.5", true, &both),
        release("v0.1.0-alpha.10", true, &both),
        release("v0.0.9", false, &both),
        // Marked as a prerelease on GitHub only.
        release("v0.0.10", true, &both),
        release("v0.2.0", false, &[ASSET]),
        release("v0.3.0", false, &[]),
        release("0.4.0", false, &both),
        release("v0.5.0-dev", false, &both),
        release("v0.6.0/../x", false, &both),
        draft,
    ]);
    let github = Recorded::default().with(RELEASES, list.to_string());
    let stable = newest(&github, false).unwrap().unwrap();
    assert_eq!((stable.tag.as_str(), stable.prerelease), ("v0.0.9", false));
    let pre = newest(&github, true).unwrap().unwrap();
    assert_eq!((pre.tag.as_str(), pre.prerelease), ("v0.1.0-alpha.10", true));

    let only_tests = serde_json::json!([release("v0.1.0-alpha.5", true, &both)]).to_string();
    let github = Recorded::default().with(RELEASES, only_tests);
    assert_eq!(newest(&github, false).unwrap(), None);

    assert!(matches!(newest(&Recorded::default(), true), Err(UpdateError::Offline(_))));
    let mut limited = Recorded::default();
    limited.0.insert(RELEASES.into(), Err(FetchError::Status(403)));
    assert!(matches!(newest(&limited, true), Err(UpdateError::TooManyQuestions)));
    let github = Recorded::default().with(RELEASES, "{\"message\": \"rate limited\"}");
    assert!(matches!(newest(&github, true), Err(UpdateError::List(_))));
}

#[test]
fn a_copy_of_homebrew_is_found_by_its_cellar() {
    for path in [
        "/opt/homebrew/Cellar/undust/0.1.0/bin/undust",
        "/usr/local/Cellar/undust/0.1.0-alpha.5/bin/undust",
        "/home/linuxbrew/.linuxbrew/Cellar/undust/0.1.0/bin/undust",
    ] {
        assert!(installed_by_homebrew(Path::new(path)), "{path}");
    }
    for path in [
        "/Users/me/.local/bin/undust",
        "/usr/local/bin/undust",
        "/opt/homebrew/bin/undust",
        "/Users/me/Cellar/other/bin/undust",
    ] {
        assert!(!installed_by_homebrew(Path::new(path)), "{path}");
    }
}

/// One entry of a tar archive, as \`tar\` of macOS writes it.
fn entry(tar: &mut Vec<u8>, name: &str, kind: u8, data: &[u8]) {
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..107].copy_from_slice(b"0000755");
    header[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
    header[156] = kind;
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    tar.extend_from_slice(&header);
    tar.extend_from_slice(data);
    tar.resize(tar.len().div_ceil(512) * 512, 0);
}

fn archive(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
    let mut tar = Vec::new();
    for (name, kind, data) in entries {
        entry(&mut tar, name, *kind, data);
    }
    tar.resize(tar.len() + 1024, 0);
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(&tar).unwrap();
    gz.finish().unwrap()
}

fn published(archive: &[u8], sum: Option<String>) -> (Recorded, Release) {
    let base = format!("https://github.com/{REPOSITORY}/releases/download/v0.2.0");
    let sum = sum.unwrap_or_else(|| hex(&Sha256::digest(archive)));
    let github = Recorded::default()
        .with(&format!("{base}/{ASSET}"), archive)
        .with(&format!("{base}/{ASSET}.sha256"), format!("{sum}  {ASSET}\n"));
    (github, Release { tag: "v0.2.0".into(), version: v("0.2.0"), prerelease: false })
}

#[test]
fn a_download_counts_only_with_the_right_checksum_and_a_program_in_it() {
    let pax = b"30 path=undust\n20 SCHILY.dev=1\n";
    let good = archive(&[
        ("PaxHeader/x", b'x', pax),
        ("./undust", b'0', MACH_O),
        ("LICENSE", b'0', b"Apache"),
    ]);
    let (github, release) = published(&good, None);
    let download = download(&github, &release).unwrap();
    assert_eq!(download.program, MACH_O);
    assert_eq!(download.sha256, hex(&Sha256::digest(&good)));

    let later = archive(&[("LICENSE", b'0', &[7; 700]), ("undust", b'0', MACH_O)]);
    let (github, release) = published(&later, None);
    assert_eq!(super::download(&github, &release).unwrap().program, MACH_O);

    let (github, release) = published(&good, Some("0".repeat(64)));
    assert!(matches!(super::download(&github, &release), Err(UpdateError::ChecksumWrong { .. })));
    let (github, release) = published(&good, Some("not a checksum".into()));
    assert!(matches!(super::download(&github, &release), Err(UpdateError::NoChecksum(_))));

    for (bad, why) in [
        (archive(&[("LICENSE", b'0', b"Apache")]), "no program"),
        (archive(&[("undust", b'2', b"")]), "a link"),
        (archive(&[("bin/undust", b'0', MACH_O)]), "another place"),
        (b"not gzip at all".to_vec(), "not an archive"),
    ] {
        let (github, release) = published(&bad, None);
        assert!(matches!(super::download(&github, &release), Err(UpdateError::NoProgram)), "{why}");
    }
    let script = archive(&[("undust", b'0', b"#!/bin/sh\n")]);
    let (github, release) = published(&script, None);
    assert!(matches!(super::download(&github, &release), Err(UpdateError::NotForMac)));
}

struct Place {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    exe: PathBuf,
}

fn place(folder: &str) -> Place {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let exe = home.join(folder).join("undust");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, "old").unwrap();
    Place { _tmp: tmp, home, exe }
}

fn says(version: &str) -> Vec<u8> {
    format!("#!/bin/sh\necho 'undust {version}'\n").into_bytes()
}

fn leftovers(exe: &Path) -> Vec<String> {
    fs::read_dir(exe.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name != "undust")
        .collect()
}

#[test]
fn the_new_copy_takes_the_place_of_the_old_one_only_if_it_starts() {
    let at = place(".local/bin");
    let guard = PathGuard::for_home(&at.home).unwrap();
    let tools = Tools::in_dirs(&at.home, []);

    let wrong = install(&at.exe, &guard, &tools, &says("0.1.0"), &v("0.2.0")).unwrap_err();
    assert!(matches!(wrong, UpdateError::DoesNotStart(_)), "{wrong}");
    let broken = install(&at.exe, &guard, &tools, b"\x7fnot a program", &v("0.2.0")).unwrap_err();
    assert!(matches!(broken, UpdateError::DoesNotStart(_)), "{broken}");
    assert_eq!(fs::read_to_string(&at.exe).unwrap(), "old");
    assert_eq!(leftovers(&at.exe), Vec::<String>::new());

    install(&at.exe, &guard, &tools, &says("0.2.0"), &v("0.2.0")).unwrap();
    assert_eq!(fs::read(&at.exe).unwrap(), says("0.2.0"));
    assert_eq!(fs::metadata(&at.exe).unwrap().permissions().mode() & 0o777, 0o755);
    assert_eq!(leftovers(&at.exe), Vec::<String>::new());
}

#[test]
fn the_path_guard_decides_where_a_program_may_be_replaced() {
    let at = place("Documents");
    let guard = PathGuard::for_home(&at.home).unwrap();
    let tools = Tools::in_dirs(&at.home, []);
    let refused = install(&at.exe, &guard, &tools, &says("0.2.0"), &v("0.2.0")).unwrap_err();
    assert!(matches!(refused, UpdateError::Refused(..)), "{refused}");
    assert_eq!(fs::read_to_string(&at.exe).unwrap(), "old");

    let at = place("bin");
    let guard = PathGuard::for_home(&at.home).unwrap();
    let tools = Tools::in_dirs(&at.home, []);
    fs::remove_file(&at.exe).unwrap();
    fs::create_dir(&at.exe).unwrap();
    let folder = install(&at.exe, &guard, &tools, &says("0.2.0"), &v("0.2.0")).unwrap_err();
    assert!(matches!(folder, UpdateError::NotAFile(_)), "{folder}");

    let system = Path::new("/usr/bin/undust");
    let refused = install(system, &guard, &tools, &says("0.2.0"), &v("0.2.0")).unwrap_err();
    assert!(matches!(refused, UpdateError::Refused(..)), "{refused}");
}

#[test]
fn only_the_new_copy_can_be_asked_for_its_version() {
    let at = place("bin");
    let tools = Tools::in_dirs(&at.home, []);
    assert!(tools.ask_new_undust(&at.exe).is_err());
    assert!(tools.ask_new_undust(Path::new(".undust-update-1")).is_err(), "only a whole path");
}
