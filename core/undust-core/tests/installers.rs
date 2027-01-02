//! Installers of every kind in a made-up home folder, and attempts to move what has to stay.
#![allow(clippy::disallowed_methods)]

use std::{
    cell::RefCell,
    collections::BTreeSet,
    fs,
    io::{self, Write},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use flate2::{
    Compression,
    write::{DeflateEncoder, ZlibEncoder},
};
use undust_core::{
    Catalog, FolderTrash, FullDiskAccess, InUseProbe, Journal, OpenPath, PathGuard, Tier,
    UndoOutcome, UndoTarget, UnmeasuredReason, WalkOptions, Watch,
    access::OffLimits,
    installers::{
        Basis, Installed, InstalledPlaces, Installer, InstallerError, InstallerFinder,
        InstallerProbe, InstallerReport, InstallerResult, MountedImage, Stays,
    },
    undo,
};

/// A Mac where programs use some files and some disk images are open.
#[derive(Default)]
struct Machine {
    used: RefCell<Vec<PathBuf>>,
    mounted: RefCell<Vec<PathBuf>>,
    /// Without the mark of a download.
    own_files: Vec<PathBuf>,
    /// Neither can be found out, like on Linux.
    blind: bool,
}

impl InUseProbe for Machine {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        if self.blind {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let used = |path: &PathBuf| OpenPath { process: "Installer".into(), path: path.clone() };
        Ok(self.used.borrow().iter().map(used).collect())
    }
}

impl InstallerProbe for Machine {
    fn mounted_images(&self) -> Result<Vec<MountedImage>, String> {
        if self.blind {
            return Err("hdiutil is gone".into());
        }
        let volumes = vec![PathBuf::from("/Volumes/Tool")];
        let image = |file: &PathBuf| MountedImage { file: file.clone(), volumes: volumes.clone() };
        Ok(self.mounted.borrow().iter().map(image).collect())
    }

    fn is_download(&self, path: &Path) -> bool {
        !self.own_files.iter().any(|own| own == path)
    }
}

struct Home {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    catalog: Catalog,
    machine: Machine,
    walk: WalkOptions,
}

impl Home {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("home")).unwrap();
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let home = Self {
            trash: FolderTrash::new(guard.home()),
            guard,
            catalog: Catalog::embedded().unwrap(),
            machine: Machine::default(),
            walk: WalkOptions::default(),
            _tmp: tmp,
        };
        home.add(
            "../system/SystemVersion.plist",
            plist(&[("ProductVersion", "26.1"), ("ProductBuildVersion", "25B78")]),
        );
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        match relative.strip_prefix("../") {
            Some(outside) => self.guard.home().parent().unwrap().join(outside),
            None => self.guard.home().join(relative),
        }
    }

    fn add(&self, file: &str, content: impl AsRef<[u8]>) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        // Before that, macOS does not know the size on the disk.
        fs::File::open(path).unwrap().sync_all().unwrap();
    }

    fn install(&self, name: &str, id: &str, version: &str) {
        self.add(&format!("../Applications/{name}.app/Contents/Info.plist"), app_info(id, version));
    }

    fn receipt(&self, id: &str, version: &str) {
        let receipt = plist(&[("PackageIdentifier", id), ("PackageVersion", version)]);
        self.add(&format!("../receipts/{id}.plist"), receipt);
    }

    fn finder(&self) -> InstallerFinder<'_> {
        InstallerFinder {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &self.machine,
            images: &self.machine,
            trash: &self.trash,
            installed: InstalledPlaces {
                app_folders: vec![self.path("../Applications")],
                receipts: vec![self.path("../receipts")],
                system_version: self.path("../system/SystemVersion.plist"),
            },
            walk: self.walk.clone(),
            users_shared: self.path("../Shared"),
        }
    }

    fn find(&self) -> InstallerReport {
        self.finder().find().unwrap()
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(self.guard.home()).unwrap().to_str().unwrap().into()
    }

    fn names(&self) -> BTreeSet<String> {
        self.find().installers.iter().map(|i| self.relative(i.path())).collect()
    }

    #[track_caller]
    fn one(&self, file: &str) -> Installer {
        let report = self.find();
        let found = report.installers.iter().find(|i| i.path() == self.path(file));
        found.unwrap_or_else(|| panic!("no {file} in {:?}", self.names())).clone()
    }

    #[track_caller]
    fn tier(&self, file: &str) -> u8 {
        self.one(file).tier().number()
    }

    fn run(
        &self,
        report: &InstallerReport,
        picks: &[&str],
    ) -> Result<InstallerResult, InstallerError> {
        let picks: Vec<PathBuf> = picks.iter().map(|pick| self.path(pick)).collect();
        let mut journal = Journal::open(self.guard.home()).unwrap();
        self.finder().run(report, &picks, &mut journal, &Watch::default())
    }

    /// Why a file stays although it could go when the list was made.
    #[track_caller]
    fn run_after(&self, report: &InstallerReport, file: &str) -> Stays {
        let mut result = self.run(report, &[file]).unwrap();
        assert!(result.moved.is_empty() && result.stayed.len() == 1);
        assert!(self.path(file).symlink_metadata().is_ok());
        result.stayed.remove(0).why
    }
}

