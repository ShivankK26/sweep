//! Everything that can end another process or open an app. Keep it small: like
//! `disk.rs` for files, this is the code to audit, and `clippy.toml` bans such calls
//! elsewhere. (`tool.rs` can also stop a program, but only one that it started.)
//!
//! * Always politely: an app is asked to quit, as its own menu does, so it can still
//!   save or refuse. Everything else gets `SIGTERM`. Nothing here can send `SIGKILL`.
//! * Only a process of this user, and never as root. A number alone does not name a
//!   process for long, so the time it started has to fit too. That is looked up right
//!   before the signal.
//! * None of it can be undone. [`crate::free`] decides and says so.

use std::{io, path::Path};

use rustix::process::{Pid, Signal, geteuid};

use crate::{free::simulators, memory, read_only::may_change, tool::Tools};

/// Names one process for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcessKey {
    pub pid: i32,
    /// See `memory::process::Reading`.
    pub started: u64,
}

/// Ends processes. A trait so tests can supply their own.
pub trait ProcessControl {
    fn is_running(&self, process: ProcessKey) -> bool;

    /// Sends `SIGTERM`. Success means that it was asked, not that it ended.
    fn ask_to_end(&self, process: ProcessKey) -> io::Result<()>;

    /// Asks an app to quit. It may ask the user about unsaved changes, or refuse.
    fn ask_app_to_quit(&self, process: ProcessKey) -> io::Result<()>;

    /// Opens an app in the background.
    fn open_app(&self, bundle: &Path) -> io::Result<()>;

    /// Waits until the simulator has shut down.
    fn shut_down_simulator(&self, device: &str) -> io::Result<()>;
}

/// The real thing.
#[derive(Clone, Debug)]
pub struct SystemControl {
    tools: Tools,
}

impl SystemControl {
    pub fn new(tools: Tools) -> Self {
        Self { tools }
    }
}

/// Refuses everything that is not clearly a process of this user that still runs.
fn checked(process: ProcessKey) -> io::Result<Pid> {
    may_change()?;
    let refused = |why: &str| Err(io::Error::new(io::ErrorKind::PermissionDenied, why));
    let user = geteuid();
    if user.is_root() {
        return refused("Undust does not end processes as root");
    }
    // 0 and negative numbers mean whole groups, and 1 is launchd.
    if process.pid <= 1 || process.pid == std::process::id() as i32 {
        return refused("Undust never ends this process");
    }
    let Some(now) = memory::process(process.pid) else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "it is no longer running"));
    };
    if process.started == 0 || now.started != process.started {
        return Err(io::Error::new(io::ErrorKind::NotFound, "it is no longer running"));
    }
    if now.owner != Some(user.as_raw()) {
        return refused("it does not belong to you");
    }
    Pid::from_raw(process.pid).ok_or_else(|| io::ErrorKind::InvalidInput.into())
}

impl ProcessControl for SystemControl {
    fn is_running(&self, process: ProcessKey) -> bool {
        memory::process(process.pid).is_some_and(|now| now.started == process.started)
    }

    #[allow(clippy::disallowed_methods)]
    fn ask_to_end(&self, process: ProcessKey) -> io::Result<()> {
        Ok(rustix::process::kill_process(checked(process)?, Signal::TERM)?)
    }

    #[cfg(target_os = "macos")]
    fn ask_app_to_quit(&self, process: ProcessKey) -> io::Result<()> {
        checked(process)?;
        macos::ask_app_to_quit(process.pid)
    }

    #[cfg(target_os = "macos")]
    fn open_app(&self, bundle: &Path) -> io::Result<()> {
        may_change()?;
        macos::open_app(bundle)
    }

