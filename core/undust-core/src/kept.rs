//! Places that Undust never cleans but that can be large: Messages, Mail, and what macOS
//! keeps for itself. The path guard refuses all of them, so no rule can offer one, and a
//! scan has no size for them. This shows what is there and what the user can do instead.
//!
//! Nothing here can be cleaned: a [`KeptPlace`] has ordinary paths, never a
//! [`crate::GuardedPath`]. Only sizes are read, no content.
//!
//! The list started as what Mole V1.42.0 (MIT, Copyright (c) 2025 tw93) cleans in these
//! places, from `lib/clean/user.sh` and `lib/clean/system.sh`.

use std::{
    cmp::Reverse,
    env, fs, io,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{
    FullDiskAccess, InUse, InUseProbe, Tier,
    access::{OffLimits, skipped},
    in_use::Activity,
    measure::{Meter, list, reason_for},
    pattern::{self, PathSet},
    scan::{UnmeasuredReason, unix_ms},
    walk::{Cancelled, WalkOptions},
};

/// Where the paths of a [`Known`] place begin.
#[derive(Clone, Copy)]
enum Base {
    Home,
    /// The top of the startup disk.
    System,
    /// The folder of the user in `/private/var/folders`, which has a `T` for temporary
    /// files, a `C` for caches and an `X`.
    UserFolder,
    /// Each disk other than the startup disk.
    Disks,
}

struct Known {
    name: &'static str,
    /// Whose it is.
    bundle_id: Option<&'static str>,
    /// Personal or Keep. Neither is ever cleaned.
    tier: Tier,
    base: Base,
    /// May have `*`, for one folder name. `<uid>` is the number of the user.
    paths: &'static [&'static str],
    explanation: &'static str,
    instead: &'static str,
}

