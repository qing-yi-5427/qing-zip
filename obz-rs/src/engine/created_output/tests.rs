use super::*;
use serde_json::json;
use std::{fs, io::Write};

mod copy;
mod publication;

#[test]
fn accepts_only_the_complete_requested_family_in_numeric_order() {
    let base = Path::new(r"X:\project\资料.7z");
    let name = |n| format!("{}.{n:03}", base.display());
    let check = |outputs: &[String], recorded: &[String], split| {
        let map = recorded.iter().map(|s| (PathBuf::from(s), ())).collect();
        ordered_files(base, split, outputs, map)
    };
    let mut many: Vec<_> = (1..=1002).map(name).collect();
    many.sort();
    let ordered = check(&many, &many, true).unwrap();
    assert_eq!(ordered[999].path, Path::new(&name(1000)));
    let single = [base.display().to_string()];
    assert!(check(&single, &single, false).is_some());
    assert!(check(&single, &single, true).is_none());
    let one = [name(1)];
    assert!(check(&one, &one, true).is_some());
    assert!(check(&one, &one, false).is_none());
    for bad in [
        vec![],
        vec![name(1), name(1)],
        vec![name(1), name(3)],
        vec![name(1), r"X:\other\资料.7z.002".into()],
        vec![name(1), r"X:\project\资料.7z.0002".into()],
        vec![name(1), r"X:\project\资料.7Z.002".into()],
    ] {
        assert!(check(&bad, &bad, true).is_none());
    }
    let pair = [name(1), name(2)];
    assert!(check(&one, &pair, true).is_none());
    assert!(check(&pair, &one, true).is_none());
    assert!(check(&[name(1), name(1)], &pair, true).is_none());
}

#[test]
fn absent_and_untrusted_requests_cannot_supply_evidence() {
    let mut options = EngineOptions::default();
    let target = r"X:\project\资料.zip";
    let capture = CreationCapture::install(&mut options, target);
    let encoded = serde_json::to_value(&options).unwrap();
    assert!(encoded.get("creation_capture").is_none());
    assert!(encoded.get("created_check").is_none());
    let fake: EngineOptions =
        serde_json::from_value(json!({"creation_capture":true,"created_check":true})).unwrap();
    assert!(fake.creation_capture.is_none() && fake.created_check.is_none());
    assert!(crate::engine::control(&fake).creation_capture.is_none());
    let mut check = EngineOptions::default();
    assert_eq!(
        capture
            .take_for_test(&[target.to_owned()], &mut check)
            .unwrap_err(),
        UNCONFIRMED
    );
    assert!(check.created_check.is_none());
    assert!(!capture.matches_receipt(&json!({"valid":true,"archive_revision":"invented"})));
}

// All real objects below are private ordinary files in a new tempdir.
// No link publication, archive worker or OS integration is invoked.
fn fixture(dir: &Path, split: bool) -> (CreationCapture, JobControl, Vec<String>) {
    let base = dir.join("资料.zip");
    let mut options = EngineOptions::default();
    if split {
        options.volume_bytes = Some(4);
    }
    let capture = CreationCapture::install(&mut options, base.to_str().unwrap());
    let ctl = crate::engine::control(&options);
    let outputs = if split {
        vec![dir.join("资料.zip.001"), dir.join("资料.zip.002")]
    } else {
        vec![base]
    };
    for (i, path) in outputs.iter().enumerate() {
        let mut temp = tempfile::NamedTempFile::new_in(dir).unwrap();
        temp.write_all(if i == 0 { b"part" } else { b"tail" })
            .unwrap();
        let pending = prepare(path, temp.as_file(), &ctl);
        assert_eq!(temp.stream_position().unwrap(), 4);
        temp.persist_noclobber(path).unwrap();
        pending.commit();
    }
    (
        capture,
        ctl,
        outputs
            .into_iter()
            .map(|p| p.to_str().unwrap().to_owned())
            .collect(),
    )
}