fn plist(entries: &[(&str, &str)]) -> String {
    let mut out = String::from("<plist version=\"1.0\"><dict>");
    for (key, value) in entries {
        out += &format!("<key>{key}</key><string>{value}</string>");
    }
    out + "</dict></plist>"
}

fn app_info(id: &str, version: &str) -> String {
    plist(&[("CFBundleIdentifier", id), ("CFBundleShortVersionString", version)])
}

/// A disk image that was made to be given to others.
fn dmg() -> Vec<u8> {
    let mut image = vec![7; 20_000];
    let mut end = b"koly".to_vec();
    end.resize(512, 0);
    // The length of the table of its blocks.
    end[231] = 100;
    image.extend(end);
    image
}

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let (mut out, mut table) = (Vec::new(), Vec::new());
    for (name, content) in files {
        let mut packed = DeflateEncoder::new(Vec::new(), Compression::default());
        packed.write_all(content.as_bytes()).unwrap();
        let packed = packed.finish().unwrap();
        let mut middle = vec![8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        middle.extend((packed.len() as u32).to_le_bytes());
        middle.extend((content.len() as u32).to_le_bytes());
        middle.extend((name.len() as u16).to_le_bytes());
        middle.extend([0, 0]);

        table.extend(b"PK\x01\x02\x14\0\x14\0\0\0");
        table.extend(&middle);
        table.extend([0; 10]);
        table.extend((out.len() as u32).to_le_bytes());
        table.extend(name.as_bytes());

        out.extend(b"PK\x03\x04\x14\0\0\0");
        out.extend(&middle);
        out.extend(name.as_bytes());
        out.extend(packed);
    }
    let start = out.len() as u32;
    let count = (files.len() as u16).to_le_bytes();
    out.extend(&table);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([count, count].concat());
    out.extend((table.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0, 0]);
    out
}

fn app_zip(name: &str, id: &str, version: &str) -> Vec<u8> {
    zip(&[
        (&format!("{name}.app/"), ""),
        (&format!("{name}.app/Contents/Info.plist"), &app_info(id, version)),
        (&format!("{name}.app/Contents/MacOS/{name}"), "program"),
        (&format!("__MACOSX/._{name}.app"), "x"),
    ])
}

/// A flat package with these files in it.
fn pkg(files: &[&str]) -> Vec<u8> {
    let (mut heap, mut table) = (Vec::new(), String::from("<?xml version=\"1.0\"?><xar><toc>"));
    let zlib = |bytes: &[u8]| {
        let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());
        packed.write_all(bytes).unwrap();
        packed.finish().unwrap()
    };
    for (i, content) in files.iter().enumerate() {
        let packed = zlib(content.as_bytes());
        table += &format!(
            "<file id=\"{i}\"><name>part{i}.pkg</name><type>directory</type><file><name>PackageInfo\
             </name><type>file</type><data><offset>{}</offset><length>{}</length><size>{}</size>\
             <encoding style=\"application/x-gzip\"/></data></file></file>",
            heap.len(),
            packed.len(),
            content.len()
        );
        heap.extend(packed);
    }
    table += "</toc></xar>";
    let packed = zlib(table.as_bytes());
    let mut out = b"xar!\0\x1c\0\x01".to_vec();
    out.extend((packed.len() as u64).to_be_bytes());
    out.extend((table.len() as u64).to_be_bytes());
    out.extend([0; 4]);
    out.extend(packed);
    out.extend(heap);
    out
}

