use super::*;

fn request(name: &str) -> ShellExtraction {
    ShellExtraction {
        path: name.into(),
        dest: "folder".into(),
        smart: true,
        quick: false,
        keep_initial: true,
        queued_revision: None,
        reviewed: None,
    }
}
fn running() -> Queue {
    let mut queue = Queue::default();
    queue.enqueue([request("first"), request("second")]);
    assert_eq!(queue.next(), Some(request("first")));
    queue.started(7);
    queue
}

#[test]
fn loaded_settings_do_not_require_an_extra_confirmation() {
    let mut queue = Queue::for_settings(true);
    let mut item = request("ordinary");
    item.keep_initial = false;
    queue.enqueue([item.clone()]);
    assert_eq!(queue.defaults_review(), None);
    assert_eq!(queue.next(), Some(item));
    queue.started(1);
    queue.finished(1, Outcome::Complete);
    assert!(queue.may_close());
}

#[test]
fn unavailable_settings_require_a_choice_and_cancellation_runs_nothing() {
    let mut queue = Queue::for_settings(false);
    assert!(queue.defaults_review().is_none());
    queue.enqueue([request("a"), request("b")]);
    let prompt = queue.defaults_review().unwrap();
    assert_eq!(prompt.count, 2);
    assert!(!prompt.quick);
    assert!(queue.next().is_none());
    assert_eq!(queue.len(), 2);
    queue.resolve_defaults(prompt, false);
    queue.resolve_defaults(prompt, true);
    assert!(queue.is_empty() && queue.next().is_none() && !queue.may_close());
    queue.enqueue([request("a"), request("b")]);
    queue.resolve_defaults(prompt, true);
    assert!(queue.next().is_none());
    assert_ne!(queue.defaults_review(), Some(prompt));
}

#[test]
fn fallback_approval_protects_originals_and_is_limited_to_the_reviewed_batch() {
    let mut queue = Queue::for_settings(false);
    let mut deep = request("deep");
    deep.quick = true;
    deep.keep_initial = false;
    queue.enqueue([deep.clone()]);
    let stale = queue.defaults_review().unwrap();
    queue.enqueue([request("ordinary")]);
    queue.resolve_defaults(stale, true);
    queue.resolve_defaults(stale, false);
    assert!(queue.next().is_none());
    let prompt = queue.defaults_review().unwrap();
    assert!(prompt.quick && prompt.count == 2);
    queue.resolve_defaults(prompt, true);
    deep.keep_initial = true;
    assert_eq!(queue.next(), Some(deep));
    queue.started(1);
    queue.enqueue([request("later")]);
    assert!(queue.defaults_review().is_none());
    queue.finished(1, Outcome::Complete);
    assert_eq!(queue.next(), Some(request("ordinary")));
    queue.started(2);
    queue.finished(2, Outcome::Complete);
    assert!(queue.next().is_none());
    let prompt = queue.defaults_review().unwrap();
    assert_eq!(prompt.count, 1);
    assert!(!prompt.quick);
    queue.resolve_defaults(prompt, true);
    assert_eq!(queue.next(), Some(request("later")));
}

#[test]
fn clearing_the_queue_also_revokes_unused_fallback_approvals() {
    let mut queue = Queue::for_settings(false);
    queue.enqueue([request("a"), request("b")]);
    queue.resolve_defaults(queue.defaults_review().unwrap(), true);
    assert_eq!(queue.next(), Some(request("a")));
    queue.started(1);
    assert!(queue.apply(queue.command(1, Update::Clear)));
    queue.enqueue([request("c")]);
    queue.finished(1, Outcome::Complete);
    assert!(queue.next().is_none());
    queue.resolve_defaults(queue.defaults_review().unwrap(), true);
    queue.abandon();
    queue.enqueue([request("d")]);
    assert!(queue.next().is_none());
}

#[test]
fn failures_require_a_choice_after_dismissal_and_retries_never_hide_them() {
    let mut queue = running();
    queue.finished(7, Outcome::Failed);
    let stale = queue.command(7, Update::Skip);
    assert!(queue.next().is_none());
    assert!(!queue.may_close());
    queue.started(8);
    assert!(!queue.apply(stale));
    queue.finished(7, Outcome::Complete);
    assert!(queue.next().is_none());
    queue.finished(8, Outcome::Complete);
    assert_eq!(queue.next(), Some(request("second")));
    queue.started(9);
    queue.finished(9, Outcome::Complete);
    assert!(queue.is_empty() && !queue.may_close());
}

#[test]
fn skip_keeps_the_next_item_and_rejects_a_second_activation() {
    let mut queue = running();
    queue.finished(7, Outcome::Failed);
    let skip = queue.command(7, Update::Skip);
    assert!(queue.apply(skip));
    assert_eq!(queue.next(), Some(request("second")));
    queue.started(8);
    queue.finished(8, Outcome::Failed);
    assert!(!queue.apply(skip));
    assert!(queue.apply(queue.command(8, Update::Skip)));
    assert!(!queue.may_close());
}

