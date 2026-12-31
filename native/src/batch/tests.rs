//! Integration cases re-exec only the named test in a new process. This keeps
//! the process-wide profile, worker registry and in-flight leases independent.
use super::*;
use std::{env, fs, path::Path, process::Command};

fn launch(root: &Path, test: &str, phase: &str) -> String {
    let mut command = Command::new(env::current_exe().unwrap());
    for name in ["LOCALAPPDATA", "APPDATA", "TEMP", "TMP"] {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        command.env(name, dir);
    }
    let result = command
        .current_dir(root)
        .args(["--exact", test, "--test-threads=1", "--nocapture"])
        .env("QING_BATCH_TEST", test)
        .env("QING_BATCH_PHASE", phase)
        .output()
        .unwrap();
    let output = format!(
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(result.status.success(), "{output}");
    assert!(output.contains("running 1 test"), "{output}");
    output
}

fn isolated(test: &str, body: impl FnOnce(&Path, &str)) {
    if env::var("QING_BATCH_TEST").as_deref() != Ok(test) {
        let root = tempfile::Builder::new()
            .prefix("qing-batch-")
            .tempdir()
            .unwrap();
        let output = launch(root.path(), test, "run");
        assert!(output.contains("1 passed"), "{output}");
        return;
    }
    let root = env::current_dir().unwrap();
    assert!(
        root.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("qing-batch-")
    );
    for name in ["LOCALAPPDATA", "APPDATA", "TEMP", "TMP"] {
        assert_eq!(root.join(name).as_os_str(), env::var_os(name).unwrap());
    }
    body(&root, &env::var("QING_BATCH_PHASE").unwrap());
}

macro_rules! profile {
    ($name:ident, $body:expr) => {
        #[test]
        fn $name() {
            let (_, scope) = module_path!().split_once("::").unwrap();
            isolated(&format!("{scope}::{}", stringify!($name)), $body);
        }
    };
}

fn text(path: impl AsRef<Path>) -> String {
    path.as_ref().to_str().unwrap().into()
}
fn archive(root: &Path, name: &str, members: &[(&str, &[u8])]) -> String {
    let source = root.join(format!("src-{name}"));
    fs::create_dir(&source).unwrap();
    let files = members
        .iter()
        .map(|(item, bytes)| {
            let path = source.join(item);
            fs::write(&path, bytes).unwrap();
            text(path)
        })
        .collect::<Vec<_>>();
    let path = text(root.join(format!("{name}.zip")));
    qing_desktop::create_zip(path.clone(), files).unwrap();
    path
}
fn pair(root: &Path) -> Vec<String> {
    vec![
        archive(root, "第一份", &[("说明.txt", b"first")]),
        archive(root, "第二份", &[("notes.txt", b"second")]),
    ]
}
fn go(plan: Plan) -> Report {
    let ctl = Control::default();
    plan.review(&ctl).unwrap().run(false, &ctl, |_| {}).unwrap()
}
fn restore() -> Report {
    let Recovery::Ready(report) = load().unwrap() else {
        panic!("no persisted batch")
    };
    *report
}

#[test]
fn windows_projection_preserves_exact_parent_and_original_numbers() {
    let case =
        |paths: &[&str]| common_folder(&paths.iter().map(|p| p.to_string()).collect::<Vec<_>>());
    assert_eq!(case(&[r"C:\a.zip", "C:/b.7z"]).as_deref(), Some(r"C:\"));
    assert_eq!(
        case(&[r"\\host\share\a.7z", r"\\host\share\b.7z"]).as_deref(),
        Some(r"\\host\share")
    );
    assert_eq!(case(&[r"C:\Folder\a.zip", r"C:\folder\b.zip"]), None);
    for path in [
        "folder.zip",
        "C:drive.zip",
        r"C:\a\..\b.zip",
        r"\\?\C:\a.zip",
        r"C:\dir\",
        r"\\host\share",
    ] {
        assert_eq!(case(&[path]), None, "{path}");
    }
    assert_eq!(
        projected_destination(r"C:\目标\", r"C:\a.tar.gz", 8, Mode::Extract),
        r"C:\目标\9-a.tar"
    );
    assert_eq!(
        projected_destination(r"C:\目标", r"b.rar", 8, Mode::Smart),
        r"C:\目标"
    );
    assert!(
        Plan::new(
            vec!["a.zip".into()],
            r"C:\out".into(),
            Mode::Deep,
            Policy::Overwrite
        )
        .unwrap()
        .review(&Control::default())
        .unwrap()
        .run(false, &Control::default(), |_| panic!("no approval"))
        .is_err()
    );
}

profile!(ordinary_test_and_extract_verify_real_output, |root, _| {
    let inputs = pair(root);
    let test = go(Plan::new(inputs.clone(), String::new(), Mode::Test, Policy::Error).unwrap());
    assert_eq!(test.summary.complete, 2);
    assert_eq!(test.summary.written, None);
    assert!(!test.summary.has_output);
    let out = root.join("普通");
    let report = go(Plan::new(inputs, text(&out), Mode::Extract, Policy::Error).unwrap());
    assert_eq!(
        report.summary.complete,
        2,
        "{:?}",
        report
            .entries
            .iter()
            .map(|e| &e.message)
            .collect::<Vec<_>>()
    );
    assert_eq!(report.summary.written, Some(2));
    assert_eq!(fs::read(out.join("1-第一份/说明.txt")).unwrap(), b"first");
    assert_eq!(fs::read(out.join("2-第二份/notes.txt")).unwrap(), b"second");
    assert!(!qing_desktop::batch_resume::running());
    assert!(matches!(load(), Ok(Recovery::Empty)));
});

profile!(
    stop_seals_smart_resume_and_stale_discard_cannot_remove_outputs,
    |root, _| {
        let out = root.join("smart");
        let plan = Plan::new(pair(root), text(&out), Mode::Smart, Policy::Error).unwrap();
        let control = Control::default();
        let mut stale = plan
            .review(&control)
            .unwrap()
            .run(false, &control, |e| {
                if let Event::Finished { index: 0, .. } = e {
                    control.stop()
                }
            })
            .unwrap();
        assert_eq!(stale.summary.pending, 1);
        assert!(stale.is_saved());
        assert!(!out.join("第二份").exists());
        let saved = restore();
        assert_eq!(saved.mode, Mode::Smart);
        assert!(saved.restored());
        let mut starts = vec![];
        let then = saved
            .resume()
            .unwrap()
            .review(&Control::default())
            .unwrap()
            .run(false, &Control::default(), |e| {
                if let Event::Started { index, .. } = e {
                    starts.push(index)
                }
            })
            .unwrap();
        assert_eq!(starts, vec![1]);
        assert!(stale.discard().is_err());
        assert_eq!(then.summary.complete, 2);
        assert_eq!(then.summary.written, None, "legacy rows lack exact counts");
        assert_eq!(fs::read(out.join("第一份/说明.txt")).unwrap(), b"first");
        assert_eq!(fs::read(out.join("第二份/notes.txt")).unwrap(), b"second");
        assert!(matches!(load(), Ok(Recovery::Empty)));
    }
);

profile!(
    cancel_between_admission_and_spawn_stops_next_and_releases_guard,
    |root, _| {
        let plan = Plan::new(
            pair(root),
            text(root.join("out")),
            Mode::Extract,
            Policy::Error,
        )
        .unwrap();
        let ctl = Control::default();
        let result = plan
            .review(&ctl)
            .unwrap()
            .run(false, &ctl, |e| {
                if matches!(e, Event::Started { index: 0, .. }) {
                    cancel_active();
                }
            })
            .unwrap();
        assert_eq!(result.summary.cancelled, 1);
        assert_eq!(result.summary.pending, 1);
        assert!(ctl.cancelled());
        assert!(!root.join("out").exists());
        assert!(!qing_desktop::batch_resume::running());
        let mut saved = restore();
        saved.discard().unwrap();
        assert!(matches!(load(), Ok(Recovery::Empty)));
        assert!(root.join("第一份.zip").is_file());
    }
);

profile!(
    batch_receipt_never_contains_passwords_or_approval,
    |root, _| {
        let mut plan = Plan::new(
            pair(root),
            text(root.join("out")),
            Mode::Extract,
            Policy::Rename,
        )
        .unwrap();
        plan.set_password(1, "fixture-secret-never-persist".into())
            .unwrap();
        let ctl = Control::default();
        let reviewed = plan.review(&ctl).unwrap();
        ctl.stop();
        let mut report = reviewed
            .run(false, &ctl, |_| panic!("nothing admitted"))
            .unwrap();
        let record =
            fs::read_to_string(root.join("LOCALAPPDATA/qing-zip/BatchResume/pending.json"))
                .unwrap();
        assert!(
            !record.contains("fixture-secret-never-persist")
                && !record.contains("password")
                && !record.contains("reviewed")
        );
        assert_eq!(report.summary.pending, 2);
        report.discard().unwrap();
    }
);

profile!(
    overwrite_requires_review_and_rejects_a_late_arrival,
    |root, _| {
        let inputs = pair(root);
        let out = root.join("out");
        let first = out.join("1-第一份/说明.txt");
        let late = out.join("2-第二份/notes.txt");
        fs::create_dir_all(first.parent().unwrap()).unwrap();
        fs::create_dir_all(late.parent().unwrap()).unwrap();
        fs::write(&first, b"existing").unwrap();
        let ctl = Control::default();
        let plan = || {
            Plan::new(inputs.clone(), text(&out), Mode::Extract, Policy::Overwrite)
                .unwrap()
                .review(&ctl)
                .unwrap()
        };
        let rejected = plan();
        assert_eq!(rejected.conflicts().len(), 1);
        assert!(
            rejected
                .run(false, &ctl, |_| panic!("not approved"))
                .is_err()
        );
        assert_eq!(fs::read(&first).unwrap(), b"existing");
        assert!(!late.exists());
        let reviewed = plan();
        let report = reviewed
            .run(true, &ctl, |event| {
                if matches!(event, Event::Finished { index: 0, .. }) {
                    fs::write(&late, b"arrived").unwrap()
                }
            })
            .unwrap();
        assert_eq!(fs::read(&first).unwrap(), b"first");
        assert_eq!(fs::read(&late).unwrap(), b"arrived");
        assert_eq!(
            report.summary.awaiting_review, 1,
            "{}",
            report.entries[1].message
        );
        let retry = report.retry_failed().unwrap().review(&ctl).unwrap();
        assert_eq!(retry.conflicts().len(), 1);
        assert_eq!(retry.conflicts()[0].index, 1);
        let report = retry.run(true, &ctl, |_| {}).unwrap();
        assert_eq!(report.summary.complete, 2);
        assert_eq!(fs::read(&late).unwrap(), b"second");
    }
);

profile!(
    skip_retry_pins_members_output_and_source_revision,
    |root, _| {
        let path = archive(
            root,
            "原包",
            &[("keep.txt", b"new"), ("written.txt", b"once")],
        );
        let out = root.join("out");
        let folder = out.join("原包");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("keep.txt"), b"keep").unwrap();
        let report =
            go(Plan::new(vec![path.clone()], text(&out), Mode::Smart, Policy::Skip).unwrap());
        assert_eq!(report.entries[0].skipped_members(), ["keep.txt"]);
        assert_eq!(report.summary.written, Some(1));
        assert_eq!(report.summary.skipped, 1);
        let retry = go(report.retry_skipped().unwrap());
        assert_eq!(retry.summary.written, Some(2));
        assert_eq!(retry.summary.renamed, 1);
        assert_eq!(retry.summary.skipped, 0);
        let item = retry.entries[0].outcomes().unwrap()["renamed_paths"][0]["to"]
            .as_str()
            .unwrap();
        assert_eq!(Path::new(item).parent(), Some(folder.as_path()));
        assert_eq!(fs::read(item).unwrap(), b"new");
        assert_eq!(fs::read(folder.join("keep.txt")).unwrap(), b"keep");
        assert_eq!(fs::read(folder.join("written.txt")).unwrap(), b"once");
        let changed = archive(root, "新包", &[("keep.txt", b"unreviewed")]);
        fs::copy(changed, path).unwrap();
        let stale = go(report.retry_skipped().unwrap());
        assert_eq!(stale.summary.failed, 1);
        assert_eq!(fs::read_dir(folder).unwrap().count(), 3);
        assert!(matches!(load(), Ok(Recovery::Empty)));
    }
);

profile!(
    full_skip_is_not_reported_as_a_successful_write,
    |root, _| {
        let path = archive(root, "same", &[("a.txt", b"new")]);
        let out = root.join("out");
        let f = out.join("1-same/a.txt");
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, b"old").unwrap();
        let r = go(Plan::new(vec![path], text(&out), Mode::Extract, Policy::Skip).unwrap());
        assert_eq!(r.summary.skipped_archives, 1);
        assert_eq!(r.summary.complete, 0);
        assert!(r.summary.attention());
        assert!(!r.summary.has_output);
        assert_eq!(fs::read(&f).unwrap(), b"old");
    }
);

profile!(
    deep_uses_an_independent_directory_and_keeps_originals,
    |root, _| {
        let out = root.join("out");
        fs::create_dir_all(out.join("第一份")).unwrap();
        fs::write(out.join("第一份/说明.txt"), b"keep").unwrap();
        let inputs = pair(root);
        let r = go(Plan::new(inputs.clone(), text(&out), Mode::Deep, Policy::Rename).unwrap());
        assert_eq!(r.summary.complete, 2, "{}", r.entries[0].message);
        assert_eq!(fs::read(out.join("第一份/说明.txt")).unwrap(), b"keep");
        assert_eq!(fs::read(out.join("第一份 (2)/说明.txt")).unwrap(), b"first");
        assert_eq!(fs::read(out.join("第二份/notes.txt")).unwrap(), b"second");
        assert!(inputs.iter().all(|p| Path::new(p).is_file()));
        assert!(r.active_deep().is_none());
    }
);

profile!(
    abrupt_process_exit_preserves_only_the_unstarted_tail,
    |root, phase| {
        let test = "batch::tests::abrupt_process_exit_preserves_only_the_unstarted_tail";
        if phase == "interrupt" {
            let plan = Plan::new(
                pair(root),
                text(root.join("out")),
                Mode::Extract,
                Policy::Error,
            )
            .unwrap();
            let ctl = Control::default();
            let _ = plan.review(&ctl).unwrap().run(false, &ctl, |event| {
                if matches!(event, Event::Started { index: 0, .. }) {
                    std::process::exit(0)
                }
            });
            panic!("missing admission");
        }
        launch(root, test, "interrupt");
        let report = restore();
        assert_eq!(report.summary.interrupted, 1);
        assert_eq!(report.summary.pending, 1);
        let done = go(report.resume().unwrap());
        assert_eq!(done.summary.interrupted, 1);
        assert_eq!(done.summary.complete, 1);
        assert!(!root.join("out/1-第一份").exists());
        assert_eq!(
            fs::read(root.join("out/2-第二份/notes.txt")).unwrap(),
            b"second"
        );
        assert!(matches!(load(), Ok(Recovery::Empty)));
    }
);

#[test]
fn unfinished_cleanup_does_not_offer_retry_or_an_unknown_directory() {
    let mut entry = Entry::new("source.zip".into(), "out".into());
    let mut progress = qzip_core::engine::JobControl::new().snapshot();
    progress.partial_output = Some(qzip_core::engine::PartialOutput {
        destination: String::new(),
        retained: 0,
        cleanup_incomplete: true,
    });
    entry.record(
        Mode::Extract,
        qing_desktop::jobs::Snapshot {
            id: 1,
            status: "cancelled".into(),
            progress,
            result: None,
            error: Some("已取消".into()),
        },
    );
    assert!(entry.message.contains("无法确认"));
    assert!(!entry.message.contains("0 项"));
    assert!(entry.output.is_none());
    let report = Report::new(vec![entry], "out".into(), Mode::Extract, Policy::Skip);
    assert_eq!(report.summary.partial, 1);
    assert!(report.summary.output_incomplete);
    assert!(!report.summary.has_output);
    assert!(report.retry_failed().is_err());
    assert!(report.retry_skipped().is_err());
}

#[test]
fn partial_failure_never_offers_an_unverified_member_retry() {
    let mut entry = Entry::new("source.zip".into(), "out".into());
    let mut progress = qzip_core::engine::JobControl::new().snapshot();
    progress.partial_output = Some(qzip_core::engine::PartialOutput {
        destination: "out".into(),
        retained: 2,
        cleanup_incomplete: true,
    });
    entry.record(
        Mode::Extract,
        qing_desktop::jobs::Snapshot {
            id: 1,
            status: "failed".into(),
            progress,
            result: None,
            error: Some("disk unavailable".into()),
        },
    );
    let report = Report::new(vec![entry], "out".into(), Mode::Extract, Policy::Skip);
    assert_eq!(report.summary.partial, 1);
    assert!(report.summary.has_output && report.summary.output_incomplete);
    assert_eq!(report.summary.written, None);
    assert!(report.retry_skipped().is_err());
    assert!(report.retry_failed().is_err());
    assert!(report.entries[0].message.contains("2 项"));
}

profile!(new_batch_does_not_displace_a_suspended_queue, |root, _| {
    let inputs = pair(root);
    let make = || {
        Plan::new(
            inputs.clone(),
            text(root.join("out")),
            Mode::Extract,
            Policy::Rename,
        )
        .unwrap()
    };
    let ctl = Control::default();
    let saved = make()
        .review(&ctl)
        .unwrap()
        .run(false, &ctl, |e| {
            if matches!(e, Event::Finished { index: 0, .. }) {
                ctl.stop()
            }
        })
        .unwrap();
    let ctl = Control::default();
    assert!(
        make()
            .review(&ctl)
            .unwrap()
            .run(false, &ctl, |_| panic!("unexpected new admission"))
            .is_err()
    );
    assert!(!qing_desktop::batch_resume::running());
    let mut paused = restore();
    assert_eq!(paused.revision, saved.revision);
    assert_eq!(paused.summary.pending, 1);
    paused.discard().unwrap();
    assert_eq!(
        fs::read(root.join("out/1-第一份/说明.txt")).unwrap(),
        b"first"
    );
    assert!(!root.join("out/2-第二份").exists());
});

profile!(
    a_missing_source_can_be_retried_without_repeating_success,
    |root, _| {
        let inputs = pair(root);
        let missing = inputs[1].clone();
        let parked = root.join("parked.zip");
        fs::rename(&missing, &parked).unwrap();
        let out = root.join("out");
        let result = go(Plan::new(inputs, text(&out), Mode::Extract, Policy::Error).unwrap());
        assert_eq!(result.summary.failed, 1);
        fs::rename(parked, missing).unwrap();
        let first = out.join("1-第一份/说明.txt");
        fs::write(&first, b"user changed").unwrap();
        let retried = go(result.retry_failed().unwrap());
        assert_eq!(retried.summary.complete, 2);
        assert_eq!(fs::read(first).unwrap(), b"user changed");
        assert_eq!(fs::read(out.join("2-第二份/notes.txt")).unwrap(), b"second");
    }
);

mod group;
