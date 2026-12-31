//! Compare the public batch dispatcher against isolated one-member reads
//! of the very same pinned ZIP. Image decoding is a separate service test.
use super::*;
use crate::engine::{with_preview_batch, ReviewedInput};
use std::io::{Cursor, Write};

const MEMBERS: [&str; 8] = [
    "图册/A.png",
    "其他/A.png",
    "001.jpg",
    "002.JPEG",
    "空 格.bmp",
    "件 6.webp",
    "007.gif",
    "末项.PNG",
];
const SIZES: [usize; 8] = [
    13,
    359,
    359,
    1023,
    CHUNK - 1,
    CHUNK,
    CHUNK + 1,
    MAX_BYTES as usize,
];
const BROKEN: [usize; 2] = [1, 6];

fn bytes(index: usize) -> Vec<u8> {
    (0..SIZES[index])
        .map(|i| (i.wrapping_mul(53).wrapping_add(index * 119) % 251) as u8)
        .collect()
}

fn build(method: CompressionMethod, damaged: bool) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(method);
    for (i, name) in MEMBERS.iter().enumerate() {
        writer.start_file(*name, options).unwrap();
        writer.write_all(&bytes(i)).unwrap();
    }
    // The callback must never grant access to this non-requested entry.
    writer.start_file("not-requested.png", options).unwrap();
    writer.write_all(b"not selected").unwrap();
    let mut file = writer.finish().unwrap().into_inner();
    if damaged {
        let offsets = {
            let archive = ZipArchive::new(Cursor::new(&file)).unwrap();
            BROKEN.map(|i| {
                let m = archive.by_index_data(i).unwrap();
                [
                    m.header_start() as usize + 14,
                    m.central_header_start() as usize + 16,
                ]
            })
        };
        for (index, pair) in BROKEN.into_iter().zip(offsets) {
            for at in pair {
                assert_eq!(
                    &file[at..at + 4],
                    &crc32fast::hash(&bytes(index)).to_le_bytes()
                );
                file[at] ^= 1;
            }
        }
    }
    file
}

fn compare(method: CompressionMethod, damaged: bool) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("普通图片.zip");
    let input = build(method, damaged);
    std::fs::write(&path, &input).unwrap();
    let ctl = JobControl::new();
    let source = ReviewedInput::capture(&path, &ctl).unwrap();
    let opts = EngineOptions {
        control: Some(ctl),
        reviewed_archive: Some(source.revision().to_owned()),
        ..Default::default()
    };
    let run = |names: &[&str]| {
        with_preview_batch(path.to_str().unwrap(), names, &opts, |read| {
            assert!(read("not-requested.png", MAX_BYTES, false).is_err());
            Ok(names
                .iter()
                .map(|name| read(name, MAX_BYTES, false))
                .collect::<Vec<_>>())
        })
        .unwrap()
        .unwrap()
    };
    // Read in neither lexical nor physical order, including equal-length
    // payloads and identical leaf names in distinct directories.
    let order = [7, 2, 1, 5, 3, 0, 6, 4];
    let names = order.map(|i| MEMBERS[i]);
    let grouped = run(&names);
    assert_eq!(grouped.len(), order.len());
    let mut errors = Vec::new();
    for (i, batch) in order.into_iter().zip(grouped) {
        let single = run(&[MEMBERS[i]]).pop().unwrap();
        if damaged && BROKEN.contains(&i) {
            let console = single.unwrap_err();
            assert!(
                console.contains("CRC Failed") || console == "preview checksum mismatch",
                "{console}"
            );
            assert_eq!(batch.unwrap_err(), INTEGRITY);
            errors.push(i);
        } else {
            let (grouped_bytes, truncated) = batch.unwrap();
            let expected = bytes(i);
            assert!(!truncated);
            assert_eq!(grouped_bytes.len(), SIZES[i]);
            assert_eq!(crc32fast::hash(&grouped_bytes), crc32fast::hash(&expected));
            assert!(grouped_bytes == expected);
            assert!(single.unwrap() == (grouped_bytes, false));
        }
    }
    assert_eq!(errors, if damaged { BROKEN.to_vec() } else { vec![] });
    assert!(input == std::fs::read(&path).unwrap());
}

#[test]
fn store_and_deflate_match_original_bytes_crcs_and_error_positions() {
    for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
        compare(method, false);
        compare(method, true);
    }
}