#[test]
fn cancelling_at_completion_prevents_reveal_autoclose_and_advance() {
    let mut queue = running();
    let stale = queue.command(7, Update::PauseAfter);
    queue.cancel_requested(7);
    // An early request may race a non-cancellable recycle step. The queue
    // can promise a pause, but only the worker knows its cancellation state.
    assert_eq!(
        queue.summary(7).as_deref(),
        Some("本项后暂停  ·  等待 1 项")
    );
    assert!(!queue.apply(stale));
    queue.finished(7, Outcome::Complete);
    assert!(!queue.may_reveal(7));
    assert!(!queue.may_close());
    assert!(queue.next().is_none());
    assert!(queue.apply(queue.command(7, Update::Continue)));
    assert_eq!(queue.next(), Some(request("second")));
    assert!(queue.may_reveal(8));
}

#[test]
fn pausing_waits_for_publication_and_never_cancels_the_worker() {
    let mut queue = running();
    assert!(queue.apply(queue.command(7, Update::PauseAfter)));
    assert!(queue.next().is_none());
    assert!(queue.apply(queue.command(7, Update::KeepGoing)));
    assert!(queue.apply(queue.command(7, Update::PauseAfter)));
    queue.finished(7, Outcome::Complete);
    assert!(queue.next().is_none());
    assert!(queue.apply(queue.command(7, Update::Continue)));
    assert_eq!(queue.next(), Some(request("second")));
    assert!(!queue.may_close());
}

#[test]
fn incomplete_deep_result_cannot_be_bypassed_or_started_over() {
    let mut queue = running();
    queue.finished(7, Outcome::Session);
    assert!(queue.next().is_none());
    assert!(!queue.apply(queue.command(7, Update::Skip)));
    assert!(!queue.apply(queue.command(7, Update::Continue)));
    assert!(queue.apply(queue.command(7, Update::Clear)));
    assert!(matches!(
        queue.phase,
        Phase::Held {
            reason: Hold::Session,
            ..
        }
    ));
    queue.started(8);
    queue.finished(8, Outcome::Complete);
    assert!(queue.is_empty() && !queue.may_close());
}

#[test]
fn partial_outputs_wait_for_review_without_automatic_replay() {
    let mut queue = running();
    queue.finished(7, Outcome::Attention);
    assert!(queue.next().is_none());
    assert!(!queue.apply(queue.command(7, Update::Skip)));
    assert!(queue.apply(queue.command(7, Update::Continue)));
    assert_eq!(queue.next(), Some(request("second")));
    assert!(!queue.may_close());
}

#[test]
fn clearing_waiting_items_keeps_only_the_active_operation() {
    let mut queue = running();
    let stale = queue.command(7, Update::Clear);
    queue.enqueue([request("third")]);
    assert!(!queue.apply(stale));
    assert_eq!(queue.len(), 2);
    assert!(queue.apply(queue.command(7, Update::Clear)));
    assert!(matches!(queue.phase, Phase::Running { job: 7, .. }));
    assert!(queue.is_empty());
    queue.finished(7, Outcome::Complete);
    assert!(!queue.may_close());
}

#[test]
fn clean_completion_closes_only_after_the_last_delivery() {
    let mut queue = running();
    queue.finished(7, Outcome::Complete);
    assert!(!queue.may_close());
    assert_eq!(queue.next(), Some(request("second")));
    queue.started(8);
    assert!(!queue.may_close());
    queue.finished(8, Outcome::Complete);
    assert!(queue.may_close());
    queue.prevent_auto_close();
    assert!(!queue.may_close());
}

#[test]
fn failed_resume_leaves_the_live_session_available() {
    let mut queue = running();
    queue.finished(7, Outcome::Session);
    queue.started(8);
    queue.finished(8, Outcome::Failed);
    assert_eq!(queue.session, Some(7));
    assert!(matches!(
        queue.phase,
        Phase::Held {
            job: 8,
            reason: Hold::Session
        }
    ));
    assert!(!queue.apply(queue.command(8, Update::Skip)));
    queue.started(9);
    queue.finished(9, Outcome::Complete);
    assert!(queue.session.is_none());
    assert_eq!(queue.next(), Some(request("second")));
    assert!(!queue.may_close());
}

#[test]
fn live_nodes_outweigh_failure_and_closed_sessions_cannot_resume() {
    use serde_json::json;
    let pending = json!({"deep_session":19,"finished":false,"cancelled":true});
    assert_eq!(Outcome::receipt(&pending, true, true), Outcome::Session);
    let retired = json!({"deep_session":19,"finished":false,"session_closed":true});
    assert_eq!(Outcome::receipt(&retired, false, false), Outcome::Attention);
    assert_eq!(Outcome::receipt(&json!({}), true, true), Outcome::Failed);
    assert_eq!(
        Outcome::receipt(&json!({"finished":true}), false, false),
        Outcome::Complete
    );
}

