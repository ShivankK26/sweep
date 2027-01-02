use std::{io::Cursor, os::unix::fs::symlink};

use ::plist::{Dictionary, Uid, Value};

use super::*;

/// Decides by file name.
struct FakeSignatures;

impl SignatureProbe for FakeSignatures {
    fn check(&self, path: &Path) -> Signature {
        let name = path.file_stem().unwrap().to_str().unwrap();
        let trust = match name {
            "apple" | "sh" | "renamed" => Trust::Apple,
            "known" | "Known" => Trust::DeveloperId,
            "adhoc" => Trust::AdHoc,
            "broken" => Trust::Broken,
            "unsigned" => Trust::Unsigned,
            _ => Trust::Unknown,
        };
        Signature {
            identifier: (name == "renamed").then(|| "com.apple.zsh".into()),
            signer: Some("Developer ID Application: Example Inc. (ABCDE12345)".into()),
            ..Signature::new(trust)
        }
    }
}

struct Mac {
    dir: tempfile::TempDir,
}

const MACH_O: &[u8] = &[0xcf, 0xfa, 0xed, 0xfe, 0, 0];

impl Mac {
    fn new() -> Self {
        // Not in /tmp, which the audit warns about.
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target");
        fs::create_dir_all(&base).unwrap();
        let base = base.canonicalize().unwrap();
        let mac = Self { dir: tempfile::tempdir_in(base).unwrap() };
        for program in ["sh", "renamed", "apple", "known", "adhoc", "broken", "unsigned", "other"] {
            mac.write(&format!("bin/{program}"), MACH_O);
        }
        mac.write("bin/script", b"#!/bin/sh\n");
        mac
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    fn write(&self, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    /// Writes a launch agent. `$BIN` stands for the folder with the programs.
    fn agent(&self, label: &str, body: &str) -> PathBuf {
        let body = body.replace("$BIN", self.path("bin").to_str().unwrap());
        self.write(
            &format!("home/Library/LaunchAgents/{label}.plist"),
            format!(
                "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>\
                 <key>Label</key><string>{label}</string>{body}</dict></plist>"
            )
            .as_bytes(),
        )
    }

    fn audit(&self) -> AuditReport {
        fs::create_dir_all(self.path("home")).unwrap();
        let places = AuditPlaces::new(self.path("home")).with_system(self.path("system"));
        audit(&places, &FakeSignatures).unwrap()
    }
}

fn find<'a>(report: &'a AuditReport, name: &str) -> &'a AuditFinding {
    let mut matching = report.findings.iter().filter(|f| f.name == name);
    let found = matching.next().unwrap_or_else(|| panic!("no {name} in {report:#?}"));
    assert!(matching.next().is_none(), "{name} is listed twice");
    found
}

fn codes(finding: &AuditFinding) -> Vec<ReasonCode> {
    finding.reasons.iter().map(|r| r.code).collect()
}

fn program(path: &str) -> String {
    format!("<key>Program</key><string>{path}</string>")
}

fn arguments(list: &[&str]) -> String {
    let list: String = list.iter().map(|a| format!("<string>{a}</string>")).collect();
    format!("<key>ProgramArguments</key><array>{list}</array>")
}

