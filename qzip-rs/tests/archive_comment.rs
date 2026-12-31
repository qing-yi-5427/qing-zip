use qzip_core::{
    archive_comment,
    engine::{self, EngineOptions, JobControl},
};
use std::{fs, path::Path};
fn p(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
fn make(t: &tempfile::TempDir, encrypted: bool) -> (String, EngineOptions) {
    let source = t.path().join("data.txt");
    fs::write(&source, b"preserve encrypted member bytes").unwrap();
    let out = p(&t.path().join("archive.zip"));
    let opts = EngineOptions {
        password: encrypted.then(|| "test-password".into()),
        ..Default::default()
    };
    engine::create(&out, &[p(&source)], "zip", &opts).unwrap();
    (out, opts)
}
#[test]
fn plain_and_aes_comments_preserve_member_bytes() {
    for encrypted in [false, true] {
        let t = tempfile::tempdir().unwrap();
        let (path, opts) = make(&t, encrypted);
        let before = fs::read(&path).unwrap();
        archive_comment::set(&path, "中文 archive comment", &opts).unwrap();
        assert_eq!(archive_comment::get(&path).unwrap(), "中文 archive comment");
        let after = fs::read(&path).unwrap();
        assert_eq!(&before[..before.len() - 2], &after[..before.len() - 2]);
        engine::test(&path, &opts).unwrap();
        archive_comment::set(&path, "", &opts).unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}
#[test]
fn zip64_end_records_survive_comment_update() {
    let t = tempfile::tempdir().unwrap();
    let (path, opts) = make(&t, false);
    let mut bytes = fs::read(&path).unwrap();
    let pos = bytes.len() - 22;
    let end = bytes.split_off(pos);
    let count = u16::from_le_bytes(end[10..12].try_into().unwrap()) as u64;
    let size = u32::from_le_bytes(end[12..16].try_into().unwrap()) as u64;
    let offset = u32::from_le_bytes(end[16..20].try_into().unwrap()) as u64;
    let mut z = b"PK\x06\x06".to_vec();
    z.extend(44u64.to_le_bytes());
    z.extend(45u16.to_le_bytes());
    z.extend(45u16.to_le_bytes());
    z.extend([0u8; 8]);
    z.extend(count.to_le_bytes());
    z.extend(count.to_le_bytes());
    z.extend(size.to_le_bytes());
    z.extend(offset.to_le_bytes());
    assert_eq!(z.len(), 56);
    bytes.extend(z);
    bytes.extend(b"PK\x06\x07");
    bytes.extend(0u32.to_le_bytes());
    bytes.extend((pos as u64).to_le_bytes());
    bytes.extend(1u32.to_le_bytes());
    let mut end = end;
    end[8..12].fill(255);
    end[12..20].fill(255);
    bytes.extend(end);
    fs::write(&path, &bytes).unwrap();
    engine::test(&path, &opts).unwrap();
    archive_comment::set(&path, "ZIP64注释", &opts).unwrap();
    assert_eq!(archive_comment::get(&path).unwrap(), "ZIP64注释");
    assert_eq!(
        &fs::read(&path).unwrap()[..bytes.len() - 2],
        &bytes[..bytes.len() - 2]
    );
    engine::test(&path, &opts).unwrap();
}
#[test]
fn invalid_multivolume_oversized_cancel_leave_source_unchanged() {
    let t = tempfile::tempdir().unwrap();
    let (path, opts) = make(&t, false);
    let before = fs::read(&path).unwrap();
    let utf8 = EngineOptions { codepage: Some(65001), ..opts.clone() };
    assert!(archive_comment::set(&path, &"界".repeat(21846), &utf8).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    let ctl = JobControl::new();
    ctl.cancel();
    assert!(archive_comment::set(
        &path,
        "cancel",
        &EngineOptions {
            control: Some(ctl),
            ..Default::default()
        }
    )
    .is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    let mut split = before;
    let n = split.len();
    split[n - 18] = 1;
    fs::write(&path, &split).unwrap();
    assert!(archive_comment::set(&path, "no", &opts)
        .unwrap_err()
        .contains("multi-volume"));
    assert_eq!(fs::read(&path).unwrap(), split);
    fs::write(&path, b"not a zip").unwrap();
    assert!(archive_comment::set(&path, "no", &opts).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"not a zip");
}
#[test]
fn embedded_eocd_signature_and_maximum_comment() {
    let t = tempfile::tempdir().unwrap();
    let (path, opts) = make(&t, false);
    let fake = String::from_utf8([b"PK\x05\x06".as_slice(), &[0u8; 18]].concat()).unwrap();
    archive_comment::set(&path, &fake, &opts).unwrap();
    assert_eq!(archive_comment::get(&path).unwrap(), fake);
    let max = "a".repeat(65535);
    archive_comment::set(&path, &max, &opts).unwrap();
    assert_eq!(archive_comment::get(&path).unwrap(), max);
}

#[cfg(windows)]
fn zip_with_legacy_comment(path: &Path, raw: &[u8]) {
    use zip::{write::SimpleFileOptions, ZipWriter};

    let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
    archive
        .start_file("invoice.txt", SimpleFileOptions::default())
        .unwrap();
    archive
        .set_raw_comment(raw.to_vec().into_boxed_slice())
        .unwrap();
    drop(archive.finish().unwrap());
}

#[cfg(windows)]
#[test]
fn reads_gbk_zip_comment_without_rewriting_archive() {
    use qzip_core::operations::{execute, Request};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.zip");
    zip_with_legacy_comment(&path, b"\xb7\xa2\xc6\xb1"); // 发票
    let before = fs::read(&path).unwrap();
    let response = execute(Request {
        operation: "comment-get".into(),
        path: p(&path),
        options: EngineOptions {
            codepage: Some(936),
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    assert_eq!(response["comment"], "发票");
    assert_eq!(response["keep_utf8"], false);
    assert_eq!(fs::read(path).unwrap(), before);
}

#[cfg(windows)]
#[test]
fn legacy_zip_comment_defaults_to_ansi_before_oem() {
    use qzip_core::operations::{execute, Request};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("comment.zip");
    let read = |codepage| {
        execute(Request {
            operation: "comment-get".into(),
            path: p(&path),
            options: EngineOptions {
                codepage,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    for raw in [b"Caf\xe9".as_slice(), b"\xb7\xa2\xc6\xb1"] {
        zip_with_legacy_comment(&path, raw);
        let ansi = read(Some(0)); // CP_ACP
        let oem = read(Some(1)); // CP_OEMCP
        println!(
            "Fixture {raw:x?} distinguishes ANSI and OEM: {}",
            ansi != oem
        );
        assert_eq!(read(None), ansi);
    }
}

#[cfg(windows)]
#[test]
fn saved_comments_stay_readable_by_legacy_code_page_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vendor.zip");
    let raw_comment = |path: &Path| zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap().comment().to_vec();
    let gbk = EngineOptions { codepage: Some(936), ..Default::default() };
    // Saving an unchanged GBK comment must not rewrite it as UTF-8 for 7-Zip/WinRAR.
    zip_with_legacy_comment(&path, b"\xb7\xa2\xc6\xb1"); // 发票
    archive_comment::set(&p(&path), "发票", &gbk).unwrap();
    assert_eq!(raw_comment(&path), b"\xb7\xa2\xc6\xb1");
    let max_gbk = "发".repeat(32767) + "!";
    let max_bytes = [b"\xb7\xa2".repeat(32767), b"!".to_vec()].concat();
    archive_comment::set(&p(&path), &max_gbk, &gbk).unwrap();
    assert_eq!(raw_comment(&path), max_bytes);
    archive_comment::set(&p(&path), &max_gbk, &gbk).unwrap();
    assert_eq!(raw_comment(&path), max_bytes);
    assert!(archive_comment::set(&p(&path), &(max_gbk + "!"), &gbk).is_err());
    assert_eq!(raw_comment(&path), max_bytes);
    // New text representable in the code page is stored in it and reads back.
    archive_comment::set(&p(&path), "供应商说明", &gbk).unwrap();
    assert_eq!(raw_comment(&path), b"\xb9\xa9\xd3\xa6\xc9\xcc\xcb\xb5\xc3\xf7"); // GBK 供应商说明
    assert_eq!(qzip_core::operations::execute(qzip_core::operations::Request {
        operation: "comment-get".into(), path: p(&path), options: gbk.clone(), ..Default::default()
    }).unwrap()["comment"], "供应商说明");
    // Text outside the code page stays UTF-8.
    archive_comment::set(&p(&path), "说明 🙂", &gbk).unwrap();
    assert_eq!(raw_comment(&path), "说明 🙂".as_bytes());
    // ASCII is unchanged; the members stay intact.
    archive_comment::set(&p(&path), "plain", &gbk).unwrap();
    assert_eq!(raw_comment(&path), b"plain");
    engine::test(&p(&path), &EngineOptions::default()).unwrap();
}

#[cfg(windows)]
#[test]
fn edited_utf8_comment_survives_filename_overrides_and_obeys_its_own_byte_limit() {
    use qzip_core::operations::{execute, Request};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("original.zip");
    let opts = EngineOptions {
        codepage: Some(936),
        ..Default::default()
    };
    zip_with_legacy_comment(&path, "资料归档中".as_bytes());
    let before = fs::read(&path).unwrap();
    let initial = execute(Request {
        operation: "comment-get".into(),
        path: p(&path),
        options: opts.clone(),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(initial["keep_utf8"], true);
    assert_eq!(initial["comment"], "资料归档中");

    let too_long = "界".repeat(21_846);
    assert_eq!(archive_comment::edited_len(&too_long, Some(936), true), 65_538);
    assert_eq!(archive_comment::edited_len(&too_long, Some(936), false), 43_692);
    assert!(archive_comment::set(&p(&path), &too_long, &opts).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);

    let exact = "界".repeat(21_845);
    archive_comment::set(&p(&path), &exact, &opts).unwrap();
    assert_eq!(archive_comment::get(&p(&path)).unwrap(), exact);
    let updated = fs::read(&path).unwrap();
    let prefix = before.len() - 2 - "资料归档中".len();
    assert_eq!(&updated[..prefix], &before[..prefix]);
    assert_eq!(&updated[prefix..prefix + 2], &u16::MAX.to_le_bytes());
    assert_eq!(&updated[prefix + 2..], exact.as_bytes());
}
