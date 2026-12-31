use super::*;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

fn layers(root: &Path) -> String {
    fs::write(root.join("before.txt"), "my text").unwrap();
    for (input, out) in [
        ("before.txt", "inner.zip"),
        ("inner.zip", "middle.zip"),
        ("middle.zip", "outer.zip"),
    ] {
        engine::create(
            root.join(out).to_str().unwrap(),
            &[root.join(input).display().to_string()],
            "zip",
            &Default::default(),
        )
        .unwrap();
    }
    root.join("outer.zip").display().to_string()
}

#[test]
fn reopen_preserves_the_old_copy_when_a_refreshed_parent_reuses_the_member_name() {
    let _guard = crate::jobs::test_registry_guard();
    cleanup();
    let dir = tempfile::tempdir().unwrap();
    let parent = layers(dir.path());
    let first = open(&parent, "middle.zip");
    let copy = fs::read(&first.path).unwrap();
    assert_eq!(open(&parent, "middle.zip").id, first.id);

    let choose = |name: &str, page| {
        let revision = engine::ReviewedInput::capture(Path::new(&parent), &JobControl::new()).unwrap();
        let opts = EngineOptions {
            reviewed_archive: Some(revision.revision().to_owned()),
            codepage: page,
            ..Default::default()
        };
        open_job(parent.clone(), name.to_owned(), opts)
    };
    for (name, codepage) in [("Middle.zip", None), ("middle.zip", Some(950))] {
        let error = choose(name, codepage).err().unwrap();
        assert!(error.contains("另存") && error.contains("关闭"));
    }

    // A different file at the same path with identical bytes is a new parent.
    let original = dir.path().join("first.zip");
    fs::rename(&parent, &original).unwrap();
    fs::copy(&original, &parent).unwrap();
    let error = choose("middle.zip", None).err().unwrap();
    assert!(error.contains("已变化") && error.contains("另存"));
    assert_eq!(session_views().len(), 1);
    assert_eq!(fs::read(&first.path).unwrap(), copy);
    close_nested(vec![first.id], false).unwrap();
    let next = open(&parent, "middle.zip");
    assert_ne!(next.id, first.id);
    assert_eq!(fs::read(&next.path).unwrap(), copy);
    assert_eq!(fs::read(&parent).unwrap(), fs::read(&original).unwrap());
    cleanup();
}

#[test]
fn reopen_rejects_new_content_even_when_the_parent_file_id_is_unchanged() {
    let _guard = crate::jobs::test_registry_guard();
    cleanup();
    let dir = tempfile::tempdir().unwrap();
    let parent = layers(dir.path());
    let first = open(&parent, "middle.zip");
    let before = fs::read(&first.path).unwrap();
    let other = tempfile::tempdir_in(dir.path()).unwrap();
    let replacement = other.path().join("middle.zip");
    fs::write(&replacement, b"replacement member").unwrap();
    let sibling = other.path().join("other.zip");
    engine::create(
        sibling.to_str().unwrap(),
        &[replacement.display().to_string()],
        "zip",
        &Default::default(),
    )
    .unwrap();
    let latest = fs::read(sibling).unwrap();
    fs::write(&parent, &latest).unwrap();
    let failure = open_job(parent.clone(), "middle.zip".into(), Default::default())
        .err()
        .unwrap();
    assert!(failure.contains("已变化") && failure.contains("关闭"));
    assert_eq!(fs::read(&first.path).unwrap(), before);
    assert_eq!(fs::read(&parent).unwrap(), latest);
    close_nested(vec![first.id], false).unwrap();
    let fresh = open(&parent, "middle.zip");
    assert_eq!(fs::read(&fresh.path).unwrap(), b"replacement member");
    cleanup();
}