fn package_info(id: &str, version: &str) -> String {
    format!("<pkg-info identifier=\"{id}\" version=\"{version}\"/>")
}

fn ipsw(devices: &[&str], version: &str, build: &str) -> Vec<u8> {
    let devices: String = devices.iter().map(|d| format!("<string>{d}</string>")).collect();
    let info = format!(
        "<plist version=\"1.0\"><dict><key>ProductVersion</key><string>{version}</string>\
         <key>ProductBuildVersion</key><string>{build}</string>\
         <key>SupportedProductTypes</key><array>{devices}</array></dict></plist>"
    );
    zip(&[("BuildManifest.plist", "x"), ("Restore.plist", &info)])
}

#[test]
fn a_disk_image_is_installed_if_a_download_has_the_name_of_an_app_that_is_not_older() {
    let mut home = Home::new();
    home.install("Example Browser", "com.example.browser", "128.0.1");
    home.install("Notes Clone", "com.apple.notes-clone", "3.0");
    home.machine.own_files.push(home.path("Desktop/Example Browser 128.0.dmg"));
    for file in [
        "Downloads/Example Browser 128.0.dmg",
        "Downloads/ExampleBrowser-128.0.1-arm64.dmg",
        "Downloads/Example Browser 129.0.dmg",
        "Downloads/Example Browser 128.0 beta.dmg",
        "Downloads/Notes Clone 2.0.dmg",
        "Downloads/Other.dmg",
        "Desktop/Example Browser 128.0.dmg",
    ] {
        home.add(file, dmg());
    }
    let sure = home.one("Downloads/Example Browser 128.0.dmg");
    assert_eq!(sure.tier(), Tier::Safest);
    assert_eq!(sure.stays, None);
    assert!(sure.reclaimable_bytes >= 20_000 && sure.last_used_unix_ms.is_some());
    let Installed::Yes { what, basis: Basis::Name } = sure.installed else { panic!() };
    assert!(what.ends_with("Applications/Example Browser.app 128.0.1"), "{what}");
    assert_eq!(home.tier("Downloads/ExampleBrowser-128.0.1-arm64.dmg"), 1);

    let newer = home.one("Downloads/Example Browser 129.0.dmg");
    assert!(matches!(newer.installed, Installed::Older { .. }), "{:?}", newer.installed);
    assert_eq!(newer.tier(), Tier::CheckFirst);
    for (file, why) in [
        ("Downloads/Example Browser 128.0 beta.dmg", "test version"),
        ("Downloads/Notes Clone 2.0.dmg", "comes with macOS"),
        ("Downloads/Other.dmg", "no installed app"),
        ("Desktop/Example Browser 128.0.dmg", "nothing marks it as a download"),
    ] {
        let found = home.one(file);
        assert_eq!((found.tier(), &found.stays), (Tier::CheckFirst, &None), "{file}");
        let Installed::Unknown { reason } = found.installed else { panic!("{file}") };
        assert!(reason.contains(why), "{file}: {reason}");
    }
}

#[test]
fn without_a_version_the_app_has_to_be_newer_than_the_download() {
    let home = Home::new();
    home.install("Old", "com.example.old", "1");
    // File times can be as coarse as a clock tick.
    thread::sleep(Duration::from_millis(30));
    home.add("Downloads/Old.dmg", dmg());
    home.add("Downloads/New.dmg", dmg());
    thread::sleep(Duration::from_millis(30));
    home.install("New", "com.example.new", "1");
    assert_eq!((home.tier("Downloads/Old.dmg"), home.tier("Downloads/New.dmg")), (2, 1));
}

#[test]
fn a_disk_image_of_the_user_is_never_offered() {
    let home = Home::new();
    home.install("Diary", "com.example.diary", "1.0");
    home.add("Documents/Diary 1.0.dmg", vec![7; 30_000]);
    let found = home.one("Documents/Diary 1.0.dmg");
    assert_eq!((found.tier(), found.stays), (Tier::Personal, Some(Stays::ReviewOnly)));
    // One that can be written to ends in the same way, but has no table.
    let mut image = dmg();
    let end = image.len();
    image[end - 512 + 231] = 0;
    home.add("Documents/Diary.dmg", image);
    assert_eq!(home.tier("Documents/Diary.dmg"), 3);
    let error = home.run(&home.find(), &["Documents/Diary 1.0.dmg"]).unwrap_err();
    assert!(matches!(error, InstallerError::NotListed(_)));
}

