//! Explorer already captured the user's intent. Start the first non-replacing,
//! keep-original operation while GPUI initializes Direct3D and DirectWrite.
//! Dispatch and handoff share one admission lock. No waiting for file I/O on
//! that lock, and a close always sees either no worker or its real control.
use super::*;
use dispatch::{Control, Event};
use std::{
    sync::{Mutex, mpsc},
    time::Instant,
};

pub(super) type Live = (Instant, Control, async_channel::Receiver<Event>);
type Profile = (Store, Preferences, Option<String>);

/// Only the UI owns this handle. The validating thread shares the slot,
/// never the window's right to start work. A failed open seals it immediately.
#[derive(Default)]
pub(crate) struct Admission(Arc<Mutex<Slot>>);
#[derive(Default)]
struct Slot {
    closed: bool,
    first: Option<(Ticket, Live)>,
    queue: VecDeque<instance::ShellExtraction>,
}
impl Drop for Admission {
    fn drop(&mut self) {
        // This can happen if the graphics device/window failed to initialize.
        // The normal path moves the job into its window and never waits here.
        // Seal before checking whether there is work. A path check could
        // finish after the window failed and still hold the other Arc.
        if let Some((_, (_, control, events))) = self.take().0 {
            let _ = control.cancel();
            while let Ok(event) = events.recv_blocking() {
                if matches!(event, Event::Finished(_)) {
                    break;
                }
            }
        }
    }
}
impl Admission {
    fn launch(
        shared: &Mutex<Slot>,
        mut requests: VecDeque<instance::ShellExtraction>,
        prefs: Option<&Preferences>,
    ) {
        // Configuration and installation checks happen outside the admission lock.
        // A read-only fallback is not permission to use different extraction limits.
        let candidate = prefs.and_then(|prefs| {
            requests
                .front()
                .filter(|s| s.keep_initial)
                .map(|s| ticket(s.clone(), prefs))
        });
        let mut slot = shared.lock().unwrap_or_else(|e| e.into_inner());
        if slot.closed {
            return;
        }
        if let Some(t) = candidate.filter(early_safe) {
            let started = Instant::now();
            if let Ok((control, events)) = dispatch::run(t.clone()) {
                requests.pop_front();
                slot.first = Some((t, (started, control, events)));
            }
        }
        slot.queue = requests;
    }
    /// Claim exactly once. Closing before path validation ends also seals the slot.
    fn take(&self) -> (Option<(Ticket, Live)>, VecDeque<instance::ShellExtraction>) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        slot.closed = true;
        (slot.first.take(), std::mem::take(&mut slot.queue))
    }
}
fn early_safe(ticket: &Ticket) -> bool {
    !ticket.recycle
        && matches!(
            ticket.request.operation.as_str(),
            "extract" | "deep-extract"
        )
        && matches!(
            ticket.request.options.overwrite.as_str(),
            "error" | "skip" | "rename"
        )
}

pub(crate) struct Startup {
    pub profile: std::thread::JoinHandle<Profile>,
    pub admission: Admission,
    pub ready: async_channel::Receiver<()>,
}

/// Both the workbench and a keep-only compact window own an initial turn.
pub(crate) fn begin(shell: bool, initial: Option<instance::InitialOpen>) -> Startup {
    let admission = Admission::default();
    let worker = Arc::clone(&admission.0);
    let (send, ready) = async_channel::bounded(1);
    let (config, read_config) = mpsc::sync_channel::<Option<Preferences>>(1);
    std::thread::spawn(move || {
        instance::queue_startup(initial);
        if shell {
            let mut requests = VecDeque::new();
            instance::queue_extractions(&mut requests, instance::take_pending_shell_extractions());
            if !requests.is_empty()
                && let Ok(prefs) = read_config.recv()
            {
                Admission::launch(&worker, requests, prefs.as_ref());
            }
        }
        crate::launch_time::mark("requests_ready");
        let _ = send.try_send(());
    });
    let profile = std::thread::spawn(move || {
        let output = Store::open(shell);
        crate::launch_time::mark("settings_ready");
        if shell {
            let _ = config.send(output.0.loaded.then(|| output.1.clone()));
        }
        output
    });
    Startup {
        profile,
        admission,
        ready,
    }
}