#[test]
fn reopen_retains_unsaved_edits_and_rechecks_after_our_own_save() {
    let _guard = crate::jobs::test_registry_guard();
    cleanup();
    let dir = tempfile::tempdir().unwrap();
    let parent = layers(dir.path());
    let outer = open(&parent, "middle.zip");
    let inner = open(&outer.path, "inner.zip");
    rename(&inner.path, "before.txt", "updated.txt");
    assert!(dirty());
    assert_eq!(open(&outer.path, "inner.zip").id, inner.id);
    save_job(&inner.path, &JobControl::new()).unwrap();
    assert!(!dirty());
    for _ in 0..2 {
        assert_eq!(open(&parent, "middle.zip").id, outer.id);
        assert_eq!(open(&outer.path, "inner.zip").id, inner.id);
    }
    assert_eq!(names(&inner.path), ["updated.txt"]);
    assert_eq!(session_views().len(), 2);
    close_nested(vec![inner.id, outer.id], false).unwrap();
    assert!(session_views().is_empty());
    cleanup();
}

#[test]
fn writeback_review_lists_related_edits_and_rejects_an_expanded_or_changed_scope() {
    let _guard = crate::jobs::test_registry_guard();
    cleanup();
    let root = tempfile::tempdir().unwrap();
    let parent = layers(root.path());
    let before = fs::read(&parent).unwrap();
    let middle = open(&parent, "middle.zip");
    rename(&middle.path, "inner.zip", "child.zip");
    let inner = open(&middle.path, "child.zip");
    let first = review_writeback(middle.id, &middle.path).unwrap();
    assert!(first.additional.is_empty());
    let changed = |review: &WritebackReview| {
        let mut writes = Vec::new();
        let issue = save_recording(
            &middle.path, &JobControl::new(), false, Some(review), &mut writes,
        ).err().unwrap();
        assert!(issue.contains("重新打开写回窗口"));
        assert!(writes.is_empty());
        assert_eq!(fs::read(&parent).unwrap(), before);
    };
    rename(&inner.path, "before.txt", "new.txt");
    changed(&first);
    let expanded = review_writeback(middle.id, &middle.path).unwrap();
    assert_eq!(expanded.additional, [("child.zip".into(), format!("{parent} › middle.zip"))]);
    assert!(!expanded.nested_parent);
    let child = review_writeback(inner.id, &inner.path).unwrap();
    assert_eq!(child.additional, [("middle.zip".into(), parent.clone())]);
    assert!(child.nested_parent);
    rename(&inner.path, "new.txt", "final.txt");
    changed(&expanded);
    let current = review_writeback(middle.id, &middle.path).unwrap();
    let mut writes = Vec::new();
    save_recording(
        &middle.path, &JobControl::new(), false, Some(&current), &mut writes,
    ).unwrap();
    assert_eq!(writes.len(), 2);
    assert!(!dirty());
    let verified = NestedArchive::open(&parent, "middle.zip", &Default::default()).unwrap();
    let checked = NestedArchive::open(
        verified.path().to_str().unwrap(), "child.zip", &Default::default(),
    ).unwrap();
    assert_eq!(names(checked.path().to_str().unwrap()), ["final.txt"]);
    close_nested(vec![middle.id, inner.id], false).unwrap();
    cleanup();
}

#[test]
fn a_session_adopted_by_the_edit_panel_survives_late_listing_cleanup() {
    let _guard = crate::jobs::test_registry_guard();
    cleanup();
    let root = tempfile::tempdir().unwrap();
    let parent = layers(root.path());
    let opened = open(&parent, "middle.zip");
    assert!(claim_reopened(opened.id, "other").is_err());
    assert!(claim_reopened(opened.id + 1, &opened.path).is_err());
    claim_reopened(opened.id, &opened.path).unwrap();
    assert!(!release_unopened(opened.id, &opened.path).unwrap());
    assert!(Path::new(&opened.path).is_file());
    close_nested(vec![opened.id], false).unwrap();
    assert!(!Path::new(&opened.path).exists());
    cleanup();
}