#[test]
fn every_kind_of_program_gets_the_right_reason() {
    use ReasonCode::*;
    use Severity::*;
    let mac = Mac::new();
    let cases: [(&str, String, Severity, &[ReasonCode]); 23] = [
        ("t.apple", program("$BIN/apple"), Info, &[Apple]),
        ("t.known", arguments(&["$BIN/known", "-x"]), Info, &[DeveloperId]),
        ("t.both", program("$BIN/known") + &arguments(&["$BIN/gone"]), Info, &[DeveloperId]),
        ("t.adhoc", program("$BIN/adhoc"), Review, &[AdHoc]),
        ("t.unsigned", program("$BIN/unsigned"), Review, &[Unsigned]),
        ("t.unknown", program("$BIN/other"), Review, &[NotChecked]),
        ("t.broken", program("$BIN/broken"), Warning, &[BrokenSignature]),
        ("t.gone", program("$BIN/gone"), Review, &[ProgramMissing]),
        ("t.relative", program("bin/known"), Review, &[RelativePath]),
        ("t.script", program("$BIN/script"), Review, &[Script]),
        ("t.shell", arguments(&["$BIN/sh", "$BIN/script"]), Review, &[Script]),
        ("t.shell-gone", arguments(&["$BIN/sh", "/gone"]), Review, &[Script, ProgramMissing]),
        ("t.inline", arguments(&["$BIN/sh", "-c", "x"]), Review, &[InlineCommand]),
        (
            "com.apple.sh",
            arguments(&["$BIN/sh", "-c", "x"]),
            Warning,
            &[PretendsToBeApple, InlineCommand],
        ),
        ("t.renamed", arguments(&["$BIN/renamed", "-c", "x"]), Review, &[InlineCommand]),
        ("t.open", arguments(&["$BIN/apple", "/a.app"]), Review, &[PassesFile]),
        ("t.system", arguments(&["$BIN/apple", "load", "/System/x"]), Info, &[Apple]),
        ("t.nothing", String::new(), Review, &[NoProgram]),
        ("t.bad", "<key>Program</key><true/>".into(), Review, &[BadSettings]),
        ("com.apple.fake", program("$BIN/known"), Warning, &[PretendsToBeApple, DeveloperId]),
        ("com.apple.script", program("$BIN/script"), Warning, &[PretendsToBeApple, Script]),
        ("com.apple.real", program("$BIN/apple"), Info, &[Apple]),
        ("t.tmp", program("/tmp/undust-no-such"), Warning, &[TemporaryPlace, ProgramMissing]),
    ];
    for (label, body, ..) in &cases {
        mac.agent(label, body);
    }
    let report = mac.audit();
    assert_eq!(report.findings.len(), cases.len());
    for (label, _, severity, expected) in cases {
        let finding = find(&report, label);
        assert_eq!(codes(finding), expected, "{label}");
        assert_eq!(finding.severity, severity, "{label}");
        assert!(finding.config.is_some() && finding.reveal == finding.config);
    }
    assert!(report.findings.is_sorted_by_key(|f| std::cmp::Reverse(f.severity)));
    assert!(find(&report, "t.known").reasons[0].text.starts_with("Signed by Example Inc."));
}

#[test]
fn injected_libraries_are_a_warning() {
    let mac = Mac::new();
    mac.agent(
        "t.injected",
        &(program("$BIN/known")
            + "<key>EnvironmentVariables</key><dict><key>DYLD_INSERT_LIBRARIES</key>\
               <string>/x.dylib</string></dict>"),
    );
    let report = mac.audit();
    assert_eq!(codes(&report.findings[0])[0], ReasonCode::InjectsLibrary);
    assert_eq!(report.count(Severity::Warning), 1);
}

#[test]
fn files_that_cannot_be_read_are_reported_and_not_skipped() {
    let mac = Mac::new();
    let folder = "system/Library/LaunchDaemons";
    mac.write(&format!("{folder}/garbage.plist"), b"\0\x01\x02 garbage");
    mac.write(&format!("{folder}/empty.plist"), b"");
    mac.write(&format!("{folder}/list.plist"), b"<plist version=\"1.0\"><array/></plist>");
    mac.write(&format!("{folder}/cut.plist"), b"<plist version=\"1.0\"><dict><key>Label");
    mac.write(&format!("{folder}/huge.plist"), &vec![b' '; MAX_CONFIG as usize + 1]);
    mac.write(&format!("{folder}/folder.plist/x"), b"");
    mac.write(&format!("{folder}/notes.txt"), b"not a settings file");
    symlink("/undust-no-such-file", mac.path(&format!("{folder}/link.plist"))).unwrap();
    let pipe = mac.path(&format!("{folder}/pipe.plist"));
    assert!(std::process::Command::new("mkfifo").arg(pipe).status().unwrap().success());

    let report = mac.audit();
    assert_eq!(report.findings.len(), 8, "{report:#?}");
    for finding in &report.findings {
        assert_eq!(codes(finding), [ReasonCode::BadSettings], "{finding:#?}");
        assert_eq!((finding.kind, finding.scope), (Kind::LaunchDaemon, Scope::AllUsers));
    }
}

