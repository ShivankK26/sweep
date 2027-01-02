//! Who signed a program, and does the signature still fit?
//!
//! Asks macOS's Security framework directly. No other program is started and the
//! network is not used.

use std::path::Path;

use serde::Serialize;

/// The result of a signature check, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    /// Part of macOS.
    Apple,
    AppStore,
    /// A developer Apple knows by name.
    DeveloperId,
    /// Signed with a certificate that Apple does not vouch for, or one that is
    /// only for development.
    OtherCertificate,
    /// A signature without a name. Many compilers add one by themselves.
    AdHoc,
    Unsigned,
    /// The program changed after it was signed.
    Broken,
    /// Apple or the developer withdrew the certificate.
    Revoked,
    /// Undust could not check.
    Unknown,
}

impl Trust {
    pub fn label(self) -> &'static str {
        match self {
            Self::Apple => "Apple",
            Self::AppStore => "App Store",
            Self::DeveloperId => "Developer ID",
            Self::OtherCertificate => "Unverified certificate",
            Self::AdHoc => "No name (ad hoc)",
            Self::Unsigned => "Not signed",
            Self::Broken => "Broken",
            Self::Revoked => "Certificate revoked",
            Self::Unknown => "Could not be checked",
        }
    }

    /// Whether Apple knows who made it.
    pub fn is_identified(self) -> bool {
        matches!(self, Self::Apple | Self::AppStore | Self::DeveloperId)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Signature {
    pub trust: Trust,
    /// The name the program was signed under, like `com.example.app`.
    pub identifier: Option<String>,
    /// Only when Apple vouches for it: anyone can write anything in here.
    pub team_id: Option<String>,
    /// Name on the certificate.
    pub signer: Option<String>,
    /// `true` if this Mac has proof that Apple scanned it. Otherwise `None`: the
    /// proof may exist online, and Undust does not ask.
    pub notarized: Option<bool>,
    /// What macOS said when the check failed.
    pub error: Option<String>,
}

impl Signature {
    pub fn new(trust: Trust) -> Self {
        Self { trust, identifier: None, team_id: None, signer: None, notarized: None, error: None }
    }

    pub fn unknown(why: impl Into<String>) -> Self {
        Self { error: Some(why.into()), ..Self::new(Trust::Unknown) }
    }
}

/// Checks signatures. A trait so tests can supply their own.
pub trait SignatureProbe {
    /// `path` is a program or a bundle.
    fn check(&self, path: &Path) -> Signature;
}

/// Asks macOS. Elsewhere every answer is [`Trust::Unknown`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemSignatures;

impl SignatureProbe for SystemSignatures {
    #[cfg(target_os = "macos")]
    fn check(&self, path: &Path) -> Signature {
        macos::check(path)
    }

    #[cfg(not(target_os = "macos"))]
    fn check(&self, _path: &Path) -> Signature {
        Signature::unknown("signatures can only be checked on macOS")
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos {
    use std::ptr::NonNull;

    use objc2_core_foundation::{
        CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, ConcreteType,
    };
    use objc2_security::{
        SecCSFlags, SecCertificate, SecCode, SecRequirement, SecStaticCode, errSecCSUnsigned,
        kSecCSSigningInformation, kSecCodeInfoCertificates, kSecCodeInfoFlags,
        kSecCodeInfoIdentifier, kSecCodeInfoTeamIdentifier,
    };

    use super::*;

    // From <Security/SecStaticCode.h>. Resources are the other files of an app.
    // Reading all of them takes long, and the program is what gets started.
    const DO_NOT_VALIDATE_RESOURCES: u32 = 1 << 2;
    // From <Security/CSCommon.h>.
    const FLAG_ADHOC: i64 = 0x2;
    // From <Security/cssmerr.h>.
    const CERT_EXPIRED: i32 = -2_147_409_654;
    const CERT_REVOKED: i32 = -2_147_409_652;
    const NOT_TRUSTED: i32 = -2_147_409_622;

    // The language is described in Apple's "Code Signing Requirement Language".
    const APPLE: &str = "anchor apple";
    const APP_STORE: &str = "anchor apple generic and \
         certificate leaf[field.1.2.840.113635.100.6.1.9] exists";
    const DEVELOPER_ID: &str = "anchor apple generic and \
         certificate 1[field.1.2.840.113635.100.6.2.6] exists and \
         certificate leaf[field.1.2.840.113635.100.6.1.13] exists";
    const NOTARIZED: &str = "notarized";

    pub fn check(path: &Path) -> Signature {
        let code = match open(path) {
            Ok(code) => code,
            Err(status) if status == errSecCSUnsigned => return Signature::new(Trust::Unsigned),
            Err(status) => return Signature::unknown(message(status)),
        };
        let status = validate(&code, None);
        if status == errSecCSUnsigned {
            return Signature::new(Trust::Unsigned);
        }
        let info = Info::of(&code);
        let mut signature = Signature {
            identifier: info.as_ref().and_then(|i| i.text(unsafe { kSecCodeInfoIdentifier })),
            signer: info.as_ref().and_then(Info::signer),
            error: (status != 0).then(|| message(status)),
            ..Signature::new(Trust::Unknown)
        };
        let meets = |requirement: &str| {
            create_requirement(requirement).is_some_and(|r| validate(&code, Some(&r)) == 0)
        };
        signature.trust = match status {
            0 if info.as_ref().is_some_and(Info::is_adhoc) => Trust::AdHoc,
            0 if meets(APPLE) => Trust::Apple,
            0 if meets(APP_STORE) => Trust::AppStore,
            0 if meets(DEVELOPER_ID) => Trust::DeveloperId,
            0 | NOT_TRUSTED | CERT_EXPIRED => Trust::OtherCertificate,
            CERT_REVOKED => Trust::Revoked,
            // The errors of code signing itself, like "signature is invalid".
            -67_100..=-66_900 => Trust::Broken,
            // Anything else, like a file that cannot be read, proves nothing.
            _ => Trust::Unknown,
        };
        if matches!(signature.trust, Trust::AppStore | Trust::DeveloperId) {
            signature.team_id =
                info.as_ref().and_then(|i| i.text(unsafe { kSecCodeInfoTeamIdentifier }));
            signature.notarized = meets(NOTARIZED).then_some(true);
        }
        signature
    }

    fn open(path: &Path) -> Result<CFRetained<SecStaticCode>, i32> {
        const NO_SUCH_FILE: i32 = -43;
        let url = if path.is_dir() {
            CFURL::from_directory_path(path)
        } else {
            CFURL::from_file_path(path)
        };
        let url = url.ok_or(NO_SUCH_FILE)?;
        let mut code: *const SecStaticCode = std::ptr::null();
        // SAFETY: `code` is a valid place for the result.
        let status = unsafe {
            SecStaticCode::create_with_path(&url, SecCSFlags::empty(), NonNull::from(&mut code))
        };
        match NonNull::new(code.cast_mut()) {
            // SAFETY: a "Create" function hands over one reference.
            Some(code) if status == 0 => Ok(unsafe { CFRetained::from_raw(code) }),
            _ => Err(if status == 0 { NO_SUCH_FILE } else { status }),
        }
    }

    fn validate(code: &SecStaticCode, requirement: Option<&SecRequirement>) -> i32 {
        let flags =
            SecCSFlags::NoNetworkAccess | SecCSFlags::from_bits_retain(DO_NOT_VALIDATE_RESOURCES);
        // SAFETY: all arguments are valid references.
        unsafe { code.check_validity(flags, requirement) }
    }

    fn create_requirement(text: &str) -> Option<CFRetained<SecRequirement>> {
        let mut requirement: *mut SecRequirement = std::ptr::null_mut();
        // SAFETY: `requirement` is a valid place for the result.
        let status = unsafe {
            SecRequirement::create_with_string(
                &CFString::from_str(text),
                SecCSFlags::empty(),
                NonNull::from(&mut requirement),
            )
        };
        // SAFETY: a "Create" function hands over one reference.
        let requirement = NonNull::new(requirement).map(|r| unsafe { CFRetained::from_raw(r) });
        requirement.filter(|_| status == 0)
    }

    fn message(status: i32) -> String {
        // SAFETY: there are no requirements for this call.
        let text =
            unsafe { objc2_security::SecCopyErrorMessageString(status, std::ptr::null_mut()) };
        text.map_or_else(|| format!("error {status}"), |text| text.to_string())
    }

    struct Info(CFRetained<CFDictionary<CFString, CFType>>);

    impl Info {
        fn of(code: &SecStaticCode) -> Option<Self> {
            let mut info: *const CFDictionary = std::ptr::null();
            // SAFETY: `info` is a valid place for the result.
            let status = unsafe {
                SecCode::copy_signing_information(
                    code,
                    SecCSFlags::from_bits_retain(kSecCSSigningInformation),
                    NonNull::from(&mut info),
                )
            };
            // SAFETY: a "Copy" function hands over one reference.
            let info = NonNull::new(info.cast_mut()).map(|i| unsafe { CFRetained::from_raw(i) })?;
            // SAFETY: the keys are strings, and every object is a `CFType`.
            (status == 0).then(|| Self(unsafe { CFRetained::cast_unchecked(info) }))
        }

        fn get<T: ConcreteType>(&self, key: &CFString) -> Option<CFRetained<T>> {
            self.0.get(key)?.downcast().ok()
        }

        fn text(&self, key: &CFString) -> Option<String> {
            self.get::<CFString>(key).map(|text| text.to_string()).filter(|text| !text.is_empty())
        }

        fn is_adhoc(&self) -> bool {
            // SAFETY: reading a constant of the framework.
            self.get::<CFNumber>(unsafe { kSecCodeInfoFlags })
                .and_then(|flags| flags.as_i64())
                .is_some_and(|flags| flags & FLAG_ADHOC != 0)
        }

        /// The name on the certificate the program was signed with.
        fn signer(&self) -> Option<String> {
            // SAFETY: reading a constant of the framework.
            let chain = self.get::<CFArray>(unsafe { kSecCodeInfoCertificates })?;
            // SAFETY: every object is a `CFType`.
            let chain: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(chain) };
            let leaf = chain.get(0)?.downcast::<SecCertificate>().ok()?;
            // SAFETY: `leaf` is a certificate.
            Some(unsafe { leaf.subject_summary() }?.to_string())
        }
    }
}
