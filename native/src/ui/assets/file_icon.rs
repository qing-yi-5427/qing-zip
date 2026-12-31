//! One pre-rendered texture per file family, theme and optical size.
//! Never look up shell icons or decode archive contents to paint a row.
use super::super::Palette;
use gpui::{prelude::*, *};
use qing_desktop::associations::ArchiveIcon;
use std::sync::{Arc, OnceLock};

mod kind;
use kind::Kind;

const COUNT: usize = Kind::ALL.len() * 4;
static PNGS: [&[u8]; COUNT] = include!(concat!(env!("OUT_DIR"), "/file-art.rs"));
static CACHE: [OnceLock<Arc<RenderImage>>; COUNT] = [const { OnceLock::new() }; COUNT];

pub fn file_icon(name: &str, folder: bool, size: f32, t: Palette, cx: &App) -> Img {
    let family = classify(name, folder);
    let index = (family as usize) * 4 + usize::from(t.dark) * 2 + usize::from(size >= 30.);
    let data = CACHE[index].get_or_init(|| {
        Image::from_bytes(ImageFormat::Png, PNGS[index].to_vec())
            .to_image_data(cx.svg_renderer())
            .expect("build-time file artwork")
    });
    img(data.clone()).size(px(size)).flex_none()
}

// Never allocate a String for a member or consult the Windows shell on
// scroll. Fail closed for unrecognized or non-ASCII suffixes.
fn suffix<'a>(tail: &str, scratch: &'a mut [u8; 12]) -> Option<&'a str> {
    let bytes = scratch.get_mut(..tail.len())?;
    if !tail.is_ascii() {
        return None;
    }
    bytes.copy_from_slice(tail.as_bytes());
    bytes.make_ascii_lowercase();
    std::str::from_utf8(bytes).ok()
}

fn archive_mark(ext: &str) -> Option<Kind> {
    Some(match ArchiveIcon::specific(ext)? {
        ArchiveIcon::Zip => Kind::Zip,
        ArchiveIcon::SevenZip => Kind::SevenZip,
        ArchiveIcon::Rar => Kind::Rar,
        ArchiveIcon::Tar => Kind::Tar,
        ArchiveIcon::Archive => Kind::Archive,
    })
}