#[test]
fn a_folder_that_cannot_be_read_is_not_called_empty() {
    let mac = Mac::new();
    // A file in the place of the folder, because root may read everything.
    mac.write("home/Library/LaunchAgents", b"");
    mac.write("system/Library/SystemExtensions/db.plist", b"garbage");
    let report = mac.audit();
    let problem = |what: &str| {
        let found = report.coverage.iter().find(|c| c.what == what).unwrap();
        found.problem.is_some()
    };
    assert!(problem("System extensions"));
    assert!(problem("Browser extensions"));
    assert!(problem("Login items and background items"));
    assert!(!problem("Launch daemons"));
    assert!(audit(&AuditPlaces::new("/undust-no-such-home"), &FakeSignatures).is_err());
}

#[test]
fn launchctl_wins_over_the_settings_file() {
    let mac = Mac::new();
    let off = "<key>Disabled</key><true/>";
    mac.agent("t.off", off);
    mac.agent("t.on-again", off);
    mac.agent("t.off-later", "");
    mac.agent("t.untouched", "");
    let uid = fs::metadata(mac.dir.path()).unwrap().uid();
    mac.write(
        &format!("system/private/var/db/com.apple.xpc.launchd/disabled.{uid}.plist"),
        b"<plist version=\"1.0\"><dict><key>t.on-again</key><false/>\
          <key>t.off-later</key><true/></dict></plist>",
    );
    let report = mac.audit();
    let state = |label| find(&report, label).enabled;
    assert_eq!(state("t.off"), Some(false));
    assert_eq!(state("t.on-again"), Some(true));
    assert_eq!(state("t.off-later"), Some(false));
    assert_eq!(state("t.untouched"), None);
}

/// Writes a database in the layout macOS 15 and 26 use.
#[derive(Default)]
struct Database {
    objects: Vec<Value>,
}

impl Database {
    fn add(&mut self, value: Value) -> Value {
        self.objects.push(value);
        Value::Uid(Uid::new(self.objects.len() as u64 - 1))
    }

    fn text(&mut self, text: Option<&str>) -> Value {
        match text {
            Some(text) => self.add(Value::String(text.into())),
            None => Value::Uid(Uid::new(0)),
        }
    }

    fn list(&mut self, items: Vec<Value>) -> Value {
        self.add(dict([("NS.objects", Value::Array(items))]))
    }

    fn item(
        &mut self,
        kind: u64,
        disposition: u64,
        identifier: &str,
        url: Option<&str>,
        executable: Option<&str>,
        container: Option<&str>,
    ) -> Value {
        let url = url.map(|url| {
            let url = self.text(Some(url));
            self.add(dict([("NS.base", Value::Uid(Uid::new(0))), ("NS.relative", url)]))
        });
        let item = dict([
            ("type", Value::Integer(kind.into())),
            ("disposition", Value::Integer(disposition.into())),
            ("identifier", self.text(Some(identifier))),
            ("name", self.text(identifier.rsplit('.').next())),
            ("url", url.unwrap_or(Value::Uid(Uid::new(0)))),
            ("executablePath", self.text(executable)),
            ("container", self.text(container)),
        ]);
        self.add(item)
    }