#[test]
fn opening_ownership_and_files_window_hold_survive_failed_listings() {
    let _guard = crate::jobs::test_registry_guard();
    cleanup();
    let dir = tempfile::tempdir().unwrap();
    let root = layers(dir.path());
    let bytes = fs::read(&root).unwrap();
    let read = || {
        let OperationResponse::Json(data) =
            open_job(root.clone(), "middle.zip".into(), Default::default()).unwrap()
        else {
            panic!()
        };
        let view = session_views()
            .into_iter()
            .find(|v| v.id == data["id"].as_u64().unwrap())
            .unwrap();
        (data["created"].as_bool().unwrap(), view)
    };
    let (created, s) = read();
    assert!(created);
    assert!(!release_unopened(s.id, "unrelated").unwrap());
    assert!(release_unopened(s.id, &s.path).unwrap());
    assert!(!Path::new(&s.path).exists());
    let (created, s) = read();
    assert!(created);
    let (again, other) = read();
    assert!(!again);
    assert_eq!(other.id, s.id);
    assert!(!release_unopened(s.id, &s.path).unwrap());
    let lease = hold(s.id).unwrap();
    let second = lease.clone();
    drop(lease);
    assert!(close_nested(vec![s.id], false).is_err());
    assert!(close_nested(vec![s.id], true).is_err());
    assert_eq!(cleanup_if_idle(), Some(false));
    assert!(Path::new(&s.path).exists());
    drop(second);
    close_nested(vec![s.id], false).unwrap();
    assert!(!Path::new(&s.path).exists());
    let (_, s) = read();
    accept_opened(s.id);
    assert!(!release_unopened(s.id, &s.path).unwrap());
    close_nested(vec![s.id], false).unwrap();
    let (_, s) = read();
    fs::write(&s.path, b"changed after extraction").unwrap();
    assert!(release_unopened(s.id, &s.path).is_err());
    assert!(dirty());
    assert!(close_nested(vec![s.id], false).is_err());
    assert_eq!(fs::read(&s.path).unwrap(), b"changed after extraction");
    close_nested(vec![s.id], true).unwrap();
    assert_eq!(fs::read(root).unwrap(), bytes);
    cleanup();
}

#[test]
fn completed_parents_survive_a_later_failure_in_the_actual_job_receipt() {
    let _guard = crate::jobs::test_registry_guard();
    cleanup();
    let dir = tempfile::tempdir().unwrap();
    let outer = layers(dir.path());
    let middle = open(&outer, "middle.zip");
    let inner = open(&middle.path, "inner.zip");
    rename(&inner.path, "before.txt", "after.txt");
    assert_eq!(
        changed_ids().unwrap(),
        std::collections::HashSet::from([inner.id])
    );
    fs::write(&outer, b"independent outer contents").unwrap();
    let request = Request {
        operation: "nested-save".into(),
        path: inner.path.clone(),
        ..Default::default()
    };
    let job = crate::jobs::start_operation(request, None).unwrap();
    let start = Instant::now();
    let report = loop {
        assert!(start.elapsed() < Duration::from_secs(30));
        let state = crate::jobs::wait_operation(job, None).unwrap();
        if state.status != "running" {
            break state;
        }
    };
    crate::jobs::forget_operation(job).unwrap();
    assert_eq!(report.status, "failed");
    assert!(report.error.unwrap().contains("已写回 1 层"));
    let Some(OperationResponse::Json(info)) = report.result.as_deref() else {
        panic!()
    };
    assert_eq!(info["partial"], true);
    assert_eq!(
        changed_ids().unwrap(),
        std::collections::HashSet::from([middle.id])
    );
    assert_eq!(info["written_parents"], serde_json::json!([middle.path]));
    let check = NestedArchive::open(&middle.path, "inner.zip", &Default::default()).unwrap();
    assert_eq!(names(check.path().to_str().unwrap()), ["after.txt"]);
    assert_eq!(fs::read(&outer).unwrap(), b"independent outer contents");
    assert!(
        session_views()
            .iter()
            .find(|s| s.id == middle.id)
            .unwrap()
            .dirty
    );
    assert!(
        !session_views()
            .iter()
            .find(|s| s.id == inner.id)
            .unwrap()
            .dirty
    );
    assert!(close_nested(vec![inner.id, middle.id], false).is_err());
    drop(check);
    close_nested(vec![inner.id, middle.id], true).unwrap();
    cleanup();
}

