//! No archive, shell or filesystem operations. The real registry is shared
//! with startup speculation, so hold the same test lock as its other users.
use super::*;

fn enrolled(slot: Slot) -> (u64, Arc<Job>) {
    let job = Arc::new(Job::new(slot, JobControl::new(), None));
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    registry().lock().unwrap().insert(id, job.clone());
    (id, job)
}

fn listing() -> OperationResponse {
    OperationResponse::Listing {
        entries: Vec::new(),
        details: Default::default(),
        archive_revision: Some("revision".into()),
        header_encrypted: None,
        legacy_names: false,
        multi_volume: false,
    }
}

fn invalid_job() -> Result<u64, String> {
    start_operation(
        Request {
            operation: "unknown".into(),
            ..Default::default()
        },
        None,
    )
}

#[test]
fn deferred_listing_and_receipts_survive_capacity_until_explicit_release() {
    let _serial = test_registry_guard();
    let (id, first) = enrolled(Slot::Listing);
    first.finish(Ok(listing()), vec![], None, |_| {});
    let snapshot = wait_operation(id, Some(true)).unwrap();
    assert_eq!(snapshot.status, "complete");
    assert!(snapshot.result.is_none());

    let mut others = Vec::new();
    for n in 1..MAX_TRACKED_JOBS {
        let (other, job) = enrolled(Slot::Other);
        let value = OperationResponse::Json(serde_json::json!({"index": n}));
        job.finish(Ok(value), vec![], None, |_| {});
        others.push(other);
    }
    assert!(invalid_job().unwrap_err().contains("稍后重试"));
    let recovered = take_archive_listing(id).unwrap();
    assert_eq!(recovered.archive_revision.as_deref(), Some("revision"));
    assert!(take_archive_listing(id).is_err());
    assert!(invalid_job().is_err());
    forget_operation(id).unwrap();

    let retry = invalid_job().unwrap();
    let job = registry().lock().unwrap()[&retry].clone();
    assert_eq!(
        wait_snapshot(&job, retry, Duration::from_secs(5))
            .unwrap()
            .status,
        "failed"
    );
    forget_operation(retry).unwrap();
    for (index, other) in others.into_iter().enumerate() {
        let receipt = operation_status(other).unwrap().result.unwrap();
        assert!(matches!(&*receipt, OperationResponse::Json(v) if v["index"] == index + 1));
        forget_operation(other).unwrap();
    }
}

#[test]
fn cancellation_keeps_resumable_sessions_and_already_published_receipts() {
    for (value, expected) in [
        (serde_json::json!({"deep_session": "resume"}), "cancelled"),
        (serde_json::json!({"written": 1}), "complete"),
    ] {
        let job = Job::new(Slot::Other, JobControl::new(), None);
        job.control.cancel();
        job.finish(
            Ok(OperationResponse::Json(value.clone())),
            vec![],
            None,
            |_| {},
        );
        let snapshot = wait_snapshot(&job, 1, Duration::ZERO).unwrap();
        assert_eq!(snapshot.status, expected);
        assert!(
            matches!(snapshot.result.as_deref(), Some(OperationResponse::Json(v)) if v == &value)
        );
    }
}

#[test]
fn failed_completion_hook_keeps_write_receipt_and_allows_release() {
    let _serial = test_registry_guard();
    let (id, job) = enrolled(Slot::Other);
    assert!(forget_operation(id).is_err());
    let output = OperationResponse::Json(serde_json::json!({"written": 1}));
    job.finish(Ok(output), vec![], None, |_| panic!("completion hook"));
    let snapshot = wait_operation(id, None).unwrap();
    assert_eq!(snapshot.status, "failed");
    assert!(snapshot.error.unwrap().contains("核对结果"));
    assert!(
        matches!(snapshot.result.as_deref(), Some(OperationResponse::Json(v)) if v["written"] == 1)
    );
    forget_operation(id).unwrap();
    forget_operation(id).unwrap();
    assert!(operation_status(id).is_err());
}

#[test]
fn failed_completion_hook_never_exposes_a_listing_or_loses_partial_updates() {
    let job = Job::new(Slot::Listing, JobControl::new(), None);
    job.finish(Ok(listing()), vec![], None, |_| panic!("completion hook"));
    let snapshot = wait_snapshot(&job, 1, Duration::ZERO).unwrap();
    assert_eq!(snapshot.status, "failed");
    assert!(snapshot.result.is_none());

    let job = Job::new(Slot::Other, JobControl::new(), None);
    job.finish(Err("outside".into()), vec!["inner".into()], None, |_| {
        panic!("completion hook")
    });
    let snapshot = wait_snapshot(&job, 2, Duration::ZERO).unwrap();
    assert_eq!(snapshot.status, "failed");
    assert!(snapshot.error.unwrap().contains("outside"));
    assert!(
        matches!(snapshot.result.as_deref(), Some(OperationResponse::Json(v))
        if v["partial"] == true && v["saved"] == false && v["written_parents"][0] == "inner")
    );
}

#[test]
fn failed_open_waits_for_all_jobs_and_cancellation_unsubscribes() {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Wake, Waker},
    };
    #[derive(Default)]
    struct Count(AtomicU64);
    impl Wake for Count {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let _guard = test_registry_guard();
    let notify = Arc::new(Count::default());
    let waker = Waker::from(notify.clone());
    let cx = &mut Context::from_waker(&waker);
    let (a, first) = enrolled(Slot::Other);
    let (b, second) = enrolled(Slot::Listing);
    let mut pending = pin!(wait_idle());
    assert!(pending.as_mut().poll(cx).is_pending());
    // A redundant poll must not create another subscription.
    assert!(pending.as_mut().poll(cx).is_pending());
    {
        let mut gone = pin!(wait_idle());
        assert!(gone.as_mut().poll(cx).is_pending());
    }
    first.finish(Err("cancelled".into()), vec![], None, |_| {});
    assert_eq!(notify.0.load(Ordering::SeqCst), 1);
    assert!(pending.as_mut().poll(cx).is_pending());
    second.finish(Ok(listing()), vec![], None, |_| {});
    assert_eq!(notify.0.load(Ordering::SeqCst), 2);
    assert_eq!(pending.as_mut().poll(cx), Poll::Ready(Ok(())));
    forget_operation(a).unwrap();
    forget_operation(b).unwrap();
}
