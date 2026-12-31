#![cfg(all(windows, target_pointer_width = "64"))]
//! Owned ordinary archive fixtures only; no host security/fault probes.
use qzip_core::engine::{
    self,
    deep_extract::{Session, Settings},
    EngineOptions, JobControl,
};
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};
fn zip(rows: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in rows {
        w.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(bytes).unwrap();
    }
    w.finish().unwrap().into_inner()
}
fn start(root: &Path, inputs: &[&Path], options: EngineOptions) -> Session {
    Session::start(
        inputs.iter().map(|p| p.display().to_string()).collect(),
        &root.join("output").display().to_string(),
        true,
        options,
        Settings {
            recovery_directory: Some(root.join("recovery").display().to_string()),
            ..Default::default()
        },
    )
    .unwrap()
}
#[test]
fn batch_defaults_to_each_source_parent_and_uses_one_dedicated_output() {
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    let extensionless = first.join("bundle");
    let archive = second.join("bundle.zip");
    let doc = zip(&[("[Content_Types].xml", b"types"), ("word/document.xml", b"document")]);
    let original = zip(&[("bundle/kept.docx", &doc)]);
    fs::write(&extensionless, &original).unwrap();
    fs::write(&archive, zip(&[("note.txt", b"note")])).unwrap();
    {
        let mut session = Session::start(
            [&extensionless, &archive].map(|p| p.display().to_string()).to_vec(),
            "",
            true,
            Default::default(),
            Settings {
                recovery_directory: Some(temp.path().join("recovery").display().to_string()),
                ..Default::default()
            },
        ).unwrap();
        let result = session.drive(&JobControl::new()).unwrap();
        assert!(result.finished && !result.partial, "{}", result.summary);
        assert_eq!(result.outputs, [first.join("bundle (2)"), second.join("bundle")].map(|p| p.display().to_string()));
        let mut roots = Vec::new();
        session.for_each_recyclable_root(|root, _| { roots.push(root.to_owned()); Ok(()) }).unwrap();
        assert_eq!(roots, [extensionless.clone(), archive.clone()]);
    }
    assert_eq!(fs::read(first.join("bundle (2)/kept.docx")).unwrap(), doc);
    assert!(!first.join("bundle (2)/bundle").exists());
    assert_eq!(fs::read(second.join("bundle/note.txt")).unwrap(), b"note");
    assert_eq!(fs::read(extensionless).unwrap(), original);
    assert!(archive.exists());
    assert_eq!(fs::read_dir(temp.path().join("recovery")).unwrap().count(), 0);
}

