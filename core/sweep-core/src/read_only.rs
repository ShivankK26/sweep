//! A tripwire for work that may only look, such as a scheduled check.
//!
//! Inside of [`read_only`], everything that could change something outside of Sweep
//! refuses with an error: `disk.rs`, the macOS Trash, `processes.rs`, and starting
//! programs. So does `network.rs`. A check has no reason to call any of them. This makes sure that a
//! mistake in it, now or later, changes nothing.
//!
//! It counts for the calling thread. The threads that a scan starts to read folders
//! and files are not covered, and call none of these either.

use std::{cell::Cell, io};

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// Does `work`, and refuses every change that it tries to make.
pub(crate) fn read_only<T>(work: impl FnOnce() -> T) -> T {
    struct Leave;
    impl Drop for Leave {
        fn drop(&mut self) {
            DEPTH.set(DEPTH.get() - 1);
        }
    }
    DEPTH.set(DEPTH.get() + 1);
    // Also when `work` panics.
    let _leave = Leave;
    work()
}

/// To be asked before every change.
pub(crate) fn may_change() -> io::Result<()> {
    if DEPTH.get() == 0 {
        return Ok(());
    }
    Err(io::Error::new(io::ErrorKind::PermissionDenied, "a scheduled check may only look"))
}

#[test]
fn it_ends_with_the_work() {
    assert!(may_change().is_ok());
    read_only(|| {
        read_only(|| assert!(may_change().is_err()));
        assert!(may_change().is_err());
    });
    assert!(may_change().is_ok());
    assert!(std::panic::catch_unwind(|| read_only(|| panic!("on purpose"))).is_err());
    assert!(may_change().is_ok());
}
