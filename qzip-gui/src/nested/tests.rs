mod lifecycle;
use super::*;
use qzip_core::{engine, operations};
fn open(parent: &str, member: &str) -> View {
    let OperationResponse::Json(value) =
        open_job(parent.into(), member.into(), EngineOptions::default()).unwrap()
    else {
        panic!()
    };
    let sessions = session_views();
    sessions
        .into_iter()
        .find(|s| Some(s.id) == value["id"].as_u64())
        .unwrap()
}
fn rename(path: &str, from: &str, to: &str) {
    let mut request = Request {
        operation: "rename".into(),
        path: path.into(),
        inputs: vec![from.into(), to.into()],
        ..Default::default()
    };
    let index = edit_copies::root().unwrap().join("index.json");
    let prior = std::fs::read(&index).ok();
    let receipt = track(&mut request).unwrap().unwrap();
    assert_eq!(std::fs::read(&index).ok(), prior, "starting a rename published a recovery record");
    operations::execute_request(request).unwrap();
    assert!(committed(path, &receipt.take().unwrap()).is_none());
}
fn names(path: &str) -> Vec<String> {
    operations::list_archive(path, &Default::default())
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect()
}
#[test]
fn manual_recycle_waits_for_edits_and_summary_skips_working_file_reads() {
    use std::os::windows::fs::OpenOptionsExt;
    let _serial = crate::jobs::test_registry_guard();
    cleanup();
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("notes.txt");
    let archive = temp.path().join("archive.zip");
    std::fs::write(&source, b"original").unwrap();
    engine::create(archive.to_str().unwrap(), &[source.display().to_string()], "zip", &Default::default()).unwrap();
    let session = open(archive.to_str().unwrap(), "notes.txt");
    registry().lock().unwrap().get_mut(&session.id).unwrap().editor = Some(crate::editor_process::EditorProcess::idle_for_test());
    for path in [archive.as_path(), temp.path()] {
        let refused = manual_recycle(vec![path.display().to_string()], |_| -> Result<(), String> {
            panic!("recycle operation started while the source was in use")
        }).unwrap_err();
        assert!(refused.contains("外部编辑"), "{refused}");
    }
    let held = std::fs::File::options().read(true).write(true).share_mode(0).open(&session.path).unwrap();
    let summaries = external_edits().unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].id, session.id);
    assert!(inspect_external_edit(session.id).is_err());
    drop(held);
    assert!(!inspect_external_edit(session.id).unwrap());
    std::fs::write(&session.path, b"editor changes").unwrap();
    assert!(inspect_external_edit(session.id).unwrap());
    assert!(finish_external_edit(session.id, false).is_err());
    assert_eq!(manual_recycle(vec![source.display().to_string()], |paths| Ok(paths.len())).unwrap(), 1);
    cleanup();
    assert_eq!(manual_recycle(vec![archive.display().to_string()], |paths| Ok(paths.len())).unwrap(), 1);
}

#[test]
fn nested_edit_and_clean_discard_work_when_the_recovery_index_is_unreadable() {
    let _registry = crate::jobs::test_registry_guard();
    cleanup();
    let fixture = tempfile::tempdir().unwrap();
    let text = fixture.path().join("before.txt");
    let inner = fixture.path().join("inner.zip");
    let outer = fixture.path().join("outer.zip");
    std::fs::write(&text, "unchanged text").unwrap();
    for (input, output) in [(&text, &inner), (&inner, &outer)] {
        engine::create(output.to_str().unwrap(), &[input.display().to_string()], "zip", &Default::default()).unwrap();
    }
    let index = edit_copies::root().unwrap().join("index.json");
    let prior = std::fs::read(&index).ok();
    std::fs::write(&index, "bad index").unwrap();
    let tab = open(outer.to_str().unwrap(), "inner.zip");
    let mut request = Request {
        operation: "rename".into(),
        path: tab.path.clone(),
        inputs: vec!["before.txt".into(), "after.txt".into()],
        ..Default::default()
    };
    let receipt = track(&mut request).unwrap().unwrap();
    operations::execute_request(request).unwrap();
    let warning = committed(&tab.path, &receipt.take().unwrap()).unwrap();
    assert!(warning.contains("跨会话恢复登记未完成"));
    assert_eq!(names(&tab.path), vec!["after.txt"]);
    assert!(close_sessions(vec![tab.id], false).is_err());
    close_sessions(vec![tab.id], true).unwrap();
    assert!(!std::path::Path::new(&tab.path).exists());
    assert_eq!(std::fs::read(&index).unwrap(), b"bad index");
    if let Some(previous) = prior {
        std::fs::write(index, previous).unwrap();
    } else {
        std::fs::remove_file(index).unwrap();
    }
}

