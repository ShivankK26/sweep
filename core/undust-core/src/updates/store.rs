//! Asks Apple which version of an app is in the App Store.

use serde::Deserialize;

use super::version::is_version;
use crate::uninstall::apps::is_bundle_id;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreApp {
    pub version: String,
    /// The number in its address.
    pub id: u64,
    pub needs_macos: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("the answer of the App Store cannot be understood")]
    Malformed,
    #[error("the App Store in the US does not list it, and Undust asks no other")]
    NotListed,
}

/// The question for one app: its bundle id, and nothing else. `None` if that could
/// not be put into an address.
pub fn question(bundle_id: &str) -> Option<String> {
    is_bundle_id(bundle_id).then(|| {
        format!("https://itunes.apple.com/lookup?entity=desktopSoftware&bundleId={bundle_id}")
    })
}

pub fn read(answer: &[u8], bundle_id: &str) -> Result<StoreApp, StoreError> {
    #[derive(Deserialize)]
    struct Answer {
        results: Vec<serde_json::Value>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Found {
        /// `software` is the version for the iPhone.
        kind: String,
        bundle_id: String,
        version: String,
        track_id: u64,
        minimum_os_version: Option<String>,
    }
    let answer: Answer = serde_json::from_slice(answer).map_err(|_| StoreError::Malformed)?;
    answer
        .results
        .into_iter()
        .filter_map(|result| serde_json::from_value::<Found>(result).ok())
        .find(|found| {
            found.kind == "mac-software"
                && found.bundle_id.eq_ignore_ascii_case(bundle_id)
                && is_version(&found.version)
        })
        .map(|found| StoreApp {
            version: found.version,
            id: found.track_id,
            needs_macos: found.minimum_os_version,
        })
        .ok_or(StoreError::NotListed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_bundle_id_is_ever_sent() {
        assert_eq!(
            question("com.example.app").unwrap(),
            "https://itunes.apple.com/lookup?entity=desktopSoftware&bundleId=com.example.app"
        );
        for id in ["", "app", "com.example&country=de", "com.example/../x", "com.ex ample"] {
            assert_eq!(question(id), None, "{id}");
        }
    }

    #[test]
    fn the_version_for_the_mac_is_used() {
        let answer = r#"{"resultCount": 3, "results": [{"kind": "ebook"},
            {"kind": "software", "bundleId": "com.example.app", "version": "9.9", "trackId": 1},
            {"kind": "mac-software", "bundleId": "com.example.App", "version": "2.4",
             "trackId": 497799835, "minimumOsVersion": "14.0", "price": 0}]}"#;
        let app = read(answer.as_bytes(), "com.example.app").unwrap();
        assert_eq!((app.version.as_str(), app.id), ("2.4", 497_799_835));
        assert_eq!(app.needs_macos.as_deref(), Some("14.0"));
        assert_eq!(read(answer.as_bytes(), "com.other"), Err(StoreError::NotListed));
        assert_eq!(read(b"{\"results\": []}", "com.x"), Err(StoreError::NotListed));
        assert_eq!(read(b"<html>", "com.x"), Err(StoreError::Malformed));
    }
}