#[test]
fn an_archive_counts_only_with_an_app_in_it_and_is_compared_by_id() {
    let home = Home::new();
    home.install("Renamed", "com.example.Tool", "2.1");
    home.add("Downloads/anything.zip", app_zip("Tool", "com.example.tool", "2.1"));
    home.add("Downloads/newer.zip", app_zip("Tool", "com.example.tool", "2.2"));
    home.add("Downloads/other.zip", app_zip("Other", "com.example.other", "1"));
    home.add("Downloads/photos.zip", zip(&[("a/1.jpg", "x"), ("com.example.app/readme", "x")]));
    home.add("Downloads/broken.zip", "PK");
    home.add("Downloads/driver.zip", zip(&[("Driver.pkg", "x"), ("README.txt", "x")]));
    let info = app_info("com.example.tool", "2.1");
    home.add(
        "Downloads/mixed.zip",
        zip(&[("Tool.app/Contents/Info.plist", &info), ("taxes.pdf", "x")]),
    );
    let names = ["anything", "driver", "mixed", "newer", "other"];
    assert_eq!(home.names(), names.map(|name| format!("Downloads/{name}.zip")).into());

    let found = home.one("Downloads/anything.zip");
    assert_eq!(found.tier(), Tier::Safest);
    assert!(matches!(found.installed, Installed::Yes { basis: Basis::BundleId, .. }));
    let found = home.one("Downloads/newer.zip");
    assert!(found.tier() == Tier::CheckFirst && matches!(found.installed, Installed::Older { .. }));
    let found = home.one("Downloads/other.zip");
    assert!(found.tier() == Tier::CheckFirst && matches!(found.installed, Installed::No { .. }));
    // The app is there, but not what else is in it.
    let Installed::Unknown { reason } = home.one("Downloads/mixed.zip").installed else { panic!() };
    assert!(reason.contains("taxes.pdf"), "{reason}");
    assert_eq!(home.tier("Downloads/driver.zip"), 2);
}

#[test]
fn a_package_is_installed_if_all_of_it_is() {
    let home = Home::new();
    home.receipt("com.example.a", "2.0");
    home.receipt("com.example.b", "1.5");
    home.receipt("com.example.app.pkg", "3.0");
    let (a, b) = (package_info("com.example.a", "2.0"), package_info("com.example.b", "1.5"));
    home.add("Downloads/both.pkg", pkg(&[&a, &b]));
    home.add("Downloads/update.pkg", pkg(&[&a, &package_info("com.example.b", "1.6")]));
    home.add("Downloads/more.pkg", pkg(&[&a, &package_info("com.example.c", "1")]));
    home.add("Downloads/empty.pkg", pkg(&[]));
    home.add("Downloads/broken.pkg", "xar!");
    let with_app = "<pkg-info identifier=\"com.example.app.pkg\" version=\"3.0\">\
                    <bundle path=\"./Applications/App.app\" id=\"com.example.app\" \
                    CFBundleShortVersionString=\"3.0\"/></pkg-info>";
    home.add("Downloads/app.pkg", pkg(&[with_app]));

    let both = home.one("Downloads/both.pkg");
    assert!(matches!(both.installed, Installed::Yes { basis: Basis::Receipt, .. }));
    assert_eq!(both.tier(), Tier::Safest);
    assert!(matches!(home.one("Downloads/update.pkg").installed, Installed::Older { .. }));
    assert!(matches!(home.one("Downloads/more.pkg").installed, Installed::No { .. }));
    for unclear in ["Downloads/empty.pkg", "Downloads/broken.pkg"] {
        let found = home.one(unclear);
        assert!(matches!(found.installed, Installed::Unknown { .. }), "{unclear}");
        assert_eq!((found.tier(), found.stays), (Tier::CheckFirst, None));
    }
    // macOS keeps the receipt of an app that was removed since.
    assert!(matches!(home.one("Downloads/app.pkg").installed, Installed::No { .. }));
    home.install("App", "com.example.app", "3.1");
    assert_eq!(home.tier("Downloads/app.pkg"), 1);
}