#[test]
fn explicit_editor_save_and_retained_copy_keep_nested_provenance() {
    let _guard = crate::jobs::test_registry_guard();
    cleanup();
    let dir = tempfile::tempdir().unwrap();
    let outer = layers(dir.path());
    let original = fs::read(&outer).unwrap();
    let middle = open(&outer, "middle.zip");
    let inner = open(&middle.path, "inner.zip");
    let editor = dir.path().join("test editor.exe");
    let status =
        std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/editor.rs"))
            .arg("-o")
            .arg(&editor)
            .status()
            .unwrap();
    assert!(status.success());
    let OperationResponse::Json(data) = edit_job(
        inner.path.clone(),
        "before.txt".into(),
        Default::default(),
        editor.display().to_string(),
    )
    .unwrap() else {
        panic!()
    };
    let id = data["id"].as_u64().unwrap();
    let path = data["path"].as_str().unwrap();
    struct Exit(String);
    impl Drop for Exit {
        fn drop(&mut self) {
            let _ = fs::write(format!("{}.command", self.0), "exit");
        }
    }
    let _exit = Exit(path.to_owned());
    let wait = |predicate: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !predicate() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(25));
        }
    };
    let marker = |suffix: &str| format!("{path}.{suffix}");
    wait(&|| Path::new(&marker("ready")).exists());
    assert!(!inspect_external_edit(id).unwrap());
    assert_eq!(external_edits().unwrap()[0].state, "running");
    assert!(hold(id).is_err());
    fs::write(marker("command"), "write:edited").unwrap();
    wait(&|| Path::new(&marker("saved")).exists());
    assert!(inspect_external_edit(id).unwrap());
    assert!(finish_external_edit(id, false).is_err());
    assert_eq!(fs::read(&outer).unwrap(), original);
    fs::write(marker("command"), "exit").unwrap();
    wait(&|| external_edits().unwrap()[0].launcher_exited);
    let OperationResponse::Json(info) = external_save_job(path, &JobControl::new()).unwrap() else {
        panic!()
    };
    assert_eq!(
        info["written_parents"],
        serde_json::json!([inner.path, middle.path, outer])
    );
    assert!(!inspect_external_edit(id).unwrap());
    let kept = finish_external_edit(id, false).unwrap().unwrap();
    assert_eq!(kept, path);
    close_nested(vec![inner.id, middle.id], false).unwrap();
    let updated = fs::read(&outer).unwrap();
    assert_ne!(updated, original);
    let a = NestedArchive::open(&outer, "middle.zip", &Default::default()).unwrap();
    let b =
        NestedArchive::open(a.path().to_str().unwrap(), "inner.zip", &Default::default()).unwrap();
    let c = NestedArchive::open(
        b.path().to_str().unwrap(),
        "before.txt",
        &Default::default(),
    )
    .unwrap();
    assert_eq!(fs::read(c.path()).unwrap(), b"edited");
    let pick = || {
        edit_copies::retained_edits()
            .unwrap()
            .into_iter()
            .find(|e| e.path == path)
            .unwrap()
    };
    let row = pick();
    assert!(row
        .label
        .contains("outer.zip › middle.zip › inner.zip › before.txt"));
    fs::write(path, b"post handoff edit").unwrap();
    let export = dir.path().join("retained.txt");
    assert!(edit_copies::save_retained_edit(row.selection, export.display().to_string()).is_err());
    assert!(!export.exists());
    edit_copies::save_retained_edit(pick().selection, export.display().to_string()).unwrap();
    assert_eq!(fs::read(export).unwrap(), b"post handoff edit");
    assert_eq!(fs::read(&outer).unwrap(), updated);
    edit_copies::forget(path).unwrap();
    cleanup();
}

