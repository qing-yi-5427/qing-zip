//! Once another launch has received an acknowledgement, it owns a place
//! until the UI drains it. Resolution may block on I/O. Never hold this
//! lock across a pipe operation, filesystem lookup or UI callback.
use std::sync::{Arc, Mutex};

pub(super) const FULL: u8 = 0;
pub(super) const ACCEPTED: u8 = 1;
pub(super) const CLOSING: u8 = 2;

#[derive(Default)]
struct State {
    accepted: u64,
    resolving: usize,
    ready: bool,
    closed: bool,
}

#[derive(Clone, Default)]
pub struct Deliveries(Arc<Mutex<State>>);

impl Deliveries {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The listener performs only a nonblocking channel send here.
    pub(super) fn admit(&self, try_send: impl FnOnce() -> bool) -> u8 {
        let mut state = self.lock();
        if state.closed {
            CLOSING
        } else if try_send() {
            state.accepted = state.accepted.wrapping_add(1);
            state.resolving += 1;
            ACCEPTED
        } else {
            FULL
        }
    }

    pub(super) fn resolved(&self) {
        let mut state = self.lock();
        state.resolving -= 1;
        state.ready = true;
    }

    /// Call just before consuming all pending paths and notices on the UI
    /// thread. A concurrent later delivery will set the flag and wake again.
    pub fn begin_drain(&self) {
        self.lock().ready = false;
    }

    pub fn pending(&self) -> bool {
        let state = self.lock();
        state.resolving != 0 || state.ready
    }

    /// Snapshot before describing pending work in a destructive exit prompt.
    /// A launch remains newer even if the UI drains it before the next click.
    pub fn accepted(&self) -> u64 {
        self.lock().accepted
    }

    /// Seal only the deliveries the user could have seen. Admission and
    /// this decision share the same lock, with no I/O under it.
    pub fn close_reviewed(&self, accepted: u64) -> bool {
        let mut state = self.lock();
        if state.accepted != accepted {
            return false;
        }
        state.closed = true;
        true
    }

    /// A normal close and a later launch cannot both claim the same idle slot.
    pub fn close_if_idle(&self) -> bool {
        let mut state = self.lock();
        if state.resolving != 0 || state.ready {
            return false;
        }
        state.closed = true;
        true
    }

    /// Stop admission only after the user confirms discarding pending work.
    /// Reopen if saving an editor or another cleanup step prevents exit.
    pub fn set_closing(&self, closing: bool) {
        self.lock().closed = closing;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_cannot_discard_a_new_even_already_drained_delivery() {
        let d = Deliveries::default();
        assert_eq!(d.admit(|| true), ACCEPTED);
        let reviewed = d.accepted();
        assert_eq!(d.admit(|| false), FULL);
        assert_eq!(d.accepted(), reviewed);
        assert_eq!(d.admit(|| true), ACCEPTED);
        assert!(!d.close_reviewed(reviewed));
        d.resolved();
        d.resolved();
        d.begin_drain();
        assert!(!d.pending());
        assert!(!d.close_reviewed(reviewed));
        let next = d.accepted();
        assert!(d.close_reviewed(next));
        assert_eq!(d.admit(|| unreachable!()), CLOSING);
        d.set_closing(false);
        assert_eq!(d.admit(|| true), ACCEPTED);
        assert!(!d.close_reviewed(next));
    }

    #[test]
    fn close_cannot_discard_a_resolving_or_undrained_launch() {
        let d = Deliveries::default();
        assert_eq!(d.admit(|| false), FULL);
        assert!(!d.pending());
        assert_eq!(d.admit(|| true), ACCEPTED);
        assert_eq!(d.admit(|| true), ACCEPTED);
        assert!(!d.close_if_idle());
        d.resolved();
        d.begin_drain();
        assert!(d.pending());
        assert!(!d.close_if_idle());
        d.resolved();
        assert!(!d.close_if_idle());
        d.begin_drain();
        assert!(d.close_if_idle());
        assert_eq!(d.admit(|| unreachable!()), CLOSING);
    }

    #[test]
    fn a_failed_explicit_exit_resumes_delivery_and_keeps_late_results() {
        let d = Deliveries::default();
        assert_eq!(d.admit(|| true), ACCEPTED);
        d.set_closing(true);
        assert_eq!(d.admit(|| unreachable!()), CLOSING);
        d.resolved();
        d.set_closing(false);
        assert!(d.pending());
        assert_eq!(d.admit(|| true), ACCEPTED);
        d.resolved();
        d.begin_drain();
        assert!(d.close_if_idle());
    }

    #[test]
    fn acknowledgement_and_automatic_close_are_mutually_exclusive() {
        use std::{sync::Barrier, thread};
        let d = Deliveries::default();
        let barrier = Barrier::new(2);
        thread::scope(|s| {
            let entrant = s.spawn(|| {
                barrier.wait();
                d.admit(|| true)
            });
            barrier.wait();
            let closed = d.close_if_idle();
            let response = entrant.join().unwrap();
            assert_eq!(response, if closed { CLOSING } else { ACCEPTED });
            assert_eq!(d.pending(), !closed);
        });
    }
}