#[test]
fn firmware_is_installed_only_if_this_mac_runs_it() {
    let home = Home::new();
    for (name, devices, version, build, tier) in [
        ("same", &["Mac14,2", "VirtualMac2,1"][..], "26.1", "25B78", 1),
        ("older", &["Mac14,2"], "15.6", "24G84", 2),
        ("other-build", &["Mac14,2"], "26.1", "25B99", 2),
        ("phone", &["iPhone17,1"], "26.1", "25B78", 2),
    ] {
        home.add(&format!("Downloads/{name}.ipsw"), ipsw(devices, version, build));
        assert_eq!(home.tier(&format!("Downloads/{name}.ipsw")), tier, "{name}");
    }
    home.add("Downloads/broken.ipsw", "x");
    assert_eq!(home.tier("Downloads/broken.ipsw"), 2);
}

#[test]
fn only_apple_makes_xip_so_its_name_is_enough() {
    let mut home = Home::new();
    home.install("Xcode", "com.apple.dt.Xcode", "26.1");
    home.machine.own_files.push(home.path("Downloads/x.iso"));
    home.add("Downloads/Xcode_26.1_Apple_silicon.xip", pkg(&[]));
    home.add("Downloads/Xcode_26.2.xip", pkg(&[]));
    home.add("Downloads/Xcode_26.0.xip", "not one");
    home.add("Downloads/x.iso", "x");
    let tiers = |home: &Home| -> Vec<(String, u8)> {
        let report = home.find();
        let mut tiers: Vec<_> = report
            .installers
            .iter()
            .map(|i| (home.relative(i.path()), i.tier().number()))
            .collect();
        tiers.sort();
        tiers
    };
    let expected = [
        ("Downloads/Xcode_26.0.xip", 2),
        ("Downloads/Xcode_26.1_Apple_silicon.xip", 1),
        ("Downloads/Xcode_26.2.xip", 2),
        ("Downloads/x.iso", 2),
    ];
    assert_eq!(tiers(&home), expected.map(|(name, tier)| (name.to_string(), tier)));
}

#[test]
fn a_download_that_is_not_complete_is_kept() {
    let home = Home::new();
    for file in [
        "Downloads/Tool.dmg.crdownload",
        "Downloads/x1.Tool.dmg.part",
        "Downloads/film.partial",
        "Downloads/Safari.dmg.download/Safari.dmg",
        "Downloads/Safari.dmg.download/Info.plist",
        "Downloads/aria.dmg.aria2",
    ] {
        home.add(file, "x");
    }
    home.add("Downloads/aria.dmg", dmg());
    // Firefox makes this until it is done.
    home.add("Downloads/empty.dmg", "");
    let report = home.find();
    assert_eq!(report.installers.len(), 7);
    for installer in &report.installers {
        assert_eq!(installer.tier(), Tier::Keep, "{}", installer.path().display());
        assert_eq!(installer.stays, Some(Stays::Downloading), "{}", installer.path().display());
        let error = home.run(&report, &[&home.relative(installer.path())]).unwrap_err();
        assert!(matches!(error, InstallerError::NotListed(_)));
    }
}

#[test]
fn folders_are_entered_only_where_downloads_are() {
    let home = Home::new();
    for file in [
        "Downloads/a.dmg",
        "Downloads/folder/b.dmg",
        "Downloads/Telegram Desktop/c.dmg",
        "Downloads/Telegram Desktop/folder/d.dmg",
        "Desktop/folder/e.dmg",
        "Documents/f.dmg",
        // None of these.
        "Downloads/folder/deeper/no.dmg",
        "Downloads/.hidden/no.dmg",
        "Downloads/.no.dmg",
        "Downloads/Tool.app/no.dmg",
        "Downloads/repository/.git/HEAD",
        "Downloads/repository/no.dmg",
        "Downloads/odd/Contents/Info.plist",
        "Downloads/odd/no.dmg",
        "Documents/folder/no.dmg",
        "Movies/no.dmg",
        "no.dmg",
        "elsewhere/no.dmg",
    ] {
        home.add(file, dmg());
    }
    symlink(home.path("elsewhere"), home.path("Downloads/link")).unwrap();
    symlink(home.path("elsewhere/no.dmg"), home.path("Downloads/link.dmg")).unwrap();
    let expected = [
        "Downloads/a.dmg",
        "Downloads/folder/b.dmg",
        "Downloads/Telegram Desktop/c.dmg",
        "Downloads/Telegram Desktop/folder/d.dmg",
        "Desktop/folder/e.dmg",
        "Documents/f.dmg",
    ];
    assert_eq!(home.names(), expected.map(String::from).into());

    // A folder that is a link leads elsewhere, so it is not one of them.
    fs::rename(home.path("Desktop"), home.path("moved")).unwrap();
    symlink(home.path("moved"), home.path("Desktop")).unwrap();
    assert!(!home.names().contains("Desktop/folder/e.dmg"));
    let gaps = home.find().unmeasured;
    assert_eq!((gaps.len(), gaps[0].reason), (1, UnmeasuredReason::SymbolicLink));
    assert_eq!(gaps[0].path, home.path("Desktop"));
}

