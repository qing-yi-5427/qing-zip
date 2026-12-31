//! Only ordinary disposable inputs and an injected receiver. No shell call.
use super::*;
use qzip_core::engine::{self, EngineOptions};
use std::{cell::Cell, fs, path::Path};

const RAR: &[u8] = include_bytes!("../../../qzip-rs/tests/fixtures/deep/rar5-m3.rar");
const LZH: &[u8] = include_bytes!("../../../qzip-rs/tests/fixtures/original-bandizip/created.lzh");
const SEVEN: &[u8] = include_bytes!("../../../qzip-rs/tests/fixtures/bcj.7z");
const ZIP: &[u8] = include_bytes!("../../../qzip-rs/tests/fixtures/original-bandizip/created.zipx");

pub(crate) fn zstd() -> Vec<u8> {
    // Single-segment Zstandard frame with one final uncompressed block.
    let plain = b"ordinary sample\n";
    let mut bytes = vec![0x28, 0xb5, 0x2f, 0xfd, 0x20, plain.len() as u8];
    bytes.extend_from_slice(&((plain.len() as u32 * 8 + 1).to_le_bytes())[..3]);
    bytes.extend_from_slice(plain);
    bytes
}

fn cab() -> Vec<u8> {
    // One uncompressed CFData record, no neighbouring cabinet.
    let data = b"hello world safe test\n".repeat(32);
    let mut cabinet = unhex(concat!(
        "4d534346000000000f030000000000002c00000000000000030101000100000000000000",
        "4700000001000000c002000000000000000021280000200073616d706c652e74787400",
        "00000000c002c002"
    ));
    cabinet.extend(data);
    cabinet
}

fn unhex(value: &str) -> Vec<u8> {
    (0..value.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&value[i..i + 2], 16).unwrap())
        .collect()
}

pub(crate) fn tlz() -> Vec<u8> {
    // LZMA-alone over a POSIX TAR containing "hello.txt" (704 bytes).
    unhex(concat!(
        "5d00008000ffffffffffffffff00341949ee8df0bac8ff9bfff20c69af11eb635489250a",
        "530af7cb32c8f4f6a36e7966b5ba916542120e57ad93f52dbe308d8364168e482e5a6551",
        "22f9a24665f34851a2b1b1196649e345921fc579dfd45e62be756016c7477d7758eabaaa",
        "525d2da043e706338f4c105307ddaa971d1e55263fffd2101860"
    ))
}

fn extract(root: &Path, name: &str, bytes: &[u8], consent: bool, expected: bool) {
    let path = root.join(name);
    fs::write(&path, bytes).unwrap();
    let dest = root.join("published");
    let control = JobControl::new();
    let request = Request {
        operation: "extract".into(),
        path: path.display().to_string(),
        dest: dest.display().to_string(),
        options: EngineOptions {
            overwrite: "error".into(),
            control: Some(control.clone()),
            ..Default::default()
        },
        ..Default::default()
    };
    let reached = Cell::new(false);
    let outcome = execute_archive_job_with_recycler(request, consent, &control, |guard| {
        guard.unchanged()?;
        assert!(dest.read_dir().unwrap().next().is_some(), "{name}");
        assert_eq!(fs::read(guard.path()).unwrap(), bytes);
        assert!(expected && consent, "{name} should have been retained");
        reached.set(true);
        Err("simulated receiver unavailable".into())
    });
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_ne!(control.snapshot().phase, "recycling");
    match outcome {
        Ok(OperationResponse::Json(result)) => {
            assert_eq!(reached.get(), expected, "{name}: {result}");
            if consent {
                assert_eq!(result["recycled"], false, "{name}");
                assert!(result["recycle_error"].is_string(), "{name}");
            }
            if expected {
                assert_eq!(result["recycle_error"], "simulated receiver unavailable");
            }
        }
        Err(error) if !expected => assert!(!error.is_empty()),
        other => panic!("{name}: {other:?}"),
    }
}

#[test]
fn whole_single_volumes_are_eligible_based_on_the_pinned_contents() {
    for (name, bytes) in [
        ("rar5.rar", RAR),
        ("改名的旧包.dat", RAR),
        ("压缩包", SEVEN),
        ("comic.cbz", ZIP),
        ("archive.zst", zstd().as_slice()),
        ("legacy.lzh", LZH),
        ("backup.tlz", tlz().as_slice()),
        ("bundle.cab", cab().as_slice()),
    ] {
        let root = tempfile::tempdir().unwrap();
        extract(root.path(), name, bytes, true, true);
    }
}

