//! Ordinary files only. No registry or recycle operations are dispatched.
use super::*;

profile!(
    deep_groups_sharing_a_source_do_not_publish_two_copies,
    |root, _| {
        let path = archive(root, "one", &[("file.txt", b"once")]);
        let out = root.join("out");
        let report = go(Plan::new(
            vec![path.clone(), path.clone()],
            text(&out),
            Mode::Deep,
            Policy::Rename,
        )
        .unwrap());
        let deep = report.deep.as_ref().unwrap();
        assert!(deep.complete(), "{}", deep.summary);
        assert_eq!(deep.outputs.len(), 1);
        assert_eq!(deep.files, 1);
        assert_eq!(report.summary.written, Some(1));
        assert_eq!(fs::read(out.join("one/file.txt")).unwrap(), b"once");
        assert_eq!(fs::read_dir(out).unwrap().count(), 1);
        assert!(Path::new(&path).is_file());
    }
);

profile!(
    deep_limits_are_cumulative_and_resume_is_bound_to_the_reviewed_node,
    |root, _| {
        let inputs = pair(root);
        let out = root.join("out");
        let mut plan = Plan::new(inputs.clone(), text(&out), Mode::Deep, Policy::Rename).unwrap();
        let mut opts = DeepOptions::default();
        opts.limits.files = 1;
        plan.set_deep_options(opts.clone()).unwrap();
        let mut report = go(plan);
        let receipt = report.deep.as_ref().unwrap();
        assert!(receipt.partial, "{}", receipt.summary);
        assert!(!receipt.pending.is_empty());
        let node = receipt.pending[0].node;
        let recovery = receipt.recovery.as_ref().unwrap().clone();
        assert!(Path::new(&recovery).is_dir());
        assert!(
            report
                .continue_deep_at(
                    DeepAttempt {
                        action: DeepAction::Skip,
                        node: Some(node + 1),
                        policy: Policy::Rename,
                        options: None,
                        confirmed: false,
                    },
                    &Control::default(),
                    |_| panic!("stale node")
                )
                .is_err()
        );
        opts.limits.files = 8;
        report
            .continue_deep_at(
                DeepAttempt {
                    action: DeepAction::Continue(None),
                    node: Some(node),
                    policy: Policy::Rename,
                    options: Some(opts),
                    confirmed: false,
                },
                &Control::default(),
                |_| {},
            )
            .unwrap();
        let complete = report.deep.as_ref().unwrap();
        assert!(complete.complete(), "{}", complete.summary);
        assert_eq!(complete.files, 2);
        assert_eq!(fs::read(out.join("第一份/说明.txt")).unwrap(), b"first");
        assert_eq!(fs::read(out.join("第二份/notes.txt")).unwrap(), b"second");
        assert!(inputs.iter().all(|p| Path::new(p).is_file()));
    }
);

profile!(
    deep_can_resume_at_each_source_folder_without_shared_parent,
    |root, _| {
        let left = root.join("left");
        let right = root.join("right");
        fs::create_dir(&left).unwrap();
        fs::create_dir(&right).unwrap();
        let inputs = vec![
            archive(&left, "a", &[("a.txt", b"left")]),
            archive(&right, "b", &[("b.txt", b"right")]),
        ];
        let plan = Plan::new(inputs, String::new(), Mode::Deep, Policy::Rename).unwrap();
        let ctl = Control::default();
        ctl.stop();
        let paused = plan.review(&ctl).unwrap().run(false, &ctl, |_| {}).unwrap();
        assert!(paused.is_saved());
        let record = restore();
        assert!(record.destination.is_empty());
        let result = go(record.resume().unwrap());
        assert!(result.deep.as_ref().unwrap().complete());
        assert_eq!(fs::read(left.join("a/a.txt")).unwrap(), b"left");
        assert_eq!(fs::read(right.join("b/b.txt")).unwrap(), b"right");
        assert!(matches!(load(), Ok(Recovery::Empty)));
    }
);

profile!(
    ending_a_deep_session_keeps_its_recovery_directory,
    |root, _| {
        let paths = pair(root);
        let mut plan = Plan::new(
            paths.clone(),
            text(root.join("out")),
            Mode::Deep,
            Policy::Rename,
        )
        .unwrap();
        let mut options = DeepOptions::default();
        options.limits.files = 1;
        plan.set_deep_options(options).unwrap();
        let mut report = go(plan);
        let location = report.deep.as_ref().unwrap().recovery.clone().unwrap();
        report
            .continue_deep(DeepAction::End, &Control::default(), |_| {})
            .unwrap();
        assert!(report.active_deep().is_none());
        assert!(Path::new(&location).is_dir());
        assert!(paths.iter().all(|p| Path::new(p).is_file()));
    }
);