#[test]
fn close_scope_preserves_the_kept_branch_and_rejects_active_files_windows() {
    let _guard = crate::jobs::test_registry_guard();
    cleanup();
    let dir = tempfile::tempdir().unwrap();
    let outer = layers(dir.path());
    let middle = open(&outer, "middle.zip");
    let inner = open(&middle.path, "inner.zip");
    let tabs = |selected: &[u64]| {
        [
            (10, &outer, None),
            (20, &middle.path, Some(middle.id)),
            (30, &inner.path, Some(inner.id)),
            (40, &outer, None),
        ]
        .into_iter()
        .map(|(id, path, session)| CloseTab {
            id,
            path: if id == 40 {
                dir.path().join("independent.zip").display().to_string()
            } else {
                path.clone()
            },
            session,
            selected: selected.contains(&id),
        })
        .collect::<Vec<_>>()
    };
    assert!(has_sessions());
    let lease = hold(inner.id).unwrap();
    assert!(plan_close(&tabs(&[10]), None, false).is_err());
    let other = plan_close(&tabs(&[10, 20, 40]), Some(30), false).unwrap();
    assert_eq!(other.tabs, [40]);
    assert!(other.sessions.is_empty());
    drop(lease);
    let plan = plan_close(&tabs(&[10]), None, false).unwrap();
    assert_eq!(plan.tabs, [10, 20, 30]);
    assert_eq!(plan.ids(), [inner.id, middle.id]);
    let plan = plan_close(&tabs(&[10, 30, 40]), Some(20), false).unwrap();
    assert_eq!(plan.tabs, [30, 40]);
    assert_eq!(plan.ids(), [inner.id]);
    rename(&inner.path, "before.txt", "after.txt");
    let out = plan_close(&tabs(&[]), None, true).unwrap();
    assert_eq!(out.next().unwrap().item.id, inner.id);
    assert_eq!(out.tabs, [10, 20, 30, 40]);
    assert!(out
        .next()
        .unwrap()
        .origin
        .ends_with("outer.zip › middle.zip"));
    assert!(close_nested(out.ids(), false).is_err());
    assert!(dirty());
    let check = save_job(&inner.path, &JobControl::new()).unwrap();
    let OperationResponse::Json(receipt) = check else {
        panic!()
    };
    assert_eq!(
        receipt["written_parents"],
        serde_json::json!([middle.path, outer])
    );
    let out = plan_close(&tabs(&[]), None, true).unwrap();
    assert!(out.next().is_none());
    close_nested(out.ids(), false).unwrap();
    assert!(!has_sessions());
    cleanup();
}

#[test]
fn a_replaced_member_identifies_the_conflicting_layer_and_keeps_both_files() {
    let _guard = crate::jobs::test_registry_guard();
    cleanup();
    let dir = tempfile::tempdir().unwrap();
    let outer = layers(dir.path());
    let middle = open(&outer, "middle.zip");
    rename(&middle.path, "inner.zip", "renamed.zip");
    let pending = fs::read(&middle.path).unwrap();
    let other = dir.path().join("replacement.zip");
    engine::create(
        other.to_str().unwrap(),
        &[dir.path().join("before.txt").display().to_string()],
        "zip",
        &Default::default(),
    )
    .unwrap();
    let changed = fs::read(&other).unwrap();
    fs::write(&outer, &changed).unwrap();
    let message = save_job(&middle.path, &JobControl::new()).unwrap_err();
    assert!(
        message.contains("middle.zip") && message.contains("父包或包内条目已变化"),
        "{message}"
    );
    assert!(session_views()
        .iter()
        .any(|s| s.id == middle.id && s.conflict && s.dirty));
    assert_eq!(fs::read(&outer).unwrap(), changed);
    assert_eq!(fs::read(&middle.path).unwrap(), pending);
    close_nested(vec![middle.id], true).unwrap();
    cleanup();
}
