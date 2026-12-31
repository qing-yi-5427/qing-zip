use super::*;

mod concurrent;

fn open(root: &Path, shell: bool) -> (Store, Preferences) {
    let (store, prefs, issue) = Store::open_at(Some(root.to_owned()), shell, false);
    assert!(issue.is_none(), "{issue:?}");
    (store, prefs)
}
fn preset(name: &str, level: u8) -> Preset {
    Preset {
        name: name.to_owned(),
        format: "zip".into(),
        level: Some(level),
        level_version: 2,
        ..Default::default()
    }
}
fn insert(p: Preset) -> ProfileEdit {
    ProfileEdit::Set {
        expected: None,
        next: p,
    }
}

#[test]
fn shell_and_workspace_dont_reset_each_other() {
    let tmp = tempfile::tempdir().unwrap();
    let (workspace, mut main) = open(tmp.path(), false);
    let (shell, mut quick) = open(tmp.path(), true);
    let file = shell.shared().unwrap();
    quick.theme = Scheme::Dark;
    shell.save(&quick);
    assert!(!file.path.parent().unwrap().exists());
    let entry = preset("发给同事", 7);
    assert!(file.edit(insert(entry.clone())).unwrap().applied);
    quick
        .compression_times
        .insert("oa-store-mtime".into(), "false".into());
    shell.save_times(&quick.compression_times, |_| true);
    drop(shell);
    main.icon_size = 200;
    workspace.save(&main);
    drop(workspace);
    let (_, p) = open(tmp.path(), false);
    assert_eq!(p.icon_size, 200);
    assert_eq!(p.theme, Scheme::System);
    assert_eq!(p.compression_times, quick.compression_times);
    assert!(p.profiles == vec![entry]);
}

#[test]
fn concurrent_creations_commit_only_the_chosen_timestamp_controls() {
    const ARCHIVE: &str = "oa-archive-time";
    const CREATED: &str = "oa-store-ctime";
    const PRESERVE: &str = "oa-preserve-atime";
    let original = Times::from([
        (ARCHIVE.to_owned(), "".into()),
        (CREATED.to_owned(), "".into()),
        (PRESERVE.to_owned(), false.into()),
    ]);
    for quick_first in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let (first, _) = open(tmp.path(), quick_first);
        let (second, _) = open(tmp.path(), !quick_first);
        let (untouched, _) = open(tmp.path(), quick_first);
        let mut a = original.clone();
        a.insert(ARCHIVE.into(), "latest".into());
        a.insert(PRESERVE.into(), true.into());
        first.save_times(&a, |key| key != CREATED);
        drop(first);
        let mut b = original.clone();
        b.insert(CREATED.into(), "true".into());
        second.save_times(&b, |key| key == CREATED);
        drop(second);
        untouched.save_times(&original, |_| false);
        drop(untouched);
        let (reset, p) = open(tmp.path(), true);
        let mut expected = a.clone();
        expected.insert(CREATED.into(), "true".into());
        assert_eq!(p.compression_times, expected);
        reset.save_times(&original, |key| key == ARCHIVE);
        drop(reset);
        expected.insert(ARCHIVE.into(), "".into());
        let (_, p) = open(tmp.path(), false);
        assert_eq!(p.compression_times, expected);
    }
}

#[test]
fn queued_time_seeds_never_hide_an_explicit_choice() {
    let mut a = Update {
        time_defaults: Times::from([("oa-store-ctime".into(), "".into())]),
        times: Times::from([
            ("oa-preserve-atime".into(), true.into()),
            ("oa-store-mtime".into(), "true".into()),
        ]),
        ..Default::default()
    };
    a.merge(Update {
        time_defaults: Times::from([
            ("oa-store-ctime".into(), "true".into()),
            ("oa-preserve-atime".into(), false.into()),
        ]),
        times: Times::from([
            ("oa-store-mtime".into(), "false".into()),
            ("oa-archive-time".into(), "latest".into()),
        ]),
        ..Default::default()
    });
    assert_eq!(a.time_defaults["oa-store-ctime"], "");
    assert_eq!(a.times["oa-preserve-atime"], true);
    assert_eq!(a.times["oa-store-mtime"], "false");
    assert_eq!(a.times["oa-archive-time"], "latest");
}