const PLACES: &[Known] = &[
    Known {
        name: "Attachments in Messages",
        bundle_id: Some("com.apple.MobileSMS"),
        tier: Tier::Personal,
        base: Base::Home,
        paths: &["Library/Messages/Attachments"],
        explanation: "Photos, videos and files that you sent or received. They may be the only \
                      copies.",
        instead: "System Settings > General > Storage > Messages lists the largest ones, and you \
                  can delete them there.",
    },
    Known {
        name: "Previews in Messages",
        bundle_id: Some("com.apple.MobileSMS"),
        tier: Tier::Keep,
        base: Base::Home,
        paths: &["Library/Messages/StickerCache", "Library/Messages/Caches"],
        explanation: "Small pictures of attachments and stickers. Messages makes them again, but \
                      they are next to its database, where Undust touches nothing.",
        instead: "They go when you delete the attachments.",
    },
    Known {
        name: "Mail",
        bundle_id: Some("com.apple.mail"),
        tier: Tier::Personal,
        base: Base::Home,
        paths: &["Library/Mail"],
        explanation: "Your messages with their attachments.",
        instead: "In Mail, sort a mailbox by size and delete what you no longer need, or choose \
                  Message > Remove Attachments.",
    },
    Known {
        name: "Attachments opened in Mail",
        bundle_id: Some("com.apple.mail"),
        tier: Tier::Personal,
        base: Base::Home,
        paths: &["Library/Containers/com.apple.mail/Data/Library/Mail Downloads"],
        explanation: "Copies that Mail made when you opened an attachment. If you changed one, the \
                      change is only here.",
        instead: "In Mail's settings, General has 'Remove unedited downloads'.",
    },
    Known {
        name: "Siri suggestions",
        bundle_id: Some("com.apple.suggestd"),
        tier: Tier::Keep,
        base: Base::Home,
        paths: &["Library/Suggestions"],
        explanation: "Names, addresses and events that macOS found in your messages and mail. A \
                      live database, not a cache.",
        instead: "You can turn suggestions off for each app in System Settings under Siri.",
    },
    Known {
        name: "Calendar cache",
        bundle_id: Some("com.apple.iCal"),
        tier: Tier::Keep,
        base: Base::Home,
        paths: &["Library/Calendars/Calendar Cache"],
        explanation: "A live database of the Calendar app, despite its name.",
        instead: "Nothing. It is small.",
    },
    Known {
        name: "Pictures of contacts",
        bundle_id: Some("com.apple.AddressBook"),
        tier: Tier::Keep,
        base: Base::Home,
        paths: &["Library/Application Support/AddressBook/Sources/*/Photos.cache"],
        explanation: "Copies of the pictures in Contacts, next to its database.",
        instead: "Nothing. It is small.",
    },
    Known {
        name: "Temporary files",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::UserFolder,
        paths: &["T"],
        explanation: "What programs put aside while they work. Many of them are running now, and \
                      macOS removes what nobody used for three days.",
        instead: "Restart your Mac. That clears most of it.",
    },
    Known {
        name: "Caches that macOS manages",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::UserFolder,
        paths: &["C"],
        explanation: "Caches of macOS and of apps from the App Store, such as small pictures for \
                      Finder. They are open all the time.",
        instead: "For the pictures, run 'undust optimize --task quick-look'. macOS looks after the \
                  rest itself.",
    },
    Known {
        name: "Compiled graphics programs",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::UserFolder,
        paths: &["C/*/com.apple.gpuarchiver", "C/*/com.apple.metal", "C/*/com.apple.metalfe"],
        explanation: "What apps and games have prepared for the graphics chip. A part of the caches \
                      that macOS manages.",
        instead: "Nothing. The apps would make them again, and stutter until then.",
    },
    Known {
        name: "Copies of running browsers",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::UserFolder,
        paths: &["X/*.code_sign_clone"],
        explanation: "Chrome and similar browsers keep a copy of themselves while they run, so that \
                      an update cannot confuse them. It shares its storage with the app.",
        instead: "Quit the browser. The rest goes when you restart your Mac.",
    },
    Known {
        name: "Trash of other disks",
        bundle_id: Some("com.apple.finder"),
        tier: Tier::Personal,
        base: Base::Disks,
        paths: &[".Trashes/<uid>"],
        explanation: "What you deleted on this disk. It takes up space there until you empty the \
                      Trash.",
        instead: "In Finder, choose Finder > Empty Trash while the disk is connected.",
    },
    Known {
        name: "Temporary files on other disks",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::Disks,
        paths: &[".TemporaryItems"],
        explanation: "What programs put aside while they saved something on this disk.",
        instead: "Nothing, unless it is large. Then look into it while no program uses the disk.",
    },
    Known {
        name: "Log of macOS",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::System,
        paths: &["private/var/db/diagnostics", "private/var/db/DiagnosticPipeline"],
        explanation: "What all programs report to macOS. It is written to all the time, and macOS \
                      removes the oldest part itself.",
        instead: "Nothing. macOS limits its size.",
    },
    Known {
        name: "Use of energy",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::System,
        paths: &["private/var/db/powerlog"],
        explanation: "Where the Battery page in System Settings has its numbers from.",
        instead: "Nothing. macOS limits its size.",
    },
    Known {
        name: "Reports about memory limits",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::System,
        paths: &["private/var/db/reportmemoryexception/MemoryLimitViolations"],
        explanation: "What macOS noted when a program used more memory than it may.",
        instead: "Nothing. Only macOS may change this folder.",
    },
    Known {
        name: "Updates of macOS",
        bundle_id: Some("com.apple.SoftwareUpdate"),
        tier: Tier::Keep,
        base: Base::System,
        paths: &["Library/Updates"],
        explanation: "Downloaded updates. One may be waiting for a restart.",
        instead: "Install it in System Settings > General > Software Update.",
    },
    Known {
        name: "Update of Rosetta",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::System,
        paths: &["Library/Apple/usr/share/rosetta/rosetta_update_bundle"],
        explanation: "A part of macOS that runs apps for Intel processors.",
        instead: "Nothing. It is small.",
    },
    Known {
        name: "Render files of Final Cut Pro",
        bundle_id: Some("com.apple.FinalCut"),
        tier: Tier::Keep,
        base: Base::Home,
        paths: &[
            "Movies/*.fcpbundle/*/Render Files/High Quality Media",
            "Movies/*.fcpbundle/*/Transcoded Media/Proxy Media",
            "Movies/*/*.fcpbundle/*/Render Files/High Quality Media",
            "Movies/*/*.fcpbundle/*/Transcoded Media/Proxy Media",
        ],
        explanation: "Renders and proxies that Final Cut Pro can make again. They are inside a \
                      library, which holds your projects, and Undust never goes into it.",
        instead: "In Final Cut Pro, select the library and choose File > Delete Generated Library \
                  Files.",
    },
    Known {
        name: "Render cache of DaVinci Resolve",
        bundle_id: Some("com.blackmagic-design.DaVinciResolve"),
        tier: Tier::Keep,
        base: Base::Home,
        paths: &["Movies/CacheClip"],
        explanation: "Renders that DaVinci Resolve can make again. They are in your Movies \
                      folder, which Undust leaves alone.",
        instead: "In DaVinci Resolve, choose Playback > Delete Render Cache.",
    },
    Known {
        name: "Cache of kubectl",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::Home,
        paths: &[".kube/cache"],
        explanation: "What kubectl learned about the APIs of your clusters. It is next to the \
                      file with the sign-ins to them, where Undust touches nothing.",
        instead: "kubectl makes it again. You can delete the folder yourself when no kubectl runs.",
    },
    Known {
        name: "Cache of the AWS command line",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::Home,
        paths: &[".aws/cli/cache"],
        explanation: "Temporary sign-ins of roles that the AWS command line took on. It is next \
                      to your keys, where Undust touches nothing.",
        instead: "They run out by themselves. Without them, the next command signs in again.",
    },
    Known {
        name: "Logs of Google Cloud",
        bundle_id: None,
        tier: Tier::Keep,
        base: Base::Home,
        paths: &[".config/gcloud/logs"],
        explanation: "What the gcloud command line wrote while it ran. It is next to your \
                      sign-ins, where Undust touches nothing.",
        instead: "gcloud removes old logs itself. You can delete the folder yourself.",
    },
    Known {
        name: "Index of Mail",
        bundle_id: Some("com.apple.mail"),
        tier: Tier::Keep,
        base: Base::Home,
        paths: &["Library/Mail/V*/MailData/Envelope Index*"],
        explanation: "The database with which Mail finds your messages. A live database, and a \
                      part of Mail's folder.",
        instead: "Mail keeps it in order itself. If Mail is slow, Mailbox > Rebuild in Mail builds \
                  a mailbox again.",
    },
    Known {
        name: "Database of Messages",
        bundle_id: Some("com.apple.MobileSMS"),
        tier: Tier::Keep,
        base: Base::Home,
        paths: &["Library/Messages/chat.db*"],
        explanation: "All your conversations. A live database, which Undust never writes into.",
        instead: "Delete old conversations in Messages, or let it keep messages for a year only, \
                  in its settings.",
    },
    Known {
        name: "History of Safari",
        bundle_id: Some("com.apple.Safari"),
        tier: Tier::Keep,
        base: Base::Home,
        paths: &["Library/Safari/History.db*", "Library/Safari/TopSites.db*"],
        explanation: "The websites that you visited, as live databases. Undust reads only their \
                      size.",
        instead: "In Safari, choose History > Clear History.",
    },
    Known {
        name: "Database of notifications",
        bundle_id: Some("com.apple.notificationcenter"),
        tier: Tier::Keep,
        base: Base::UserFolder,
        paths: &["0/com.apple.notificationcenter"],
        explanation: "The notifications that macOS keeps for Notification Center. A live \
                      database of macOS.",
        instead: "Clear notifications in Notification Center, or turn them off for an app in \
                  System Settings > Notifications.",
    },
    Known {
        name: "Unfinished Time Machine backups",
        bundle_id: Some("com.apple.TimeMachine"),
        tier: Tier::Personal,
        base: Base::Disks,
        paths: &["Backups.backupdb/*/*.inProgress"],
        explanation: "A backup that Time Machine started and did not finish, on a backup disk \
                      that is not APFS.",
        instead: "Time Machine removes it when the next backup is done. If none runs, an \
                  administrator can remove it with 'sudo tmutil delete' and its path.",
    },
];