#[test]
fn the_folder_of_mail_is_looked_into_but_the_path_guard_keeps_it() {
    let mail = "Library/Containers/com.apple.mail/Data/Library/Mail Downloads";
    let mut home = Home::new();
    home.install("Tool", "com.example.tool", "1.0");
    home.add(&format!("{mail}/0A1B/Tool.zip"), app_zip("Tool", "com.example.tool", "1.0"));
    home.add("Library/Mail Downloads/Tool 1.0.dmg", dmg());
    let report = home.find();
    assert_eq!(report.installers.len(), 2);
    for installer in &report.installers {
        // This Mac has it, and yet it cannot be tier 1.
        assert!(matches!(installer.installed, Installed::Yes { .. }));
        assert_eq!(installer.tier(), Tier::Keep);
        assert!(matches!(installer.stays, Some(Stays::Protected(_))));
        assert!(home.run(&report, &[&home.relative(installer.path())]).is_err());
    }
    // Without Full Disk Access nothing says whether there is anything.
    home.walk.off_limits = OffLimits::new(FullDiskAccess::NotGranted, home.guard.home());
    let report = home.find();
    let gap = report.unmeasured.iter().find(|gap| gap.path == home.path(mail)).unwrap();
    assert_eq!(gap.reason, UnmeasuredReason::NeedsFullDiskAccess);
}

#[test]
fn shared_folders_and_those_the_guards_refuse_are_only_shown() {
    let home = Home::new();
    home.install("Tool", "com.example.tool", "1.0");
    let zip = || app_zip("Tool", "com.example.tool", "1.0");
    for file in [
        "Public/Tool.zip",
        "Public/Drop Box/Tool.zip",
        "../Shared/Tool.zip",
        "../Shared/Downloads/folder/Tool.zip",
    ] {
        home.add(file, zip());
    }
    for file in [
        "Library/Downloads/Tool.zip",
        "Library/Application Support/Telegram Desktop/Tool.zip",
        "Library/Mobile Documents/com~apple~CloudDocs/Downloads/Tool.zip",
    ] {
        home.add(file, zip());
    }
    home.add("../Shared/deeper/still/no.zip", zip());
    let report = home.find();
    assert_eq!(report.installers.len(), 7, "{:?}", home.names());
    assert_eq!(report.ready().count(), 0);
    for installer in &report.installers {
        assert!(matches!(installer.installed, Installed::Yes { .. }));
        let shared = installer.path().starts_with(home.path("Public"))
            || installer.path().starts_with(home.path("../Shared"));
        if shared {
            assert_eq!(
                (installer.tier(), &installer.stays),
                (Tier::Personal, &Some(Stays::Shared))
            );
        } else {
            assert_eq!(installer.tier(), Tier::Keep);
            assert!(matches!(installer.stays, Some(Stays::Protected(_))));
        }
        let mut journal = Journal::open(home.guard.home()).unwrap();
        let picks = [installer.path().to_path_buf()];
        assert!(home.finder().run(&report, &picks, &mut journal, &Watch::default()).is_err());
    }
}