profile!(
    sensitive_deep_operations_stay_unstarted_without_confirmation,
    |root, _| {
        let inputs = pair(root);
        let out = root.join("output");
        for (policy, recycle_after) in [
            (Policy::Rename, true),
            (Policy::Overwrite, false),
            (Policy::Overwrite, true),
        ] {
            let mut plan = Plan::new(inputs.clone(), text(&out), Mode::Deep, policy).unwrap();
            plan.set_deep_options(DeepOptions {
                recycle_after,
                ..Default::default()
            })
            .unwrap();
            let reviewed = plan.review(&Control::default()).unwrap();
            assert!(reviewed.needs_confirmation());
            assert!(
                reviewed
                    .run(false, &Control::default(), |_| panic!(
                        "unexpected dispatch"
                    ))
                    .is_err()
            );
            assert!(!out.exists());
            assert!(inputs.iter().all(|p| Path::new(p).is_file()));
            assert!(matches!(load(), Ok(Recovery::Empty)));
        }
        let mut plan = Plan::new(inputs, text(&out), Mode::Deep, Policy::Skip).unwrap();
        assert!(
            plan.set_deep_options(DeepOptions {
                recycle_after: true,
                ..Default::default()
            })
            .is_err()
        );
    }
);

profile!(
    group_credentials_require_explicit_group_selection,
    |root, _| {
        let paths = pair(root);
        let mut plan =
            Plan::new(paths, text(root.join("out")), Mode::Deep, Policy::Rename).unwrap();
        assert!(plan.set_password(0, "first-only".into()).is_err());
        assert!(plan.deep_password.is_none());
        plan.set_deep_password("known-for-all".into()).unwrap();
        assert_eq!(plan.deep_password.as_deref(), Some("known-for-all"));
        plan.set_deep_password(String::new()).unwrap();
        assert!(plan.deep_password.is_none());
    }
);

profile!(
    abrupt_exit_after_group_admission_never_offers_untouched_siblings,
    |root, phase| {
        if phase == "interrupt" {
            let inputs = pair(root);
            let ctl = Control::default();
            let plan =
                Plan::new(inputs, text(root.join("out")), Mode::Deep, Policy::Rename).unwrap();
            let _ = plan.review(&ctl).unwrap().run(false, &ctl, |event| {
                if matches!(event, Event::Started { .. }) {
                    std::process::exit(0)
                }
            });
            panic!("missing group admission");
        }
        launch(
            root,
            "batch::tests::group::abrupt_exit_after_group_admission_never_offers_untouched_siblings",
            "interrupt",
        );
        let mut report = restore();
        assert!(report.is_saved());
        assert_eq!(report.summary.pending, 0);
        assert_eq!(report.summary.interrupted, 2);
        assert!(report.resume().is_err());
        report.discard().unwrap();
        assert!(matches!(load(), Ok(Recovery::Empty)));
        assert!(!root.join("out").exists());
        assert!(
            report
                .entries
                .iter()
                .all(|entry| Path::new(&entry.path).is_file())
        );
    }
);

profile!(
    second_and_first_volumes_publish_one_verified_output,
    |root, _| {
        use qzip_core::engine::{self, EngineOptions};
        let input = root.join("payload.bin");
        let content = (0..16384).map(|n| (n % 251) as u8).collect::<Vec<_>>();
        fs::write(&input, &content).unwrap();
        engine::create(
            &text(root.join("split.7z")),
            &[text(&input)],
            "7z",
            &EngineOptions {
                method: Some("Copy".to_owned()),
                volume_bytes: Some(4096),
                ..Default::default()
            },
        )
        .unwrap();
        let inputs = vec![
            text(root.join("split.7z.002")),
            text(root.join("split.7z.001")),
        ];
        let before = inputs
            .iter()
            .map(|s| fs::read(s).unwrap())
            .collect::<Vec<_>>();
        let out = root.join("output");
        let report = go(Plan::new(inputs.clone(), text(&out), Mode::Deep, Policy::Rename).unwrap());
        let receipt = report.deep.as_ref().unwrap();
        assert!(receipt.complete(), "{}", receipt.summary);
        assert_eq!(receipt.archives, 1);
        assert_eq!(receipt.outputs.len(), 1);
        assert_eq!(receipt.files, 1);
        assert_eq!(fs::read(out.join("split/payload.bin")).unwrap(), content);
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
        for (part, source) in inputs.into_iter().zip(before) {
            assert_eq!(fs::read(part).unwrap(), source);
        }
    }
);