#[test]
fn racing_edits_keep_both_names_and_reject_stale_confirmations() {
    let tmp = tempfile::tempdir().unwrap();
    let (shell, _) = open(tmp.path(), true);
    let (workspace, _) = open(tmp.path(), false);
    let a = shell.shared().unwrap();
    let b = workspace.shared().unwrap();
    let peer = b.clone();
    let job = thread::spawn(move || peer.edit(insert(preset("书", 4))).unwrap().applied);
    let old = preset("文档", 5);
    assert!(a.edit(insert(old.clone())).unwrap().applied);
    assert!(job.join().unwrap());
    let conflict = b.edit(insert(old.clone())).unwrap();
    assert!(!conflict.applied);
    assert_eq!(conflict.profiles.len(), 2);
    let current = preset("文档", 7);
    let replace = || ProfileEdit::Set {
        expected: Some(old.clone()),
        next: current.clone(),
    };
    assert!(b.edit(replace()).unwrap().applied);
    assert!(!a.edit(replace()).unwrap().applied);
    assert!(!a.edit(ProfileEdit::Remove(old)).unwrap().applied);
    let update = a.edit(ProfileEdit::Remove(current)).unwrap();
    assert!(update.applied);
    assert!(update.profiles == vec![preset("书", 4)]);
}
#[test]
fn writers_recheck_the_file_and_preserve_invalid_or_newer_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let (shell, _) = open(tmp.path(), true);
    let (main, p) = open(tmp.path(), false);
    let file = shell.shared().unwrap();
    fs::create_dir_all(file.path.parent().unwrap()).unwrap();
    for bad in ["invalid", r#"{"schema":2,"preferences":{}}"#] {
        fs::write(&file.path, bad).unwrap();
        assert!(file.edit(insert(preset("电子书", 3))).is_err());
        main.save(&p);
        assert!(
            main.errors
                .recv_blocking()
                .unwrap()
                .contains("无法保存设置")
        );
        assert_eq!(fs::read_to_string(&file.path).unwrap(), bad);
    }
}
#[test]
fn queued_updates_keep_the_latest_values_in_both_groups() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, mut p) = open(tmp.path(), false);
    for i in 100..120 {
        p.icon_size = i;
        store.save(&p);
        store.save_times(
            &BTreeMap::from([("oa-preserve-atime".to_owned(), (i % 2 == 1).into())]),
            |_| true,
        );
    }
    drop(store);
    let (_, p) = open(tmp.path(), false);
    assert_eq!(p.icon_size, 119);
    assert_eq!(p.compression_times["oa-preserve-atime"], true);
}

#[test]
fn two_workspaces_do_not_publish_stale_settings_on_unrelated_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, mut first) = open(tmp.path(), false);
    let (b, mut second) = open(tmp.path(), false);
    first.theme = Scheme::Dark;
    first.tree = false;
    first.deep_limits.depth = 2;
    first.deep_limits.recovery_directory = Some(r"G:\样本\恢复".into());
    first.editor = r"G:\样本\编辑器.exe".into();
    assert_eq!(
        a.shared().unwrap().save_editor("", &first.editor).unwrap(),
        first.editor
    );
    a.save(&first);
    drop(a);
    second.icon_size = 202;
    second.deep_limits.archives = 72;
    second.reduce_motion = true;
    b.save(&second);
    drop(b);
    let (_, saved) = open(tmp.path(), false);
    assert_eq!(saved.theme, Scheme::Dark);
    assert!(!saved.tree);
    assert_eq!(saved.editor, first.editor);
    assert_eq!(saved.icon_size, 202);
    assert!(saved.reduce_motion);
    assert_eq!(saved.deep_limits.depth, 2);
    assert_eq!(saved.deep_limits.archives, 72);
    assert_eq!(
        saved.deep_limits.recovery_directory,
        first.deep_limits.recovery_directory
    );
}