fn classify(name: &str, folder: bool) -> Kind {
    if folder {
        return Kind::Folder;
    }
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let parts = name.rsplit_once('.');
    let tail = parts.map_or(name, |(_, ext)| ext);
    let mut lower = [0; 12];
    let Some(ext) = suffix(tail, &mut lower) else {
        return Kind::Blank;
    };
    let Some((stem, _)) = parts else {
        return match ext {
            "readme" | "license" | "licence" | "changelog" | "authors" | "notice" => Kind::Text,
            "makefile" | "dockerfile" => Kind::Code,
            _ => Kind::Blank,
        };
    };
    if let Some(kind) = archive_mark(ext) {
        return kind;
    }
    match ext {
        // Only an explicit inner suffix identifies a compressed tarball.
        "gz" | "gzip" | "bz2" | "bzip2" | "xz" | "lzma" | "zst" | "zstd" | "lz4" | "lz" | "z"
        | "br" | "brotli" => {
            if stem
                .get(stem.len().saturating_sub(4)..)
                .is_some_and(|end| end.eq_ignore_ascii_case(".tar"))
            {
                Kind::Tar
            } else {
                Kind::Archive
            }
        }
        // Treat several common volume conventions as visual hints only.
        _ if matches!(ext.as_bytes(), [b'z', b'0'..=b'9', b'0'..=b'9']) => Kind::Zip,
        _ if matches!(ext.as_bytes(), [b'r', b'0'..=b'9', b'0'..=b'9']) => Kind::Rar,
        _ if (3..=6).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_digit()) => stem
            .rsplit_once('.')
            .and_then(|(_, part)| suffix(part, &mut [0; 12]).and_then(archive_mark))
            .unwrap_or(if ext == "001" {
                Kind::Archive
            } else {
                Kind::Blank
            }),
        "tpz" | "cab" | "arj" | "lzh" | "lha" | "cpio" | "wim" | "esd" | "apk" | "jar" | "war"
        | "deb" | "rpm" | "xar" | "egg" | "alz" | "ace" | "lz5" | "liz" | "lizard" | "asar"
        | "aes" | "uu" | "uue" | "xxe" | "pma" | "zpaq" | "daa" | "isz" => Kind::Archive,
        "txt" | "md" | "markdown" | "rst" | "nfo" | "log" | "srt" | "ass" | "vtt" | "readme"
        | "license" | "licence" | "changelog" | "authors" | "notice" => Kind::Text,
        "docx" | "docm" | "doc" | "odt" | "rtf" | "wps" | "epub" => Kind::Document,
        "xlsx" | "xlsm" | "xls" | "csv" | "tsv" | "ods" | "et" => Kind::Sheet,
        "ppt" | "pptx" | "pps" | "ppsx" | "odp" | "dps" => Kind::Slide,
        "pdf" => Kind::Pdf,
        "jpg" | "jpeg" | "jfif" | "gif" | "webp" | "png" | "bmp" | "svg" | "ico" | "tif"
        | "tiff" | "avif" | "heic" | "heif" | "psd" | "raw" => Kind::Image,
        "mp3" | "aac" | "wav" | "flac" | "ape" | "ogg" | "opus" | "m4a" | "wma" | "aiff"
        | "mid" | "midi" => Kind::Music,
        "mkv" | "mp4" | "avi" | "mov" | "rmvb" | "webm" | "mpeg" | "mpg" | "m4v" | "flv"
        | "wmv" | "m2ts" => Kind::Video,
        "js" | "jsx" | "tsx" | "ts" | "rs" | "py" | "cpp" | "c" | "h" | "hpp" | "cs" | "java"
        | "kt" | "html" | "htm" | "css" | "json" | "xml" | "go" | "sql" | "lua" | "rb" | "php"
        | "sh" | "ps1" | "bat" | "cmd" | "vue" | "swift" | "dart" | "makefile" | "dockerfile" => {
            Kind::Code
        }
        "toml" | "ini" | "cfg" | "conf" | "yaml" | "yml" | "properties" | "gitignore"
        | "editorconfig" | "env" => Kind::Settings,
        "iso" | "img" | "vhd" | "vhdx" | "dmg" | "vmdk" | "vdi" | "romfs" | "ufs" | "ufs2"
        | "zealfs" => Kind::Disk,
        "exe" | "msi" | "msix" | "msixbundle" | "appx" | "dll" | "sys" | "wasm" => Kind::Program,
        _ => Kind::Blank,
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, PNGS, classify};

    #[test]
    fn extension_is_the_last_component_and_does_not_override_a_folder() {
        for (name, kind) in [
            ("dir.Txt/无后缀", Kind::Blank),
            (r"c:\示例.zip\abc.LOG", Kind::Text),
            ("说明.TxT", Kind::Text),
            ("说明.txt.exe", Kind::Program),
            ("README", Kind::Text),
            ("zip", Kind::Blank),
            (".gitignore", Kind::Settings),
            ("a.tar.Zst", Kind::Tar),
            ("a.tar.gz", Kind::Tar),
            ("资料.tar.gz.exe", Kind::Program),
            ("archive.zip.exe", Kind::Program),
            ("文案.RAR", Kind::Rar),
            ("项目.TbZ2", Kind::Tar),
            ("备份.ZiPx", Kind::Zip),
            ("文档.7z", Kind::SevenZip),
            ("work.7z.001", Kind::SevenZip),
            ("work.7Z.002", Kind::SevenZip),
            ("movie.Z11", Kind::Zip),
            ("movie.R25", Kind::Rar),
            ("work.ZIP.0002", Kind::Zip),
            ("sample.001", Kind::Archive),
            ("video.2024", Kind::Blank),
            ("🍃.gz", Kind::Archive),
            ("文档.压缩.gz", Kind::Archive),
            ("文件.版本.gz", Kind::Archive),
            ("账单.tAr.ZIP", Kind::Zip),
            ("目录.tar/data.gz", Kind::Archive),
            ("x.未知类型", Kind::Blank),
            ("x.JPG", Kind::Image),
            ("x.abcdefghijklmn", Kind::Blank),
            ("", Kind::Blank),
        ] {
            assert_eq!(classify(name, false), kind);
            assert_eq!(classify(name, true), Kind::Folder);
        }
    }

    #[test]
    fn every_association_has_an_icon_and_the_five_marks_remain_distinct() {
        for (ext, _) in qing_desktop::associations::settings::formats() {
            let kind = classify(&format!("归档{ext}"), false);
            assert!(
                matches!(
                    kind,
                    Kind::Zip
                        | Kind::SevenZip
                        | Kind::Rar
                        | Kind::Tar
                        | Kind::Archive
                        | Kind::Disk
                        | Kind::Program
                ),
                "{ext} classified as {kind:?}"
            );
        }
        let families = [
            Kind::Zip,
            Kind::SevenZip,
            Kind::Rar,
            Kind::Tar,
            Kind::Archive,
        ];
        for slot in 0..4 {
            for (i, a) in families.iter().enumerate() {
                for b in &families[..i] {
                    assert!(
                        PNGS[*a as usize * 4 + slot] != PNGS[*b as usize * 4 + slot],
                        "Artwork for {a:?} and {b:?} is indistinguishable"
                    );
                }
            }
        }
    }

    #[test]
    fn each_icon_has_two_optical_sizes_for_each_theme() {
        let (groups, incomplete) = PNGS.as_chunks::<4>();
        assert!(incomplete.is_empty(), "Incomplete icon family");
        for group in groups {
            for (i, bytes) in group.iter().enumerate() {
                assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
                let side = if i % 2 == 0 { 36_u32 } else { 176 };
                assert_eq!(bytes[16..20], side.to_be_bytes());
                assert_eq!(bytes[20..24], side.to_be_bytes());
            }
            assert!(group[0] != group[2], "List artwork missing a theme");
            assert!(group[1] != group[3], "Grid artwork missing a theme");
        }
    }
}
