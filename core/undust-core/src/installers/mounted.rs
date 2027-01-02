//! What macOS knows about files besides their content: which disk images are open, and what
//! is a download.

use std::path::{Path, PathBuf};

use plist::Value;

use crate::{Tools, audit::is_quarantined, audit::plist::parse};

/// A trait so that tests can supply their own answers.
pub trait InstallerProbe {
    /// The disk images that are open right now. An error means "unknown", and then every
    /// disk image stays.
    fn mounted_images(&self) -> Result<Vec<MountedImage>, String>;

    /// Whether macOS or a browser marked the file as downloaded.
    fn is_download(&self, path: &Path) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountedImage {
    pub file: PathBuf,
    /// Where its volumes are. Empty if it has none that show.
    pub volumes: Vec<PathBuf>,
}

/// Asks macOS. The only program it starts is `hdiutil info`.
pub struct SystemInstallerProbe<'a>(pub &'a Tools);

impl InstallerProbe for SystemInstallerProbe<'_> {
    fn mounted_images(&self) -> Result<Vec<MountedImage>, String> {
        read(&self.0.ask_about_disk_images()?)
    }

    fn is_download(&self, path: &Path) -> bool {
        is_quarantined(path) == Some(true) || has_source(path)
    }
}

/// Where a browser got the file from. Unlike the quarantine mark, this stays for ever.
#[cfg(target_os = "macos")]
fn has_source(path: &Path) -> bool {
    let mut value = [0u8; 1];
    let read = rustix::fs::lgetxattr(path, "com.apple.metadata:kMDItemWhereFroms", &mut value[..]);
    // Too long for the buffer means that it is there.
    matches!(read, Ok(1..) | Err(rustix::io::Errno::RANGE))
}

#[cfg(not(target_os = "macos"))]
fn has_source(_: &Path) -> bool {
    false
}

/// Reads what `hdiutil info -plist` prints. What makes no sense is an error, because "none"
/// would let an open image go.
fn read(answer: &str) -> Result<Vec<MountedImage>, String> {
    let strange = || "'hdiutil info' gave a strange answer".to_string();
    let Ok(Value::Dictionary(answer)) = parse(answer.as_bytes()) else { return Err(strange()) };
    let images = answer.get("images").and_then(Value::as_array).ok_or_else(strange)?;
    let read = |image: &Value| {
        let image = image.as_dictionary()?;
        let file = image.get("image-path")?.as_string()?;
        let parts = image.get("system-entities").and_then(Value::as_array);
        let volumes = parts.into_iter().flatten().filter_map(|part| {
            Some(PathBuf::from(part.as_dictionary()?.get("mount-point")?.as_string()?))
        });
        Some(MountedImage { file: file.into(), volumes: volumes.collect() })
    };
    images.iter().map(|image| read(image).ok_or_else(strange)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_images_are_read_from_what_hdiutil_prints() {
        let answer = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>framework</key><string>671</string>
  <key>images</key><array><dict>
    <key>image-path</key><string>/Users/alex/Downloads/Tool.dmg</string>
    <key>writeable</key><false/>
    <key>system-entities</key><array>
      <dict><key>dev-entry</key><string>/dev/disk4</string></dict>
      <dict><key>dev-entry</key><string>/dev/disk4s1</string>
        <key>mount-point</key><string>/Volumes/Tool</string></dict>
    </array>
  </dict></array>
</dict></plist>"#;
        let expected = MountedImage {
            file: "/Users/alex/Downloads/Tool.dmg".into(),
            volumes: vec!["/Volumes/Tool".into()],
        };
        assert_eq!(read(answer), Ok(vec![expected]));
        let none = r#"<plist version="1.0"><dict><key>images</key><array/></dict></plist>"#;
        assert_eq!(read(none), Ok(vec![]));
        for strange in [
            "",
            "hdiutil: info failed",
            r#"<plist version="1.0"><dict/></plist>"#,
            r#"<plist version="1.0"><dict><key>images</key><array><dict/></array></dict></plist>"#,
        ] {
            assert!(read(strange).is_err(), "{strange}");
        }
    }
}
