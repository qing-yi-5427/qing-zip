//! Lexical rules for a user-edited destination. This layer never creates or
//! probes a directory. The engine still authorizes every final output.
use super::{FORMATS, extension, names};
use std::path::Path;

/// These directories are owned by a ShellDragDirectory and removed on drop,
/// even if another window has since created a new file under them. Recognise
/// only the exact private-stage name, including the 16-byte random suffix.
/// A shell handoff can cross process-specific TEMP directories.
pub(super) fn transient(directory: &Path) -> bool {
    directory.iter().filter_map(|s| s.to_str()).any(|leaf| {
        let Some((kind, nonce)) = leaf.rsplit_once('-') else {
            return false;
        };
        nonce.len() == 32
            && nonce.bytes().all(|b| b.is_ascii_hexdigit())
            && [
                "qing-zip-drag",
                "qing-zip-member",
                "qing-zip-archive-export",
                "qing-zip-archive-add",
            ]
            .iter()
            .any(|key| kind.eq_ignore_ascii_case(key))
    })
}

/// A single decision for the form (focus the offending field) and the job
/// planner (cover imported plans and retries as well).
pub fn check_directory(directory: &str, sources: &[String]) -> Result<(), &'static str> {
    let path = Path::new(directory);
    if transient(path)
        || directory.is_empty()
            && sources
                .first()
                .is_some_and(|s| Path::new(s).parent().is_some_and(transient))
    {
        return Err("请先选择保存位置，临时文件夹会在使用后清理。");
    }
    if !path.is_absolute() {
        return Err("请选择完整的保存目录。");
    }
    Ok(())
}

const ALTERNATES: &[(&str, &str)] = &[
    ("tgz", ".tgz"),
    ("tbz2", ".tbz2"),
    ("tbz2", ".tbz"),
    ("txz", ".txz"),
    ("tzst", ".tzst"),
    ("tzst", ".tar.zstd"),
    ("gzip", ".gzip"),
    ("zstd", ".zstd"),
    ("brotli", ".brotli"),
    ("lizard", ".lizard"),
];

fn suffix(file: &str) -> Option<(&'static str, &'static str)> {
    let leaf = file.rsplit(['/', '\\']).next()?;
    FORMATS
        .iter()
        .chain(ALTERNATES)
        .copied()
        .filter(|(_, ext)| {
            leaf.len() > ext.len()
                && leaf
                    .get(leaf.len() - ext.len()..)
                    .is_some_and(|tail| tail.eq_ignore_ascii_case(ext))
        })
        .max_by_key(|(_, ext)| ext.len())
}

pub fn format_from_name(file: &str) -> Option<&'static str> {
    suffix(unquote(file)).map(|(format, _)| format)
}

/// An existing equivalent extension is intentionally retained, including
/// casing. A compound extension is replaced as a unit.
pub fn adjust_extension(file: &str, format: &str) -> String {
    let file = unquote(file);
    let ext = extension(format);
    if file.is_empty() || ext.is_empty() || file.ends_with(['/', '\\']) {
        return file.to_owned();
    }
    let base = match suffix(file) {
        Some((existing, _)) if existing == format => return file.to_owned(),
        Some((_, old)) => &file[..file.len() - old.len()],
        None => file,
    };
    format!("{base}{ext}")
}

fn unquote(input: &str) -> &str {
    input
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(input)
}

pub fn split_destination(input: &str) -> Result<(Option<&str>, &str), &'static str> {
    let input = unquote(input);
    let (directory, name) = if input.contains(['/', '\\']) {
        let path = Path::new(input);
        if !path.is_absolute() {
            return Err("请填写完整的保存路径，或只输入文件名。");
        }
        let parent = path
            .parent()
            .and_then(Path::to_str)
            .ok_or("请选择完整的保存目录。")?;
        let name = input.rsplit(['/', '\\']).next().unwrap_or_default();
        (Some(parent), name)
    } else {
        (None, input)
    };
    if !names::valid(name) {
        return Err("压缩包文件名无效。");
    }
    Ok((directory, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_supported_extensions_map_to_the_writer() {
        for (writer, ext) in FORMATS.iter().chain(ALTERNATES) {
            let name = format!("归档.2026{}", ext.to_ascii_uppercase());
            assert_eq!(format_from_name(&name), Some(*writer), "{name}");
            assert_eq!(adjust_extension(&name, writer), name);
            let target = if *writer == "zip" { "7z" } else { "zip" };
            assert_eq!(
                adjust_extension(&name, target),
                format!("归档.2026{}", extension(target))
            );
        }
        assert_eq!(adjust_extension("work.tar.zstd", "txz"), "work.tar.xz");
        assert_eq!(adjust_extension("archive.zip.zip", "7z"), "archive.zip.7z");
        assert_eq!(adjust_extension("notes.txt", "tgz"), "notes.txt.tar.gz");
        assert_eq!(adjust_extension(".zip", "zip"), ".zip.zip");
        assert_eq!(format_from_name("中文📦"), None);
        assert_eq!(format_from_name(r"C:\dir.tar.gz\memo"), None);
    }

    #[test]
    fn pasted_full_path_preserves_drive_and_non_ascii_name() {
        assert_eq!(
            split_destination(r#""C:\文档\甲 乙.tar.gz""#),
            Ok((Some(r"C:\文档"), "甲 乙.tar.gz"))
        );
        assert_eq!(split_destination(r"C:\a.7z"), Ok((Some(r"C:\"), "a.7z")));
        assert_eq!(split_destination("报告.v2"), Ok((None, "报告.v2")));
        assert_eq!(format_from_name(r#""C:\a.TAR.GZ""#), Some("tgz"));
    }

    #[test]
    fn do_not_repair_invalid_paths_or_silently_drop_spaces() {
        for file in [
            "",
            " ",
            ".",
            "..",
            "x.",
            "x.zip ",
            "a?",
            "bad:part",
            r#"a"b"#,
            "COM3.zip",
            "aux.7z",
            r"C:\folder\",
            "here/name.zip",
            r"C:input\file.zip",
        ] {
            assert!(split_destination(file).is_err(), "{file:?}");
        }
    }
}
