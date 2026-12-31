//! User-entered names and locations. No filesystem access on the GUI thread.
use qing_zip::compression::{check_directory, split_destination};
use std::path::Path;

pub(super) fn stem_end(leaf: &str) -> usize {
    leaf.to_ascii_lowercase()
        .rfind(".tar.")
        .filter(|&i| !leaf[i + 5..].contains('.'))
        .or_else(|| leaf.rfind('.'))
        .filter(|&i| i > 0)
        .unwrap_or(leaf.len())
}

pub(super) fn suggested(path: &str) -> Option<(String, String)> {
    let file = Path::new(path);
    let parent = file.parent()?.to_str()?;
    check_directory(parent, &[]).ok()?;
    let leaf = file.file_name()?.to_str()?;
    let split = stem_end(leaf);
    let name = format!("{} - 副本{}", &leaf[..split], &leaf[split..]);
    if name.encode_utf16().count() > 255 {
        return None;
    }
    Some((parent.to_owned(), name))
}

type FieldError = (&'static str, &'static str);

/// The same pasted full filename convention as the new archive sheet, but
/// the chosen extension never causes any data conversion when copying.
pub(super) fn destination(directory: &str, input: &str) -> Result<String, FieldError> {
    let (parent, name) =
        split_destination(input).map_err(|_| ("filename", "请检查文件名或填写完整的目标路径。"))?;
    let address = directory
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(directory);
    let folder = parent.unwrap_or(address);
    let key = if parent.is_some() {
        "filename"
    } else {
        "directory"
    };
    if folder.is_empty() || folder.contains('"') || folder.ends_with([' ', '.']) {
        return Err((key, "请选择保存位置，或拖入一个文件夹。"));
    }
    check_directory(folder, &[]).map_err(|msg| (key, msg))?;
    Ok(Path::new(folder).join(name).to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_keep_compound_extensions_without_exposing_transient_folders() {
        let proposal = suggested(r"D:\文档\备份.TAR.GZ").unwrap();
        assert_eq!(proposal.0, r"D:\文档");
        assert_eq!(proposal.1, "备份 - 副本.TAR.GZ");
        assert_eq!(&proposal.1[..stem_end(&proposal.1)], "备份 - 副本");
        assert_eq!(suggested(r"D:\.example").unwrap().1, ".example - 副本");
        assert_eq!(
            suggested(r"D:\package.v2.zip").unwrap().1,
            "package.v2 - 副本.zip"
        );
        assert_eq!(
            suggested(r"D:\qing-zip-member-0123456789abcdef0123456789abcdef\内层.zip"),
            None
        );
        assert_eq!(suggested(&format!(r"D:\{}.zip", "卷".repeat(250))), None);
    }

    #[test]
    fn full_names_override_the_folder_but_cannot_escape_validation() {
        assert_eq!(
            destination(r#""D:\team folder""#, "交接.7z").unwrap(),
            r"D:\team folder\交接.7z"
        );
        assert_eq!(
            destination(r"C:\not used", r#""D:\team folder\交接.7z""#).unwrap(),
            r"D:\team folder\交接.7z"
        );
        assert_eq!(destination("", "文件").unwrap_err().0, "directory");
        assert_eq!(
            destination(
                r"D:\qing-zip-drag-0123456789abcdef0123456789abcdef",
                "a.zip"
            )
            .unwrap_err()
            .0,
            "directory"
        );
        for name in [
            "",
            r"..\b.zip",
            r"C:relative.zip",
            r"C:\trailing. ",
            r"C:\a.zip.",
            r"C:\qing-zip-drag-0123456789abcdef0123456789abcdef\包.zip",
        ] {
            assert_eq!(destination(r"D:\folder", name).unwrap_err().0, "filename");
        }
    }
}
