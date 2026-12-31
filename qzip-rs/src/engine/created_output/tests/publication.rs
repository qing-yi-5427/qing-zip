//! A writer may attest to bytes without invoking an archive decoder.
//! Use only synthetic ordinary files under a fresh temporary directory.
use super::{CreationCapture, EngineOptions, JobControl};
use crate::engine::created_output::{discard, prepare, record_digest, CopyCapture};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, fs::File, path::Path};

fn published(dir: &Path, split: bool) -> (CopyCapture, JobControl, Vec<String>) {
    let base = dir.join("report.zip");
    let mut opts = EngineOptions {
        volume_bytes: split.then_some(4),
        ..Default::default()
    };
    let pending = CopyCapture::install(&mut opts, base.to_str().unwrap()).unwrap();
    let ctl = crate::engine::control(&opts);
    let paths = if split {
        vec![dir.join("report.zip.001"), dir.join("report.zip.002")]
    } else {
        vec![base]
    };
    for (i, path) in paths.iter().enumerate() {
        let bytes = if i == 0 { b"data" } else { b"tail" };
        if split {
            fs::write(path, bytes).unwrap();
            let digest = Sha256::digest(bytes).into();
            record_digest(path, &File::open(path).unwrap(), digest, &ctl);
        } else {
            let staged = dir.join("pending");
            fs::write(&staged, bytes).unwrap();
            let record = prepare(path, &File::open(&staged).unwrap(), &ctl);
            fs::rename(staged, path).unwrap();
            record.commit();
        }
    }
    let names = paths.into_iter().map(|p| p.display().to_string()).collect();
    (pending, ctl, names)
}

#[test]
fn published_files_are_copyable_without_conferring_test_success() {
    for split in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let (pending, ctl, names) = published(temp.path(), split);
        let proof = pending.finish(&names).unwrap();
        let capture = ctl.creation_capture.unwrap();
        let claimed = json!({"valid":true, "archive_revision":"invented"});
        assert!(!capture.matches_receipt(&claimed));
        assert!(capture.copy_proof(&claimed).is_none());
        assert!(capture
            .take_for_test(&names, &mut EngineOptions::default())
            .is_err());
        for name in &names {
            assert!(File::options().write(true).open(name).is_ok());
        }
        let pins = proof.pin_for_copy(&names, Default::default()).unwrap();
        assert_eq!(pins.paths(), names.as_slice());
        for name in &names {
            assert!(File::options().write(true).open(name).is_err());
        }
        drop(pins);
        assert_eq!(fs::read(&names[0]).unwrap(), b"data");
    }
}

#[test]
fn publication_rejects_wrong_order_incomplete_foreign_and_discarded_sets() {
    for mode in [
        "order",
        "missing",
        "extra",
        "duplicate",
        "foreign",
        "discard",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let (pending, ctl, mut names) = published(temp.path(), true);
        match mode {
            "order" => names.reverse(),
            "missing" => names.truncate(1),
            "extra" => names.push(temp.path().join("report.zip.003").display().to_string()),
            "duplicate" => names[1] = names[0].clone(),
            "foreign" => names[1] = names[1].replace("report.zip", "another.zip"),
            "discard" => discard(&ctl),
            _ => unreachable!(),
        }
        assert!(pending.finish(&names).is_none());
        assert_eq!(
            fs::read(temp.path().join("report.zip.002")).unwrap(),
            b"tail"
        );
    }
}

#[test]
fn publication_never_rebuilds_identity_or_digest_from_a_later_file() {
    for replacement in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let (pending, _, names) = published(temp.path(), true);
        // Change the output before the application's completion callback.
        // Preserve the old object when replacing it to exclude ID reuse.
        if replacement {
            fs::rename(&names[1], temp.path().join("kept")).unwrap();
            fs::write(&names[1], b"tail").unwrap();
        } else {
            fs::write(&names[1], b"edit").unwrap();
        }
        let proof = pending.finish(&names).unwrap();
        assert!(proof.pin_for_copy(&names, Default::default()).is_err());
        assert!(File::options().write(true).open(&names[0]).is_ok());
    }
}

#[test]
fn path_only_cancelled_and_preexisting_captures_never_grant_copy() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("plain.zip");
    let name = path.to_str().unwrap();
    fs::write(&path, b"bytes").unwrap();
    for cancelled in [false, true] {
        let mut opts = EngineOptions::default();
        let pending = CopyCapture::install(&mut opts, name).unwrap();
        if cancelled {
            let ctl = crate::engine::control(&opts);
            ctl.cancel();
            prepare(&path, &File::open(&path).unwrap(), &ctl).commit();
        }
        assert!(pending.finish(&[name.to_owned()]).is_none());
        assert_eq!(fs::read(&path).unwrap(), b"bytes");
    }
    let mut opts = EngineOptions::default();
    let verified = CreationCapture::install(&mut opts, name);
    assert!(CopyCapture::install(&mut opts, name).is_none());
    let ctl = crate::engine::control(&opts);
    prepare(&path, &File::open(&path).unwrap(), &ctl).commit();
    let mut test = EngineOptions::default();
    verified
        .take_for_test(&[name.to_owned()], &mut test)
        .unwrap();
    assert!(CopyCapture::install(&mut test, name).is_none());
    assert!(test.created_check.is_some());
}
