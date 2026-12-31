//! The compact window owns one serial extraction queue. The engine owns the
//! active operation and any resumable deep session. A failed job retains the
//! existing sanitized retry ticket, never a second copy of the request.
use qing_desktop::instance::{self, ShellExtraction};
use std::collections::VecDeque;
mod controls;
mod delivery;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Hold {
    User,
    Failure,
    Review,
    Session,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Phase {
    #[default]
    Ready,
    Running {
        job: u64,
        pause_after: bool,
    },
    Held {
        job: u64,
        reason: Hold,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    Complete,
    Failed,
    Attention,
    Session,
}

impl Outcome {
    pub(super) fn receipt(value: &serde_json::Value, failed: bool, issue: bool) -> Self {
        if value["deep_session"].is_u64()
            && value["finished"] == false
            && value["session_closed"] != true
        {
            Self::Session
        } else if failed
            && value["deep_session"].is_u64()
            && (value["finished"] == true || value["session_closed"] == true)
        {
            // Cancellation can race a terminal publication or discard.
            // The prior session is no longer live, so pause for review.
            Self::Attention
        } else if failed {
            Self::Failed
        } else if issue || value["cancelled"] == true || value["session_closed"] == true {
            Self::Attention
        } else {
            Self::Complete
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Update {
    PauseAfter,
    KeepGoing,
    Skip,
    Continue,
    PreserveWaiting,
    Preserve(usize),
    Remove(usize),
    Clear,
}

/// A command targets what was rendered, including a paused state or an
/// outstanding cancellation. Stale accessibility and pointer events are inert.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Command {
    job: u64,
    version: u64,
    update: Update,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct DefaultsReview {
    version: u64,
    pub(super) count: usize,
    pub(super) quick: bool,
}

#[derive(Default)]
pub(super) struct Queue {
    waiting: VecDeque<ShellExtraction>,
    // None uses a successfully loaded profile. Otherwise only the reviewed
    // prefix of the queue may run with defaults, never a later delivery.
    approved_defaults: Option<usize>,
    phase: Phase,
    version: u64,
    cancelled: Option<u64>,
    /// The job holding the live deep session may predate a failed resume.
    session: Option<u64>,
    interrupted: bool,
}

impl Queue {
    pub(super) fn for_settings(loaded: bool) -> Self {
        Self {
            approved_defaults: (!loaded).then_some(0),
            ..Self::default()
        }
    }

    pub(super) fn tracks(operation: &str) -> bool {
        matches!(
            operation,
            "extract" | "deep-extract" | "deep-resume" | "deep-discard"
        )
    }

    fn changed(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    pub(super) fn enqueue(&mut self, incoming: impl IntoIterator<Item = ShellExtraction>) {
        let mut items = incoming.into_iter().peekable();
        if items.peek().is_some() {
            instance::queue_extractions(&mut self.waiting, items);
            self.changed();
        }
    }

    pub(super) fn len(&self) -> usize {
        self.waiting.len()
    }
    pub(super) fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub(super) fn defaults_review(&self) -> Option<DefaultsReview> {
        (self.approved_defaults == Some(0) && self.phase == Phase::Ready && !self.is_empty()).then(
            || DefaultsReview {
                version: self.version,
                count: self.len(),
                quick: self.waiting.iter().any(|item| item.quick),
            },
        )
    }

    pub(super) fn resolve_defaults(&mut self, review: DefaultsReview, proceed: bool) {
        if self.defaults_review() != Some(review) {
            return;
        }
        if proceed {
            self.approved_defaults = Some(review.count);
        } else {
            self.clear_waiting();
        }
        self.interrupted = true;
        self.changed();
    }

    fn clear_waiting(&mut self) {
        self.waiting.clear();
        if let Some(count) = &mut self.approved_defaults {
            *count = 0;
        }
    }

    /// Called by the single UI event loop immediately before dispatch. The
    /// next admission gets a job row even if creating a worker fails.
    pub(super) fn next(&mut self) -> Option<ShellExtraction> {
        if self.phase != Phase::Ready || self.approved_defaults == Some(0) {
            return None;
        }
        let mut request = self.waiting.pop_front()?;
        if let Some(count) = &mut self.approved_defaults {
            *count -= 1;
            request.preserve_original();
        }
        Some(request)
    }

    pub(super) fn started(&mut self, job: u64) {
        self.phase = Phase::Running {
            job,
            pause_after: false,
        };
        self.changed();
    }

    pub(super) fn prevent_auto_close(&mut self) {
        self.interrupted = true;
    }

    pub(super) fn cancel_requested(&mut self, id: u64) {
        if matches!(self.phase,Phase::Running{job,..} if job==id) {
            self.cancelled = Some(id);
            self.interrupted = true;
            self.changed();
        }
    }

    pub(super) fn finished(&mut self, id: u64, outcome: Outcome) {
        let Phase::Running { job, pause_after } = self.phase else {
            return;
        };
        if job != id {
            return;
        }
        let cancelled = self.cancelled == Some(id);
        self.interrupted |= outcome != Outcome::Complete;
        match outcome {
            Outcome::Session => self.session = Some(id),
            Outcome::Failed => {}
            Outcome::Complete | Outcome::Attention => self.session = None,
        }
        let hold = match outcome {
            Outcome::Failed if self.session.is_some() => Some(Hold::Session),
            Outcome::Session => Some(Hold::Session),
            Outcome::Failed => Some(Hold::Failure),
            Outcome::Attention if !self.is_empty() => Some(Hold::Review),
            Outcome::Complete if (cancelled || pause_after) && !self.is_empty() => Some(Hold::User),
            _ => None,
        };
        self.phase = hold.map_or(Phase::Ready, |reason| Phase::Held { job, reason });
        self.changed();
    }

    pub(super) fn may_reveal(&self, id: u64) -> bool {
        self.cancelled != Some(id)
    }

    /// Completing a retry or emptying the queue never turns an interrupted
    /// invocation back into an all-success invocation.
    pub(super) fn may_close(&self) -> bool {
        !self.interrupted && self.phase == Phase::Ready && self.is_empty()
    }

    pub(super) fn abandon(&mut self) {
        self.clear_waiting();
        self.session = None;
        self.phase = Phase::Ready;
        self.interrupted = true;
        self.changed();
    }

    fn command(&self, job: u64, update: Update) -> Command {
        Command {
            job,
            version: self.version,
            update,
        }
    }

    fn can_preserve(&self, id: u64) -> bool {
        self.approved_defaults.is_none()
            && matches!(self.phase, Phase::Running { job, .. } | Phase::Held { job, .. } if job == id)
            && self
                .waiting
                .iter()
                .any(|item| item.quick && !item.keep_initial)
    }

    fn apply(&mut self, command: Command) -> bool {
        if self.version != command.version {
            return false;
        }
        let waiting = !self.is_empty();
        let wanted = command.job;
        // Removing the final request has the same phase transitions as Clear.
        // A live session stays held even when nothing is queued behind it.
        if let Update::Remove(index) = command.update {
            if index >= self.len()
                || !matches!(self.phase, Phase::Running { job, .. } | Phase::Held { job, .. } if job == wanted)
            {
                return false;
            }
            if self.len() == 1 {
                return self.apply(self.command(wanted, Update::Clear));
            }
            self.waiting.remove(index);
            if let Some(count) = &mut self.approved_defaults
                && index < *count
            {
                *count -= 1;
            }
            self.interrupted = true;
            self.changed();
            return true;
        }
        match (self.phase, command.update) {
            (_, Update::Preserve(index)) if self.can_preserve(wanted) => {
                let Some(item) = self.waiting.get_mut(index) else {
                    return false;
                };
                if !item.quick || item.keep_initial {
                    return false;
                }
                item.preserve_original();
            }
            (_, Update::PreserveWaiting) if self.can_preserve(wanted) => {
                for item in &mut self.waiting {
                    if item.quick {
                        item.preserve_original();
                    }
                }
            }
            (Phase::Running { job, pause_after }, Update::PauseAfter | Update::KeepGoing)
                if job == wanted
                    && waiting
                    && self.cancelled != Some(job)
                    && pause_after == (command.update == Update::KeepGoing) =>
            {
                self.phase = Phase::Running {
                    job,
                    pause_after: !pause_after,
                };
                self.interrupted = true;
            }
            (
                Phase::Held {
                    job,
                    reason: Hold::Failure,
                },
                Update::Skip,
            ) if job == wanted => {
                self.phase = Phase::Ready;
                self.interrupted = true;
            }
            (
                Phase::Held {
                    job,
                    reason: Hold::User | Hold::Review,
                },
                Update::Continue,
            ) if job == wanted && waiting => {
                self.phase = Phase::Ready;
            }
            (Phase::Running { job, .. }, Update::Clear) if job == wanted && waiting => {
                self.clear_waiting();
                self.phase = Phase::Running {
                    job,
                    pause_after: false,
                };
                self.interrupted = true;
            }
            (Phase::Held { job, reason }, Update::Clear) if job == wanted && waiting => {
                self.clear_waiting();
                // An unfinished deep operation still owns a real session.
                if reason != Hold::Session {
                    self.phase = Phase::Ready;
                }
                self.interrupted = true;
            }
            _ => return false,
        }
        self.changed();
        true
    }
}