#[test]
fn typed_streams_still_require_a_complete_decode() {
    for (format, name) in [
        ("tar", "file.tar"),
        ("tgz", "file.tar.gz"),
        ("tbz2", "file.tbz2"),
        ("txz", "file.txz"),
        ("tzst", "file.tar.zst"),
        ("lz4", "file.lz4"),
        ("lz5", "file.lz5"),
        ("lizard", "file.lizard"),
    ] {
        let source = tempfile::tempdir().unwrap();
        let member = source.path().join("plain.txt");
        fs::write(&member, b"test item\n".repeat(32)).unwrap();
        let archive = source.path().join(name);
        engine::create(
            archive.to_str().unwrap(),
            &[member.display().to_string()],
            format,
            &EngineOptions::default(),
        )
        .unwrap();
        let mut bytes = fs::read(archive).unwrap();
        let valid = tempfile::tempdir().unwrap();
        extract(valid.path(), name, &bytes, true, true);
        bytes.extend_from_slice(b"unrelated bytes");
        let tailed = tempfile::tempdir().unwrap();
        extract(tailed.path(), name, &bytes, true, false);
    }
}

#[test]
fn corrupted_or_split_sources_never_authorize_the_receiver() {
    for (name, body) in [
        ("fake.tar", b"not a tar".as_slice()),
        ("legacy.lzh", LZH),
        ("packed.dat", RAR),
        ("renamed.zipx", ZIP),
        ("sample.zst", zstd().as_slice()),
        ("backup.tar.lzma", tlz().as_slice()),
        ("files.cab", cab().as_slice()),
    ] {
        for bytes in [
            body[..body.len() / 2].to_vec(),
            [body, b"unrelated bytes"].concat(),
        ] {
            let root = tempfile::tempdir().unwrap();
            extract(root.path(), name, &bytes, true, false);
        }
    }
    for name in [
        "sample.7z.001",
        "sample.z01",
        "sample.r00",
        "sample.part1.rar",
    ] {
        let dir = tempfile::tempdir().unwrap();
        extract(dir.path(), name, SEVEN, true, false);
    }
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("renamed.dat.002"), b"related part").unwrap();
    extract(dir.path(), "renamed.dat", ZIP, true, false);
}

#[test]
fn unrequested_or_unrelated_sources_are_never_submitted() {
    let keep = tempfile::tempdir().unwrap();
    extract(keep.path(), "original.rar", RAR, false, false);
    let mut sfx = b"MZ".to_vec();
    sfx.extend_from_slice(SEVEN);
    let mut tailed = SEVEN.to_vec();
    tailed.extend_from_slice(b"foreign tail");
    for (name, bytes) in [
        ("example.docx", ZIP),
        ("package.msix", ZIP),
        ("setup.exe", SEVEN),
        ("fake.zip", b"not a real archive".as_slice()),
        ("short.bin", b"PK".as_slice()),
        ("self-extract.7z", sfx.as_slice()),
        ("suffix.7z", tailed.as_slice()),
    ] {
        let root = tempfile::tempdir().unwrap();
        extract(root.path(), name, bytes, true, false);
    }
}

fn check_pair(first: &str, second: &str, names: &[&str], eligible: bool) {
    let root = tempfile::tempdir().unwrap();
    let inputs = root.path().join("inputs");
    fs::create_dir_all(inputs.join(second).parent().unwrap()).unwrap();
    fs::write(inputs.join(first), b"<Types/>").unwrap();
    fs::write(inputs.join(second), b"<document/>").unwrap();
    let archive = root.path().join("fixture.zip");
    engine::create(
        archive.to_str().unwrap(),
        &[
            inputs.join(first).display().to_string(),
            inputs
                .join(second.split('/').next().unwrap())
                .display()
                .to_string(),
        ],
        "zip",
        &EngineOptions::default(),
    )
    .unwrap();
    let bytes = fs::read(archive).unwrap();
    for name in names {
        let run = tempfile::tempdir().unwrap();
        extract(run.path(), name, &bytes, true, eligible);
        // A failure to extract must not count as a successful veto.
        let output = run.path().join("published");
        assert_eq!(fs::read(output.join(first)).unwrap(), b"<Types/>");
        assert_eq!(fs::read(output.join(second)).unwrap(), b"<document/>");
    }
}

