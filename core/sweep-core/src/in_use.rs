//! In-use checks: is the app that owns this data running right now?

use std::io;

use serde::Serialize;

/// Result of an in-use check. Not knowing is its own answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum InUse {
    /// The rule has nothing to check, e.g. for old log files.
    NotApplicable,
    No,
    Yes {
        evidence: String,
    },
    Unknown {
        reason: String,
    },
}

impl InUse {
    /// Whether it is safe to pre-select. Unknown counts as "no".
    pub fn is_clear(&self) -> bool {
        matches!(self, InUse::NotApplicable | InUse::No)
    }
}

/// Lists running programs. A trait so tests can supply their own.
pub trait InUseProbe {
    /// Executable names of all running processes, without folders.
    fn running_processes(&self) -> io::Result<Vec<String>>;
}

/// Asks the operating system. Implemented on macOS only for now; elsewhere every
/// process check comes back as [`InUse::Unknown`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemProbe;

impl InUseProbe for SystemProbe {
    #[cfg(target_os = "macos")]
    fn running_processes(&self) -> io::Result<Vec<String>> {
        macos::running_processes()
    }

    #[cfg(not(target_os = "macos"))]
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "process checks are only available on macOS",
        ))
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos {
    use std::{ffi::c_void, io, path::Path};

    pub fn running_processes() -> io::Result<Vec<String>> {
        // SAFETY: a null buffer asks only for the number of processes.
        let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        if count <= 0 {
            return Err(io::Error::last_os_error());
        }
        // Leave room for processes that start between the two calls.
        let mut pids = vec![0 as libc::pid_t; count as usize + 64];
        let bytes = (pids.len() * size_of::<libc::pid_t>()) as libc::c_int;
        // SAFETY: `pids` is valid for writes of `bytes` bytes.
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
        if count <= 0 {
            return Err(io::Error::last_os_error());
        }
        pids.truncate(count as usize);
        Ok(pids.into_iter().filter_map(executable_name).collect())
    }

    /// `None` for the kernel and for processes that already ended.
    fn executable_name(pid: libc::pid_t) -> Option<String> {
        let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: `buffer` is valid for writes of its full length.
        let len = unsafe {
            libc::proc_pidpath(pid, buffer.as_mut_ptr().cast::<c_void>(), buffer.len() as u32)
        };
        let path = std::str::from_utf8(buffer.get(..usize::try_from(len).ok()?)?).ok()?;
        Some(Path::new(path).file_name()?.to_str()?.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_is_not_clear() {
        assert!(InUse::No.is_clear() && InUse::NotApplicable.is_clear());
        assert!(!InUse::Unknown { reason: String::new() }.is_clear());
        assert!(!InUse::Yes { evidence: String::new() }.is_clear());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finds_this_test_process() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_str().unwrap().to_string();
        assert!(SystemProbe.running_processes().unwrap().contains(&me));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn is_a_stub_elsewhere() {
        let error = SystemProbe.running_processes().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    }
}
