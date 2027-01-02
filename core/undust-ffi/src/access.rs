//! What the onboarding and the partial mode banner need from [`undust_core::access`].

use std::path::Path;

use undust_core::access;

/// Mirrors [`access::FullDiskAccess`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FullDiskAccess {
    Granted,
    NotGranted,
    /// macOS gave no clear answer. Never show this as granted.
    Unknown,
}

impl From<access::FullDiskAccess> for FullDiskAccess {
    fn from(access: access::FullDiskAccess) -> Self {
        match access {
            access::FullDiskAccess::Granted => Self::Granted,
            access::FullDiskAccess::NotGranted => Self::NotGranted,
            access::FullDiskAccess::Unknown => Self::Unknown,
        }
    }
}

/// Asks macOS whether this app may read everything. Only looks, and never makes
/// macOS show a prompt.
#[uniffi::export]
pub fn full_disk_access(home: String) -> FullDiskAccess {
    access::full_disk_access(Path::new(&home)).into()
}

/// The names of everything Undust skips without Full Disk Access.
#[uniffi::export]
pub fn protected_area_names() -> Vec<String> {
    access::protected_areas(Path::new("/")).into_iter().map(|area| area.name).collect()
}