#[test]
fn renamed_document_does_not_become_eligible_as_a_zip() {
    for (first, second) in [
        ("[Content_Types].xml", "word/document.xml"),
        ("AppxManifest.xml", "AppxBlockMap.xml"),
    ] {
        check_pair(first, second, &["renamed.zip"], false);
    }
}

#[test]
fn visio_and_opc_documents_keep_the_original_even_when_renamed() {
    check_pair(
        "[Content_Types].xml",
        "visio/document.xml",
        &["drawing.vsdx", "renamed.zip"],
        false,
    );
    check_pair(
        "[Content_Types].xml",
        "_rels/.rels",
        &["print.xps", "print.oxps", "renamed.zip"],
        false,
    );
}

#[test]
fn ordinary_zip_does_not_lose_recycling_for_a_single_or_nested_opc_marker() {
    check_pair("readme.xml", "_rels/.rels", &["ordinary.zip"], true);
    check_pair(
        "[Content_Types].xml",
        "other/_rels/.rels",
        &["ordinary.zip"],
        true,
    );
}

#[test]
fn format_proof_is_not_an_extension_or_a_type_string_alone() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("looks-like-a.zip");
    let request = Request {
        path: path.display().to_string(),
        ..Default::default()
    };
    for bytes in [
        b"PK".as_slice(),
        b"PK\x03\x04",
        b"7z\xbc\xaf\x27\x1c",
        b"Rar!\x1a\x07\x01\x00",
        b"\x28\xb5\x2f\xfd",
        b"MSCF",
        b"\x1f\x8b\x08",
        b"ordinary text",
    ] {
        fs::write(&path, bytes).unwrap();
        let file = File::open(&path).unwrap();
        assert!(verified_volume(&file, &request, &JobControl::new()).is_err());
    }
    for header in [
        "Type = Cab\nPhysical Size = 100\nVolumes = 2",
        "Type = Lzh\nPhysical Size = 99",
        "Type = tar\nPhysical Size = 100\nTail Size = 4",
        "Type = 7z\nOffset = 500",
        "Type = PE\nType = 7z",
        "Type = zip\nType = split",
        "Type = zstd\nType = zip",
        "Type = unknown",
    ] {
        assert!(validate_archive_header(header, 100).is_err(), "{header}");
    }
}

#[test]
fn only_the_reviewed_original_can_reach_the_mock_after_publication() {
    for replace in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("renamed.dat");
        let dest = dir.path().join("out");
        let received = dir.path().join("mock-bin");
        let prior = dir.path().join("original.dat");
        fs::write(&path, RAR).unwrap();
        let control = JobControl::new();
        let revision = engine::ReviewedInput::capture(&path, &control)
            .unwrap()
            .revision()
            .to_owned();
        if replace {
            fs::rename(&path, &prior).unwrap();
            fs::write(&path, RAR).unwrap();
        }
        let request = Request {
            operation: "extract".into(),
            path: path.display().to_string(),
            dest: dest.display().to_string(),
            options: EngineOptions {
                reviewed_archive: Some(revision),
                control: Some(control.clone()),
                ..Default::default()
            },
            ..Default::default()
        };
        let outcome = execute_archive_job_with_recycler(request, true, &control, |guard| {
            assert!(!replace);
            assert_eq!(
                fs::metadata(dest.join("bigtext_64k.bin")).unwrap().len(),
                65536
            );
            guard.unchanged()?;
            commit_recycle(&control)?;
            drop(guard);
            fs::rename(&path, &received).map_err(|e| e.to_string())
        });
        if replace {
            assert!(outcome.is_err() && !received.exists());
            assert_eq!(fs::read(prior).unwrap(), RAR);
            assert_eq!(fs::read(path).unwrap(), RAR);
        } else {
            let OperationResponse::Json(result) = outcome.unwrap() else {
                panic!("missing result")
            };
            assert_eq!(result["recycled"], true);
            assert!(result.get("recycle_error").is_none());
            assert!(!path.exists());
            assert_eq!(fs::read(received).unwrap(), RAR);
        }
    }
}