/// Something that exists on this Mac and that Undust never cleans.
#[derive(Clone, Debug, Serialize)]
pub struct KeptPlace {
    pub name: &'static str,
    /// The app or the part of macOS that it belongs to.
    pub bundle_id: Option<&'static str>,
    pub tier: Tier,
    /// What the sizes are the sum of.
    pub paths: Vec<PathBuf>,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    /// Without what it shares with files somewhere else.
    pub reclaimable_bytes: u64,
    pub files: u64,
    pub changed_unix_ms: Option<u64>,
    /// Goes by open files. Undust sees only those of the user's own programs.
    pub in_use: InUse,
    /// Why parts are missing, so the real size is larger. `None` if nothing is.
    pub problem: Option<UnmeasuredReason>,
    pub explanation: &'static str,
    /// What the user can do about it without Undust.
    pub instead: &'static str,
}

/// Where to look.
#[derive(Clone, Debug)]
pub struct KeptPlaces {
    pub home: PathBuf,
    /// `/`, or a stand-in for it.
    pub system: PathBuf,
    /// `None` if macOS did not say where it is.
    pub user_folder: Option<PathBuf>,
    pub disks: Vec<PathBuf>,
    pub user_id: u32,
    pub full_disk_access: FullDiskAccess,
}

impl KeptPlaces {
    /// The real places of the user who runs this. `home` has to be free of links.
    pub fn new(home: &Path, full_disk_access: FullDiskAccess) -> Self {
        Self {
            home: home.into(),
            system: "/".into(),
            user_folder: user_folder(&env::temp_dir()),
            disks: if cfg!(target_os = "macos") {
                disks(Path::new("/Volumes"))
            } else {
                Vec::new()
            },
            user_id: rustix::process::getuid().as_raw(),
            full_disk_access,
        }
    }

