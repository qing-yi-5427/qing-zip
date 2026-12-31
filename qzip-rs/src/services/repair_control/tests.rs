use super::*;
use crate::operations::{execute, Request};
use crate::services::{repair_zip_with_options, stage_repair, ZIP_REPAIR_PUBLISHING};
use std::fs;
use std::io::Cursor;

#[test]
fn cancellation_wins_before_publication() {
    let control = JobControl::new();
    control.set("recovering", None, "preparing");
    // The desktop cancellation path owns the phase lock before setting
    // the flag. A publisher starting at the same time cannot pass it.
    let ready = std::sync::Barrier::new(2);
    std::thread::scope(|threads| {
        let phase = control.progress.lock().unwrap();
        let publisher = threads.spawn(|| {
            ready.wait();
            control.begin_repair_publication()
        });
        ready.wait();
        control.cancel();
        drop(phase);
        assert_eq!(
            publisher.join().unwrap().unwrap_err(),
            "operation cancelled"
        );
    });
    assert_eq!(control.snapshot().phase, "recovering");
}

#[test]
fn publication_closes_cancellation_without_relabelling() {
    let control = JobControl::new();
    control.set("testing", Some(100), "verified RAR");
    control.begin_repair_publication().unwrap();
    // Both desktop cancellation entry points use this phase while the
    // scanner is returning the receipt, including the last rename.
    let progress = control.snapshot();
    assert_eq!(progress.phase, ZIP_REPAIR_PUBLISHING);
    assert!(progress.message.contains("原包保持不变"));
    assert!(progress.message.contains("不可取消"));
    assert_eq!(progress.percent, None);
    assert!(control.check().is_ok());
}

#[test]
fn cancelled_verification_never_becomes_a_skipped_record() {
    let control = JobControl::new();
    let mut skipped = Vec::new();
    let bad = Err::<(), _>("size or CRC mismatch".to_string());
    assert_eq!(checked_record(&control, 1, bad, &mut skipped), Ok(None));
    let work = Work {
        control: &control,
        remaining: 10,
    };
    control.cancel();
    let result = work.stored_crc(b"abc");
    assert_eq!(result, Err("operation cancelled".into()));
    assert_eq!(
        checked_record(&control, 2, result, &mut skipped),
        Err("operation cancelled".into())
    );
    assert_eq!(skipped, ["offset 1: size or CRC mismatch"]);
}

// Ordinary, local, unencrypted Store fixture. The missing central directory
// is intentional. No system archiver or actual user data is involved.
const DATA: &[u8] = b"recovered payload";
const LIMIT: u64 = 4096;

fn sample() -> Vec<u8> {
    let name = b"sample.txt";
    let mut header = [0; 30];
    header[..4].copy_from_slice(b"PK\x03\x04");
    header[4..6].copy_from_slice(&20u16.to_le_bytes());
    header[14..18].copy_from_slice(&crate::util::crc32(DATA).to_le_bytes());
    header[18..22].copy_from_slice(&(DATA.len() as u32).to_le_bytes());
    header[22..26].copy_from_slice(&(DATA.len() as u32).to_le_bytes());
    header[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
    [header.as_slice(), name, DATA].concat()
}

fn request(input: &Path, output: &Path, control: &JobControl) -> Request {
    let mut request = Request {
        operation: "repair".into(),
        path: input.to_str().unwrap().into(),
        dest: output.to_str().unwrap().into(),
        max_bytes: Some(LIMIT),
        ..Default::default()
    };
    request.options.control = Some(control.clone());
    request
}

#[test]
fn cancelled_repair_removes_only_its_unpublished_candidate() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("source.zip");
    let target = root.path().join("copy.zip");
    fs::write(&input, sample()).unwrap();

    let cancelled = JobControl::new();
    cancelled.cancel();
    assert_eq!(
        execute(request(&input, &target, &cancelled)).unwrap_err(),
        "operation cancelled"
    );
    assert!(!target.exists());

    let control = JobControl::new();
    let _policy = crate::machine_policy::native("independent archive service").unwrap();
    let dest = target.to_str().unwrap();
    let (candidate, report) =
        stage_repair(input.to_str().unwrap(), dest, LIMIT, None, None, &control).unwrap();
    assert_eq!(report.recovered, ["sample.txt"]);
    assert!(!target.exists());
    assert!(candidate.as_file().metadata().unwrap().len() > 0);
    control.cancel();
    assert_eq!(
        publish(&control, candidate, dest).unwrap_err(),
        "operation cancelled"
    );
    assert!(!target.exists());
    assert_eq!(fs::read(&input).unwrap(), sample());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn successful_repair_preserves_input_and_rejects_existing_output() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("source.zip");
    let target = root.path().join("copy.zip");
    fs::write(&input, sample()).unwrap();
    let control = JobControl::new();
    let report = execute(request(&input, &target, &control)).unwrap();
    assert_eq!(report["complete"], false);
    assert_eq!(report["recovered"], serde_json::json!(["sample.txt"]));
    assert_eq!(report["skipped"], serde_json::json!([]));
    assert_eq!(control.snapshot().phase, ZIP_REPAIR_PUBLISHING);
    let copy = fs::read(&target).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(&copy)).unwrap();
    assert_eq!(archive.len(), 1);
    let mut bytes = Vec::new();
    archive
        .by_name("sample.txt")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, DATA);
    assert!(repair_zip_with_options(
        input.to_str().unwrap(),
        target.to_str().unwrap(),
        LIMIT,
        None,
        None
    )
    .is_err());
    assert_eq!(fs::read(&target).unwrap(), copy);
    assert_eq!(fs::read(&input).unwrap(), sample());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}
