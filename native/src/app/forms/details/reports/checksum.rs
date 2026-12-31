//! Compare a single pasted checksum line. Directory manifests are verified by
//! qzip_core::checksum::verify_manifest. Never interpret a pasted name as a path
//! to read, or search arbitrary text for a digest-shaped substring.
use qing_zip::ui::caption;
use serde_json::Value;

struct Reference<'a> {
    algorithm: Option<&'a str>,
    digest: &'a str,
    file: Option<&'a str>,
}

fn is_algorithm(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn algorithm_key(s: &str) -> impl Iterator<Item = u8> + '_ {
    s.bytes()
        .filter(|&c| c != b'-')
        .map(|c| c.to_ascii_uppercase())
}

fn basename(s: &str) -> &str {
    s.rsplit(['/', '\\']).next().unwrap_or_default()
}

impl<'a> Reference<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        // CRLF and ASCII padding belong to the pasted line. Non-ASCII
        // whitespace at the end of a GNU file name may be part of that name.
        let line = line.trim_ascii();
        if line.contains(['\r', '\n', '\0']) {
            return None;
        }
        // Prefer the BSD format even when the file name itself is a hex string.
        let (algorithm, digest, file) = if let Some((label, rest)) = line.split_once(" (")
            && is_algorithm(label)
            && let Some((name, digest)) = rest.rsplit_once(") = ")
        {
            (Some(label), digest, Some(name))
        } else if let Some((label, digest)) = line.split_once(':')
            && is_algorithm(label.trim_end())
        {
            (Some(label.trim_end()), digest.trim_start(), None)
        } else if let Some((digest, rest)) = line.split_once([' ', '\t']) {
            // GNU text mode uses exactly one space after the separator.
            // Any additional spaces can be part of the file name.
            let name = rest.strip_prefix(' ').unwrap_or(rest);
            (None, digest, Some(name.strip_prefix('*').unwrap_or(name)))
        } else {
            (None, line, None)
        };
        if !(8..=256).contains(&digest.len())
            || !digest.len().is_multiple_of(2)
            || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            || file.is_some_and(str::is_empty)
        {
            return None;
        }
        Some(Self {
            algorithm,
            digest,
            file,
        })
    }

    fn compare(&self, algorithm: &str, hash: &str, path: &str) -> Option<&'static str> {
        match self.algorithm {
            Some(label) if !algorithm_key(label).eq(algorithm_key(algorithm)) => return None,
            None if self.digest.len() != hash.len() => return None,
            _ => {}
        }
        if !self.digest.eq_ignore_ascii_case(hash) {
            return Some("不一致");
        }
        if let Some(name) = self.file {
            let (expected, actual) = (basename(name), basename(path));
            if !expected.eq_ignore_ascii_case(actual)
                && expected.to_lowercase() != actual.to_lowercase()
            {
                return Some("值一致，文件名不同");
            }
        }
        Some("一致")
    }
}

fn files(receipt: &Value) -> &[Value] {
    receipt["checksums"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(receipt))
}

pub(super) fn count(receipt: &Value) -> usize {
    files(receipt).len()
}

fn each_hash(entry: &Value, mut add: impl FnMut(&str, &str)) {
    if let Some(hashes) = entry["hashes"].as_object() {
        for (algorithm, hash) in hashes {
            if let Some(hash) = hash.as_str() {
                add(algorithm, hash);
            }
        }
    } else {
        // The original single-file and default algorithm response is flat.
        for (algorithm, key) in [
            ("CRC32", "crc32"),
            ("MD5", "md5"),
            ("SHA1", "sha1"),
            ("SHA256", "sha256"),
        ] {
            if let Some(hash) = entry[key].as_str() {
                add(algorithm, hash);
            }
        }
    }
}