#[test]
fn double_handoff_requires_our_locked_files_and_exact_reader_acknowledgement() {
    for split in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let (capture, ctl, mut names) = fixture(tmp.path(), split);
        names.reverse();
        let mut opts = EngineOptions::default();
        let path = capture.take_for_test(&names, &mut opts).unwrap();
        assert_eq!(path, *names.last().unwrap());
        assert!(capture
            .take_for_test(&names, &mut EngineOptions::default())
            .is_err());
        assert!(serde_json::to_value(&opts)
            .unwrap()
            .get("created_check")
            .is_none());
        let check = opts.created_check.unwrap();
        let receipt = json!({"valid":true,"archive_revision":"bound"});
        assert!(!check.input_confirmed());
        assert!(check.confirm("bound").is_err());
        assert!(!capture.matches_receipt(&receipt));
        let mut locked = check.pin(Path::new(&path), &ctl).unwrap();
        assert!(check.clone().input_confirmed());
        assert_eq!(locked.split, split);
        assert_eq!(locked.parts.len(), if split { 2 } else { 0 });
        assert_eq!(locked.anchor.stream_position().unwrap(), 0);
        assert!(check.clone().pin(Path::new(&path), &ctl).is_err());
        assert!(check.confirm("").is_err());
        check.confirm("bound").unwrap();
        assert!(capture.matches_receipt(&receipt));
        assert!(check.confirm("another").is_err());
        assert!(!capture.matches_receipt(&json!({"valid":false,"archive_revision":"bound"})));
        assert!(!capture.matches_receipt(&json!({"valid":true,"archive_revision":"another"})));
        assert!(!capture.matches_receipt(&json!({"valid":true})));
        drop(locked);
    }
}

#[test]
fn rejects_equal_replacement_and_same_length_edit_on_first_or_later_parts() {
    for (split, replace) in [(false, false), (false, true), (true, false), (true, true)] {
        let tmp = tempfile::tempdir().unwrap();
        let (capture, ctl, names) = fixture(tmp.path(), split);
        let mut opts = EngineOptions::default();
        let path = capture.take_for_test(&names, &mut opts).unwrap();
        let check = opts.created_check.unwrap();
        let victim = names.last().unwrap();
        if replace {
            fs::rename(victim, tmp.path().join("original")).unwrap();
            fs::write(victim, if split { b"tail" } else { b"part" }).unwrap();
        } else {
            fs::write(victim, b"edit").unwrap();
        }
        let before = fs::read(victim).unwrap();
        assert_eq!(
            check.pin(Path::new(&path), &ctl).err().as_deref(),
            Some(UNCONFIRMED)
        );
        assert!(check.confirm("foreign").is_err());
        assert!(!check.input_confirmed());
        assert_eq!(fs::read(victim).unwrap(), before);
    }
}

#[test]
fn cancelled_handoff_and_duplicate_registration_are_terminal() {
    for duplicate in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let (capture, ctl, names) = fixture(tmp.path(), false);
        let path = Path::new(&names[0]);
        let mut opts = EngineOptions::default();
        if duplicate {
            prepare(path, &File::open(path).unwrap(), &ctl).commit();
            assert_eq!(
                capture.take_for_test(&names, &mut opts).unwrap_err(),
                UNCONFIRMED
            );
        } else {
            capture.take_for_test(&names, &mut opts).unwrap();
            let check = opts.created_check.unwrap();
            ctl.cancel();
            assert_eq!(
                check.pin(path, &ctl).err().as_deref(),
                Some("operation cancelled")
            );
            assert!(check.pin(path, &JobControl::new()).is_err());
            assert!(!check.input_confirmed());
            assert!(check.confirm("late").is_err());
        }
        assert_eq!(fs::read(path).unwrap(), b"part");
    }
}

