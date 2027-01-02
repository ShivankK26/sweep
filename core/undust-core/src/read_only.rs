//! A tripwire for work that may only look, such as a scheduled check.
//!
//! Inside of [`read_only`], everything that could change something outside of Undust
//! refuses with an error: `disk.rs`, the macOS Trash, `processes.rs`, and starting
//! programs. So does `network.rs`. A check has no reason to call any of them. This makes sure that a
//! mistake in it, now or later, changes nothing.
//!
//! It counts for the calling thread. The threads that a scan starts to read folders
//! and files are not covered, and call none of these either.
//!
//! [`only_ask`] is the same for a report, which also asks other programs. There, `tool.rs`
//! still starts what it knows to be a question, and nothing else.

use std::{cell::Cell, io, thread::LocalKey};

type Depth = Cell<u32>;

thread_local! {
    static NO_CHANGES: Depth = const { Cell::new(0) };
    static NO_QUESTIONS: Depth = const { Cell::new(0) };
}

/// Does `work`, and refuses every change that it tries to make. Starts no programs.
pub(crate) fn read_only<T>(work: impl FnOnce() -> T) -> T {
    only_ask(|| within(&NO_QUESTIONS, work))
}

/// Does `work`, and refuses every change that it tries to make. Programs may be asked.
pub(crate) fn only_ask<T>(work: impl FnOnce() -> T) -> T {
    within(&NO_CHANGES, work)
}

fn within<T>(depth: &'static LocalKey<Depth>, work: impl FnOnce() -> T) -> T {
    struct Leave(&'static LocalKey<Depth>);
    impl Drop for Leave {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }
    depth.set(depth.get() + 1);
    // Also when `work` panics.
    let _leave = Leave(depth);
    work()
}

/// To be asked before every change.
pub(crate) fn may_change() -> io::Result<()> {
    allowed(NO_CHANGES.get())
}

/// To be asked before a program starts that only answers a question.
pub(crate) fn may_ask() -> io::Result<()> {
    allowed(NO_QUESTIONS.get())
}

fn allowed(depth: u32) -> io::Result<()> {
    if depth == 0 {
        return Ok(());
    }
    Err(io::Error::new(io::ErrorKind::PermissionDenied, "a check or report may only look"))
}

#[test]
fn it_ends_with_the_work() {
    assert!(may_change().is_ok());
    read_only(|| {
        read_only(|| assert!(may_change().is_err()));
        assert!(may_change().is_err() && may_ask().is_err());
    });
    assert!(may_change().is_ok() && may_ask().is_ok());
    only_ask(|| {
        assert!(may_change().is_err() && may_ask().is_ok());
        read_only(|| assert!(may_ask().is_err()));
        assert!(may_change().is_err() && may_ask().is_ok());
    });
    assert!(may_change().is_ok());
    assert!(std::panic::catch_unwind(|| read_only(|| panic!("on purpose"))).is_err());
    assert!(may_change().is_ok());
}