fn ticket(shell: instance::ShellExtraction, prefs: &Preferences) -> Ticket {
    let mut req = request(
        if shell.quick {
            "deep-extract"
        } else {
            "extract"
        },
        &shell.path,
    );
    req.dest = shell.dest;
    req.smart = shell.smart;
    req.options.overwrite = prefs.overwrite.clone();
    req.capture_revision = true;
    if shell.quick {
        // The engine compares the revision under its read pins, including on
        // resume. A queue delay must not silently select a replacement.
        req.options.reviewed_archive = shell.queued_revision;
        let mut settings = prefs.deep_limits.clone();
        settings.dedicated_output = true;
        req.deep = Some(settings);
    }
    let mut ticket = Ticket::from(req);
    ticket.remember = prefs.remember;
    // The verb alone cannot authorize recycling. Require this executable's
    // complete, currently enabled Explorer registration and explicit setting.
    ticket.recycle = shell.quick
        && !shell.keep_initial
        && shell.reviewed.is_some()
        && !isolated()
        && prefs.overwrite != "skip"
        && desktop::associations::quick_menu::quick_extraction_settings()
            .is_ok_and(|v| v.enabled && !v.keep_initial);
    if ticket.recycle {
        ticket.shell_sources = shell.reviewed;
    }
    ticket
}

impl Work {
    fn shell_intent(&self) -> Intent {
        Intent::Extract {
            open: self.prefs.open_after,
            close: self.prefs.close_after,
        }
    }
    pub(super) fn shell_job(
        &mut self,
        shell: instance::ShellExtraction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut task = ticket(shell, &self.prefs);
        if !self.store.loaded {
            task.recycle = false;
            task.shell_sources = None;
        }
        self.start(task, self.shell_intent(), w, cx)
    }
    pub(super) fn claim_startup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(admission) = self.admission.take() {
            let (running, queue) = admission.take();
            self.shell_queue.enqueue(queue);
            if let Some((ticket, job)) = running {
                self.admit(ticket, self.shell_intent(), Some(job), w, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Admission, Preferences, VecDeque, early_safe, instance, ticket};
    fn example() -> instance::ShellExtraction {
        instance::ShellExtraction {
            path: "sample.zip".into(),
            dest: "work".into(),
            smart: true,
            quick: true,
            keep_initial: true,
            queued_revision: None,
            reviewed: None,
        }
    }
    #[test]
    fn optimized_route_cannot_replace_or_recycle() {
        let mut queued = example();
        queued.queued_revision = Some("original".into());
        let mut req = ticket(queued, &Preferences::default());
        assert_eq!(
            req.request.options.reviewed_archive.as_deref(),
            Some("original")
        );
        assert!(req.shell_sources.is_none() && !req.recycle);
        assert!(early_safe(&req));
        assert!(req.request.capture_revision && req.request.smart);
        assert!(req.request.deep.as_ref().unwrap().dedicated_output);
        req.recycle = true;
        assert!(!early_safe(&req));
        req.recycle = false;
        req.request.options.overwrite = "overwrite".into();
        assert!(!early_safe(&req));
        req.request.options.overwrite = "rename".into();
        req.request.operation = "create".into();
        assert!(!early_safe(&req));
    }
    #[test]
    fn closing_before_validation_prevents_late_start() {
        let admission = Admission::default();
        assert!(admission.take().0.is_none());
        Admission::launch(
            &admission.0,
            VecDeque::from([example()]),
            Some(&Preferences::default()),
        );
        let (live, queued) = admission.take();
        assert!(live.is_none() && queued.is_empty());
    }
    #[test]
    fn window_setup_failure_cannot_accept_late_validated_paths() {
        let owner = Admission::default();
        let validating = owner.0.clone();
        drop(owner);
        // No settings means this must only be queued, even if the seal fails.
        Admission::launch(&validating, VecDeque::from([example()]), None);
        let slot = validating.lock().unwrap();
        assert!(slot.closed && slot.first.is_none() && slot.queue.is_empty());
    }

    #[test]
    fn recycling_verb_is_queued_until_ui_exists() {
        let admission = Admission::default();
        let mut verb = example();
        verb.keep_initial = false;
        Admission::launch(
            &admission.0,
            VecDeque::from([verb.clone()]),
            Some(&Preferences::default()),
        );
        let (live, queue) = admission.take();
        assert!(live.is_none());
        assert_eq!(queue, VecDeque::from([verb]));
        assert!(admission.take().1.is_empty());
    }

    #[test]
    fn unavailable_settings_hold_even_early_safe_requests_for_review() {
        let admission = Admission::default();
        let mut ordinary = example();
        ordinary.quick = false;
        let requests = VecDeque::from([example(), ordinary]);
        Admission::launch(&admission.0, requests.clone(), None);
        let (live, queue) = admission.take();
        assert!(live.is_none());
        assert_eq!(queue, requests);
        assert!(admission.take().1.is_empty());
    }
}