#[test]
fn copy_fallback_hands_off_the_actual_persisted_object() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    fs::write(&source, b"verified-by-copy").unwrap();
    let target = tmp.path().join("copied.zip");
    let mut options = EngineOptions::default();
    let capture = CreationCapture::install(&mut options, target.to_str().unwrap());
    let ctl = crate::engine::control(&options);
    crate::engine::publish_new_copy(&source, &target, &ctl, false).unwrap();
    let mut test = EngineOptions::default();
    capture
        .take_for_test(&[target.to_str().unwrap().into()], &mut test)
        .unwrap();
    let locked = test.created_check.unwrap().pin(&target, &ctl).unwrap();
    assert!(!locked.split);
    assert_eq!(fs::read(&target).unwrap(), fs::read(&source).unwrap());
}

#[test]
fn digest_order_is_stable_and_late_cancellation_prevents_confirmation() {
    let tmp = tempfile::tempdir().unwrap();
    let (capture, _, mut names) = fixture(tmp.path(), true);
    names.reverse();
    let mut opts = EngineOptions::default();
    let path = capture.take_for_test(&names, &mut opts).unwrap();
    let check = opts.created_check.unwrap();
    let test = JobControl::new();
    let mut locked = check.pin(Path::new(&path), &test).unwrap();
    assert_eq!(locked.digests.len(), 2);
    assert!(matches_digest(&locked.parts[1].1, &locked.digests[1], &test).unwrap());
    locked.anchor.seek(SeekFrom::Start(2)).unwrap();
    assert!(!matches_digest(&locked.anchor, &locked.digests[1], &test).unwrap());
    assert!(matches_digest(&locked.anchor, &locked.digests[0], &test).unwrap());
    assert_eq!(locked.anchor.stream_position().unwrap(), 2);
    test.cancel();
    assert!(check.input_confirmed());
    assert_eq!(check.confirm("late").unwrap_err(), "operation cancelled");
    assert!(!capture.matches_receipt(&json!({"valid":true,"archive_revision":"late"})));
}

#[test]
fn discard_releases_every_reference_and_prevents_reuse() {
    let tmp = tempfile::tempdir().unwrap();
    let (capture, ctl, names) = fixture(tmp.path(), true);
    discard(&ctl);
    discard(&ctl);
    prepare(Path::new(&names[0]), &File::open(&names[0]).unwrap(), &ctl).commit();
    assert!(capture.0.files.lock().unwrap().is_none());
    assert_eq!(
        capture
            .take_for_test(&names, &mut EngineOptions::default())
            .unwrap_err(),
        UNCONFIRMED
    );
    assert_eq!(fs::read(&names[0]).unwrap(), b"part");
    assert_eq!(fs::read(&names[1]).unwrap(), b"tail");
}

#[test]
fn explicit_single_part_keeps_split_shape_and_never_reads_future_siblings() {
    let tmp = tempfile::tempdir().unwrap();
    let stage = tmp.path().join("stage");
    let base = tmp.path().join("sample.7z");
    let output = tmp.path().join("sample.7z.001");
    let mut options = EngineOptions {
        volume_bytes: Some(4096),
        ..Default::default()
    };
    let capture = CreationCapture::install(&mut options, base.to_str().unwrap());
    let ctl = crate::engine::control(&options);
    fs::write(&stage, b"staged").unwrap();
    let pending = prepare_staged(&output, &stage, &ctl).unwrap();
    fs::rename(&stage, &output).unwrap();
    pending.commit();
    fs::write(tmp.path().join("sample.7z.002"), b"unrelated").unwrap();
    let mut test = EngineOptions::default();
    capture
        .take_for_test(&[output.to_str().unwrap().to_owned()], &mut test)
        .unwrap();
    let locked = test.created_check.unwrap().pin(&output, &ctl).unwrap();
    assert!(locked.split);
    assert_eq!(locked.parts.len(), 1);
    assert_eq!(locked.parts[0].0, output);
    assert_eq!(locked.digests.len(), 1);
    assert!(matches_digest(&locked.anchor, &locked.digests[0], &ctl).unwrap());
}