    /// Measures what exists, the largest first. Reads only.
    pub fn look(
        &self,
        probe: &dyn InUseProbe,
        walk: &WalkOptions,
    ) -> Result<Vec<KeptPlace>, Cancelled> {
        let off_limits = OffLimits::new(self.full_disk_access, &self.home);
        let walk = WalkOptions { off_limits: off_limits.clone(), ..walk.clone() };
        let mut activity = Activity::new(probe);
        let mut out = Vec::new();
        for known in PLACES {
            let bases: Vec<&Path> = match known.base {
                Base::Home => vec![&self.home],
                Base::System => vec![&self.system],
                Base::UserFolder => self.user_folder.as_deref().into_iter().collect(),
                Base::Disks => self.disks.iter().map(PathBuf::as_path).collect(),
            };
            for base in bases {
                let mut found = Found { off_limits: &off_limits, paths: vec![], gaps: vec![] };
                for path in known.paths {
                    found.expand(base, &path.replace("<uid>", &self.user_id.to_string()));
                }
                if found.paths.is_empty() && found.gaps.is_empty() {
                    continue;
                }
                let place = measure(known, found, &walk, &mut activity)?;
                // An empty folder, such as that of Mail for someone who does not use it.
                if place.files > 0 || place.problem.is_some() {
                    out.push(place);
                }
            }
        }
        out.sort_by_key(|place| Reverse(place.reclaimable_bytes));
        Ok(out)
    }
}

/// What exists of the paths of one place.
struct Found<'a> {
    off_limits: &'a OffLimits,
    paths: Vec<PathBuf>,
    gaps: Vec<(PathBuf, UnmeasuredReason)>,
}

impl Found<'_> {
    /// Follows no links, so nothing outside of `base` is reached.
    fn expand(&mut self, base: &Path, path: &str) {
        let mut found = vec![base.to_path_buf()];
        for part in path.split('/') {
            let mut next = Vec::new();
            for folder in found {
                if !pattern::is_glob(part) {
                    next.push(folder.join(part));
                    continue;
                }
                let wildcard = pattern::component_glob(part).expect("a valid pattern");
                match list(&folder) {
                    Ok(children) => next.extend(children.into_iter().filter(|child| {
                        child.file_name().is_some_and(|name| wildcard.is_match(Path::new(name)))
                    })),
                    Err(e) if is_missing(&e) => {}
                    Err(e) => self.gaps.push((folder, reason_for(&e))),
                }
            }
            next.retain(|path| self.exists(path));
            found = next;
        }
        self.paths.append(&mut found);
    }

    /// Whether there is a file or folder. If that cannot be told, it is a gap.
    fn exists(&mut self, path: &Path) -> bool {
        if let Some(place) = self.off_limits.covering(path) {
            self.gaps.extend(skipped(place));
            return false;
        }
        match fs::symlink_metadata(path) {
            Ok(meta) => !meta.is_symlink(),
            Err(e) if is_missing(&e) => false,
            Err(e) => {
                self.gaps.push((path.into(), reason_for(&e)));
                false
            }
        }
    }
}

fn is_missing(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}

