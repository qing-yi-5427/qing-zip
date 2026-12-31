//! A dirty window can wait hundreds of milliseconds when Windows stops
//! delivering regular composition pulses. Arm one deadline for the oldest
//! change. A normal paint cancels it. Never render inside a native callback.
use std::{
    cell::Cell,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::InvalidateRect,
    UI::{
        Input::KeyboardAndMouse::IsWindowEnabled,
        WindowsAndMessaging::{IsIconic, IsWindowVisible, KillTimer, SetTimer},
    },
};

// Private to our HWNDs. GPUI reserves timer 1 for its modal move/resize loop.
pub(super) const ID: usize = 0x5146_524d;
const GRACE: Duration = Duration::from_millis(32);

#[derive(Default)]
pub(super) struct Repaint {
    deadline: Cell<Option<Instant>>,
    modal_depth: Cell<u32>,
}

impl Repaint {
    // Window messages and view notifications both run on the owning thread.
    // Only the live HWND's registration retains the state.
    pub fn request(&self, hwnd: HWND) {
        if self.deadline.get().is_none() && self.modal_depth.get() == 0 && eligible(hwnd) {
            let now = Instant::now();
            self.arm(hwnd, now + GRACE, now);
        }
    }

    fn arm(&self, hwnd: HWND, deadline: Instant, now: Instant) {
        let Some(delay) = remaining(deadline, now) else {
            return;
        };
        if unsafe { SetTimer(Some(hwnd), ID, delay, None) } != 0 {
            self.deadline.set(Some(deadline));
        }
    }

    pub fn cancel(&self, hwnd: HWND) {
        if self.deadline.take().is_some() {
            unsafe {
                let _ = KillTimer(Some(hwnd), ID);
            }
        }
    }

    pub fn modal(&self, hwnd: HWND, enter: bool) {
        let depth = self.modal_depth.get();
        if enter {
            self.modal_depth.set(depth.saturating_add(1));
            self.cancel(hwnd);
        } else if depth != 0 {
            self.modal_depth.set(depth - 1);
            self.request(hwnd);
        }
    }

    pub fn timer(&self, hwnd: HWND) {
        // KillTimer cannot remove a message already in the queue. Reject a
        // retired request and keep the original due time of a newer one.
        let Some(deadline) = self.deadline.get() else {
            return;
        };
        self.cancel(hwnd);
        if self.modal_depth.get() != 0 || !eligible(hwnd) {
            return;
        }
        let now = Instant::now();
        if remaining(deadline, now).is_some() {
            self.arm(hwnd, deadline, now);
        } else {
            // Invalidate only this client. GPUI's normal paint path checks
            // current dirtiness and owns layout, presentation and validation.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

fn eligible(hwnd: HWND) -> bool {
    unsafe {
        !hwnd.0.is_null()
            && IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && IsWindowEnabled(hwnd).as_bool()
    }
}

fn remaining(deadline: Instant, now: Instant) -> Option<u32> {
    let ns = deadline.checked_duration_since(now)?.as_nanos();
    (ns > 0).then(|| ns.div_ceil(1_000_000).min(u32::MAX as u128) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_timer_respects_the_new_deadline_without_extending_it() {
        let now = Instant::now();
        let due = now + GRACE;
        assert_eq!(remaining(due, now), Some(32));
        assert_eq!(
            remaining(due, now + Duration::from_micros(14_812)),
            Some(18)
        );
        assert_eq!(remaining(due, due - Duration::from_nanos(1)), Some(1));
        assert_eq!(remaining(due, due), None);
        assert_eq!(remaining(due, due + Duration::from_millis(5)), None);
    }

    #[test]
    fn no_window_never_creates_a_thread_timer() {
        let repaint = Repaint::default();
        let none = HWND::default();
        repaint.request(none);
        assert_eq!(repaint.deadline.get(), None);
        repaint.timer(none);
        repaint.modal(none, true);
        repaint.modal(none, true);
        repaint.modal(none, false);
        repaint.request(none);
        assert_eq!(repaint.modal_depth.get(), 1);
        assert_eq!(repaint.deadline.get(), None);
        repaint.modal(none, false);
        repaint.modal(none, false);
        assert_eq!(repaint.modal_depth.get(), 0);
    }
}