#[test]
fn prefixed_wrong_extension_chain_preserves_final_photos_directory() {
    let t = tempfile::tempdir().unwrap();
    let final_zip = zip(&[("照片/a.jpg", b"photo")]);
    let middle = zip(&[("wrapper/第二层.zip", &final_zip)]);
    let mut bytes = b"ordinary non-archive prefix\r\n".to_vec();
    bytes.extend(zip(&[("第一层.zip", &middle)]));
    let source = t.path().join("资料.jpg");
    fs::write(&source, bytes).unwrap();
    let mut s = start(t.path(), &[&source], Default::default());
    let report = s.drive(&JobControl::new()).unwrap();
    assert!(
        report.finished,
        "{}",
        serde_json::to_string(&report).unwrap()
    );
    assert!(
        !report.partial,
        "{}",
        serde_json::to_string(&report).unwrap()
    );
    assert_eq!(
        fs::read(t.path().join("output/资料/照片/a.jpg")).unwrap(),
        b"photo"
    );
    assert!(source.exists());
}
#[test]
fn mixed_contents_apply_smart_child_folder_rule() {
    let t = tempfile::tempdir().unwrap();
    let inner = zip(&[("inner/a.txt", b"a")]);
    let source = t.path().join("outer.zip");
    fs::write(
        &source,
        zip(&[("readme.txt", b"readme"), ("inner.zip", &inner)]),
    )
    .unwrap();
    let mut s = start(t.path(), &[&source], Default::default());
    let report = s.drive(&JobControl::new()).unwrap();
    assert!(
        report.finished,
        "{} {:?}",
        serde_json::to_string(&report).unwrap(),
        report.publish_error
    );
    assert_eq!(
        fs::read(t.path().join("output/outer/inner/a.txt")).unwrap(),
        b"a"
    );
    assert!(!t.path().join("output/outer/inner/inner").exists());
    assert!(!t.path().join("output/outer/inner.zip").exists());
}
#[test]
fn selected_outputs_only_are_expanded_and_budgeted() {
    let t = tempfile::tempdir().unwrap();
    let chosen = zip(&[("kept.txt", b"chosen")]);
    let unselected = vec![0u8; 65536];
    let source = t.path().join("selected.zip");
    fs::write(
        &source,
        zip(&[("chosen.zip", &chosen), ("unselected.bin", &unselected)]),
    )
    .unwrap();
    let options = EngineOptions {
        selected: vec!["chosen.zip".into()],
        ..Default::default()
    };
    let mut s = Session::start(
        vec![source.display().to_string()],
        &t.path().join("output").display().to_string(),
        true,
        options,
        Settings {
            bytes: 4096,
            recovery_directory: Some(t.path().join("recovery").display().to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let report = s.drive(&JobControl::new()).unwrap();
    assert!(
        report.finished,
        "{}",
        serde_json::to_string(&report).unwrap()
    );
    assert_eq!(
        fs::read(t.path().join("output/selected/kept.txt")).unwrap(),
        b"chosen"
    );
    assert!(report.accounted_bytes < 4096);
}
#[test]
fn visible_header_encryption_scopes_known_password_and_resume_keeps_done_work() {
    let t = tempfile::tempdir().unwrap();
    let input = t.path().join("secret.txt");
    fs::write(&input, b"secret").unwrap();
    let encrypted = t.path().join("locked.zip");
    engine::create(
        encrypted.to_str().unwrap(),
        &[input.display().to_string()],
        "zip",
        &EngineOptions {
            password: Some("fixture-pass".into()),
            encryption: Some("AES256".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let source = t.path().join("outer.zip");
    fs::write(
        &source,
        zip(&[("locked.zip", &fs::read(encrypted).unwrap())]),
    )
    .unwrap();
    let mut s = start(t.path(), &[&source], EngineOptions {
        extraction_password_use: Some(Default::default()),
        ..Default::default()
    });
    let pending = s.drive(&JobControl::new()).unwrap();
    assert_eq!(pending.pending.len(), 1);
    assert_eq!(s.used_passwords().count(), 0);
    let spent = pending.accounted_bytes;
    s.resume(
        pending.pending[0].node,
        false,
        Some("fixture-pass".into()),
        None,
    )
    .unwrap();
    let report = s.drive(&JobControl::new()).unwrap();
    assert!(
        report.finished,
        "{}",
        serde_json::to_string(&report).unwrap()
    );
    assert_eq!(
        fs::read(t.path().join("output/outer/secret.txt")).unwrap(),
        b"secret"
    );
    assert_eq!(report.accounted_bytes, spent + 6);
    assert_eq!(s.used_passwords().collect::<Vec<_>>(), vec![("locked.zip", "fixture-pass")]);
    let mut reused = start(
        t.path(),
        &[&source],
        EngineOptions {
            password: Some("fixture-pass".into()),
            overwrite: "rename".into(),
            ..Default::default()
        },
    );
    let pending = reused.drive(&JobControl::new()).unwrap();
    assert_eq!(pending.pending.len(), 1);
    reused.resume(pending.pending[0].node, false, Some("fixture-pass".into()), None).unwrap();
    assert!(reused.drive(&JobControl::new()).unwrap().finished);
}
#[test]
fn manual_credentials_unlock_different_layers_without_publishing_or_remembering_intermediates() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let input = root.join("最终文件.txt");
    fs::write(&input, b"only this file").unwrap();
    let inner = root.join("inside.zip");
    let outer = root.join("资料.7z");
    for (archive, member, format, password) in [
        (&inner, &input, "zip", " inner fixture "),
        (&outer, &inner, "7z", "outer fixture"),
    ] {
        engine::create(archive.to_str().unwrap(), &[member.display().to_string()], format,
            &EngineOptions {
                password: Some(password.into()),
                encryption: (format == "zip").then(|| "AES256".into()),
                header_encryption: (format == "7z").then_some(true),
                ..Default::default()
            }).unwrap();
    }
    let original = fs::read(&outer).unwrap();
    let mut session = start(root, &[&outer], EngineOptions {
        extraction_password_use: Some(Default::default()),
        ..Default::default()
    });
    let first = session.drive(&JobControl::new()).unwrap();
    assert_eq!(first.pending.len(), 1);
    session.resume_with_password_choice(first.pending[0].node, false, Some("outer fixture".into()), None, false).unwrap();
    let second = session.drive(&JobControl::new()).unwrap();
    assert_eq!(second.pending.len(), 1);
    assert_ne!(first.pending[0].node, second.pending[0].node);
    assert!(!root.join("output/资料").exists());
    session.resume_with_password_choice(second.pending[0].node, false, Some(" inner fixture ".into()), None, false).unwrap();
    let done = session.drive(&JobControl::new()).unwrap();
    assert!(done.finished && !done.partial, "{}", serde_json::to_string(&done).unwrap());
    assert_eq!(done.archives, 2);
    assert_eq!(session.used_passwords().count(), 0);
    assert!(!serde_json::to_string(&done).unwrap().contains("fixture"));
    let mut checked = false;
    session.for_each_recyclable_root(|path, password| {
        assert_eq!(path, outer);
        assert_eq!(password, Some("outer fixture"));
        checked = true;
        Ok(())
    }).unwrap();
    assert!(checked);
    assert_eq!(fs::read(&outer).unwrap(), original);
    let output = root.join("output/资料");
    assert_eq!(fs::read_dir(&output).unwrap().count(), 1);
    assert_eq!(fs::read(output.join("最终文件.txt")).unwrap(), b"only this file");
}

#[test]
fn no_implicit_book_access_and_missing_credentials_preserve_a_resumable_original() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let plain = root.join("plain.zip");
    fs::write(&plain, zip(&[("readme.txt", b"plain")])).unwrap();
    let mut session = start(root, &[&plain], Default::default());
    assert!(session.drive(&JobControl::new()).unwrap().finished);
    let outer = root.join("locked.zip");
    engine::create(outer.to_str().unwrap(), &[plain.display().to_string()], "zip",
        &EngineOptions { password: Some("manual".into()), encryption: Some("AES256".into()), ..Default::default() }).unwrap();
    let original = fs::read(&outer).unwrap();
    let mut session = start(root, &[&outer], Default::default());
    let pending = session.drive(&JobControl::new()).unwrap();
    assert!(!pending.finished && pending.pending.len() == 1);
    assert!(session.for_each_recyclable_root(|_, _| panic!("unverified root")).is_err());
    assert!(!root.join("output/locked").exists());
    assert_eq!(fs::read(&outer).unwrap(), original);
    session.resume(pending.pending[0].node, false, Some("manual".into()), None).unwrap();
    let result = session.drive(&JobControl::new()).unwrap();
    assert!(result.finished && !result.partial, "{}", result.summary);
    assert_eq!(fs::read(root.join("output/locked/readme.txt")).unwrap(), b"plain");
}

#[test]
fn application_container_and_bad_batch_input_do_not_expand_or_abort_good_input() {
    let t = tempfile::tempdir().unwrap();
    let doc = zip(&[
        ("[Content_Types].xml", b"types"),
        ("word/document.xml", b"doc"),
    ]);
    let good = t.path().join("good.zip");
    let bad = t.path().join("bad.zip");
    fs::write(&good, zip(&[("paper.docx", &doc), ("a.txt", b"a")])).unwrap();
    fs::write(&bad, b"ordinary invalid archive").unwrap();
    let mut s = start(t.path(), &[&good, &bad], Default::default());
    let paused = s.drive(&JobControl::new()).unwrap();
    assert_eq!(paused.pending.len(), 1);
    assert!(!paused.finished);
    assert_eq!(paused.outputs, vec![t.path().join("output").join("good").display().to_string()]);
    assert_eq!(paused.files, 2);
    assert_eq!(fs::read(t.path().join("output/good/a.txt")).unwrap(), b"a");
    let spent = paused.accounted_bytes;
    assert_eq!(paused.protected_archives, vec!["paper.docx"]);
    s.resume(paused.pending[0].node, true, None, None).unwrap();
    let report = s.drive(&JobControl::new()).unwrap();
    assert!(report.finished);
    assert!(report.partial);
    assert_eq!(report.outputs, paused.outputs);
    assert_eq!(report.files, paused.files);
    assert_eq!(report.accounted_bytes, spent);
    assert_eq!(
        fs::read(t.path().join("output/good/paper.docx")).unwrap(),
        doc
    );
}
#[test]
fn publication_retry_copies_only_unresolved_files() {
    let t = tempfile::tempdir().unwrap();
    let source = t.path().join("retry.zip");
    fs::write(&source, zip(&[("a.txt", b"a"), ("b.txt", b"b")])).unwrap();
    let output = t.path().join("output/retry");
    fs::create_dir_all(&output).unwrap();
    fs::write(output.join("b.txt"), b"existing").unwrap();
    let mut s = start(t.path(), &[&source], Default::default());
    let paused = s.drive(&JobControl::new()).unwrap();
    assert!(!paused.finished);
    assert!(
        paused.publish_error.is_some(),
        "{}",
        serde_json::to_string(&paused).unwrap()
    );
    assert!(paused.recovery_path.is_some());
    s.retry_publication("rename".into()).unwrap();
    let done = s.drive(&JobControl::new()).unwrap();
    assert!(done.finished, "{} {:?}", done.summary, done.publish_error);
    assert_eq!(done.files, 2);
    assert_eq!(fs::read(output.join("a.txt")).unwrap(), b"a");
    assert!(!output.join("a (2).txt").exists());
    assert_eq!(fs::read(output.join("b.txt")).unwrap(), b"existing");
}
#[test]
fn publication_retry_identifies_the_changed_output_and_keeps_recovery() {
    for change in ["replaced", "edited", "moved"] {
        let t = tempfile::tempdir().unwrap();
        let archive = t.path().join("work.zip");
        let original = zip(&[("saved.txt", b"data"), ("conflict.txt", b"new")]);
        fs::write(&archive, &original).unwrap();
        let output = t.path().join("output/work");
        fs::create_dir_all(&output).unwrap();
        let conflict = output.join("conflict.txt");
        fs::write(&conflict, b"prior").unwrap();
        let opts = EngineOptions { overwrite: "skip".into(), ..Default::default() };
        let mut session = start(t.path(), &[&archive], opts);
        let paused = session.drive(&JobControl::new()).unwrap();
        assert!(!paused.finished && paused.partial && paused.publish_error.is_some());
        let recovery = session.recovery_location().unwrap().to_owned();
        let saved = output.join("saved.txt");
        let moved = output.join("user-copy.txt");
        assert_eq!(fs::read(&saved).unwrap(), b"data");
        if change == "edited" {
            fs::write(&saved, b"edit").unwrap();
        } else {
            fs::rename(&saved, &moved).unwrap();
            if change == "replaced" {
                // Identical bytes under a different file identity.
                fs::write(&saved, b"data").unwrap();
            }
        }
        for _ in 0..2 {
            session.retry_publication("rename".into()).unwrap();
            let retry = session.drive(&JobControl::new()).unwrap();
            assert!(retry.partial && !retry.finished);
            let error = retry.publish_error.as_deref().unwrap();
            assert!(error.contains("saved.txt") && error.contains("恢复结果已保留"), "{error}");
            assert!(session.for_each_recyclable_root(|_, _| panic!("incomplete")).is_err());
            assert!(recovery.is_dir());
            assert_eq!(session.recovery_location(), Some(recovery.as_path()));
            assert_eq!(fs::read(&archive).unwrap(), original);
            assert_eq!(fs::read(&conflict).unwrap(), b"prior");
            assert!(!output.join("saved (1).txt").exists());
            assert!(!output.join("saved (2).txt").exists());
            match change {
                "edited" => assert_eq!(fs::read(&saved).unwrap(), b"edit"),
                "replaced" => assert_eq!(fs::read(&saved).unwrap(), b"data"),
                _ => assert!(!saved.exists()),
            }
            if change != "edited" {
                assert_eq!(fs::read(&moved).unwrap(), b"data");
            }
        }
    }
}

#[test]
fn directory_merge_retry_preserves_mapping_without_duplicate_folders() {
    let t = tempfile::tempdir().unwrap();
    let source = t.path().join("retry.zip");
    fs::write(
        &source,
        zip(&[("folder/a.txt", b"a"), ("folder/b.txt", b"b")]),
    )
    .unwrap();
    let output = t.path().join("output/retry/folder");
    fs::create_dir_all(&output).unwrap();
    fs::write(output.join("b.txt"), b"existing").unwrap();
    let mut s = start(t.path(), &[&source], Default::default());
    let paused = s.drive(&JobControl::new()).unwrap();
    assert!(paused.publish_error.is_some());
    s.retry_publication("rename".into()).unwrap();
    let done = s.drive(&JobControl::new()).unwrap();
    assert!(done.finished, "{}", serde_json::to_string(&done).unwrap());
    assert_eq!(done.files, 2);
    assert!(!output.parent().unwrap().join("folder (2)").exists());
    assert!(!output.join("a (2).txt").exists());
}
#[test]
fn raw_gzip_tar_stream_is_bounded_and_unpacked_as_another_level() {
    let t = tempfile::tempdir().unwrap();
    let input = t.path().join("hello.txt");
    fs::write(&input, b"hello").unwrap();
    let source = t.path().join("data.tgz");
    engine::create(
        source.to_str().unwrap(),
        &[input.display().to_string()],
        "tgz",
        &EngineOptions::default(),
    )
    .unwrap();
    let mut s = start(t.path(), &[&source], Default::default());
    let report = s.drive(&JobControl::new()).unwrap();
    assert!(
        report.finished,
        "{}",
        serde_json::to_string(&report).unwrap()
    );
    assert_eq!(
        fs::read(t.path().join("output/data/hello.txt")).unwrap(),
        b"hello"
    );
    assert_eq!(report.archives, 2);
    assert!(report.accounted_bytes > 5);
}
#[test]
fn real_sevenz_inside_prefixed_jpg_then_zip_preserves_terminal_folder() {
    let t = tempfile::tempdir().unwrap();
    let inner = t.path().join("第二层.zip");
    fs::write(&inner, zip(&[("照片/a.jpg", b"photo")])).unwrap();
    let seven = t.path().join("第一层.7z");
    engine::create(
        seven.to_str().unwrap(),
        &[inner.display().to_string()],
        "7z",
        &EngineOptions::default(),
    )
    .unwrap();
    let source = t.path().join("资料.jpg");
    let mut bytes = b"prefix\r\n".to_vec();
    bytes.extend(zip(&[("第一层.7z", &fs::read(seven).unwrap())]));
    fs::write(&source, bytes).unwrap();
    let mut s = start(t.path(), &[&source], Default::default());
    let report = s.drive(&JobControl::new()).unwrap();
    assert!(
        report.finished,
        "{}",
        serde_json::to_string(&report).unwrap()
    );
    assert_eq!(
        fs::read(t.path().join("output/资料/照片/a.jpg")).unwrap(),
        b"photo"
    );
}
#[test]
fn complete_split_sevenz_selection_resolves_to_one_archive() {
    let t = tempfile::tempdir().unwrap();
    let input = t.path().join("payload.bin");
    let bytes = (0..16384).map(|n| (n % 251) as u8).collect::<Vec<_>>();
    fs::write(&input, &bytes).unwrap();
    let source = t.path().join("split.7z");
    engine::create(
        source.to_str().unwrap(),
        &[input.display().to_string()],
        "7z",
        &EngineOptions {
            method: Some("Copy".into()),
            volume_bytes: Some(4096),
            ..Default::default()
        },
    )
    .unwrap();
    let first = t.path().join("split.7z.001");
    let second = t.path().join("split.7z.002");
    let mut s = start(t.path(), &[&second, &first], Default::default());
    let report = s.drive(&JobControl::new()).unwrap();
    assert!(
        report.finished,
        "{}",
        serde_json::to_string(&report).unwrap()
    );
    assert_eq!(report.archives, 1);
    assert_eq!(
        fs::read(t.path().join("output/split/payload.bin")).unwrap(),
        bytes
    );
}
#[test]
fn one_manual_resume_does_not_touch_a_paused_sibling_archive() {
    let t = tempfile::tempdir().unwrap();
    let input = t.path().join("secret.txt");
    fs::write(&input, b"secret").unwrap();
    let encrypted = t.path().join("locked.zip");
    engine::create(
        encrypted.to_str().unwrap(),
        &[input.display().to_string()],
        "zip",
        &EngineOptions {
            password: Some("fixture-pass".into()),
            encryption: Some("AES256".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let encrypted = fs::read(encrypted).unwrap();
    let source = t.path().join("siblings.zip");
    fs::write(
        &source,
        zip(&[("a.zip", &encrypted), ("b.zip", &encrypted)]),
    )
    .unwrap();
    let mut s = start(t.path(), &[&source], Default::default());
    let paused = s.drive(&JobControl::new()).unwrap();
    assert_eq!(paused.pending.len(), 2);
    s.resume(
        paused.pending[0].node,
        false,
        Some("fixture-pass".into()),
        None,
    )
    .unwrap();
    let remaining = s.drive(&JobControl::new()).unwrap();
    assert_eq!(remaining.pending.len(), 1);
    assert_eq!(remaining.pending[0].node, paused.pending[1].node);
    assert_eq!(remaining.accounted_bytes, paused.accounted_bytes + 6);
    s.resume(remaining.pending[0].node, false, Some("fixture-pass".into()), None).unwrap();
    let done = s.drive(&JobControl::new()).unwrap();
    assert!(done.finished, "{}", serde_json::to_string(&done).unwrap());
    assert_eq!(done.accounted_bytes, paused.accounted_bytes + 12);
    for folder in ["a", "b"] {
        assert_eq!(
            fs::read(
                t.path()
                    .join("output/siblings")
                    .join(folder)
                    .join("secret.txt")
            )
            .unwrap(),
            b"secret"
        );
    }
}
#[test]
fn missing_extension_and_other_compressed_tar_formats() {
    let t = tempfile::tempdir().unwrap();
    let opaque = t.path().join("opaque");
    let original = zip(&[("a.txt", b"plain")]);
    fs::write(&opaque, &original).unwrap();
    let mut s = start(t.path(), &[&opaque], Default::default());
    assert!(s.drive(&JobControl::new()).unwrap().finished);
    assert_eq!(
        fs::read(t.path().join("output/opaque/a.txt")).unwrap(),
        b"plain"
    );
    assert_eq!(fs::read(opaque).unwrap(), original);
    let input = t.path().join("hello.txt");
    fs::write(&input, b"hello").unwrap();
    for format in ["tbz2", "txz"] {
        let source = t.path().join(format!("data-{format}.{format}"));
        engine::create(
            source.to_str().unwrap(),
            &[input.display().to_string()],
            format,
            &Default::default(),
        )
        .unwrap();
        let mut s = start(t.path(), &[&source], Default::default());
        let done = s.drive(&JobControl::new()).unwrap();
        assert!(done.finished, "{}", serde_json::to_string(&done).unwrap());
        assert_eq!(
            fs::read(t.path().join(format!("output/data-{format}/hello.txt"))).unwrap(),
            b"hello"
        );
    }
}
#[test]
fn ordinary_rar5_nested_archive_uses_existing_decoder() {
    let t = tempfile::tempdir().unwrap();
    let source = t.path().join("rar-parent.zip");
    fs::write(
        &source,
        zip(&[("payload.rar", include_bytes!("fixtures/deep/rar5-m3.rar"))]),
    )
    .unwrap();
    let mut s = start(t.path(), &[&source], Default::default());
    let done = s.drive(&JobControl::new()).unwrap();
    assert!(done.finished, "{}", serde_json::to_string(&done).unwrap());
    assert_eq!(
        fs::metadata(t.path().join("output/rar-parent/bigtext_64k.bin"))
            .unwrap()
            .len(),
        65536
    );
}
#[test]
fn confirmed_encrypted_numbered_7z_is_cleaned_only_inside_the_recovery_tree() {
    let t = tempfile::tempdir().unwrap();
    let inner_file = t.path().join("payload.bin");
    let data = vec![0x44; 16384];
    fs::write(&inner_file, &data).unwrap();
    engine::create(
        t.path().join("parts.7z").to_str().unwrap(),
        &[inner_file.display().to_string()],
        "7z",
        &EngineOptions {
            method: Some("Copy".into()),
            password: Some("fixture-pass".into()),
            header_encryption: Some(true),
            volume_bytes: Some(8192),
            ..Default::default()
        },
    ).unwrap();
    let names = ["parts.7z.001", "parts.7z.002", "parts.7z.003"];
    let volumes = names.map(|name| fs::read(t.path().join(name)).unwrap());
    for with_extra in [false, true] {
        let mut rows: Vec<_> = names.iter().zip(&volumes)
            .map(|(name, content)| (*name, content.as_slice())).collect();
        if with_extra { rows.push(("parts.7z.004", b"ordinary companion")); }
        let source = t.path().join(if with_extra { "extra.zip" } else { "outer.zip" });
        let bytes = zip(&rows);
        fs::write(&source, &bytes).unwrap();
        let mut session = start(t.path(), &[&source], EngineOptions {
            password: Some("fixture-pass".into()),
            ..Default::default()
        });
        let paused = session.drive(&JobControl::new()).unwrap();
        assert_eq!(paused.pending.len(), 1);
        session.resume(paused.pending[0].node, false, Some("fixture-pass".into()), None).unwrap();
        let report = session.drive(&JobControl::new()).unwrap();
        assert!(report.finished && !report.partial, "{}", report.summary);
        if with_extra {
            assert_eq!(fs::read(t.path().join("output/extra/parts.7z.004")).unwrap(), b"ordinary companion");
            assert!(!report.retained_matching_files.is_empty());
        } else {
            assert!(report.retained_matching_files.is_empty(), "{}", report.summary);
            assert_eq!(fs::read(t.path().join("output/outer/payload.bin")).unwrap(), data);
            assert_eq!(fs::read_dir(t.path().join("output/outer")).unwrap().count(), 1);
        }
        assert_eq!(fs::read(&source).unwrap(), bytes);
    }
    for (name, received) in names.iter().zip(&volumes) {
        assert_eq!(fs::read(t.path().join(name)).unwrap(), *received);
    }
}

#[test]
fn ordinary_numeric_sibling_is_retained_without_false_partial_or_wrapper_loss() {
    let t = tempfile::tempdir().unwrap();
    let source = t.path().join("ordinary.zip");
    let inner = zip(&[("a.txt", b"a")]);
    let ordinary = b"this is an ordinary numbered text file";
    let original = zip(&[("bundle.001", &inner), ("bundle.002", ordinary)]);
    fs::write(&source, &original).unwrap();
    let mut s = start(t.path(), &[&source], Default::default());
    let report = s.drive(&JobControl::new()).unwrap();
    assert!(
        report.finished,
        "{}",
        serde_json::to_string(&report).unwrap()
    );
    assert!(!report.partial);
    assert_eq!(report.archives, 2);
    assert_eq!(
        fs::read(t.path().join("output/ordinary/bundle/a.txt")).unwrap(),
        b"a"
    );
    assert_eq!(
        fs::read(t.path().join("output/ordinary/bundle.002")).unwrap(),
        ordinary
    );
    assert!(report
        .retained_matching_files
        .iter()
        .any(|p| p.ends_with("bundle.002")));
    assert_eq!(fs::read(source).unwrap(), original);
}

#[test]
fn mixed_zip_public_selection_works_without_a_password() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("mixed.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.add_directory("public/", options).unwrap();
    writer.start_file("public/文 档[1].txt", options).unwrap();
    writer.write_all(b"clear").unwrap();
    writer.start_file("private.txt", options.with_aes_encryption(zip::AesMode::Aes256, "fixture-pass")).unwrap();
    writer.write_all(b"secret").unwrap();
    writer.finish().unwrap();
    let mut session = start(t.path(), &[&path], EngineOptions {
        selected: vec!["public/".into()],
        ..Default::default()
    });
    let report = session.drive(&JobControl::new()).unwrap();
    assert!(report.finished, "{}", serde_json::to_string(&report).unwrap());
    let output = t.path().join("output/mixed");
    assert_eq!(fs::read(output.join("public/文 档[1].txt")).unwrap(), b"clear");
    assert!(!output.join("private.txt").exists());
    let mut shared_password = start(t.path(), &[&path], EngineOptions {
        selected: vec!["public/".into()],
        password: Some("unrelated-fixture-pass".into()),
        overwrite: "rename".into(),
        ..Default::default()
    });
    let report = shared_password.drive(&JobControl::new()).unwrap();
    assert!(report.finished, "{}", serde_json::to_string(&report).unwrap());
    let mut private = start(t.path(), &[&path], EngineOptions {
        selected: vec!["private.txt".into()],
        ..Default::default()
    });
    let pending = private.drive(&JobControl::new()).unwrap();
    assert_eq!(pending.pending.len(), 1);
    assert!(pending.pending[0].reason.contains("密码"));
}

#[test]
fn batch_protects_originals_and_unselected_split_volumes_at_the_final_target() {
    let t = tempfile::tempdir().unwrap();
    let target = t.path().join("output/wrapper");
    fs::create_dir_all(&target).unwrap();
    let original = zip(&[("verified.txt", b"keep")]);
    let sibling = target.join("preserve.input");
    fs::write(&sibling, &original).unwrap();
    let volume_base = target.join("split.7z");
    let payload = t.path().join("payload.bin");
    fs::write(&payload, (0..8192).map(|n| (n % 251) as u8).collect::<Vec<_>>()).unwrap();
    engine::create(
        volume_base.to_str().unwrap(), &[payload.display().to_string()], "7z",
        &EngineOptions { method: Some("Copy".into()), volume_bytes: Some(4096), ..Default::default() },
    ).unwrap();
    let first = target.join("split.7z.001");
    let second = target.join("split.7z.002");
    let second_before = fs::read(&second).unwrap();
    for (index, (collision, preserved)) in [("preserve.input", &original), ("split.7z.002", &second_before)].into_iter().enumerate() {
        // A fixed destination keeps these ordinary archive fixtures next to the source files.
        let settings = Settings { recovery_directory: Some(t.path().join("recovery").display().to_string()), ..Default::default() };
        let root = t.path().join(format!("run-{index}"));
        fs::create_dir_all(&root).unwrap();
        let wrapper = root.join("wrapper.zip");
        fs::write(&wrapper, zip(&[("ordinary.txt", b"keep"), (collision, b"would overwrite")])).unwrap();
        let mut session = Session::start(
            [&wrapper, &sibling, &first].into_iter().map(|path| path.display().to_string()).collect(),
            target.parent().unwrap().to_str().unwrap(),
            false,
            EngineOptions { overwrite: "overwrite".into(), ..Default::default() },
            settings,
        ).unwrap();
        let mut paused = session.drive(&JobControl::new()).unwrap();
        if index == 1 {
            assert_eq!(paused.pending.len(), 1);
            session.resume(paused.pending[0].node, true, None, None).unwrap();
            paused = session.drive(&JobControl::new()).unwrap();
        }
        assert!(!paused.finished);
        assert!(paused.publish_error.as_deref().is_some_and(|message| message.contains(collision)), "{}", serde_json::to_string(&paused).unwrap());
        assert!(paused.recovery_path.is_some());
        assert_eq!(&fs::read(target.join(collision)).unwrap(), preserved);
        assert!(paused.outputs.iter().any(|path| path.ends_with("split")));
        session.retry_publication("rename".into()).unwrap();
        let done = session.drive(&JobControl::new()).unwrap();
        assert!(done.finished, "{}", serde_json::to_string(&done).unwrap());
        assert_eq!(&fs::read(target.join(collision)).unwrap(), preserved);
    }
}