#[test]
fn invalid_profiles_explain_the_problem_without_echoing_values_or_writing() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(r"qing-zip\native\settings-v1.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    for (value, reason) in [
        (
            r#"{"schema":1,"preferences":"fixture-private-value"}"#,
            "配置格式有误（第 1 行",
        ),
        (r#"{"schema":1,"preferences":"#, "配置内容不完整（第 1 行"),
        (r#"{"schema":2,"preferences":{}}"#, "第 2 版配置"),
        (
            r#"{"schema":77,"preferences":"fixture-private-value"}"#,
            "第 77 版配置",
        ),
    ] {
        fs::write(&path, value).unwrap();
        let (store, prefs, problem) = Store::open_at(Some(tmp.path().to_owned()), false, false);
        let problem = problem.expect("read-only reason");
        assert!(problem.contains(reason), "{problem}");
        assert!(!problem.contains("fixture-private-value"));
        assert!(!store.loaded);
        store.save(&prefs);
        drop(store);
        assert_eq!(fs::read_to_string(&path).unwrap(), value);
        assert!(!path.with_extension("lock").exists());
    }
}

#[test]
fn read_only_profiles_do_not_offer_editor_writes() {
    let (store, _, warning) = Store::open_at(None, false, false);
    assert!(warning.is_some() && !store.loaded && store.shared().is_err());
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(r"qing-zip\native\settings-v1.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    for bad in ["invalid", r#"{"schema":2,"preferences":{}}"#] {
        fs::write(&path, bad).unwrap();
        let (store, _, warning) = Store::open_at(Some(tmp.path().to_owned()), false, false);
        assert!(warning.is_some() && !store.loaded && store.shared().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        assert!(!path.with_extension("lock").exists());
    }
}

#[test]
fn editor_save_detects_a_newer_choice_and_workspace_writes_cannot_revert_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (workspace, mut prefs) = open(tmp.path(), false);
    let (peer, _) = open(tmp.path(), false);
    let a = workspace.shared().unwrap();
    let b = peer.shared().unwrap();
    let one = r"G:\样本\编辑器甲.exe";
    let two = r"G:\样本\编辑器乙.exe";
    assert_eq!(a.save_editor("", one).unwrap(), one);
    let before = fs::read(&a.path).unwrap();
    assert_eq!(b.save_editor("", two).unwrap(), one);
    assert_eq!(fs::read(&a.path).unwrap(), before);
    assert_eq!(b.save_editor(one, two).unwrap(), two);
    // The workspace's cached editor changed locally but the other window
    // saved a newer value before this unrelated preference was queued.
    prefs.editor = one.into();
    prefs.theme = Scheme::Dark;
    workspace.save(&prefs);
    drop(workspace);
    let (_, saved) = open(tmp.path(), false);
    assert_eq!(saved.editor, two);
    assert_eq!(saved.theme, Scheme::Dark);
    assert_eq!(b.save_editor(two, "").unwrap(), "");
    let (_, reset) = open(tmp.path(), false);
    assert!(reset.editor.is_empty());
    assert_eq!(reset.theme, Scheme::Dark);
}

#[test]
fn editor_save_propagates_write_denial_and_protects_unreadable_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let (workspace, _) = open(tmp.path(), false);
    let file = workspace.shared().unwrap();
    let old = r"G:\样本\原编辑器.exe";
    file.save_editor("", old).unwrap();
    let original = fs::read(&file.path).unwrap();
    let error = file
        .commit_editor(old, "", |_, _| {
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into())
        })
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    assert_eq!(fs::read(&file.path).unwrap(), original);
    for bad in ["invalid", r#"{"schema":2,"preferences":{}}"#] {
        fs::write(&file.path, bad).unwrap();
        let error = file.save_editor(old, "").unwrap_err();
        assert!(error.contains("未能保存外部编辑器"));
        assert_eq!(fs::read_to_string(&file.path).unwrap(), bad);
    }
}

