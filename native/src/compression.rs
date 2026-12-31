//! Creation policy shared by the sheet and the background planner.
//! Do not persist a plan or attach credentials to previews or receipts.
pub mod names;
mod output;
use crate::dispatch::{Ticket, request};
use qzip_core::engine::EngineOptions;
pub use output::{adjust_extension, check_directory, format_from_name, split_destination};
use std::{collections::HashSet, path::Path};

pub const FORMATS: &[(&str, &str)] = &[
    ("zip", ".zip"),
    ("7z", ".7z"),
    ("zipx", ".zipx"),
    ("tar", ".tar"),
    ("tgz", ".tar.gz"),
    ("tbz2", ".tar.bz2"),
    ("txz", ".tar.xz"),
    ("tzst", ".tar.zst"),
    ("gzip", ".gz"),
    ("bzip2", ".bz2"),
    ("xz", ".xz"),
    ("zstd", ".zst"),
    ("brotli", ".br"),
    ("lz4", ".lz4"),
    ("lz5", ".lz5"),
    ("lizard", ".liz"),
    ("wim", ".wim"),
    ("sfx", ".exe"),
    ("iso", ".iso"),
    ("lzh", ".lzh"),
];
pub fn extension(format: &str) -> &'static str {
    FORMATS
        .iter()
        .find(|(f, _)| *f == format)
        .map(|(_, ext)| *ext)
        .unwrap_or("")
}
/// Keep the complete source name, including every original extension. The
/// same rule is used for a single source and for each separate output.
fn output_name(input: &str, format: &str) -> String {
    let base = Path::new(input)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archive");
    format!("{base}{}", extension(format))
}

/// Purely lexical suggestion. The background output planner still validates
/// the actual paths, source overlap, collisions and supported formats.
pub fn suggested_base(sources: &[String]) -> Option<(String, String)> {
    let source = Path::new(sources.first()?);
    let mut parent = source.parent()?;
    let base = if sources.len() == 1 {
        source.file_name()?.to_str()?
    } else {
        fn key(p: &Path) -> String {
            p.to_string_lossy()
                .trim_end_matches(['/', '\\'])
                .replace('/', "\\")
                .to_lowercase()
        }
        // A selected ancestor may occur in any position. Never prefill a
        // location inside it, even for separate compression.
        let selected: HashSet<_> = sources.iter().skip(1).map(|s| key(Path::new(s))).collect();
        for folder in parent.ancestors() {
            if selected.contains(&key(folder)) {
                parent = folder.parent()?;
            }
        }
        parent
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archive")
    };
    if output::transient(parent) {
        let name = if sources.len() == 1 { base } else { "archive" };
        return Some((String::new(), name.to_owned()));
    }
    Some((parent.to_str()?.to_owned(), base.to_owned()))
}
pub fn single(f: &str) -> bool {
    matches!(
        f,
        "gzip" | "bzip2" | "xz" | "zstd" | "brotli" | "lz4" | "lz5" | "lizard"
    )
}
pub fn volumes(f: &str) -> bool {
    !matches!(
        f,
        "tgz"
            | "tbz2"
            | "txz"
            | "tzst"
            | "iso"
            | "lzh"
            | "zstd"
            | "brotli"
            | "lz4"
            | "lz5"
            | "lizard"
    )
}
pub fn seven(f: &str) -> bool {
    matches!(f, "7z" | "sfx")
}
pub fn times(f: &str) -> bool {
    seven(f) || f == "zip"
}
pub fn threads(f: &str) -> bool {
    !matches!(f, "iso" | "lzh" | "zipx")
}
pub fn algorithms(f: &str) -> &'static [&'static str] {
    match f {
        "zip" => &["AES256", "AES192", "AES128", "ZipCrypto"],
        "zipx" => &["AES256", "AES192", "AES128"],
        "7z" | "sfx" => &["AES256"],
        _ => &[],
    }
}
pub fn methods(f: &str) -> &'static [&'static str] {
    match f {
        "zip" => &[
            "",
            "Deflate",
            "Deflate64",
            "ZSTD",
            "Store",
            "BZip2",
            "LZMA",
            "PPMd",
        ],
        "7z" => &[
            "", "LZMA2", "LZMA", "ZSTD", "Brotli", "LZ4", "LZ5", "Lizard", "Kanzi", "PPMd",
            "BZip2", "Copy",
        ],
        "sfx" => &["", "LZMA2", "LZMA", "PPMd", "BZip2", "Copy"],
        "zipx" => &["", "XZ", "Store"],
        _ => &[""],
    }
}
pub fn levels(f: &str, m: &str) -> &'static [u8] {
    if matches!(f, "iso" | "tar") {
        return &[];
    }
    if f == "lzh" {
        return &[0, 5];
    }
    match if m.is_empty() { f } else { m } {
        "Lizard" | "lizard" => &[10, 19, 29, 49],
        "LZ4" | "lz4" => &[1, 5, 9, 12],
        "LZ5" | "lz5" => &[1, 5, 9, 15],
        "Brotli" | "brotli" => &[0, 1, 5, 9, 11],
        _ => &[0, 1, 5, 9],
    }
}
pub fn word(f: &str, m: &str) -> Option<(u32, u32)> {
    if !times(f) {
        return None;
    }
    match m {
        "" if seven(f) => Some((5, 273)),
        "" | "Deflate" if f == "zip" => Some((3, 258)),
        "Deflate64" => Some((3, 257)),
        "LZMA" | "LZMA2" => Some((5, 273)),
        "PPMd" => Some((2, if f == "zip" { 16 } else { 32 })),
        _ => None,
    }
}
pub fn select_level(f: &str, m: &str, level: Option<u8>, old_profile: bool) -> Option<u8> {
    let values = levels(f, m);
    if old_profile && level == Some(9) {
        return values.last().copied();
    }
    level
        .filter(|v| values.contains(v))
        .or_else(|| values.iter().copied().find(|v| *v == 5))
        .or_else(|| values.first().copied())
}
pub fn reconcile(f: &str, m: &str, l: u8, level_changed: bool) -> (String, u8) {
    let store = match f {
        "7z" | "sfx" => "Copy",
        "zip" | "zipx" => "Store",
        _ => return (m.into(), l),
    };
    if level_changed {
        if l == 0 {
            return (store.into(), 0);
        }
        if m == store {
            return (String::new(), l);
        }
    } else {
        if m == store {
            return (store.into(), 0);
        }
        if l == 0 {
            return (m.into(), 5);
        }
    }
    (m.into(), l)
}
pub fn number(value: &str, name: &str, min: u64, max: u64) -> Result<Option<u64>, String> {
    let text = value.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match text.parse::<u64>() {
        Ok(n) if (min..=max).contains(&n) => Ok(Some(n)),
        _ => Err(format!("请为{name}输入 {min} 到 {max} 之间的整数。")),
    }
}

