//! Decides how much attention something deserves, and says why in plain words.

use std::{
    cell::RefCell,
    cmp::Reverse,
    collections::HashMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use super::{
    AuditFinding, Kind, Program, Reason, ReasonCode, Recommendation, Scope, Severity, Signature,
    SignatureProbe, Trust,
    launchd::{Code, interpreted},
};

/// Where launchd looks for a program given without a folder.
const DEFAULT_PATH: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// Anyone can write here and macOS empties these folders, so no honest installer
/// leaves a program in them.
const TEMPORARY: [&str; 6] = [
    "/tmp",
    "/private/tmp",
    "/var/tmp",
    "/private/var/tmp",
    "/var/folders",
    "/private/var/folders",
];

/// Looking at a path here could make macOS connect to a server.
const NETWORK: [&str; 2] = ["/net", "/Network"];

/// Something that starts by itself or is loaded by macOS.
#[derive(Clone, Debug)]
pub struct Subject {
    pub kind: Kind,
    pub scope: Scope,
    pub name: String,
    /// The settings file, if there is one.
    pub config: Option<PathBuf>,
    /// As written in the settings.
    pub program: Option<String>,
    pub arguments: Vec<String>,
    pub enabled: Option<bool>,
    /// Libraries loaded into the program.
    pub injected: Option<String>,
    /// What was already wrong with the settings.
    pub reasons: Reasons,
}

impl Subject {
    pub fn new(kind: Kind, scope: Scope, name: impl Into<String>) -> Self {
        Self {
            kind,
            scope,
            name: name.into(),
            config: None,
            program: None,
            arguments: Vec::new(),
            enabled: None,
            injected: None,
            reasons: Reasons::default(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Reasons(Vec<Reason>);

impl Reasons {
    fn add(&mut self, severity: Severity, code: ReasonCode, text: impl Into<String>) {
        self.0.push(Reason { code, severity, text: text.into() });
    }

    pub fn review(&mut self, code: ReasonCode, text: impl Into<String>) {
        self.add(Severity::Review, code, text);
    }

    fn info(&mut self, code: ReasonCode, text: impl Into<String>) {
        self.add(Severity::Info, code, text);
    }

    fn warn(&mut self, code: ReasonCode, text: impl Into<String>) {
        self.add(Severity::Warning, code, text);
    }
}

/// What is at a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    Bundle,
    Binary,
    /// A script, or some other file that is not machine code.
    Text,
    Missing,
    DiskNotConnected,
    OnNetwork,
    Unreadable,
}

impl Found {
    fn exists(self) -> Option<bool> {
        match self {
            Self::Bundle | Self::Binary | Self::Text => Some(true),
            Self::Missing => Some(false),
            Self::DiskNotConnected | Self::OnNetwork | Self::Unreadable => None,
        }
    }
}

pub struct Assessor<'a> {
    signatures: &'a dyn SignatureProbe,
    /// Several agents often start the same program.
    checked: RefCell<HashMap<PathBuf, Signature>>,
}

impl<'a> Assessor<'a> {
    pub fn new(signatures: &'a dyn SignatureProbe) -> Self {
        Self { signatures, checked: RefCell::default() }
    }

    fn signature(&self, path: &Path) -> Signature {
        if let Some(known) = self.checked.borrow().get(path) {
            return known.clone();
        }
        let signature = self.signatures.check(path);
        self.checked.borrow_mut().insert(path.to_path_buf(), signature.clone());
        signature
    }

    pub fn assess(&self, subject: Subject) -> AuditFinding {
        let Subject { kind, scope, name, config, enabled, mut reasons, .. } = subject;
        let mut signature = None;
        let program = subject.program.map(|written| {
            let (program, checked) = self.program(&name, &written, subject.arguments, &mut reasons);
            signature = checked;
            program
        });
        if program.is_none() && reasons.0.is_empty() {
            reasons.review(
                ReasonCode::NoProgram,
                "It does not say what to start, so it probably does nothing.",
            );
        }
        if let Some(libraries) = subject.injected {
            reasons.warn(
                ReasonCode::InjectsLibrary,
                format!(
                    "It loads extra code into the program ({libraries}). Developers do this for \
                     testing. Malware does it to hide."
                ),
            );
        }

        let mut reasons = reasons.0;
        // Keeps the order of equally serious reasons.
        reasons.sort_by_key(|reason| Reverse(reason.severity));
        let severity = reasons.first().map_or(Severity::Info, |reason| reason.severity);
        let config = config.as_deref().map(text);
        let place = config.as_ref().or(program.as_ref().map(|p| &p.path));
        AuditFinding {
            id: format!("{}:{}", kind.id(), place.unwrap_or(&name)),
            reveal: config.clone().or_else(|| {
                program.as_ref().filter(|p| p.exists == Some(true)).map(|p| p.path.clone())
            }),
            kind,
            scope,
            name,
            severity,
            recommendation: Recommendation::for_severity(severity),
            reasons,
            config,
            program,
            signature,
            enabled,
        }
    }

    fn program(
        &self,
        name: &str,
        written: &str,
        arguments: Vec<String>,
        reasons: &mut Reasons,
    ) -> (Program, Option<Signature>) {
        let Some(path) = resolve(written) else {
            reasons.review(
                ReasonCode::RelativePath,
                "Its settings do not give the full path of the program, so Sweep cannot tell what \
                 would start.",
            );
            let path = written.to_string();
            return (
                Program { path, exists: None, arguments, script: None, quarantined: None },
                None,
            );
        };
        let found = look_at(&path);
        explain_place(&path, found, "program", reasons);

        let code = interpreted(written, &arguments);
        let script = match code {
            Some(Code::Script(script)) => {
                reasons.review(
                    ReasonCode::Script,
                    format!(
                        "It uses {} to run the script {}. Nothing vouches for what the script \
                         does.",
                        file_name(written),
                        file_name(script)
                    ),
                );
                script.starts_with('/').then(|| PathBuf::from(script))
            }
            Some(Code::Inline) => {
                reasons.review(
                    ReasonCode::InlineCommand,
                    format!(
                        "It uses {} to run a command from its settings. Nothing vouches for what \
                         that command does.",
                        file_name(written)
                    ),
                );
                None
            }
            None => None,
        };
        if let Some(script) = &script {
            explain_place(script, look_at(script), "script", reasons);
        }

        let quarantined = is_quarantined(&path);
        let mut signature = None;
        match found {
            Found::Bundle | Found::Binary => {
                let checked = self.signature(&path);
                // That Apple made the shell is no reason to trust the script.
                if code.is_none() || checked.trust != Trust::Apple {
                    explain_signature(&checked, reasons);
                }
                if quarantined == Some(true)
                    && !checked.trust.is_identified()
                    && checked.trust != Trust::Unknown
                {
                    reasons.warn(
                        ReasonCode::DownloadedUnidentified,
                        "It was downloaded from the internet, and Apple does not know who made it.",
                    );
                }
                signature = Some(checked);
            }
            Found::Text => reasons.review(
                ReasonCode::Script,
                "It starts a script. Scripts are normally not signed, so nothing says who wrote \
                 it or whether it was changed.",
            ),
            _ => {}
        }

        // Apple's own items are in /System, where nobody else can add any.
        let trust = signature.as_ref().map(|s| s.trust);
        let not_apple = match trust {
            Some(Trust::Apple) => code.is_some(),
            Some(Trust::Unknown) => false,
            Some(_) => true,
            None => found == Found::Text,
        };
        if not_apple && name.to_ascii_lowercase().starts_with("com.apple.") {
            reasons.warn(
                ReasonCode::PretendsToBeApple,
                "Its name says it is from Apple, but Apple did not sign what it runs.",
            );
        }
        let program = Program {
            path: text(&path),
            exists: found.exists(),
            arguments,
            script: script.as_deref().map(text),
            quarantined,
        };
        (program, signature)
    }
}

/// The program launchd would start. `None` if that cannot be known.
fn resolve(written: &str) -> Option<PathBuf> {
    if written.starts_with('/') {
        return Some(PathBuf::from(written));
    }
    if written.contains('/') || written.starts_with('~') {
        return None;
    }
    DEFAULT_PATH.iter().map(|dir| Path::new(dir).join(written)).find(|path| path.is_file())
}

fn look_at(path: &Path) -> Found {
    if NETWORK.iter().any(|dir| path.starts_with(dir)) {
        return Found::OnNetwork;
    }
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
            return if disk_is_missing(path) { Found::DiskNotConnected } else { Found::Missing };
        }
        Err(_) => return Found::Unreadable,
    };
    if meta.is_dir() {
        return Found::Bundle;
    }
    // Opening a pipe would wait for ever.
    if !meta.is_file() {
        return Found::Unreadable;
    }
    let mut start = [0; 4];
    match File::open(path).and_then(|mut file| file.read_exact(&mut start)) {
        Ok(()) if is_mach_o(start) => Found::Binary,
        Ok(()) => Found::Text,
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Found::Text,
        Err(_) => Found::Unreadable,
    }
}

/// From <mach-o/loader.h> and <mach-o/fat.h>, in both byte orders.
fn is_mach_o(start: [u8; 4]) -> bool {
    const MAGIC: [u32; 4] = [0xfeed_face, 0xfeed_facf, 0xcafe_babe, 0xcafe_babf];
    MAGIC.contains(&u32::from_be_bytes(start)) || MAGIC.contains(&u32::from_le_bytes(start))
}

fn disk_is_missing(path: &Path) -> bool {
    let mut parts = path.strip_prefix("/Volumes").into_iter().flat_map(Path::components);
    parts.next().is_some_and(|disk| !Path::new("/Volumes").join(disk).exists())
}

/// Whether the file is marked as downloaded. `None` if that cannot be read.
fn is_quarantined(path: &Path) -> Option<bool> {
    if !cfg!(target_os = "macos") || NETWORK.iter().any(|dir| path.starts_with(dir)) {
        return None;
    }
    let mut value = [0u8; 1024];
    match rustix::fs::getxattr(path, "com.apple.quarantine", &mut value) {
        // Too long for the buffer still means that it is there.
        Ok(_) | Err(rustix::io::Errno::RANGE) => Some(true),
        #[cfg(target_os = "macos")]
        Err(rustix::io::Errno::NOATTR) => Some(false),
        Err(_) => None,
    }
}

fn explain_place(path: &Path, found: Found, what: &str, reasons: &mut Reasons) {
    if TEMPORARY.iter().any(|dir| path.starts_with(dir)) {
        reasons.warn(
            ReasonCode::TemporaryPlace,
            format!(
                "The {what} is in a folder for temporary files. Properly installed software does \
                 not start from there."
            ),
        );
    }
    match found {
        Found::Missing => reasons.review(
            ReasonCode::ProgramMissing,
            format!(
                "The {what} it should start is gone. This is usually left over from an app that \
                 was removed."
            ),
        ),
        Found::DiskNotConnected => reasons.review(
            ReasonCode::NotChecked,
            format!("The {what} is on a disk that is not connected, so Sweep could not check it."),
        ),
        Found::OnNetwork => reasons.review(
            ReasonCode::NotChecked,
            format!("The {what} is on a server. Sweep does not connect to it, so it is unchecked."),
        ),
        Found::Unreadable => reasons
            .review(ReasonCode::NotChecked, format!("Sweep was not able to look at the {what}.")),
        Found::Bundle | Found::Binary | Found::Text => {}
    }
}

fn explain_signature(signature: &Signature, reasons: &mut Reasons) {
    match signature.trust {
        Trust::Apple => {
            reasons.info(ReasonCode::Apple, "The program it starts is part of macOS.");
        }
        Trust::AppStore => {
            reasons.info(ReasonCode::AppStore, "The program comes from the App Store.");
        }
        Trust::DeveloperId => {
            let signer = signature.signer.as_deref().map_or("a known developer", company);
            let scanned = if signature.notarized == Some(true) {
                "Apple has scanned it for malware."
            } else {
                "This Mac has no proof that Apple scanned it, which is common for older software \
                 and small helpers."
            };
            reasons.info(ReasonCode::DeveloperId, format!("Signed by {signer}. {scanned}"));
        }
        Trust::OtherCertificate => reasons.review(
            ReasonCode::OtherCertificate,
            "It is signed, but not with a certificate for software that Apple lets developers \
             share. Apps from a company or from this Mac's own developer can look like this.",
        ),
        Trust::AdHoc => reasons.review(
            ReasonCode::AdHoc,
            "Its signature has no name, so nothing says who made it. That is normal for software \
             built on this Mac or installed with Homebrew.",
        ),
        Trust::Unsigned => reasons.review(
            ReasonCode::Unsigned,
            "It is not signed, so nothing says who made it or whether it was changed.",
        ),
        Trust::Broken => reasons.warn(
            ReasonCode::BrokenSignature,
            "Its signature no longer fits. The program was changed after it was signed, or it is \
             damaged.",
        ),
        Trust::Revoked => reasons.warn(
            ReasonCode::Revoked,
            "The certificate it was signed with was withdrawn. Apple does that when a developer \
             spreads malware or loses the certificate.",
        ),
        Trust::Unknown => reasons.review(
            ReasonCode::NotChecked,
            format!(
                "Sweep could not check who signed it ({}).",
                signature.error.as_deref().unwrap_or("no reason given")
            ),
        ),
    }
}

/// "Developer ID Application: Example Inc. (ABCDE12345)" is for "Example Inc.".
fn company(signer: &str) -> &str {
    let name = signer.split_once(": ").map_or(signer, |(_, name)| name);
    name.rsplit_once(" (").map_or(name, |(name, _)| name)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').find(|part| !part.is_empty()).unwrap_or(path)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_company_behind_a_certificate() {
        assert_eq!(company("Developer ID Application: A: B (C) (ABCDE12345)"), "A: B (C)");
        assert_eq!(company("me"), "me");
    }

    #[test]
    fn knows_machine_code_in_both_byte_orders() {
        for start in [[0xcf, 0xfa, 0xed, 0xfe], [0xca, 0xfe, 0xba, 0xbe]] {
            assert!(is_mach_o(start));
        }
        assert!(!is_mach_o(*b"#!/b"));
    }

    #[test]
    fn servers_are_never_contacted() {
        assert_eq!(look_at(Path::new("/net/example.com/x")), Found::OnNetwork);
        assert_eq!(look_at(Path::new("/Volumes/sweep-no-such-disk/x")), Found::DiskNotConnected);
        assert_eq!(look_at(Path::new("/sweep-no-such-file")), Found::Missing);
    }

    #[test]
    fn only_plain_names_are_looked_up_like_launchd_does() {
        assert!(resolve("sh").is_some_and(|p| p.ends_with("sh")));
        for unknown in ["~/x", "bin/x", "../x", "sweep-no-such-program"] {
            assert_eq!(resolve(unknown), None, "{unknown}");
        }
    }
}