fn measure(
    known: &Known,
    found: Found,
    walk: &WalkOptions,
    activity: &mut Activity,
) -> Result<KeptPlace, Cancelled> {
    // A new one each time: a place can be a part of another, and each has its full size.
    let mut meter = Meter::new(walk.clone());
    let (mut paths, mut gaps) = (found.paths, found.gaps);
    let used: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let mut place = KeptPlace {
        name: known.name,
        bundle_id: known.bundle_id,
        tier: known.tier,
        in_use: activity.check_open(&used),
        paths: Vec::new(),
        logical_bytes: 0,
        allocated_bytes: 0,
        reclaimable_bytes: 0,
        files: 0,
        changed_unix_ms: None,
        problem: None,
        explanation: known.explanation,
        instead: known.instead,
    };
    for path in &paths {
        let m = meter.measure(path, &PathSet::default())?;
        place.logical_bytes += m.logical;
        place.allocated_bytes += m.allocated;
        place.reclaimable_bytes += m.reclaimable;
        place.files += m.files;
        place.changed_unix_ms = place.changed_unix_ms.max(m.newest.and_then(unix_ms));
        gaps.extend(m.gaps);
    }
    place.problem = gaps.first().map(|(_, why)| *why);
    if paths.is_empty() {
        // Then the user should at least know where it would be.
        paths.extend(gaps.into_iter().map(|(path, _)| path));
        paths.dedup();
    }
    place.paths = paths;
    Ok(place)
}

/// macOS gives every user a folder with a random name, and `$TMPDIR` is the `T` in it. The
/// variable can also be something else, and then this knows nothing.
fn user_folder(temporary: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(temporary).ok()?;
    let inside = real.strip_prefix("/private/var/folders").ok()?;
    let is_ours = inside.components().count() == 3 && inside.ends_with("T");
    if is_ours { real.parent().map(Into::into) } else { None }
}

/// The disks in `volumes`. Not the startup disk, which is a link there, and none in the
/// network, where looking could take very long.
fn disks(volumes: &Path) -> Vec<PathBuf> {
    let is_disk = |path: &PathBuf| {
        let is_hidden = path.file_name().is_none_or(|name| name.as_encoded_bytes()[0] == b'.');
        !is_hidden && fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) && is_local(path)
    };
    list(volumes).unwrap_or_default().into_iter().filter(is_disk).collect()
}

#[cfg(target_os = "macos")]
fn is_local(path: &Path) -> bool {
    rustix::fs::statfs(path).is_ok_and(|disk| disk.f_flags & libc::MNT_LOCAL as u32 != 0)
}