    fn finish(mut self, user: &str, items: Vec<Value>) -> Vec<u8> {
        let user = self.text(Some(user));
        let items = self.list(items);
        let users = self.add(dict([
            ("NS.keys", Value::Array(vec![user])),
            ("NS.objects", Value::Array(vec![items])),
        ]));
        let store = self.add(dict([("itemsByUserIdentifier", users)]));
        let archive = dict([
            ("$version", Value::Integer(100_000.into())),
            ("$top", dict([("store", store)])),
            ("$objects", Value::Array(self.objects)),
        ]);
        let mut bytes = Vec::new();
        archive.to_writer_binary(Cursor::new(&mut bytes)).unwrap();
        bytes
    }
}

fn dict<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Dictionary(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<Dictionary>())
}

const DATABASE: &str =
    "system/private/var/db/com.apple.backgroundtaskmanagement/BackgroundItems-v16.btm";
const DAEMONS: &str = "FFFFEEEE-DDDD-CCCC-BBBB-AAAAFFFFFFFE";

fn database(mac: &Mac) -> Vec<u8> {
    let app = mac.path("Known.app");
    let agent = mac.path("home/Library/LaunchAgents/t.agent.plist");
    let mut db = Database::default();
    db.add(Value::String("$null".into()));
    let app_url = format!("file://{}/", app.display());
    let agent_url = format!("file://{}", agent.display());
    let items = vec![
        db.item(0x20, 0x2, "Example Inc.", None, None, None),
        db.item(0x2, 0xb, "2.t.app", Some(&app_url), None, None),
        db.item(0x2, 0x2, "2.t.container", Some(&app_url), None, None),
        db.item(
            0x4,
            0x2,
            "4.t.helper",
            Some("Contents/Library/LoginItems/Gone%20Helper.app"),
            None,
            Some("2.t.app"),
        ),
        db.item(
            0x10,
            0x3,
            "16.t.inside",
            Some("Contents/Library/LaunchDaemons/t.inside.plist"),
            Some("Contents/MacOS/known"),
            Some("2.t.app"),
        ),
        db.item(0x10008, 0x1, "8.t.agent", Some(&agent_url), Some("/x"), None),
        db.item(0x10010, 0x3, "16.t.stale", Some("file:///undust-gone.plist"), Some("/x"), None),
        db.item(0x8, 0x3, "8.t.lost", Some("Contents/x.plist"), Some("/undust-gone"), None),
        Value::Boolean(true),
    ];
    db.finish(DAEMONS, items)
}

#[test]
fn login_items_and_parts_of_apps_come_from_the_database_of_macos() {
    let mac = Mac::new();
    mac.write("Known.app/Contents/MacOS/known", MACH_O);
    mac.write(
        "Known.app/Contents/Library/LaunchDaemons/t.inside.plist",
        b"<plist version=\"1.0\"><dict><key>Label</key><string>t.inside</string>\
          <key>BundleProgram</key><string>Contents/MacOS/known</string></dict></plist>",
    );
    mac.agent("t.agent", &program("$BIN/known"));
    mac.write(&DATABASE.replace("v16", "v4"), b"an old version");
    mac.write(DATABASE, &database(&mac));

    let report = mac.audit();
    assert_eq!(report.findings.len(), 5, "{report:#?}");
    assert_eq!(codes(find(&report, "lost")), [ReasonCode::ProgramMissing]);
    let list = report.coverage.iter().find(|c| c.what.starts_with("Login items")).unwrap();
    assert!(list.problem.as_ref().unwrap().starts_with("1 of its entries"), "{list:?}");
    let app = find(&report, "app");
    assert_eq!(
        (app.kind, app.severity, app.enabled),
        (Kind::LoginItem, Severity::Info, Some(true))
    );
    assert_eq!(app.reveal.as_deref(), mac.path("Known.app").to_str());

    let helper = find(&report, "helper");
    assert_eq!((helper.kind, helper.enabled), (Kind::LoginItem, Some(false)));
    assert_eq!(codes(helper), [ReasonCode::ProgramMissing]);
    assert!(helper.program.as_ref().unwrap().path.ends_with("LoginItems/Gone Helper.app"));

    let inside = find(&report, "t.inside");
    assert_eq!((inside.kind, inside.severity), (Kind::LaunchDaemon, Severity::Info));
    assert_eq!(inside.enabled, Some(true));

    assert_eq!(find(&report, "t.agent").enabled, Some(false), "switched off in System Settings");
}