pub struct Draft {
    pub sources: Vec<String>,
    pub aliases: Vec<String>,
    pub format: String,
    pub directory: String,
    pub filename: String,
    pub separate: bool,
    pub verify: bool,
    pub options: EngineOptions,
}
pub struct Plan {
    pub tasks: Vec<Ticket>,
    pub review: bool,
}
impl Draft {
    pub fn plan(mut self) -> Result<Plan, String> {
        if self.sources.is_empty() {
            return Err("请选择文件或文件夹。".into());
        }
        if extension(&self.format).is_empty() {
            return Err("请选择支持的格式。".into());
        }
        if self.options.password.is_some() && algorithms(&self.format).is_empty() {
            return Err("此格式不支持加密，请改用支持加密的格式或清空密码。".into());
        }
        if single(&self.format)
            && (!self.separate && self.sources.len() != 1
                || self.sources.iter().any(|s| !Path::new(s).is_file()))
        {
            return Err("此格式每次只能压缩一个文件。可以分别压缩多个文件，或改用 ZIP。".into());
        }
        check_directory(&self.directory, &self.sources)?;
        let directory = Path::new(&self.directory);
        if !self.separate {
            if self.filename.contains(['/', '\\'])
                || !names::valid(&self.filename)
                || !names::valid(&adjust_extension(&self.filename, &self.format))
            {
                return Err("压缩包文件名无效。".into());
            }
            self.options.input_aliases = names::plan(&self.sources, self.aliases, &self.format)?;
        } else {
            self.options.input_aliases.clear();
        }
        let make = |name: &str| directory.join(name).to_string_lossy().into_owned();
        let paths: Vec<String> = if self.separate {
            self.sources
                .iter()
                .map(|s| make(&output_name(s, &self.format)))
                .collect()
        } else {
            vec![make(&adjust_extension(&self.filename, &self.format))]
        };
        let sources = if self.separate {
            self.sources.into_iter().map(|s| vec![s]).collect()
        } else {
            vec![self.sources]
        };
        let planned = qing_desktop::plan_compression_outputs(
            paths.clone(),
            self.format.clone(),
            self.options.volume_bytes,
            sources.clone(),
        )?;
        if planned.len() != paths.len() {
            return Err("引擎返回的输出数量与请求不符。".into());
        }
        // Separate mode derives each output name and hides the filename
        // field, even on a retry with only one unpublished source left.
        let review = self.separate
            || paths != planned
            || planned.len() > 1
            || self.options.volume_bytes.is_some();
        let tasks = planned
            .into_iter()
            .zip(sources)
            .map(|(output, inputs)| {
                let mut req = request("create", &output);
                req.inputs = inputs;
                req.options = self.options.clone();
                req.format = self.format.clone();
                Ticket {
                    request: req,
                    verify_created: self.verify,
                    ..Default::default()
                }
            })
            .collect();
        Ok(Plan { tasks, review })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switches_never_leave_store_at_a_compressing_level() {
        for f in ["zip", "7z", "zipx", "sfx"] {
            let (store, l) = reconcile(f, "", 0, true);
            assert_eq!(l, 0);
            assert_eq!(reconcile(f, &store, 5, true), (String::new(), 5));
            assert_eq!(reconcile(f, &store, 5, false), (store, 0));
        }
        assert_eq!(select_level("lz5", "", Some(9), true), Some(15));
        assert_eq!(select_level("lizard", "", Some(0), true), Some(10));
        assert_eq!(word("zip", "PPMd"), Some((2, 16)));
    }
    #[test]
    fn filenames_preserve_base_and_compound_extensions() {
        assert_eq!(adjust_extension("项目.tar.gz", "txz"), "项目.tar.xz");
        assert_eq!(adjust_extension("工作.ZIP", "zip"), "工作.ZIP");
        assert_eq!(output_name("文件.txt", "gzip"), "文件.txt.gz");
        assert_eq!(FORMATS.len(), 20);
    }
    #[cfg(windows)]
    #[test]
    fn output_defaults_use_complete_names_and_leave_selected_ancestors() {
        let suggest = |items: &[&str]| {
            suggested_base(&items.iter().map(|p| p.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(suggest(&[]), None);
        assert_eq!(suggest(&[r"D:\"]), None);
        assert_eq!(suggest(&[r"\\server\share\"]), None);
        assert_eq!(
            suggest(&[r"D:\工作\文稿.v2.txt"]),
            Some((r"D:\工作".into(), "文稿.v2.txt".into()))
        );
        assert_eq!(
            suggest(&[r"D:\工作\日志", r"D:\工作\旧稿"]),
            Some((r"D:\工作".into(), "工作".into()))
        );
        assert_eq!(
            suggest(&[r"D:\abc\包\日志\新稿", r"d:/ABC/包/", r"d:\ABC\包\日志"]),
            Some((r"D:\abc".into(), "abc".into()))
        );
        assert_eq!(
            suggest(&[r"D:\abc\同名", r"d:\ABC"]),
            Some((r"D:\".into(), "archive".into()))
        );
        assert_eq!(suggest(&[r"D:\abc", r"d:\"]), None);
        assert_eq!(output_name("项目.zip", "zip"), "项目.zip.zip");
        assert_eq!(output_name("项目.v1", "tgz"), "项目.v1.tar.gz");
        assert_eq!(output_name("说明.txt", "zip"), "说明.txt.zip");
    }
    #[test]
    fn shell_exports_never_become_output_folders() {
        let stage = r"D:\Temp\qing-zip-drag-0123456789abCDef0123456789abCDef";
        let mut items = vec![format!(r"{stage}\报告.txt")];
        assert_eq!(
            suggested_base(&items),
            Some((String::new(), "报告.txt".into()))
        );
        assert!(check_directory("", &items).is_err());
        assert!(check_directory(stage, &items).is_err());
        let child = format!(r"{stage}\资料");
        assert!(check_directory(&child.to_uppercase(), &[]).is_err());
        items.push(format!(r"{child}\首页.txt"));
        assert_eq!(
            suggested_base(&items),
            Some((String::new(), "archive".into()))
        );
        assert!(check_directory(r"D:\文档", &items).is_ok());
        for safe in [
            r"D:\Temp",
            r"D:\qing-zip-drag-notes",
            r"C:\temp\qing-zip-drag-0123456789abcdef0123456789abcdef备份",
        ] {
            assert!(check_directory(safe, &items).is_ok());
        }
    }

    #[test]
    fn bounds_checked_before_scaling() {
        assert!(number("18446744073709551615", "分卷", 1, u64::MAX >> 20).is_err());
        assert!(number("-1", "字典", 1, 256).is_err());
        assert_eq!(number("", "分卷", 1, 100).unwrap(), None);
    }
}