/// Inspect only the new private view. No decoder process or public family
/// discovery participates in these integration checks.
fn inspect_created_view(path: &str, expected: &[(&str, &[u8])]) -> PathBuf {
    let first = Path::new(path);
    let directory = first.parent().unwrap();
    assert_eq!(directory.parent(), Some(std::env::temp_dir().as_path()));
    assert!(directory
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with(".qing-zip-stage-"));
    assert_eq!(first.file_name().unwrap(), expected[0].0);
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        expected.iter().map(|(name, _)| *name).collect::<Vec<_>>()
    );
    for (name, bytes) in expected {
        let mut current = engine_stream::pin(&directory.join(name)).unwrap();
        let mut actual = Vec::new();
        current.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, *bytes);
    }
    directory.to_owned()
}

#[test]
fn reviewed_split_test_sees_only_the_published_family_and_binds_success() {
    let tmp = tempfile::tempdir().unwrap();
    let (capture, _, mut names) = fixture(tmp.path(), true);
    let foreign = tmp.path().join("资料.zip.003");
    fs::write(&foreign, b"foreign").unwrap();
    names.reverse();
    let mut opts = EngineOptions::default();
    let path = capture.take_for_test(&names, &mut opts).unwrap();
    let check = opts.created_check.take().unwrap();
    let mut seen = None;
    let (token, bytes) =
        crate::engine::ReviewedInput::test_created(Path::new(&path), &check, &opts, |fixed| {
            assert!(check.input_confirmed());
            assert!(!capture.matches_receipt(&json!({"valid":true})));
            seen = Some(inspect_created_view(
                fixed,
                &[("资料.zip.001", b"part"), ("资料.zip.002", b"tail")],
            ));
            Ok(())
        })
        .unwrap();
    assert!(!seen.unwrap().exists());
    assert_eq!(bytes, Some(8));
    assert!(!token.is_empty());
    assert!(capture.matches_receipt(&json!({"valid":true,"archive_revision":token})));
    assert_eq!(fs::read(&foreign).unwrap(), b"foreign");
    assert_eq!(fs::read(&names[0]).unwrap(), b"tail");
    assert_eq!(fs::read(&names[1]).unwrap(), b"part");
}

#[test]
fn reviewed_split_failure_cancellation_or_replacement_never_acknowledges_a_revision() {
    for mode in ["cancel", "error", "replacement"] {
        let tmp = tempfile::tempdir().unwrap();
        let (capture, _, names) = fixture(tmp.path(), true);
        let ctl = JobControl::new();
        let mut opts = EngineOptions {
            control: Some(ctl.clone()),
            ..Default::default()
        };
        let path = capture.take_for_test(&names, &mut opts).unwrap();
        let check = opts.created_check.take().unwrap();
        if mode == "replacement" {
            fs::rename(&names[1], tmp.path().join("original")).unwrap();
            fs::write(&names[1], b"tail").unwrap();
        }
        let mut seen = None;
        let error =
            crate::engine::ReviewedInput::test_created(Path::new(&path), &check, &opts, |fixed| {
                seen = Some(inspect_created_view(
                    fixed,
                    &[("资料.zip.001", b"part"), ("资料.zip.002", b"tail")],
                ));
                if mode == "cancel" {
                    ctl.cancel();
                    Ok(())
                } else {
                    Err("decoder failed".into())
                }
            })
            .unwrap_err();
        assert_eq!(
            error,
            match mode {
                "cancel" => "operation cancelled",
                "error" => "decoder failed",
                _ => UNCONFIRMED,
            }
        );
        assert_eq!(check.input_confirmed(), mode != "replacement");
        assert_eq!(seen.is_some(), mode != "replacement");
        assert!(seen.is_none_or(|dir| !dir.exists()));
        assert!(capture.0.confirmed.get().is_none());
        assert_eq!(fs::read(&names[1]).unwrap(), b"tail");
    }
}