#[test]
fn nested_recovery_exports_the_latest_detached_parent_without_touching_the_outer() {
    let _registry = crate::jobs::test_registry_guard();
    cleanup();
    let temp = tempfile::tempdir().unwrap();
    let text = temp.path().join("before.txt");
    let inner = temp.path().join("inner.zip");
    let middle = temp.path().join("middle.zip");
    let outer = temp.path().join("outer.zip");
    std::fs::write(&text, "my text").unwrap();
    for (input, output) in [(&text, &inner), (&inner, &middle), (&middle, &outer)] {
        engine::create(output.to_str().unwrap(), &[input.display().to_string()], "zip", &Default::default()).unwrap();
    }
    let middle = open(outer.to_str().unwrap(), "middle.zip");
    let inner = open(&middle.path, "inner.zip");
    rename(&inner.path, "before.txt", "after.txt");
    assert!(!edit_copies::retained_copy_records().unwrap().iter().any(|r| r.path == inner.path));
    // A separate ordinary writer changes the outer file between the edit
    // and explicit save; the inner is copied into the middle before the conflict.
    std::fs::write(&outer, "independent outer contents").unwrap();
    assert!(save_job(&inner.path, &JobControl::new()).is_err());
    assert!(!session_views().iter().find(|s| s.id == inner.id).unwrap().dirty);
    assert!(session_views().iter().find(|s| s.id == middle.id).unwrap().dirty);
    let detached = {
        let mut sessions = registry().lock().unwrap();
        let detached = std::mem::take(&mut *sessions);
        update_dirty(&sessions);
        detached
    };
    let recovered = edit_copies::retained_copy_records().unwrap().into_iter()
        .filter(|record| record.path == middle.path || record.path == inner.path).collect::<Vec<_>>();
    assert_eq!(recovered.len(), 1);
    let record = &recovered[0];
    assert_eq!(record.path, middle.path);
    let nested = record.nested.as_ref().unwrap();
    assert_eq!(key(&nested.outer), key(outer.to_str().unwrap()));
    assert_eq!(nested.members, vec!["middle.zip"]);
    let picked = serde_json::to_string(record).unwrap();
    assert!(edit_copies::save_copy(&picked, outer.to_str().unwrap()).is_err());
    let destination = temp.path().join("saved.zip");
    edit_copies::save_copy(&picked, destination.to_str().unwrap()).unwrap();
    assert!(edit_copies::save_copy(&picked, temp.path().join("other.zip").to_str().unwrap()).is_err());
    let readback = NestedArchive::open(destination.to_str().unwrap(), "inner.zip", &Default::default()).unwrap();
    assert_eq!(names(readback.path().to_str().unwrap()), vec!["after.txt"]);
    assert_eq!(std::fs::read(&outer).unwrap(), b"independent outer contents");
    assert_eq!(std::fs::read(&text).unwrap(), b"my text");
    drop(detached);
}