/// Keep the same simple text layout as the previous checksum tool. Status
/// labels, the user's reference and task timings never enter the result.
pub(super) fn plain(receipt: &Value) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    for entry in files(receipt) {
        if !result.is_empty() {
            result.push_str("\r\n\r\n");
        }
        result.push_str(&caption(entry["path"].as_str().unwrap_or_default()));
        each_hash(entry, |algorithm, hash| {
            let _ = write!(result, "\r\n{algorithm}: {hash}");
        });
    }
    result
}

pub(super) struct Report {
    pub rows: Vec<(String, String)>,
    pub warning: Option<String>,
}

pub(super) fn report(receipt: &Value, input: &str) -> Report {
    let reference = Reference::parse(input);
    let mut rows = Vec::new();
    let mut compared = false;
    for entry in files(receipt) {
        let path = entry["path"].as_str().unwrap_or_default();
        let shown = caption(path);
        each_hash(entry, |algorithm, hash| {
            let result = reference
                .as_ref()
                .and_then(|r| r.compare(algorithm, hash, path));
            compared |= result.is_some();
            let label = match result {
                Some(result) => format!("{algorithm}    {result}    {shown}"),
                None => format!("{algorithm}    {shown}"),
            };
            rows.push((label, hash.to_owned()));
        });
    }
    let warning = match reference {
        _ if input.trim().is_empty() || compared || rows.is_empty() => None,
        None => Some("请输入一个完整校验值，或粘贴校验清单中的一行。".into()),
        Some(Reference {
            algorithm: Some(name),
            ..
        }) => Some(format!("本次没有计算 {name}，请核对算法后重新计算。")),
        Some(_) => Some("本次结果没有此长度的校验值，请检查所选算法。".into()),
    };
    Report { rows, warning }
}

#[cfg(test)]
mod tests {
    use super::{Reference, count, plain, report};
    use serde_json::json;

    #[test]
    fn copied_report_is_grouped_by_input_and_does_not_include_task_labels() {
        let data = json!({"checksums":[{"path":"中文.txt","hashes":{"CRC32":"eeef0905","MD5":"abcd"}},{"path":"b","sha256":"1234"}]});
        assert_eq!(count(&data), 2);
        assert_eq!(
            plain(&data),
            "中文.txt\r\nCRC32: eeef0905\r\nMD5: abcd\r\n\r\nb\r\nSHA256: 1234"
        );
        assert!(plain(&json!({"checksums":[]})).is_empty());
    }

    #[test]
    fn plain_labeled_gnu_and_bsd_lines_support_spaces_and_non_ascii_names() {
        let hash = "1a".repeat(32);
        for line in [
            hash.to_uppercase(),
            format!("SHA-256: {hash}"),
            format!("sha256 \t: {hash}"),
            format!("{hash}  新 项目.zip\r\n"),
            format!(r"{hash} *资料\新 项目.zip"),
            format!("{hash}\t*新 项目.ZIP"),
            format!("SHA256 (新 项目.zip) = {hash}"),
        ] {
            let r = Reference::parse(&line).unwrap();
            assert_eq!(
                r.compare("SHA256", &hash, "C:/资料/新 项目.zip"),
                Some("一致"),
                "{line}"
            );
        }
    }

    #[test]
    fn gnu_file_name_keeps_visible_and_nonbreaking_spacing() {
        let padded = Reference::parse("AABBCD01   周报").unwrap();
        assert_eq!(padded.compare("CRC32", "aabbcd01", " 周报"), Some("一致"));
        assert_eq!(
            padded.compare("CRC32", "aabbcd01", "周报"),
            Some("值一致，文件名不同")
        );
        for space in ['\u{3000}', '\u{a0}'] {
            let line = format!("\t AABBCD01 *周报{space}\r\n");
            let reference = Reference::parse(&line).unwrap();
            assert_eq!(
                reference.compare("CRC32", "aabbcd01", &format!("C:/数据/周报{space}")),
                Some("一致")
            );
            assert_eq!(
                reference.compare("CRC32", "aabbcd01", "C:/数据/周报"),
                Some("值一致，文件名不同")
            );
        }
    }

