//! A long-running tool may display its sheet only while the originating
//! context is still current. Navigating away, opening another sheet or
//! choosing to continue in the background keeps results in task history.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Origin {
    page: Page,
    tab: Option<u64>,
    next_id: u64,
}

impl Origin {
    // A delayed tool sheet and permission to surface an issue at completion
    // are independent. Extraction, edit and test commands never get a timer.
    pub(super) fn wants_progress(intent: &Intent) -> bool {
        matches!(
            intent,
            Intent::Details
                | Intent::InnerRepair { .. }
                | Intent::Recheck(_)
                | Intent::Checksums(_)
                | Intent::Repack
                | Intent::External
        )
    }
    fn watches_completion(intent: &Intent) -> bool {
        Self::wants_progress(intent)
            || matches!(
                intent,
                Intent::Extract { .. }
                    | Intent::Add { .. }
                    | Intent::Mutate
                    | Intent::Create(_)
                    | Intent::Normal
            )
    }
    pub(super) fn capture(v: &Work, intent: &Intent) -> Option<Self> {
        (!v.shell && Self::watches_completion(intent)).then(|| Self::current(v))
    }
    fn current(v: &Work) -> Self {
        Self {
            page: v.page,
            tab: v.active,
            next_id: v.next_id,
        }
    }
    fn accepts(self, now: Self, occupied: bool, showing: bool) -> bool {
        // The progress sheet itself advances next_id. Once it is dismissed,
        // even returning to this tab must not reopen the next sheet.
        !occupied
            && self.page == now.page
            && self.tab == now.tab
            && (showing || self.next_id == now.next_id)
    }
    pub(super) fn available(self, v: &Work) -> bool {
        self.can_continue(v, false)
    }
    pub(super) fn can_continue(self, v: &Work, showing: bool) -> bool {
        self.accepts(
            Self::current(v),
            v.form.is_some()
                || v.popup.is_some()
                || v.panel_return.is_some()
                || v.closing
                || v.find_focused
                || v.hidden_for_tools,
            showing,
        )
    }
}

/// Cancelling from history is a new interaction. Keep the operation's
/// original owner intact for all other results and source-tab checks.
pub(in crate::app) struct CancelledReview {
    pub(super) job: u64,
    origin: Origin,
}

impl CancelledReview {
    pub(in crate::app) fn capture(work: &Work, job: u64) -> Option<Self> {
        (!work.shell && work.page == Page::Jobs && work.form.is_none()).then(|| Self {
            job,
            origin: Origin::current(work),
        })
    }

    pub(super) fn available(&self, work: &Work) -> bool {
        self.origin.available(work)
    }
}

impl Job {
    pub(in crate::app) fn origin_tab(&self) -> Option<u64> {
        self.origin.and_then(|origin| origin.tab)
    }
}

impl Work {
    pub(super) fn link_tool_result(&mut self, id: u64) {
        if self.page == Page::Tools
            && let Some(form) = self.form.as_mut().filter(|f| f.displays_job(id))
        {
            form.return_to_tool_search = true;
        }
    }

    pub(super) fn tool_progress_after_delay(
        &self,
        id: u64,
        origin: Origin,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(w, async move |this, cx| {
            Timer::after(Duration::from_millis(220)).await;
            let _ = this.update_in(cx, |v, w, cx| {
                if origin.available(v) && v.job(id).is_some_and(Job::running) {
                    v.job_details(id, w, cx);
                    if v.job(id).is_some_and(|job| job.from_tool_search) {
                        v.link_tool_result(id);
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Intent, Origin, Page};

    #[test]
    fn background_operations_guard_completion_without_opening_delayed_progress() {
        for intent in [
            Intent::Extract {
                open: false,
                close: false,
            },
            Intent::Add {
                tab: 3,
                protected: false,
            },
            Intent::Mutate,
            Intent::Normal,
        ] {
            assert!(Origin::watches_completion(&intent));
            assert!(!Origin::wants_progress(&intent));
        }
        assert!(Origin::wants_progress(&Intent::Details));
        assert!(Origin::watches_completion(&Intent::Details));
        assert!(!Origin::watches_completion(&Intent::Nested));
    }

    #[test]
    fn a_partial_cancellation_can_be_reviewed_only_in_the_same_history_view() {
        let owner = Origin {
            page: Page::Jobs,
            tab: Some(1),
            next_id: 21,
        };
        assert!(owner.accepts(owner, false, false));
        assert!(!owner.accepts(owner, true, false));
        assert!(!owner.accepts(
            Origin {
                page: Page::Archive,
                ..owner
            },
            false,
            false
        ));
        assert!(!owner.accepts(
            Origin {
                next_id: 22,
                ..owner
            },
            false,
            false
        ));
    }

    #[test]
    fn an_outdated_result_cannot_take_focus_from_another_draft_or_tab() {
        let opened = Origin {
            page: Page::Tools,
            tab: Some(5),
            next_id: 7,
        };
        assert!(opened.accepts(opened, false, false));
        assert!(!opened.accepts(opened, true, false));
        let progress = Origin {
            next_id: 9,
            ..opened
        };
        assert!(opened.accepts(progress, false, true));
        assert!(!opened.accepts(progress, false, false));
        assert!(!opened.accepts(progress, true, true));
        for other in [
            Origin {
                page: Page::Archive,
                ..opened
            },
            Origin {
                tab: Some(4),
                ..opened
            },
        ] {
            assert!(!opened.accepts(other, false, false));
            assert!(!opened.accepts(other, false, true));
        }
    }
}