#[test]
fn mismatched_parent_revision_stops_outer_save_and_preserves_child_recovery() {
    let _registry = crate::jobs::test_registry_guard();
    cleanup();
    let temp = tempfile::tempdir().unwrap();
    let text = temp.path().join("before.txt");
    let inner = temp.path().join("inner.zip");
    let middle = temp.path().join("middle.zip");
    let outer = temp.path().join("outer.zip");
    let separate = temp.path().join("separate.zip");
    std::fs::write(&text, "keep this ordinary text").unwrap();
    for (input, output) in [(&text, &inner), (&inner, &middle), (&middle, &outer), (&text, &separate)] {
        engine::create(
            output.to_str().unwrap(),
            &[input.display().to_string()],
            "zip",
            &Default::default(),
        ).unwrap();
    }
    let original = std::fs::read(&outer).unwrap();
    let middle = open(outer.to_str().unwrap(), "middle.zip");
    let inner = open(&middle.path, "inner.zip");
    rename(&inner.path, "before.txt", "after.txt");

    let mut options = EngineOptions::default();
    let receipt = EditReceipt::capture(&mut options);
    engine::update(
        separate.to_str().unwrap(),
        "rename",
        &["before.txt".into(), "separate.txt".into()],
        &options,
    ).unwrap();
    // Supply a real revision of an unrelated ordinary scratch archive. This
    // exercises the mismatch branch without racing or replacing a live file.
    TEST_SAVE_REVISION.with(|revision| {
        revision.replace(Some(receipt.take().expect("expected a real archive revision")));
    });
    let Err(message) = save_job(&inner.path, &JobControl::new()) else {
        panic!("an unconfirmed parent must stop the outer save");
    };
    assert!(message.contains("已停止向外写回"));
    assert!(message.contains("请从「inner.zip」标签另存为"));
    assert_eq!(std::fs::read(&outer).unwrap(), original);
    for path in [&inner.path, &middle.path] {
        let Err(retry) = save_job(path, &JobControl::new()) else {
            panic!("an unconfirmed parent must still block a retry");
        };
        assert_eq!(retry, message);
        assert_eq!(std::fs::read(&outer).unwrap(), original);
    }
    let nested = NestedArchive::open(&middle.path, "inner.zip", &Default::default()).unwrap();
    assert_eq!(names(nested.path().to_str().unwrap()), vec!["after.txt"]);
    let sessions = session_views();
    assert!(sessions.iter().any(|view| view.id == middle.id && view.conflict));
    assert!(close_sessions(vec![inner.id], false).is_err(),
        "ordinary close must keep the last confirmed child copy");

    let detached = {
        let mut sessions = registry().lock().unwrap();
        let detached = std::mem::take(&mut *sessions);
        update_dirty(&sessions);
        detached
    };
    let recoverable = edit_copies::retained_copy_records().unwrap().into_iter()
        .filter(|record| record.path == inner.path || record.path == middle.path)
        .collect::<Vec<_>>();
    assert_eq!(recoverable.len(), 1);
    assert_eq!(recoverable[0].path, inner.path);
    let selection = serde_json::to_string(&recoverable[0]).unwrap();
    let destination = temp.path().join("preserved-inner.zip");
    edit_copies::save_copy(&selection, destination.to_str().unwrap()).unwrap();
    assert_eq!(std::fs::read(destination).unwrap(), std::fs::read(&inner.path).unwrap());
    drop(detached);
}

#[test]
fn session_graph_uses_filesystem_spelling_for_temp_aliases() {
    // A separate process avoids mutating TEMP while unrelated tests run.
    // Hosted Windows runners can supply a short-name TEMP; an alternate
    // spelling on case-insensitive NTFS reproduces the same key mismatch.
    let temp = tempfile::Builder::new().prefix("NestedMixedCaseTemp-").tempdir().unwrap();
    let actual = crate::desktop::canonical_spelling(temp.path(), true).unwrap();
    let alias = temp.path().with_file_name(temp.path().file_name().unwrap().to_string_lossy().to_uppercase());
    if crate::desktop::canonical_spelling(&alias, true).ok().as_deref() != Some(actual.as_str()) {
        // This volume is case-sensitive: do not reinterpret a distinct path.
        return;
    }
    assert_ne!(key(&alias.to_string_lossy()), key(&actual));
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "nested::tests::session_graph_saves_siblings_and_descendants_and_retains_external_conflicts", "--nocapture"])
        .env("TEMP", &alias).env("TMP", &alias).output().unwrap();
    assert!(output.status.success(), "nested graph with aliased TEMP failed: {}\n{}",
        String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
}