#[test]
fn what_is_open_or_in_use_stays() {
    let mut home = Home::new();
    home.add("Downloads/open.dmg", dmg());
    home.add("Downloads/used.pkg", pkg(&[]));
    home.add("Downloads/free.dmg", dmg());
    // Under another name, as macOS may report it.
    symlink(home.path("Downloads"), home.path("alias")).unwrap();
    home.machine.mounted.borrow_mut().push(home.path("alias/open.dmg"));
    home.machine.used.borrow_mut().push(home.path("Downloads/used.pkg"));
    let open = home.one("Downloads/open.dmg");
    assert_eq!(open.stays, Some(Stays::Mounted(" at /Volumes/Tool".into())));
    assert!(matches!(home.one("Downloads/used.pkg").stays, Some(Stays::InUse(_))));

    // Between the list and the move.
    let report = home.find();
    assert_eq!(report.ready().count(), 1);
    home.machine.mounted.borrow_mut().push(home.path("Downloads/free.dmg"));
    assert!(matches!(home.run_after(&report, "Downloads/free.dmg"), Stays::Mounted(_)));
    home.machine.mounted.borrow_mut().clear();
    home.machine.used.borrow_mut().push(home.path("Downloads/free.dmg"));
    assert!(matches!(home.run_after(&report, "Downloads/free.dmg"), Stays::InUse(_)));

    // Not knowing is no.
    home.machine.blind = true;
    let report = home.find();
    assert_eq!(report.ready().count(), 0);
    let why = |file: &str| home.one(file).stays.unwrap();
    assert!(matches!(why("Downloads/free.dmg"), Stays::MountUnknown(_)));
    assert!(matches!(why("Downloads/used.pkg"), Stays::InUseUnknown(_)));
}

#[test]
fn chosen_installers_go_to_the_trash_and_come_back() {
    let home = Home::new();
    let files = ["Downloads/a.dmg", "Desktop/b.dmg", "Documents/c.dmg", "Downloads/stays.dmg"];
    for file in files {
        home.add(file, dmg());
    }
    // An old package is a folder. The general guard lets it go from Downloads only.
    let info = app_info("com.example.old", "1");
    home.add("Downloads/Old.mpkg/Contents/Info.plist", &info);
    home.add("Desktop/Old.mpkg/Contents/Info.plist", &info);
    assert_eq!(home.tier("Desktop/Old.mpkg"), 4);

    let report = home.find();
    let picks = [files[0], files[1], files[2], "Downloads/Old.mpkg"];
    let result = home.run(&report, &picks).unwrap();
    assert!(result.is_ok() && result.stayed.is_empty(), "{:?}", result.stayed);
    assert_eq!(result.moved.len(), 4);
    assert!(result.moved_bytes >= 60_000);
    for pick in picks {
        assert!(!home.path(pick).exists(), "{pick}");
    }
    assert!(home.path("Downloads/stays.dmg").exists() && home.path("Desktop/Old.mpkg").exists());

    let mut journal = Journal::open(home.guard.home()).unwrap();
    assert!(journal.entries().iter().all(|entry| entry.rule_id == "picked:installers"));
    let undone = undo(&home.guard, &home.trash, &mut journal, &UndoTarget::Last).unwrap();
    assert_eq!(undone.len(), 4);
    assert!(undone.iter().all(|undone| undone.outcome == UndoOutcome::Restored));
    for pick in picks {
        assert!(home.path(pick).exists(), "{pick}");
    }
}

#[test]
fn nothing_moves_that_is_not_in_the_list_or_changed_since() {
    let home = Home::new();
    home.add("Downloads/a.dmg", dmg());
    home.add("Downloads/b.dmg", dmg());
    home.add("Documents/taxes.pdf", "x");
    let report = home.find();
    assert!(matches!(home.run(&report, &[]), Err(InstallerError::NothingSelected)));
    for wrong in ["Documents/taxes.pdf", "Downloads", "", "Downloads/../Documents/taxes.pdf"] {
        let error = home.run(&report, &["Downloads/a.dmg", wrong]).unwrap_err();
        assert!(matches!(error, InstallerError::NotListed(_)), "{wrong}");
    }
    assert!(home.path("Downloads/a.dmg").exists());

    thread::sleep(Duration::from_millis(30));
    home.add("Downloads/a.dmg", [dmg(), dmg()].concat());
    assert_eq!(home.run_after(&report, "Downloads/a.dmg"), Stays::Changed);
    // The folder leads somewhere else by now.
    fs::rename(home.path("Downloads"), home.path("moved")).unwrap();
    symlink(home.path("moved"), home.path("Downloads")).unwrap();
    assert!(matches!(home.run_after(&report, "Downloads/b.dmg"), Stays::Protected(_)));
}