#[test]
fn a_late_cancel_cannot_hold_the_queue_on_a_retired_session() {
    use serde_json::json;
    for terminal in [
        json!({"deep_session":19,"finished":true,"cancelled":true}),
        json!({"deep_session":19,"finished":false,"session_closed":true}),
    ] {
        let mut queue = running();
        queue.finished(7, Outcome::Session);
        queue.started(8);
        queue.cancel_requested(8);
        queue.finished(8, Outcome::receipt(&terminal, true, true));
        assert_eq!(queue.session, None);
        assert!(queue.next().is_none());
        assert!(!queue.may_close());
        assert!(queue.apply(queue.command(8, Update::Continue)));
        assert_eq!(queue.next(), Some(request("second")));
    }
}

#[test]
fn removal_is_bound_to_the_displayed_job_and_queue_revision() {
    let mut q = running();
    q.enqueue([request("third"), request("fourth")]);
    let stale = q.command(7, Update::Remove(1));
    q.enqueue([request("later")]);
    assert!(!q.apply(stale));
    assert!(!q.apply(q.command(8, Update::Remove(0))));
    assert!(!q.apply(q.command(7, Update::Remove(4))));
    let remove = q.command(7, Update::Remove(1));
    assert!(q.apply(remove));
    assert!(!q.apply(remove));
    assert!(q.next().is_none());
    q.finished(7, Outcome::Complete);
    for name in ["second", "fourth", "later"] {
        assert_eq!(q.next(), Some(request(name)));
    }
    assert!(q.is_empty() && !q.may_close());
}

#[test]
fn removal_cannot_transfer_defaults_approval_or_discard_a_session() {
    let mut q = Queue::for_settings(false);
    q.enqueue([request("first"), request("approved")]);
    q.resolve_defaults(q.defaults_review().unwrap(), true);
    assert_eq!(q.next(), Some(request("first")));
    q.started(1);
    q.enqueue([request("new"), request("later")]);
    assert!(q.apply(q.command(1, Update::Remove(2))));
    assert_eq!(q.approved_defaults, Some(1));
    assert!(q.apply(q.command(1, Update::Remove(0))));
    q.finished(1, Outcome::Complete);
    assert!(q.next().is_none());
    assert_eq!(q.defaults_review().unwrap().count, 1);

    let mut q = running();
    q.finished(7, Outcome::Session);
    assert!(q.apply(q.command(7, Update::Remove(0))));
    assert!(q.is_empty() && q.held(7));
    assert_eq!(q.session, Some(7));
}

#[test]
fn keep_waiting_is_one_way_and_bound_to_the_visible_queue() {
    let quick = |name| ShellExtraction {
        quick: true,
        keep_initial: false,
        ..request(name)
    };
    let mut queue = running();
    assert!(!queue.can_preserve(7));
    queue.enqueue([quick("third")]);
    let stale = queue.command(7, Update::PreserveWaiting);
    queue.enqueue([quick("fourth")]);
    assert!(!queue.apply(stale));
    assert!(!queue.apply(queue.command(6, Update::PreserveWaiting)));
    assert_eq!(queue.waiting.iter().filter(|s| !s.keep_initial).count(), 2);
    queue.finished(7, Outcome::Failed);
    let phase = queue.phase;
    let keep = queue.command(7, Update::PreserveWaiting);
    assert!(queue.apply(keep));
    assert_eq!(queue.phase, phase);
    assert!(!queue.can_preserve(7));
    assert!(!queue.apply(keep));
    queue.enqueue([quick("third"), quick("fifth")]);
    assert!(queue.apply(queue.command(7, Update::Skip)));
    assert_eq!(queue.next().unwrap().path, "second");
    for name in ["third", "fourth"] {
        let item = queue.next().unwrap();
        assert_eq!(item.path, name);
        assert!(item.keep_initial);
    }
    assert_eq!(queue.next(), Some(quick("fifth")));
}

#[test]
fn preserving_one_waiting_archive_never_changes_another_or_follows_a_shifted_row() {
    let quick = |name| ShellExtraction {
        quick: true,
        keep_initial: false,
        ..request(name)
    };
    let mut queue = running();
    queue.enqueue([quick("third"), quick("fourth")]);
    assert_eq!(
        queue
            .waiting_actions(7)
            .filter(|row| row.2.is_some())
            .count(),
        2
    );
    assert_eq!(queue.waiting_actions(8).count(), 0);
    let stale = queue.command(7, Update::Preserve(1));
    assert!(!queue.apply(queue.command(7, Update::Preserve(0))));
    assert!(!queue.apply(queue.command(6, Update::Preserve(1))));
    assert!(!queue.apply(queue.command(7, Update::Preserve(3))));
    assert!(queue.apply(queue.command(7, Update::Remove(0))));
    assert!(!queue.apply(stale));
    assert!(queue.apply(queue.command(7, Update::Preserve(0))));
    assert!(!queue.apply(queue.command(7, Update::Preserve(0))));
    assert_eq!(
        queue
            .waiting_actions(7)
            .filter(|row| row.2.is_some())
            .count(),
        1
    );
    queue.finished(7, Outcome::Complete);
    let protected = queue.next().unwrap();
    assert_eq!(protected.path, "third");
    assert!(protected.keep_initial);
    assert_eq!(queue.next(), Some(quick("fourth")));
}
