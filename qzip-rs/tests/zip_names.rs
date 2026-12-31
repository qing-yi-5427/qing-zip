use qzip_core::{engine::EngineOptions, operations::{execute, Request}};
use std::{fs, path::Path};

/// Stored entries whose names are UTF-8 without general-purpose bit 11, as
/// written by macOS Archive Utility.
fn unflagged_zip(path: &Path, names: &[(&[u8], &[u8])]) {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (index, &(name, extra)) in names.iter().enumerate() {
        let data = format!("data{index}").into_bytes();
        let crc = crc32(&data);
        let offset = out.len() as u32;
        let len = data.len() as u32;
        out.extend(b"PK\x03\x04");
        out.extend([20u16, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        out.extend([crc, len, len].iter().flat_map(|v| v.to_le_bytes()));
        out.extend([name.len() as u16, extra.len() as u16].iter().flat_map(|v| v.to_le_bytes()));
        out.extend(name);
        out.extend(extra);
        out.extend(&data);
        central.extend(b"PK\x01\x02");
        central.extend([20u16, 20, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        central.extend([crc, len, len].iter().flat_map(|v| v.to_le_bytes()));
        central.extend([name.len() as u16, extra.len() as u16, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        central.extend([32u32, offset].iter().flat_map(|v| v.to_le_bytes()));
        central.extend(name);
        central.extend(extra);
    }
    let directory = out.len() as u32;
    let count = names.len() as u16;
    out.extend(&central);
    out.extend(b"PK\x05\x06");
    out.extend([0u16, 0, count, count].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([central.len() as u32, directory].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(0u16.to_le_bytes());
    fs::write(path, out).unwrap();
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn request(operation: &str, path: &Path, dest: &Path, codepage: Option<u32>) -> Request {
    Request {
        operation: operation.into(),
        path: path.to_string_lossy().into_owned(),
        dest: dest.to_string_lossy().into_owned(),
        options: EngineOptions { codepage, ..Default::default() },
        ..Default::default()
    }
}

#[test]
fn macos_zip_names_are_listed_and_extracted_as_utf8() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("mac.zip");
    unflagged_zip(&archive, &[("报表/数据.txt".as_bytes(), &[]), (b"a.txt", &[])]);
    let listed = execute(request("list", &archive, dir.path(), None)).unwrap();
    let names: Vec<_> = listed["entries"].as_array().unwrap().iter()
        .map(|entry| entry["name"].as_str().unwrap().replace('\\', "/")).collect();
    assert!(names.contains(&"报表/数据.txt".to_string()), "{names:?}");
    let out = dir.path().join("out");
    execute(request("extract", &archive, &out, None)).unwrap();
    assert_eq!(fs::read(out.join("报表").join("数据.txt")).unwrap(), b"data0");
    let path = archive.to_str().unwrap();
    let options = EngineOptions { selected: vec!["报表/数据.txt".into()], ..Default::default() };
    let selected = dir.path().join("selected");
    qzip_core::operations::extract_archive(path, selected.to_str().unwrap(), &options).unwrap();
    assert_eq!(fs::read(selected.join("报表").join("数据.txt")).unwrap(), b"data0");
    assert!(!selected.join("a.txt").exists());
    assert_eq!(qzip_core::operations::preview_archive(path, "报表/数据.txt", &EngineOptions::default()).unwrap(), b"data0");
    // An explicit code page is still the user's choice.
    let legacy = dir.path().join("legacy");
    execute(request("extract", &archive, &legacy, Some(936))).unwrap();
    assert!(!legacy.join("报表").exists());
}

#[test]
fn numeric_zip_names_use_the_same_logical_directory_across_all_reads() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("package.zip");
    let legacy = b"caf\x82.txt";
    let unicode = "café.txt";
    let mut extra = vec![0x75, 0x70];
    extra.extend((5 + unicode.len() as u16).to_le_bytes());
    extra.push(1);
    extra.extend(crc32(legacy).to_le_bytes());
    extra.extend(unicode.as_bytes());
    unflagged_zip(&archive, &[("报告.txt".as_bytes(), &[]), ("成绩单.txt".as_bytes(), &[]), (legacy, &extra)]);
    let bytes = fs::read(&archive).unwrap();
    let split = dir.path().join("package.zip.001");
    for (index, chunk) in bytes.chunks(bytes.len().div_ceil(4)).enumerate() {
        fs::write(split.with_extension(format!("{:03}", index + 1)), chunk).unwrap();
    }
    for (source, dest, page) in [(&archive, "whole", None), (&split, "split", None), (&split, "forced", Some(65001))] {
        let out = dir.path().join(dest);
        let listed = execute(request("list", source, &out, page)).unwrap();
        let names = listed["entries"].as_array().unwrap().iter()
            .map(|e| e["name"].as_str().unwrap()).collect::<Vec<_>>();
        assert!(names.contains(&"成绩单.txt") && names.contains(&"报告.txt") && names.contains(&unicode), "{names:?}");
        execute(request("test", source, &out, page)).unwrap();
        execute(request("extract", source, &out, page)).unwrap();
        assert_eq!(fs::read(out.join("报告.txt")).unwrap(), b"data0");
        assert_eq!(fs::read(out.join("成绩单.txt")).unwrap(), b"data1");
        assert_eq!(fs::read(out.join(unicode)).unwrap(), b"data2");
    }
    let opts = EngineOptions { selected: vec!["成绩单.txt".into()], ..Default::default() };
    let out = dir.path().join("selected");
    qzip_core::operations::extract_archive(split.to_str().unwrap(), out.to_str().unwrap(), &opts).unwrap();
    assert_eq!(fs::read(out.join("成绩单.txt")).unwrap(), b"data1");
    assert!(!out.join("报告.txt").exists());
    assert_eq!(qzip_core::operations::preview_archive(split.to_str().unwrap(), "成绩单.txt", &EngineOptions::default()).unwrap(), b"data1");

    let legacy_list = execute(request("list", &split, dir.path(), Some(936))).unwrap();
    assert!(!legacy_list["entries"].as_array().unwrap().iter().any(|e| e["name"] == "成绩单.txt"));
    fs::remove_file(split.with_extension("002")).unwrap();
    assert!(execute(request("list", &split, dir.path(), None)).is_err());
}

#[test]
fn legacy_gbk_names_keep_the_system_code_page() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("gbk.zip");
    unflagged_zip(&archive, &[(b"\xb1\xa8\xb1\xed.txt", &[])]); // 报表.txt in GBK
    let out = dir.path().join("out");
    execute(request("extract", &archive, &out, Some(936))).unwrap();
    assert_eq!(fs::read(out.join("报表.txt")).unwrap(), b"data0");
}

#[test]
fn unicode_path_member_and_unflagged_utf8_neighbour_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("mixed.zip");
    let legacy = b"caf\x82.txt"; // CP437
    let unicode = "café.txt";
    let report = "报告.txt";
    let mut extra = vec![0x75, 0x70];
    extra.extend((5 + unicode.len() as u16).to_le_bytes());
    extra.push(1);
    extra.extend(crc32(legacy).to_le_bytes());
    extra.extend(unicode.as_bytes());
    unflagged_zip(&archive, &[(legacy, &extra), (report.as_bytes(), &[])]);
    let before = fs::read(&archive).unwrap();

    let out = dir.path().join("out");
    let listed = execute(request("list", &archive, &out, None)).unwrap();
    let names: Vec<_> = listed["entries"].as_array().unwrap().iter()
        .map(|e| e["name"].as_str().unwrap()).collect();
    assert!(names.contains(&unicode) && names.contains(&report), "{names:?}");
    execute(request("test", &archive, &out, None)).unwrap();
    execute(request("extract", &archive, &out, None)).unwrap();
    assert_eq!(fs::read(out.join(unicode)).unwrap(), b"data0");
    assert_eq!(fs::read(out.join(report)).unwrap(), b"data1");
    assert_eq!(fs::read(&archive).unwrap(), before);
}

#[cfg(windows)]
#[test]
fn nested_utf8_member_can_be_saved_back() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("outer.zip");
    let member = "数据.txt";
    unflagged_zip(&archive, &[(member.as_bytes(), &[])]);
    let options = EngineOptions::default();
    let path = archive.to_str().unwrap();
    let mut opened = qzip_core::engine::nested::NestedArchive::open(path, member, &options).unwrap();
    fs::write(opened.path(), b"new data").unwrap();
    opened.save(&options).unwrap();
    assert_eq!(qzip_core::operations::preview_archive(path, member, &options).unwrap(), b"new data");
}

#[test]
fn windows_invalid_member_names_are_mapped_like_7zip() {
    use std::io::Write;
    let cases = [("what?.txt", "what_.txt"), ("title:note.txt", "title_note.txt"), ("CON.txt", "_CON.txt"),
        ("name.", "name_"), ("dir. /x.txt", "dir__/x.txt"), ("fine.txt", "fine.txt")];
    for (mapped, expected) in cases {
        assert_eq!(qzip_core::extract::member_path(mapped).unwrap(), Path::new(expected), "{mapped}");
    }
    for unsafe_name in ["../evil.txt", "/abs.txt", "C:/absolute.txt", "C:relative.txt", "a/../b", "a//b", "\\\\server\\x", "line\nPath = x"] {
        assert!(qzip_core::extract::member_path(unsafe_name).is_err(), "{unsafe_name}");
    }
    // User-chosen names stay strict.
    assert!(qzip_core::extract::relative_path("what?.txt").is_err());
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("odd.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
    for (name, _) in cases {
        writer.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(name.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    let out = dir.path().join("out");
    execute(request("extract", &archive, &out, None)).unwrap();
    for (name, expected) in cases {
        assert_eq!(fs::read(out.join(expected)).unwrap(), name.as_bytes(), "{name}");
    }
    // Selecting a mapped member still extracts it.
    let selected = dir.path().join("selected");
    let mut one = request("extract", &archive, &selected, None);
    one.options.selected = vec!["what?.txt".into()];
    execute(one).unwrap();
    assert_eq!(fs::read(selected.join("what_.txt")).unwrap(), b"what?.txt");
}

#[test]
fn legacy_gbk_pairs_that_also_parse_as_utf8_do_not_turn_into_symbols() {
    for (raw, original) in [
        (&b"\xcd\xbc\xc6\xac.txt"[..],"图片.txt"),
        (&b"\xc4\xbf\xc2\xbc.txt"[..],"目录.txt"),
    ] {
        let dir=tempfile::tempdir().unwrap();
        let archive=dir.path().join("short.zip");
        unflagged_zip(&archive,&[(raw, &[])]);
        let listed=execute(request("list",&archive,dir.path(),None)).unwrap();
        assert_eq!(listed["entries"][0]["name"],original);
        let out=dir.path().join("out");
        execute(request("extract",&archive,&out,None)).unwrap();
        assert_eq!(fs::read(out.join(original)).unwrap(),b"data0");
        let utf8=execute(request("list",&archive,dir.path(),Some(65001))).unwrap();
        assert_eq!(utf8["entries"][0]["name"],std::str::from_utf8(raw).unwrap());
    }
}
