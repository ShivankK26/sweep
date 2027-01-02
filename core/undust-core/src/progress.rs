//! How far a scan or a cleanup is, for another thread to look at.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Starting,
    /// Looking for what the rules describe. Steps are rules.
    Searching,
    /// Steps are the items found.
    Measuring,
    /// To the Trash. Steps are items.
    Moving,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub phase: Phase,
    /// Steps of this phase that are finished.
    pub done: usize,
    pub total: usize,
    /// What the steps of this phase found or moved so far.
    pub reclaimable_bytes: u64,
    /// What it works on right now: an app while scanning, a path while moving.
    pub current: Option<String>,
}

/// Clones share the same state.
#[derive(Clone, Debug, Default)]
pub struct StepProgress(Arc<Mutex<Step>>);

impl StepProgress {
    pub fn get(&self) -> Step {
        self.lock().clone()
    }

    pub(crate) fn begin(&self, phase: Phase, total: usize) {
        *self.lock() = Step { phase, total, ..Step::default() };
    }

    /// Starts the next step, which also ends the one before.
    pub(crate) fn next(&self, what: impl Into<String>) {
        let mut step = self.lock();
        if step.current.replace(what.into()).is_some() {
            step.done += 1;
        }
    }

    pub(crate) fn add(&self, reclaimable_bytes: u64) {
        self.lock().reclaimable_bytes += reclaimable_bytes;
    }

    /// Only plain values are in there, so a panic elsewhere cannot break them.
    fn lock(&self) -> MutexGuard<'_, Step> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_counts_once_the_next_one_starts() {
        let progress = StepProgress::default();
        progress.begin(Phase::Measuring, 2);
        assert_eq!((progress.get().done, progress.get().current), (0, None));
        progress.next("a");
        progress.add(5);
        assert_eq!(progress.get().done, 0);
        progress.clone().next("b");
        let step = progress.get();
        assert_eq!((step.done, step.total, step.reclaimable_bytes), (1, 2, 5));
        assert_eq!(step.current.as_deref(), Some("b"));
        progress.begin(Phase::Moving, 1);
        assert_eq!(progress.get(), Step { phase: Phase::Moving, total: 1, ..Step::default() });
    }
}