#[test]
fn changing_the_view_never_restores_a_history_cleared_in_another_window() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(r"qing-zip\native\settings-v1.json");
    let mut seed = Preferences::default();
    seed.remember_path(r"G:\样本\旧.zip");
    save(&path, seed).unwrap();
    let (store, mut stale) = open(tmp.path(), false);
    save(&path, Preferences::default()).unwrap();
    stale.list_style = "icons".into();
    store.save(&stale);
    drop(store);
    let (_, actual) = open(tmp.path(), false);
    assert!(actual.recent.is_empty());
    assert_eq!(actual.list_style, "icons");
}

#[test]
fn stale_mru_actions_apply_in_order_and_do_not_replace_the_disk_list() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(r"qing-zip\native\settings-v1.json");
    let mut seed = Preferences::default();
    let old = r"G:\样本\旧.zip";
    let new = r"G:\样本\新.7z";
    let also = r"G:\样本\原件.rar";
    seed.remember_path(also);
    seed.remember_path(old);
    save(&path, seed).unwrap();
    let (a, mut first) = open(tmp.path(), false);
    let (b, mut second) = open(tmp.path(), false);
    let (c, mut third) = open(tmp.path(), false);
    let (d, mut fourth) = open(tmp.path(), false);
    a.remember(&mut first, new);
    drop(a);
    b.forget(&mut second, r"g:\样本\旧.ZIP");
    b.remember(&mut second, also);
    drop(b);
    assert_eq!(
        Snapshot::load(&path).unwrap().unwrap().value.recent,
        [also, new]
    );
    c.clear_history(&mut third);
    c.remember(&mut third, new);
    c.forget(&mut third, new);
    drop(c);
    assert!(
        Snapshot::load(&path)
            .unwrap()
            .unwrap()
            .value
            .recent
            .is_empty()
    );
    // An explicit reopen is meaningful even if it used to be the top item.
    d.remember(&mut fourth, old);
    drop(d);
    assert_eq!(Snapshot::load(&path).unwrap().unwrap().value.recent, [old]);
}

#[test]
fn repeated_saves_compare_to_this_writers_last_accepted_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, mut p) = open(tmp.path(), false);
    let file = store.shared().unwrap();
    let mut first = p.clone();
    first.theme = Scheme::Dark;
    first.icon_size = 188;
    file.publish(
        &p,
        &Update {
            workspace: Some(Box::new(first.clone())),
            ..Default::default()
        },
    )
    .unwrap();
    let (peer, mut other) = open(tmp.path(), false);
    other.icon_size = 201;
    other.status = false;
    peer.save(&other);
    drop(peer);
    // Revert an earlier theme edit, without reverting the peer's zoom.
    p.icon_size = first.icon_size;
    file.publish(
        &first,
        &Update {
            workspace: Some(Box::new(p)),
            ..Default::default()
        },
    )
    .unwrap();
    let (_, saved) = open(tmp.path(), false);
    assert_eq!(saved.theme, Scheme::System);
    assert_eq!(saved.icon_size, 201);
    assert!(!saved.status);
}

#[test]
fn opening_unchanged_recents_and_restoring_the_old_order_invalidate_prior_commands() {
    let (store, mut p, _) = Store::open_at(None, false, false);
    let first = r"G:\History\Book.zip";
    let second = r"G:\History\Other.zip";
    store.remember(&mut p, first);
    let visible = store.history_version();
    store.remember(&mut p, first);
    assert_ne!(store.history_version(), visible);
    let repeated = store.history_version();
    store.remember(&mut p, second);
    store.forget_resolved(&mut p, second);
    assert_eq!(p.recent, [first]);
    assert_ne!(store.history_version(), repeated);
}

#[test]
fn shell_launch_does_not_write_workspace_history() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, mut p) = open(tmp.path(), true);
    store.remember(&mut p, r"G:\样本\临时.7z");
    store.clear_history(&mut p);
    drop(store);
    assert!(!tmp.path().join("qing-zip").exists());
}

