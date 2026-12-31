//! Only ordinary fresh temporary files and in-memory buffers. Do not
//! create links or touch the machine policy, shell or external viewers.
use super::*;
use std::io::{Cursor, Write};

const NAMES: [&str; 2] = ["相册/A.png", "别处/A.png"];
const GOOD: &[u8] = b"exact neighbor";
const BAD: &[u8] = b"payload to damage";

fn options() -> EngineOptions {
    EngineOptions {
        reviewed_archive: Some("unit-test-revision".into()),
        control: Some(JobControl::new()),
        ..Default::default()
    }
}

fn fixture(
    method: CompressionMethod,
    first: &[u8],
    damage: bool,
) -> (tempfile::TempDir, std::path::PathBuf, Vec<Entry>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tiles.zip");
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let config = zip::write::SimpleFileOptions::default().compression_method(method);
    for (name, contents) in [(NAMES[0], first), (NAMES[1], GOOD)] {
        writer.start_file(name, config).unwrap();
        writer.write_all(contents).unwrap();
    }
    let mut bytes = writer.finish().unwrap().into_inner();
    let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut entries = Vec::new();
    for i in 0..archive.len() {
        let member = archive.by_index(i).unwrap();
        entries.push(Entry {
            name: member.name().unwrap().replace('/', "\\"),
            size: member.size(),
            packed_size: member.compressed_size(),
            method: if method == CompressionMethod::Stored {
                "Store"
            } else {
                "Deflate"
            }
            .into(),
            size_known: true,
            crc: format!("{:08X}", member.crc32()),
            is_dir: false,
            encrypted: false,
            created: String::new(),
            modified: String::new(),
            accessed: String::new(),
            attributes: String::new(),
            comment: String::new(),
        });
    }
    let offset = archive.by_index_raw(0).unwrap().data_start().unwrap() as usize;
    drop(archive);
    if damage {
        bytes[offset] ^= 0x40;
    }
    std::fs::write(&path, bytes).unwrap();
    (dir, path, entries)
}

#[test]
fn exact_members_with_duplicate_leaf_names_follow_the_validated_listing() {
    for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
        for content in [vec![], vec![100; CHUNK], vec![42; 9 * CHUNK + 3]] {
            let (_dir, path, mut entries) = fixture(method, &content, false);
            entries.reverse();
            let original = std::fs::read(&path).unwrap();
            let mut source = crate::engine_stream::pin(&path).unwrap();
            let mut batch = Batch::prepare(&mut source, &path, &entries, &NAMES, &options())
                .unwrap()
                .expect("ordinary ZIP qualifies");
            assert_eq!(batch.read(&entries[0], GOOD.len() as u64).unwrap(), GOOD);
            assert_eq!(batch.read(&entries[1], MAX_BYTES).unwrap(), content);
            assert_eq!(batch.read(&entries[0], MAX_BYTES).unwrap(), GOOD);
            assert_eq!(original, std::fs::read(&path).unwrap());
        }
    }
}

#[test]
fn corruption_fails_one_member_and_keeps_the_neighbor_readable() {
    for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
        let (_dir, path, entries) = fixture(method, BAD, true);
        let mut source = crate::engine_stream::pin(&path).unwrap();
        let mut batch = Batch::prepare(&mut source, &path, &entries, &NAMES, &options())
            .unwrap()
            .unwrap();
        assert_eq!(batch.read(&entries[0], MAX_BYTES).unwrap_err(), INTEGRITY);
        assert_eq!(batch.read(&entries[1], MAX_BYTES).unwrap(), GOOD);
        assert_eq!(batch.read(&entries[0], MAX_BYTES).unwrap_err(), INTEGRITY);
    }
}

#[test]
fn deflate_requires_stream_end_exact_range_and_declared_length() {
    let ctl = JobControl::new();
    let mut n = 97u32;
    let data = (0..5 * CHUNK + 51)
        .map(|_| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (n >> 24) as u8
        })
        .collect::<Vec<_>>();
    let mut packed = miniz_oxide::deflate::compress_to_vec(&data, 3);
    assert!(packed.len() > 2 * CHUNK);
    assert_eq!(inflate(&packed, data.len(), &ctl).unwrap(), data);
    assert!(inflate(&packed, data.len() + 1, &ctl).is_err());
    assert!(inflate(&packed, data.len() - 1, &ctl).is_err());
    assert!(inflate(&packed[..packed.len() - 1], data.len(), &ctl).is_err());
    packed.push(0);
    assert!(inflate(&packed, data.len(), &ctl).is_err());
    ctl.cancel();
    assert_eq!(
        inflate(&packed, data.len(), &ctl).unwrap_err(),
        "operation cancelled"
    );
}

#[test]
fn cancellation_and_caller_limits_are_enforced_after_qualification() {
    let (_dir, path, entries) = fixture(CompressionMethod::Stored, BAD, false);
    let settings = options();
    let mut source = crate::engine_stream::pin(&path).unwrap();
    let mut batch = Batch::prepare(&mut source, &path, &entries, &NAMES, &settings)
        .unwrap()
        .unwrap();
    assert!(batch
        .read(&entries[0], BAD.len() as u64 - 1)
        .unwrap_err()
        .contains("limit"));
    settings.control.as_ref().unwrap().cancel();
    assert_eq!(
        batch.read(&entries[1], MAX_BYTES).unwrap_err(),
        "operation cancelled"
    );
    drop(batch);
    assert!(
        matches!(Batch::prepare(&mut source, &path, &entries, &NAMES, &settings), Err(e) if e == "operation cancelled")
    );
}

