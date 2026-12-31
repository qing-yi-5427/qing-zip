//! A workbench has one close decision for all overlapping extractions.
//! Completed tasks can be cleared before their peers finish, so do not
//! infer this decision from the bounded task history.
#[derive(Default)]
pub(in crate::app) struct CloseGroup {
    active: usize,
    keep_open: bool,
}

impl CloseGroup {
    pub(super) fn admitted(&mut self) {
        self.active += 1;
    }

    pub(super) fn finished(&mut self, close_on_success: bool) -> bool {
        let Some(remaining) = self.active.checked_sub(1) else {
            // Never close on behalf of a job we did not admit.
            return false;
        };
        self.active = remaining;
        self.keep_open |= !close_on_success;
        remaining == 0 && !std::mem::take(&mut self.keep_open)
    }
}

#[cfg(test)]
mod tests {
    use super::CloseGroup;

    #[test]
    fn only_unanimous_success_can_close_after_the_last_peer() {
        for a in [true, false] {
            for b in [true, false] {
                let mut group = CloseGroup::default();
                group.admitted();
                group.admitted();
                assert!(!group.finished(a));
                assert_eq!(group.finished(b), a && b);
                group.admitted();
                assert!(group.finished(true));
                assert!(!group.finished(true));
            }
        }
    }

    #[test]
    fn a_failed_or_cancelled_member_survives_reuse_of_its_slot() {
        let mut group = CloseGroup::default();
        group.admitted();
        group.admitted();
        assert!(!group.finished(false));
        group.admitted();
        assert!(!group.finished(true));
        assert!(!group.finished(true));
        group.admitted();
        assert!(group.finished(true));
    }
}