    #[test]
    fn checks_file_name_and_digest_independently() {
        for (line, expected) in [
            ("AABBCD01  *hello.txt", "一致"),
            ("AABBCD01  相同内容.txt", "值一致，文件名不同"),
            ("CRC32 (a.txt) = AABBCD01", "值一致，文件名不同"),
            ("aabbcd02", "不一致"),
            ("CRC32 (aabbcd01) = 00000000", "不一致"),
            ("CRC32 (aabbcd01) = wrong) = 00000000", "不一致"),
        ] {
            assert_eq!(
                Reference::parse(line)
                    .unwrap()
                    .compare("CRC32", "aabbcd01", "hello.txt"),
                Some(expected),
                "{line}"
            );
        }
        let line = Reference::parse("CRC32 (Ä (1).txt) = AABBCD01").unwrap();
        assert_eq!(line.compare("CRC32", "aabbcd01", "ä (1).txt"), Some("一致"));
    }

    #[test]
    fn unrelated_algorithm_or_length_never_reuses_a_matching_hex_substring() {
        let hash = "ba".repeat(32);
        let result = json!({"path":"a.zip","hashes":{"SHA256":hash, "CRC32":"aabbcd01"}});
        for input in [
            "MD5: AABBCD01".into(),
            format!("SHA3-256: {hash}"),
            format!("SHA-512 (a.zip) = {hash}"),
            "aa".repeat(20),
        ] {
            let rendered = report(&result, &input);
            assert!(rendered.warning.is_some(), "{input}");
            assert!(rendered.rows.iter().all(|(name, _)| !name.contains("一致")));
        }
        let selected = report(&result, &format!("sha-256: {hash}"));
        assert!(selected.warning.is_none());
        assert!(
            selected
                .rows
                .contains(&("SHA256    一致    a.zip".into(), hash))
        );
        assert!(
            selected
                .rows
                .contains(&("CRC32    a.zip".into(), "aabbcd01".into()))
        );
    }

    #[test]
    fn only_a_complete_single_line_is_a_reference() {
        for input in [
            "abcdefg",
            "aabbcc",
            "123456789",
            "garbage 00000000",
            "00000000 *",
            "CRC32 () = 00000000",
            "CRC32 00000000",
            "CRC32: 00000000 extras",
            "CRC32 (00000000) = wrong",
            "CRC32 (a)\r\n = 00000000",
            "00000000\r\n00000000",
            "00000000 a.txt\n00000000 b.txt",
            "00000000\0garbage",
            "0x00000000",
            "no:label:00000000",
        ] {
            assert!(Reference::parse(input).is_none(), "{input:?}");
            let view = report(&json!({"crc32":"00000000"}), input);
            assert!(view.warning.is_some());
            assert_eq!(view.rows[0].1, "00000000");
            assert!(!view.rows[0].0.contains("一致"));
        }
        assert!(Reference::parse(&"aa".repeat(129)).is_none());
    }

    #[test]
    fn flat_files_and_ordered_batches_keep_exact_copyable_values() {
        let legacy = json!({"path":"one","crc32":"00000000","md5":"ab","sha1":"cd","sha256":"ef"});
        let batch = json!({"checksums":[legacy,{"path":"two", "hashes":{"CRC32":"ffffffff"}}]});
        let view = report(&batch, "CRC32: 00000000");
        assert_eq!(view.rows.len(), 5);
        assert_eq!(
            view.rows[0],
            ("CRC32    一致    one".into(), "00000000".into())
        );
        assert_eq!(
            view.rows[4],
            ("CRC32    不一致    two".into(), "ffffffff".into())
        );
        assert!(view.warning.is_none());
        assert!(report(&json!({"checksums":[]}), "").rows.is_empty());
        let plain = report(&legacy, "  ");
        assert!(plain.warning.is_none());
        assert_eq!(plain.rows[0].0, "CRC32    one");
    }
}
