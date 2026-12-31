use super::*;

fn header(mode: BatchMode) -> SavedBatch {
    let destination = r"C:\sample\out".to_owned();
    SavedBatch {
        version: mode.version(true),
        revision: "active".into(),
        plan: BatchPlan {
            mode,
            destination: destination.clone(),
            overwrite: Overwrite::Rename,
            entries: vec![Entry {
                path: r"C:\sample\last.zip".into(),
                dest: destination,
                status: Status::Pending,
                has_output: false,
            }],
        },
    }
}

fn admitted(mode: BatchMode) -> SavedBatch {
    let mut bytes = serde_json::to_vec(&header(mode)).unwrap();
    bytes.push(b'\n');
    if mode == BatchMode::Deep {
        bytes.extend_from_slice(ALL_DEEP);
    } else {
        serde_json::to_writer(
            &mut bytes,
            &Admission {
                index: 0,
                previous: None,
            },
        )
        .unwrap();
    }
    bytes.push(b'\n');
    assert!(has_marker(&bytes));
    decode(&bytes).unwrap()
}

#[test]
fn final_admission_replays_as_interrupted_until_explicit_completion() {
    for mode in [BatchMode::Extract, BatchMode::Smart, BatchMode::Deep] {
        let replay = admitted(mode);
        // The old destructor inferred completion from this condition alone.
        assert_eq!(next_pending(&replay.plan, None), None);
        assert_eq!(replay.plan.entries[0].status, Status::Interrupted);
        let plan = replay.plan.clone();
        assert!(check_completion(&plan, "active", Record::Running(replay)).is_ok());
        let pending = header(mode);
        let plan = pending.plan.clone();
        assert!(check_completion(&plan, "active", Record::Running(pending)).is_err());
    }
}

#[test]
fn reread_protects_a_different_run_changed_plan_or_stopped_record() {
    let plan = admitted(BatchMode::Deep).plan;
    let mut successor = admitted(BatchMode::Deep);
    successor.revision = "new".into();
    let mut changed = admitted(BatchMode::Deep);
    changed.plan.entries[0].has_output = true;
    let mut stopped = header(BatchMode::Deep);
    stopped.version = BatchMode::Deep.version(false);
    for record in [
        Record::Running(successor),
        Record::Running(changed),
        Record::Ready(stopped),
        Record::Missing,
        Record::Damaged(vec![]),
        Record::Unsupported,
    ] {
        assert!(check_completion(&plan, "active", record).is_err());
    }
}