#[test]
fn lists_system_and_kernel_extensions() {
    let mac = Mac::new();
    let app = mac.path("bin/known");
    mac.write(
        "system/Library/SystemExtensions/db.plist",
        format!(
            "<plist version=\"1.0\"><dict><key>extensions</key><array><dict>\
             <key>identifier</key><string>t.network</string>\
             <key>state</key><string>activated_waiting_for_user</string>\
             <key>originPath</key><string>{}</string></dict></array></dict></plist>",
            app.display()
        )
        .as_bytes(),
    );
    mac.write(
        "system/Library/Extensions/Known.kext/Contents/Info.plist",
        b"<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key>\
          <string>t.kext</string></dict></plist>",
    );
    let report = mac.audit();
    let network = find(&report, "t.network");
    assert_eq!((network.kind, network.enabled), (Kind::SystemExtension, Some(false)));
    assert_eq!(codes(network), [ReasonCode::DeveloperId]);
    assert_eq!(find(&report, "t.kext").kind, Kind::KernelExtension);
}

/// Damaged files must lead to an answer and never to a crash or a hang.
#[test]
fn survives_damaged_files() {
    let mac = Mac::new();
    let agent = fs::read(mac.agent("t.agent", &arguments(&["$BIN/known", "a", "b"]))).unwrap();
    let mut binary = Vec::new();
    Value::from_reader(Cursor::new(&agent))
        .unwrap()
        .to_writer_binary(Cursor::new(&mut binary))
        .unwrap();
    let database = database(&mac);

    // A linear congruential generator, so that a failure can be repeated.
    let mut state = 1u64;
    let mut random = move |below: usize| {
        state =
            state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % below
    };
    let mut readable = 0;
    for original in [&agent, &binary, &database] {
        for _ in 0..4000 {
            let mut bytes = original.clone();
            for _ in 0..=random(4) {
                let at = random(bytes.len());
                match random(4) {
                    0 => bytes.truncate(at.max(1)),
                    1 => bytes[at] = random(256) as u8,
                    2 => bytes[at] ^= 1 << random(8),
                    _ => bytes.insert(at, random(256) as u8),
                }
            }
            if let Ok(value) = plist::parse(&bytes) {
                readable += 1;
                let _ = launchd::parse(&value);
                for entry in btm::parse(&value).unwrap_or_default().0 {
                    let _ = entry.path(&[]);
                }
            }
        }
    }
    assert!(readable > 100, "the damage is too heavy to test anything: {readable}");
}

#[test]
fn ids_are_unique_even_for_twins() {
    let mac = Mac::new();
    let mut db = Database::default();
    db.add(Value::String("$null".into()));
    let url = format!("file://{}", mac.path("Known.app").display());
    let twins = (0..2).map(|_| db.item(0x2, 0x3, "2.t.twin", Some(&url), None, None)).collect();
    let bytes = db.finish(DAEMONS, twins);
    mac.write(DATABASE, &bytes);
    let report = mac.audit();
    assert_eq!(report.findings.len(), 2);
    assert_ne!(report.findings[0].id, report.findings[1].id);
}

/// Runs against the real macOS it is on.
#[cfg(target_os = "macos")]
mod on_a_mac {
    use std::process::Command;

    use super::*;

    fn codesign(args: &[&str], path: &Path) {
        assert!(Command::new("codesign").args(args).arg(path).status().unwrap().success());
    }

