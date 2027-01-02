//! Apps outside of the usual folders. Files of an app in `~/Downloads` or on
//! another disk are not leftovers.

use std::path::PathBuf;

/// Knows where apps are. A trait so tests can supply their own.
pub trait AppRegistry {
    /// Every place with an app of this id, except the Trash.
    fn find(&self, bundle_id: &str) -> Vec<PathBuf>;
}

/// Asks Launch Services, which knows every app this Mac has seen. Starts no
/// program. Elsewhere it knows nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemRegistry;

impl AppRegistry for SystemRegistry {
    #[cfg(target_os = "macos")]
    fn find(&self, bundle_id: &str) -> Vec<PathBuf> {
        macos::find(bundle_id)
    }

    #[cfg(not(target_os = "macos"))]
    fn find(&self, _bundle_id: &str) -> Vec<PathBuf> {
        Vec::new()
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos {
    use std::{ffi::c_void, path::PathBuf, ptr::NonNull};

    use objc2_core_foundation::{CFArray, CFRetained, CFString, CFURL};

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        // From <CoreServices/LaunchServices/LSInfo.h>. Its replacement is part of
        // AppKit, which a command line tool should not need.
        fn LSCopyApplicationURLsForBundleIdentifier(
            id: &CFString,
            error: *mut *mut c_void,
        ) -> *mut CFArray<CFURL>;
    }

    pub fn find(bundle_id: &str) -> Vec<PathBuf> {
        let id = CFString::from_str(bundle_id);
        // SAFETY: `id` is a valid string, and the error may be null.
        let urls = unsafe { LSCopyApplicationURLsForBundleIdentifier(&id, std::ptr::null_mut()) };
        // SAFETY: a "Copy" function hands over one reference.
        let Some(urls) = NonNull::new(urls).map(|urls| unsafe { CFRetained::from_raw(urls) })
        else {
            return Vec::new();
        };
        let in_trash =
            |path: &PathBuf| path.iter().any(|name| name == ".Trash" || name == ".Trashes");
        urls.iter().filter_map(|url| url.to_file_path()).filter(|path| !in_trash(path)).collect()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn knows_finder() {
            let paths = find("com.apple.finder");
            assert!(paths.iter().any(|path| path.ends_with("Finder.app")), "{paths:?}");
            assert!(find("com.example.undust-no-such-app").is_empty());
        }
    }
}