#[test]
fn confirmed_removal_in_a_quick_window_only_retires_the_matching_disk_record() {
    let tmp = tempfile::tempdir().unwrap();
    let (shell, mut local) = open(tmp.path(), true);
    let (workspace, mut main) = open(tmp.path(), false);
    let source = r"G:\History\Book.zip";
    let sibling = r"G:\History\book.zip";
    main.theme = Scheme::Dark;
    workspace.save(&main);
    workspace.remember(&mut main, sibling);
    workspace.remember(&mut main, source);
    drop(workspace);
    shell.remember(&mut local, r"G:\History\unrelated.zip");
    shell.forget_resolved(&mut local, "g:/History/Book.zip");
    drop(shell);
    let (_, saved) = open(tmp.path(), false);
    assert_eq!(saved.recent, [sibling]);
    assert_eq!(saved.theme, Scheme::Dark);
}

#[test]
fn quick_removal_leaves_absent_unrelated_or_damaged_settings_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(r"qing-zip\native\settings-v1.json");
    let source = r"G:\History\Source.zip";
    let (empty, mut local) = open(tmp.path(), true);
    empty.forget_resolved(&mut local, source);
    drop(empty);
    assert!(!tmp.path().join("qing-zip").exists());

    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let raw = r#"{"schema":1,"preferences":{"theme":"dark","recent":["G:\\History\\source.zip"]}}"#;
    fs::write(&path, raw).unwrap();
    let (shell, mut local) = open(tmp.path(), true);
    shell.forget_resolved(&mut local, source);
    drop(shell);
    assert_eq!(fs::read_to_string(&path).unwrap(), raw);

    let (shell, mut local) = open(tmp.path(), true);
    let moved = tmp.path().join("previous.json");
    fs::rename(&path, &moved).unwrap();
    shell.forget_resolved(&mut local, r"G:\History\source.zip");
    drop(shell);
    assert!(!path.exists());
    assert_eq!(fs::read_to_string(&moved).unwrap(), raw);

    fs::rename(&moved, &path).unwrap();
    let (shell, mut local) = open(tmp.path(), true);
    fs::write(&path, b"invalid").unwrap();
    shell.forget_resolved(&mut local, source);
    let errors = shell.errors.clone();
    drop(shell);
    assert!(errors.try_recv().unwrap().contains("无法保存设置"));
    assert_eq!(fs::read(&path).unwrap(), b"invalid");
}

#[test]
fn normalizing_history_deduplicates_resolved_names_before_enforcing_the_limit() {
    let mut prefs = Preferences::default();
    for i in 0..14 {
        prefs.recent.extend([
            format!(r"G:\History\{i}.zip"),
            format!("g:/History/{i}.zip"),
        ]);
    }
    prefs.normalize();
    assert_eq!(prefs.recent.len(), 12);
    assert_eq!(prefs.recent.first().unwrap(), r"G:\History\0.zip");
    assert_eq!(prefs.recent.last().unwrap(), r"G:\History\11.zip");
}

#[test]
fn removal_after_loading_or_saving_does_not_recreate_old_settings() {
    for initially_native in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(r"qing-zip\native\settings-v1.json");
        let moved = tmp.path().join("moved.json");
        if initially_native {
            save(
                &path,
                Preferences {
                    editor: "old.exe".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        let (store, mut p) = open(tmp.path(), false);
        let file = store.shared().unwrap();
        if !initially_native {
            file.save_editor("", "old.exe").unwrap();
        }
        let before = fs::read(&path).unwrap();
        fs::rename(&path, &moved).unwrap();
        assert!(
            file.save_editor("old.exe", "new.exe")
                .unwrap_err()
                .contains("移走")
        );
        assert!(file.edit(insert(preset("new", 5))).is_err());
        p.theme = Scheme::Dark;
        let errors = store.errors.clone();
        store.save(&p);
        drop(store);
        assert!(errors.try_recv().unwrap().contains("移走"));
        assert!(!path.exists());
        assert_eq!(fs::read(&moved).unwrap(), before);
        fs::rename(&moved, &path).unwrap();
        assert_eq!(
            file.save_editor("old.exe", "restored.exe").unwrap(),
            "restored.exe"
        );
    }
}