#[test]
fn session_graph_saves_siblings_and_descendants_and_retains_external_conflicts() {
    let _registry = crate::jobs::test_registry_guard();
    cleanup();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let text = root.join("content.txt");
    std::fs::write(&text, "original").unwrap();
    let deep = root.join("deep.zip");
    engine::create(
        deep.to_str().unwrap(),
        &[text.display().to_string()],
        "zip",
        &Default::default(),
    )
    .unwrap();
    let a = root.join("a.zip");
    let b = root.join("b.zip");
    engine::create(
        a.to_str().unwrap(),
        &[deep.display().to_string(), text.display().to_string()],
        "zip",
        &Default::default(),
    )
    .unwrap();
    engine::create(
        b.to_str().unwrap(),
        &[text.display().to_string()],
        "zip",
        &Default::default(),
    )
    .unwrap();
    let outer = root.join("outer.zip");
    engine::create(
        outer.to_str().unwrap(),
        &[a.display().to_string(), b.display().to_string()],
        "zip",
        &Default::default(),
    )
    .unwrap();
    let a = open(outer.to_str().unwrap(), "a.zip");
    let b = open(outer.to_str().unwrap(), "b.zip");
    let deep = open(&a.path, "deep.zip");
    rename(&deep.path, "content.txt", "deep-edited.txt");
    assert!(dirty());
    save_job(&deep.path, &JobControl::new()).unwrap();
    assert!(!dirty());
    assert!(session_views().iter().all(|s| !s.conflict));
    let check =
        NestedArchive::open(outer.to_str().unwrap(), "a.zip", &Default::default()).unwrap();
    let check_deep = NestedArchive::open(
        check.path().to_str().unwrap(),
        "deep.zip",
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        names(check_deep.path().to_str().unwrap()),
        vec!["deep-edited.txt"]
    );
    assert_eq!(
        open(&outer.to_string_lossy().to_lowercase(), "b.zip").id,
        b.id
    );
    assert!(validate_request(
        &Request {
            path: outer.to_string_lossy().to_lowercase(),
            operation: "extract".into(),
            ..Default::default()
        },
        true
    )
    .is_err());
    rename(&b.path.to_lowercase(), "content.txt", "b-edited.txt");
    save_job(&b.path, &JobControl::new()).unwrap();
    assert!(!dirty());
    assert!(session_views().iter().all(|s| !s.conflict));
    rename(&a.path, "content.txt", "a-edited.txt");
    assert_eq!(cleanup_if_idle(), Some(false));
    assert!(std::path::Path::new(&a.path).exists());
    assert!(close_sessions(vec![a.id], false).is_err());
    // A genuine outside writer changes the same object. No receipt can authorize it.
    let confirmed_outer = std::fs::read(&outer).unwrap();
    std::fs::write(&outer, "outside version").unwrap();
    assert!(save_job(&a.path, &JobControl::new()).is_err());
    assert_eq!(std::fs::read(&outer).unwrap(), b"outside version");
    assert!(std::path::Path::new(&a.path).exists());
    assert!(dirty());
    // A retry is safe once the original object again contains the expected bytes.
    std::fs::write(&outer, confirmed_outer).unwrap();
    save_job(&a.path, &JobControl::new()).unwrap();
    assert!(!dirty());
    rename(&a.path, "a-edited.txt", "a-unsaved.txt");
    assert!(close_sessions(vec![a.id, b.id, deep.id], false).is_err());
    close_sessions(vec![a.id, b.id, deep.id], true).unwrap();
    assert!(!dirty());
    assert!(session_views().is_empty());
    assert!(!std::path::Path::new(&a.path).exists());
}
