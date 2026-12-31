//! Only ordinary synthetic files in a new temporary directory. The test
//! reader acknowledges its pins directly, without a decoder or shell.
use super::{fixture, CreationCapture, EngineOptions, JobControl};
use crate::engine::created_output::{prepare, CopyProof, UNCONFIRMED};
use serde_json::json;
use std::{fs, fs::File, path::Path};

fn confirmed(capture: &CreationCapture, names: &[String]) -> CopyProof {
    let receipt = json!({"valid":true, "archive_revision":"reader"});
    assert!(capture.copy_proof(&receipt).is_none());
    let mut opts = EngineOptions::default();
    let path = capture.take_for_test(names, &mut opts).unwrap();
    let check = opts.created_check.unwrap();
    let pins = check.pin(Path::new(&path), &JobControl::new()).unwrap();
    assert!(capture.copy_proof(&receipt).is_none());
    check.confirm("reader").unwrap();
    drop(pins);
    for wrong in [
        json!({"valid":false, "archive_revision":"reader"}),
        json!({"valid":true, "archive_revision":"other"}),
        json!({"valid":true}),
    ] {
        assert!(capture.copy_proof(&wrong).is_none());
    }
    capture.copy_proof(&receipt).unwrap()
}

fn rejected(proof: &CopyProof, names: &[String]) {
    assert_eq!(
        proof
            .pin_for_copy(names, JobControl::new().cancelled)
            .err()
            .as_deref(),
        Some(UNCONFIRMED)
    );
}

#[test]
fn copy_requires_the_exact_ordered_receipt_and_holds_only_its_family() {
    fn shareable<T: Clone + Send + Sync>() {}
    shareable::<CopyProof>();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("outputs");
    fs::create_dir(&dir).unwrap();
    let (capture, _, names) = fixture(&dir, true);
    let mut reversed = names.clone();
    reversed.reverse();
    // First verification has always accepted complete, unordered input.
    // The copy request must use the resulting numeric order.
    let proof = confirmed(&capture, &reversed);
    drop(capture);
    assert_eq!(format!("{proof:?}"), "CopyProof { volume_count: 2 }");
    let other = dir.join("资料.zip.003");
    fs::write(&other, b"unrelated").unwrap();
    let mut extra = names.clone();
    extra.push(other.to_str().unwrap().to_owned());
    for bad in [
        vec![],
        names[..1].to_vec(),
        vec![names[0].clone(), names[0].clone()],
        vec![names[0].clone(), names[1].replace(".zip.", ".ZIP.")],
        reversed,
        extra,
    ] {
        rejected(&proof, &bad);
    }

    let cancelled = JobControl::new();
    cancelled.cancel();
    assert_eq!(
        proof.pin_for_copy(&names, cancelled.cancelled).err().as_deref(),
        Some("operation cancelled")
    );
    let held = proof.clone().pin_for_copy(&names, Default::default()).unwrap();
    assert_eq!(held.paths(), names.as_slice());
    for path in &names {
        assert!(File::options().write(true).open(path).is_err());
    }
    assert!(fs::rename(&dir, tmp.path().join("moved")).is_err());
    fs::write(&other, b"still unrelated").unwrap();
    drop(held);
    for path in &names {
        assert!(File::options().write(true).open(path).is_ok());
    }
    let again = proof.pin_for_copy(&names, Default::default()).unwrap();
    assert_eq!(again.paths(), names.as_slice());
    drop(again);
    fs::rename(&dir, tmp.path().join("moved")).unwrap();
}

#[test]
fn copy_rejects_missing_or_equal_byte_replacements_and_releases_earlier_pins() {
    for (split, index) in [(false, 0), (true, 0), (true, 1)] {
        let tmp = tempfile::tempdir().unwrap();
        let (capture, _, names) = fixture(tmp.path(), split);
        let proof = confirmed(&capture, &names);
        let old = tmp.path().join("original");
        let path = &names[index];
        let bytes = fs::read(path).unwrap();
        // Preserve the old file under a different name to rule out ID reuse.
        fs::rename(path, &old).unwrap();
        rejected(&proof, &names);
        fs::write(path, &bytes).unwrap();
        rejected(&proof, &names);
        for name in &names {
            assert!(File::options().write(true).open(name).is_ok());
        }
        assert_eq!(fs::read(&old).unwrap(), bytes);
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn copy_checks_middle_bytes_and_preserves_a_single_split_receipt_spelling() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("sample.7z");
    let path = tmp.path().join("sample.7z.001");
    let mut bytes = vec![7u8; 1024 * 1024];
    fs::write(&path, &bytes).unwrap();
    let mut opts = EngineOptions {
        volume_bytes: Some(2 * 1024 * 1024),
        ..Default::default()
    };
    let capture = CreationCapture::install(&mut opts, base.to_str().unwrap());
    let ctl = crate::engine::control(&opts);
    prepare(&path, &File::open(&path).unwrap(), &ctl).commit();
    let names = [format!("{}/sample.7z.001", tmp.path().display())];
    let proof = confirmed(&capture, &names);
    let other = tmp.path().join("sample.7z.002");
    fs::write(&other, b"unrelated").unwrap();
    let held = proof.pin_for_copy(&names, Default::default()).unwrap();
    assert_eq!(held.paths(), &[path.to_str().unwrap().to_owned()]);
    fs::write(&other, b"unchanged family").unwrap();
    drop(held);
    if names[0] != path.to_str().unwrap() {
        rejected(&proof, &[path.to_str().unwrap().to_owned()]);
    }
    bytes[550_000] ^= 1;
    fs::write(&path, &bytes).unwrap();
    rejected(&proof, &names);
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::read(other).unwrap(), b"unchanged family");
}

#[test]
fn cancelled_reader_never_issues_a_copy_proof() {
    let tmp = tempfile::tempdir().unwrap();
    let (capture, _, names) = fixture(tmp.path(), false);
    let mut opts = EngineOptions::default();
    let path = capture.take_for_test(&names, &mut opts).unwrap();
    let check = opts.created_check.unwrap();
    let ctl = JobControl::new();
    let _held = check.pin(Path::new(&path), &ctl).unwrap();
    ctl.cancel();
    assert_eq!(check.confirm("reader").unwrap_err(), "operation cancelled");
    let receipt = json!({"valid":true, "archive_revision":"reader"});
    assert!(capture.copy_proof(&receipt).is_none());
}