#[cfg(not(target_os = "macos"))]
fn is_local(_: &Path) -> bool {
    true
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;
    use crate::{OpenPath, PathGuard};

    struct Messages(PathBuf);

    impl InUseProbe for Messages {
        fn running_processes(&self) -> io::Result<Vec<String>> {
            Ok(vec!["Messages".into()])
        }

        fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
            Ok(vec![OpenPath { process: "Messages".into(), path: self.0.clone() }])
        }
    }

    fn write(path: &Path, size: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![b'x'; size]).unwrap();
    }

    fn places(root: &Path, full_disk_access: FullDiskAccess) -> KeptPlaces {
        KeptPlaces {
            home: root.join("home"),
            system: root.join("system"),
            user_folder: Some(root.join("folders")),
            disks: disks(&root.join("Volumes")),
            user_id: 501,
            full_disk_access,
        }
    }

    #[test]
    fn what_exists_is_measured_and_the_rest_left_out() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let photo = root.join("home/Library/Messages/Attachments/0a/photo.heic");
        write(&photo, 300_000);
        write(&root.join("home/Library/Messages/chat.db"), 900_000);
        write(&root.join("folders/C/com.example/com.apple.metal/x"), 50_000);
        write(&root.join("folders/C/com.example/other"), 50_000);
        write(&root.join("Volumes/Backup/.Trashes/501/old.mov"), 20_000);
        write(&root.join("Volumes/Backup/.Trashes/502/theirs.mov"), 20_000);
        fs::create_dir_all(root.join("home/Library/Mail")).unwrap();
        std::os::unix::fs::symlink("/", root.join("Volumes/Startup")).unwrap();
        std::os::unix::fs::symlink(&root, root.join("home/Library/Suggestions")).unwrap();

        let probe = Messages(photo);
        let look = |access| places(&root, access).look(&probe, &WalkOptions::default()).unwrap();
        let found = look(FullDiskAccess::Granted);
        let names: Vec<_> = found.iter().map(|place| place.name).collect();
        assert_eq!(
            names,
            [
                "Database of Messages",
                "Attachments in Messages",
                "Caches that macOS manages",
                "Compiled graphics programs",
                "Trash of other disks",
            ]
        );
        assert_eq!(found[0].paths, [root.join("home/Library/Messages/chat.db")]);
        let found = &found[1..];
        assert_eq!(found[0].paths, [root.join("home/Library/Messages/Attachments")]);
        assert_eq!((found[0].logical_bytes, found[0].files), (300_000, 1));
        assert_eq!(found[0].in_use, InUse::Yes { evidence: "Messages is using it".into() });
        assert_eq!(found[1].in_use, InUse::No);
        assert_eq!((found[1].logical_bytes, found[2].logical_bytes), (100_000, 50_000));
        assert_eq!(found[3].paths, [root.join("Volumes/Backup/.Trashes/501")]);
        assert_eq!(found[3].logical_bytes, 20_000);
        assert!(found.iter().all(|place| place.problem.is_none()), "{found:?}");

        // Not even its size is read without the permission of the user.
        let found = look(FullDiskAccess::NotGranted);
        let messages = found.iter().find(|place| place.name == "Attachments in Messages").unwrap();
        assert_eq!(messages.problem, Some(UnmeasuredReason::NeedsFullDiskAccess));
        assert_eq!((messages.allocated_bytes, messages.files), (0, 0));
        assert_eq!(messages.paths, [root.join("home/Library/Messages")]);
    }

    #[test]
    fn renders_databases_and_unfinished_backups_get_a_size() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let home = root.join("home");
        let event = "Movies/Trips/Trips.fcpbundle/Rome";
        write(&home.join(format!("{event}/Render Files/High Quality Media/r.mov")), 40_000);
        write(&home.join(format!("{event}/Transcoded Media/Proxy Media/p.mov")), 30_000);
        write(&home.join(format!("{event}/Original Media/keep.mov")), 90_000);
        write(&home.join("Movies/CacheClip/c.dvcc"), 25_000);
        write(&home.join(".aws/cli/cache/role.json"), 1_000);
        write(&home.join(".aws/credentials"), 1_000);
        write(&home.join("Library/Mail/V10/MailData/Envelope Index"), 8_000);
        write(&home.join("Library/Mail/V10/MailData/Envelope Index-wal"), 2_000);
        write(&home.join("Library/Safari/History.db"), 6_000);
        write(&root.join("folders/0/com.apple.notificationcenter/db2/db"), 4_000);
        let backup = "Volumes/Backup/Backups.backupdb/Mac";
        write(&root.join(format!("{backup}/2026-12-01-101010.inProgress/a")), 70_000);
        write(&root.join(format!("{backup}/2026-11-01-101010/done")), 70_000);

        let probe = Messages(root.join("nothing"));
        let found =
            places(&root, FullDiskAccess::Granted).look(&probe, &WalkOptions::default()).unwrap();
        let size = |name: &str| {
            let place = found.iter().find(|place| place.name == name).expect(name);
            assert!(!place.tier.is_actionable(), "{name}");
            place.logical_bytes
        };
        assert_eq!(size("Render files of Final Cut Pro"), 70_000);
        assert_eq!(size("Render cache of DaVinci Resolve"), 25_000);
        assert_eq!(size("Cache of the AWS command line"), 1_000);
        assert_eq!(size("Index of Mail"), 10_000);
        assert_eq!(size("History of Safari"), 6_000);
        assert_eq!(size("Database of notifications"), 4_000);
        assert_eq!(size("Unfinished Time Machine backups"), 70_000);
        assert!(found.iter().all(|place| place.name != "Cache of kubectl"));
    }

    /// The reason why these are not rules. If the guard ever lets one through, it should
    /// become a rule instead of being listed here.
    #[test]
    fn the_path_guard_refuses_every_place() {
        let home = Path::new("/Users/alex");
        let guard = PathGuard::lexical(home).unwrap();
        for known in PLACES {
            assert!(!known.tier.is_actionable(), "{}", known.name);
            let base = match known.base {
                Base::Home => home,
                Base::System => Path::new("/"),
                Base::UserFolder => Path::new("/private/var/folders/ab/cd"),
                Base::Disks => Path::new("/Volumes/Backup"),
            };
            for path in known.paths {
                let path = base.join(path.replace(['*', '<', '>'], "x"));
                assert!(guard.check(&path).is_err(), "{}", path.display());
                assert!(guard.check(&path.join("child")).is_err(), "{}", path.display());
            }
        }
    }

    #[test]
    fn a_temporary_folder_somewhere_else_is_not_taken_for_the_one_of_macos() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("T")).unwrap();
        let nested = tmp.path().join("T");
        for path in [Path::new("/tmp"), Path::new("/missing/T"), tmp.path(), &nested] {
            assert_eq!(user_folder(path), None, "{}", path.display());
        }
    }
}