#[test]
fn single_password_codepage_policy_and_non_image_requests_keep_the_engine() {
    let mut opts = options();
    assert!(eligible(&NAMES, &opts));
    for names in [&NAMES[..1], &["note.txt", "b.png"], &["x.jpg"; 9]] {
        assert!(!eligible(names, &opts));
    }
    machine_policy::with_rules([&["zip"], &[], &[], &[]], || {
        assert!(!eligible(&NAMES, &opts));
    });
    opts.password = Some("fixture".into());
    assert!(!eligible(&NAMES, &opts));
    opts.password = None;
    opts.codepage = Some(936);
    assert!(!eligible(&NAMES, &opts));
    opts.codepage = None;
    opts.reviewed_archive = None;
    assert!(!eligible(&NAMES, &opts));
}

#[test]
fn unknown_or_conflicting_metadata_never_enters_the_small_image_reader() {
    let (_dir, path, entries) = fixture(CompressionMethod::Deflated, BAD, false);
    let mut source = crate::engine_stream::pin(&path).unwrap();
    let mut check = |change: fn(&mut Entry)| {
        let mut altered = entries.clone();
        change(&mut altered[1]);
        assert!(
            Batch::prepare(&mut source, &path, &altered, &NAMES, &options())
                .unwrap()
                .is_none()
        );
    };
    check(|e| e.encrypted = true);
    check(|e| e.size_known = false);
    check(|e| e.name = "other/A.png".into());
    check(|e| e.crc.clear());
    check(|e| e.packed_size += 1);
    check(|e| e.method = "Store".into());
    let large = vec![55; MAX_BYTES as usize + 1];
    let (_dir, path, entries) = fixture(CompressionMethod::Deflated, &large, false);
    let mut source = crate::engine_stream::pin(&path).unwrap();
    assert!(
        Batch::prepare(&mut source, &path, &entries, &NAMES, &options())
            .unwrap()
            .is_none()
    );
}

#[test]
fn reviewed_batch_dispatch_checks_authorization_limits_and_independent_crc() {
    // Exercise the real listing and callback. The ZIP-specific integrity
    // error distinguishes this path from the console's stream diagnostic.
    for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
        let (_dir, path, _) = fixture(method, BAD, true);
        let before = std::fs::read(&path).unwrap();
        let verified = super::super::ReviewedInput::capture(&path, &JobControl::new()).unwrap();
        let opts = EngineOptions {
            reviewed_archive: Some(verified.revision().to_owned()),
            ..options()
        };
        let outcome =
            super::super::with_preview_batch(path.to_str().unwrap(), &NAMES, &opts, |read| {
                assert!(read("other.png", MAX_BYTES, false).is_err());
                assert!(read(NAMES[1], 0, false).is_err());
                assert!(read(NAMES[1], 32 * 1024 * 1024 + 1, false).is_err());
                assert!(read(NAMES[1], 1, false).is_err());
                assert_eq!(read(NAMES[0], MAX_BYTES, false).unwrap_err(), INTEGRITY);
                assert_eq!(read(NAMES[1], MAX_BYTES, false)?, (GOOD.to_vec(), false));
                Ok(())
            });
        assert!(matches!(outcome, Ok(Some(()))), "{outcome:?}");
        assert_eq!(before, std::fs::read(&path).unwrap());
    }
}

#[test]
fn ordinary_descriptor_archives_remain_readable_with_existing_engine() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("streamed.zip");
    let mut writer = zip::ZipWriter::new_stream(File::create(&path).unwrap());
    let option =
        zip::write::SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for name in NAMES {
        writer.start_file(name, option).unwrap();
        writer.write_all(GOOD).unwrap();
    }
    drop(writer.finish().unwrap());
    let before = std::fs::read(&path).unwrap();
    assert_ne!(before[6] & 8, 0);
    let verified = super::super::ReviewedInput::capture(&path, &JobControl::new()).unwrap();
    let opts = EngineOptions {
        reviewed_archive: Some(verified.revision().to_owned()),
        ..options()
    };
    let entries = super::super::list(path.to_str().unwrap(), &opts).unwrap();
    let mut source = crate::engine_stream::pin(&path).unwrap();
    assert!(Batch::prepare(&mut source, &path, &entries, &NAMES, &opts)
        .unwrap()
        .is_none());
    let outcome = super::super::with_preview_batch(path.to_str().unwrap(), &NAMES, &opts, |read| {
        for name in NAMES {
            assert_eq!(read(name, MAX_BYTES, false)?, (GOOD.to_vec(), false));
        }
        Ok(())
    });
    assert!(matches!(outcome, Ok(Some(()))), "{outcome:?}");
    assert_eq!(before, std::fs::read(&path).unwrap());
}
