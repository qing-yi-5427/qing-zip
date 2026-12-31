use super::*;
use std::sync::Arc;

fn empty_listing() -> ArchiveListing {
    ArchiveListing {
        entries: Arc::new(Vec::new()),
        details: Default::default(),
        archive_revision: Some("fixture".into()),
        header_encrypted: None,
        multi_volume: false,
        legacy_names: false,
        matched_password_id: None,
    }
}

#[test]
fn refused_cancellation_keeps_the_worker_and_progress_live() {
    let control = Control::default();
    control.attach(7, |_| panic!("no cancellation pending"));
    let denied = control.cancel_with(|id| {
        assert_eq!(id, 7);
        assert!(!control.cancelling());
        Err("recycling".into())
    });
    assert_eq!(denied.unwrap_err(), "recycling");
    assert!(!control.cancelling());
    control
        .cancel_with(|id| {
            assert_eq!(id, 7);
            Ok(())
        })
        .unwrap();
    assert!(control.cancelling());
    control.cancel_with(|_| panic!("already accepted")).unwrap();
}

#[test]
fn cancellation_before_admission_is_forwarded_and_observes_refusal() {
    for accepted in [true, false] {
        let control = Control::default();
        control.cancel_with(|_| panic!("no active job")).unwrap();
        assert!(control.cancelling());
        let mut seen = None;
        control.attach(17, |id| {
            seen = Some(id);
            accepted.then_some(()).ok_or_else(|| "recycling".into())
        });
        assert_eq!(seen, Some(17));
        assert_eq!(control.cancelling(), accepted);
    }
}

#[test]
fn between_stages_cancellation_cannot_target_the_previous_job() {
    let control = Control::default();
    control.attach(3, |_| panic!("no cancellation pending"));
    control.detach(3);
    control.cancel_with(|_| panic!("stale worker")).unwrap();
    control.attach(9, |id| {
        assert_eq!(id, 9);
        Ok(())
    });
    control.detach(3);
    assert_eq!(*control.active.lock().unwrap(), 9);
    assert!(control.cancelling());
}

#[test]
fn cancelled_listing_is_not_taken_or_indexed() {
    let control = Control::default();
    control.cancel_with(|_| panic!("no active worker")).unwrap();
    let result = control.load_listing(|| panic!("listing already cancelled"));
    assert!(matches!(result, Err(f) if f.cancelled && f.receipt.is_none()));

    let control = Control::default();
    let result = control.load_listing(|| {
        control.cancel_with(|_| panic!("worker detached")).unwrap();
        Ok(empty_listing())
    });
    assert!(matches!(result, Err(f) if f.cancelled));
}

#[test]
fn late_cancel_discards_a_ready_directory_but_never_a_write_receipt() {
    for cancelled in [false, true] {
        let control = Control::default();
        let directory = control.load_listing(|| Ok(empty_listing()));
        let mut released = false;
        let result = discard_cancelled_listing(directory, cancelled, |_| released = true);
        assert_eq!(released, cancelled);
        if cancelled {
            assert!(matches!(result, Err(f) if f.cancelled));
        } else {
            assert!(matches!(result, Ok(Output::Directory(_))));
        }
    }
    let written = Ok(Output::Receipt(serde_json::json!({"files": 1})));
    let result = discard_cancelled_listing(written, true, |_| panic!("write receipt"));
    assert!(matches!(result, Ok(Output::Receipt(value)) if value["files"] == 1));
    let failed = Err(Box::new(Failure::from("engine".to_owned())));
    let result = discard_cancelled_listing(failed, true, |_| panic!("error"));
    assert!(matches!(result, Err(f) if !f.cancelled && f.message == "engine"));
}