    #[cfg(not(target_os = "macos"))]
    fn ask_app_to_quit(&self, _process: ProcessKey) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    #[cfg(not(target_os = "macos"))]
    fn open_app(&self, _bundle: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn shut_down_simulator(&self, device: &str) -> io::Result<()> {
        if geteuid().is_root() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        simulators::shut_down(&self.tools, device).map_err(io::Error::other)
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos {
    use std::{ffi::c_void, io, path::Path};

    use objc2_app_kit::NSRunningApplication;
    use objc2_core_foundation::CFURL;

    pub fn ask_app_to_quit(pid: i32) -> io::Result<()> {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid).ok_or_else(
            || io::Error::new(io::ErrorKind::NotFound, "macOS does not list this app"),
        )?;
        // Not `forceTerminate`, which is a SIGKILL.
        if app.terminate() {
            Ok(())
        } else {
            Err(io::Error::other("macOS could not ask it to quit"))
        }
    }

    // From <CoreServices/LaunchServices/LSOpen.h>. Its replacement answers in a block
    // on another thread, which a command line tool has no use for.
    #[repr(C)]
    struct LaunchSpec {
        app: *const CFURL,
        items: *const c_void,
        parameters: *const c_void,
        flags: u32,
        reference: *mut c_void,
    }
    const DEFAULTS: u32 = 0x1;
    const DO_NOT_SWITCH: u32 = 0x200;

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn LSOpenFromURLSpec(spec: *const LaunchSpec, opened: *mut *const CFURL) -> i32;
    }

    pub fn open_app(bundle: &Path) -> io::Result<()> {
        let url = CFURL::from_directory_path(bundle).ok_or(io::ErrorKind::InvalidInput)?;
        let spec = LaunchSpec {
            app: &*url,
            items: std::ptr::null(),
            parameters: std::ptr::null(),
            flags: DEFAULTS | DO_NOT_SWITCH,
            reference: std::ptr::null_mut(),
        };
        // SAFETY: `spec` and what it points to outlive the call, and the result may be
        // null.
        match unsafe { LSOpenFromURLSpec(&spec, std::ptr::null_mut()) } {
            0 => Ok(()),
            code => Err(io::Error::other(format!("macOS could not open it (error {code})"))),
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::process::{Child, Command};

    use super::*;

    fn control() -> SystemControl {
        SystemControl::new(Tools::in_dirs(Path::new("/"), []))
    }

    fn sleeper() -> (Child, ProcessKey) {
        let child = Command::new("sleep").arg("60").spawn().unwrap();
        let pid = child.id() as i32;
        (child, ProcessKey { pid, started: memory::process(pid).unwrap().started })
    }

    #[test]
    fn a_process_is_asked_to_end_and_not_killed() {
        use std::os::unix::process::ExitStatusExt;
        if geteuid().is_root() {
            return;
        }
        let (mut child, key) = sleeper();
        assert!(control().is_running(key));
        control().ask_to_end(key).unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(Signal::TERM.as_raw()));
        assert!(!control().is_running(key));
        assert_eq!(control().ask_to_end(key).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_reused_number_and_special_processes_are_refused() {
        let (mut child, key) = sleeper();
        let me = std::process::id() as i32;
        let started = memory::process(me).unwrap().started;
        for wrong in [
            // Another process had this number when Undust looked.
            ProcessKey { started: key.started + 1, ..key },
            ProcessKey { started: 0, ..key },
            ProcessKey { pid: me, started },
            ProcessKey { pid: 1, started: 0 },
            ProcessKey { pid: 0, started: 0 },
            ProcessKey { pid: -1, started: 0 },
            ProcessKey { pid: -key.pid, ..key },
        ] {
            assert!(control().ask_to_end(wrong).is_err(), "{wrong:?}");
            assert!(control().ask_app_to_quit(wrong).is_err(), "{wrong:?}");
        }
        assert!(child.try_wait().unwrap().is_none(), "it still runs");
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn processes_of_others_are_refused() {
        if geteuid().is_root() {
            return;
        }
        // launchd or init, the only one that surely belongs to somebody else.
        let Some(first) = memory::process(1) else { return };
        assert_ne!(first.owner, Some(geteuid().as_raw()));
        let other = ProcessKey { pid: 1, started: first.started };
        assert!(control().ask_to_end(other).is_err());
    }

    /// With the real TextEdit. Without a login session there is nothing to test.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_app_is_opened_and_asked_to_quit() {
        use std::{thread::sleep, time::Duration};
        let app = Path::new("/System/Applications/TextEdit.app");
        let find = || {
            let program = app.join("Contents/MacOS/TextEdit");
            let pid = crate::in_use::macos::all_pids().unwrap().into_iter().find(|&pid| {
                crate::in_use::macos::executable_path(pid).is_some_and(|path| path == program)
            })?;
            Some(ProcessKey { pid, started: memory::process(pid)?.started })
        };
        let until = |wanted: bool| {
            (0..100).find_map(|_| {
                sleep(Duration::from_millis(200));
                (find().is_some() == wanted).then(find)
            })
        };
        // Do not disturb the TextEdit of whoever runs the tests.
        if find().is_some() || std::env::var_os("CI").is_none() {
            return;
        }
        control().open_app(app).unwrap();
        let key = until(true).expect("it opened").unwrap();
        sleep(Duration::from_secs(3));
        // Needs a permission that a user would give by hand.
        if std::env::var_os("UNDUST_MAY_ASK_TEXTEDIT").is_some() {
            use crate::free::{Facts, SystemFacts};
            let facts = SystemFacts::new(Path::new("/"), Tools::in_dirs(Path::new("/"), []));
            let documents = facts.documents("com.apple.TextEdit").unwrap();
            assert_eq!(documents.unsaved, 0, "{documents:?}");
            let error = facts.documents("com.example.not-running").unwrap_err();
            assert!(!error.is_empty());
        }
        control().ask_app_to_quit(key).unwrap();
        assert!(until(false).is_some(), "it quit");
        assert!(control().open_app(Path::new("/Applications/No Such App.app")).is_err());
    }
}
