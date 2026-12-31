//! Service acknowledgements are simulated. No job, journal or shell is opened.
use super::{Control, Ordering};

#[test]
fn denied_recycle_cancel_stops_admission_without_cancelling_the_current_item() {
    let control = Control::default();
    control
        .0
        .worker
        .attach(12, |_| panic!("no pending request"));
    let result = control.cancel_with(|id| {
        assert_eq!(id, 12);
        assert!(control.stopping());
        assert!(!control.cancelled());
        Err("recycling".into())
    });
    assert_eq!(result.unwrap_err(), "recycling");
    control.0.worker.detach(12);
    assert!(control.stopping());
    assert!(!control.cancelled());
}

#[test]
fn cancellation_during_admission_keeps_the_tail_even_when_the_worker_refuses() {
    for accepted in [true, false] {
        let control = Control::default();
        control.cancel_with(|_| panic!("still starting")).unwrap();
        assert!(control.stopping());
        assert!(control.review_control().cancelled.load(Ordering::SeqCst));
        let mut sent = None;
        control.0.worker.attach(3, |id| {
            sent = Some(id);
            accepted.then_some(()).ok_or_else(|| "recycling".into())
        });
        assert_eq!(sent, Some(3));
        assert_eq!(control.cancelled(), accepted);
        control.0.worker.detach(3);
        assert!(control.stopping());
    }
}

#[test]
fn stopping_after_current_is_distinct_from_an_accepted_cancel() {
    let control = Control::default();
    control.0.worker.attach(7, |_| panic!("no pending request"));
    control.stop();
    assert!(control.stopping());
    assert!(!control.cancelled());
    assert!(!control.review_control().cancelled.load(Ordering::SeqCst));
    control
        .cancel_with(|id| {
            assert_eq!(id, 7);
            Ok(())
        })
        .unwrap();
    assert!(control.stopping());
    assert!(control.cancelled());
    control.cancel_with(|_| panic!("already sent")).unwrap();
    control.0.worker.detach(7);
}
