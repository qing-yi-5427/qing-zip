use super::*;

fn fixture(mode: Mode, status: Status) -> Report {
    let dest = r"C:\sample\out".to_owned();
    let mut entry = Entry::new(r"C:\sample\last.zip".into(), dest.clone());
    entry.status = status;
    Report::new(vec![entry], dest, mode, journal::Overwrite::Rename)
}

#[test]
fn terminal_outcomes_without_a_tail_only_retire_the_current_log() {
    for status in [
        Status::Complete,
        Status::Partial,
        Status::Failed,
        Status::Cancelled,
    ] {
        let mut report = fixture(Mode::Extract, status);
        let mut retired = false;
        settle(
            &mut report,
            &mut |_| panic!("unexpected warning"),
            "active",
            || {
                retired = true;
                Ok(())
            },
            |_| panic!("no tail to seal"),
        );
        assert!(retired);
        assert!(!report.is_saved());
    }
}

#[test]
fn stopped_after_admission_with_failed_seal_keeps_the_replay_revision() {
    for mode in [Mode::Extract, Mode::Smart, Mode::Deep] {
        let mut report = fixture(mode, Status::Pending);
        let mut warned = false;
        settle(
            &mut report,
            &mut |event| warned = matches!(event, Event::Warning(_)),
            "active",
            || panic!("admitted does not mean dispatched"),
            |plan| {
                assert_eq!(plan.entries[0].status, Status::Pending);
                Err("simulated seal failure".into())
            },
        );
        assert!(warned);
        assert_eq!(report.revision.as_deref(), Some("active"));
        assert_eq!(report.entries[0].status, Status::Pending);
        assert!(report.warnings[0].contains("simulated seal failure"));
    }
}

#[test]
fn cancellation_with_an_unstarted_tail_adopts_the_new_stopped_revision() {
    let mut report = fixture(Mode::Extract, Status::Pending);
    let mut first = Entry::new(r"C:\sample\first.zip".into(), report.destination.clone());
    first.status = Status::Cancelled;
    report.entries.insert(0, first);
    report.refresh();
    settle(
        &mut report,
        &mut |_| panic!("unexpected warning"),
        "active",
        || panic!("unstarted tail"),
        |plan| {
            assert_eq!(plan.entries[0].status, Status::Cancelled);
            assert_eq!(plan.entries[1].status, Status::Pending);
            Ok("stopped".into())
        },
    );
    assert_eq!(report.revision.as_deref(), Some("stopped"));
}

#[test]
fn stale_summary_or_unconfirmed_completion_cannot_silently_retire_a_record() {
    let mut report = fixture(Mode::Extract, Status::Complete);
    report.entries[0].status = Status::Pending;
    report.destination.clear();
    settle(
        &mut report,
        &mut |_| {},
        "active",
        || panic!("pending entry with stale summary"),
        |_| panic!("invalid plan"),
    );
    assert_eq!(report.revision.as_deref(), Some("active"));
    assert_eq!(report.warnings.len(), 1);

    let mut report = fixture(Mode::Extract, Status::Complete);
    settle(
        &mut report,
        &mut |_| {},
        "active",
        || Err("changed".into()),
        |_| panic!("nothing to seal"),
    );
    assert_eq!(report.revision.as_deref(), Some("active"));
    assert!(report.warnings[0].contains("changed"));
}