    #[test]
    fn tells_signatures_apart() {
        let tmp = tempfile::tempdir().unwrap();
        let copy = |name: &str| {
            let path = tmp.path().join(name);
            fs::copy("/bin/ls", &path).unwrap();
            path
        };
        let check = |path: &Path| SystemSignatures.check(path);

        let apple = check(Path::new("/bin/ls"));
        assert_eq!(apple.trust, Trust::Apple, "{apple:?}");
        assert_eq!(apple.identifier.as_deref(), Some("com.apple.ls"));
        assert!(apple.signer.is_some() && apple.team_id.is_none());

        let unsigned = copy("unsigned");
        codesign(&["--remove-signature"], &unsigned);
        assert_eq!(check(&unsigned).trust, Trust::Unsigned);

        let adhoc = copy("adhoc");
        codesign(&["--force", "--sign", "-"], &adhoc);
        assert_eq!(check(&adhoc).trust, Trust::AdHoc);

        // Change the code of every architecture a little.
        let broken = copy("broken");
        let mut bytes = fs::read(&broken).unwrap();
        let text = b"usage: ";
        let places: Vec<usize> =
            (0..bytes.len() - text.len()).filter(|&i| bytes[i..].starts_with(text)).collect();
        assert!(!places.is_empty());
        for at in places {
            bytes[at] = b'U';
        }
        fs::write(&broken, bytes).unwrap();
        let broken = check(&broken);
        assert_eq!(broken.trust, Trust::Broken, "{broken:?}");
        assert!(broken.error.is_some());

        // Found by its signature, although the name says nothing.
        let shell = tmp.path().join("helper");
        fs::copy("/bin/zsh", &shell).unwrap();
        assert_eq!(check(&shell).identifier.as_deref(), Some("com.apple.zsh"));

        assert_eq!(check(Path::new("/undust-no-such-file")).trust, Trust::Unknown);
        assert_eq!(check(Path::new("/System/Applications/Calculator.app")).trust, Trust::Apple);
    }

    /// GitHub's Macs have Chrome.
    #[test]
    fn recognises_a_notarized_app() {
        let chrome = Path::new("/Applications/Google Chrome.app");
        if !chrome.exists() {
            eprintln!("skipped: Chrome is not installed");
            return;
        }
        let signature = SystemSignatures.check(chrome);
        assert_eq!(signature.trust, Trust::DeveloperId, "{signature:?}");
        assert_eq!(signature.team_id.as_deref(), Some("EQHXZ8M8AV"));
        assert_eq!(signature.notarized, Some(true));
    }

    #[test]
    fn audits_this_mac() {
        let home = std::env::var("HOME").unwrap();
        let report = audit(&AuditPlaces::new(&home), &SystemSignatures).unwrap();
        for finding in &report.findings {
            assert!(!finding.reasons.is_empty(), "{finding:#?}");
        }
        let files = ["/Library/LaunchAgents", "/Library/LaunchDaemons"]
            .iter()
            .flat_map(|dir| fs::read_dir(dir).into_iter().flatten())
            .filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|e| e == "plist"));
        let listed = report
            .findings
            .iter()
            .filter(|f| f.config.as_ref().is_some_and(|c| c.starts_with("/Library/Launch")));
        assert_eq!(listed.count(), files.count());
    }

    #[test]
    fn knows_the_account_in_the_database() {
        assert_eq!(
            btm::user_uuid(0).as_deref(),
            Some("FFFFEEEE-DDDD-CCCC-BBBB-AAAA00000000"),
            "root"
        );
    }

    #[test]
    fn sees_the_mark_of_a_download() {
        let mac = Mac::new();
        mac.agent("t.downloaded", &program("$BIN/adhoc"));
        let file = mac.path("bin/adhoc");
        let mark = ["-w", "com.apple.quarantine", "0081;0;Test;"];
        assert!(Command::new("xattr").args(mark).arg(file).status().unwrap().success());
        let report = mac.audit();
        assert_eq!(
            codes(&report.findings[0]),
            [ReasonCode::DownloadedUnidentified, ReasonCode::AdHoc]
        );
    }
}
