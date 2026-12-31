use crate::associations;
use std::path::PathBuf;

// GPUI uses the Windows Runtime worker pool (MTA). rfd initializes STA
// and silently returns None on RPC_E_CHANGED_MODE. Construct and run the
// whole dialog on a fresh thread. Callers already wait off the UI thread.
pub(crate) fn dialog<T: Send>(show: impl FnOnce() -> T + Send) -> Result<T, String> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("qzip-file-dialog".into())
            .spawn_scoped(scope, show)
            .map_err(|e| format!("无法启动文件选择窗口：{e}"))?
            .join()
            .map_err(|_| "文件选择窗口异常退出，请重新选择。".to_owned())
    })
}

pub fn try_pick_location(from: Option<String>, archive: bool) -> Result<Option<String>, String> {
    selected_file(dialog(|| {
        let mut picker = rfd::FileDialog::new();
        if let Some(dir) = from.filter(|d| !d.is_empty()) {
            picker = picker.set_directory(dir);
        }
        if archive {
            picker
                .set_title("选择压缩包")
                .add_filter("压缩包", &associations::file_dialog_extensions())
                .add_filter("所有文件", &["*"])
                .pick_file()
        } else {
            picker.set_title("选择文件夹").pick_folder()
        }
    })?)
}

// The legacy service surface uses an empty selection for cancellation.
// Native callers also distinguish a cancelled picker from a path we cannot
// represent. Never manufacture a replacement character in a filesystem path.
fn selected_path(path: PathBuf) -> Result<String, String> {
    let message = "所选路径包含无法识别的字符，未使用本次选择。";
    let value = path.into_os_string().into_string().map_err(|_| message)?;
    if value.is_empty() || value.contains('"') || value.chars().any(char::is_control) {
        return Err(message.into());
    }
    Ok(value)
}

pub(crate) fn selected_file(path: Option<PathBuf>) -> Result<Option<String>, String> {
    path.map(selected_path).transpose()
}

pub(crate) fn selected_files(paths: Option<Vec<PathBuf>>) -> Result<Vec<String>, String> {
    paths
        .unwrap_or_default()
        .into_iter()
        .map(selected_path)
        .collect()
}

fn single(path: Option<PathBuf>) -> Result<String, String> {
    Ok(selected_file(path)?.unwrap_or_default())
}

pub fn try_pick_file() -> Result<String, String> {
    single(dialog(|| rfd::FileDialog::new().pick_file())?)
}

pub fn pick_files() -> Vec<String> {
    try_pick_files().unwrap_or_default()
}

pub fn try_pick_files() -> Result<Vec<String>, String> {
    let mut extensions = associations::file_dialog_extensions();
    extensions.push("r??");
    selected_files(dialog(|| {
        rfd::FileDialog::new()
            .set_title("打开压缩文件")
            .add_filter("归档/安装包", &extensions)
            .add_filter("所有文件", &["*"])
            .pick_files()
    })?)
}

pub fn pick_folder() -> String {
    try_pick_folder().unwrap_or_default()
}

pub fn try_pick_folder() -> Result<String, String> {
    single(dialog(|| {
        rfd::FileDialog::new().set_title("选择文件夹").pick_folder()
    })?)
}

pub fn pick_archive_save(format: String, suggestion: Option<String>) -> String {
    try_pick_archive_save(format, suggestion).unwrap_or_default()
}

pub fn try_pick_archive_save(format: String, suggestion: Option<String>) -> Result<String, String> {
    let ext = match format.as_str() {
        "7z" => "7z",
        "tar" => "tar",
        "tgz" => "tar.gz",
        "tbz2" => "tar.bz2",
        "txz" => "tar.xz",
        "tzst" => "tar.zst",
        "gzip" => "gz",
        "xz" => "xz",
        "bzip2" => "bz2",
        "wim" => "wim",
        "sfx" => "exe",
        "iso" => "iso",
        "zipx" => "zipx",
        "lzh" => "lzh",
        "zstd" => "zst",
        "brotli" => "br",
        "lz4" => "lz4",
        "lz5" => "lz5",
        "lizard" => "liz",
        _ => "zip",
    };
    save_at(
        "新建压缩包",
        suggestion.as_deref().unwrap_or_default(),
        &format!("archive.{ext}"),
    )
}

fn save_at(title: &str, proposal: &str, fallback: &str) -> Result<String, String> {
    let path = std::path::Path::new(proposal);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(fallback);
    single(dialog(|| {
        let mut dialog = rfd::FileDialog::new().set_title(title).set_file_name(name);
        if let Some(parent) = path.parent().filter(|parent| parent.is_absolute()) {
            dialog = dialog.set_directory(parent);
        }
        dialog.save_file()
    })?)
}

pub fn pick_save() -> String {
    dialog(|| {
        rfd::FileDialog::new()
            .set_title("新建 zip")
            .set_file_name("archive.zip")
            .add_filter("ZIP", &["zip"])
            .save_file()
    })
    .and_then(single)
    .unwrap_or_default()
}

pub fn pick_copy_save(path: String) -> String {
    try_pick_copy_save(path).unwrap_or_default()
}

pub fn try_pick_copy_save(path: String) -> Result<String, String> {
    save_at("另存为", &path, "archive.zip")
}

pub fn pick_combined_save(path: String) -> String {
    try_pick_combined_save(path).unwrap_or_default()
}

pub fn try_pick_combined_save(path: String) -> Result<String, String> {
    try_pick_combined_output(path, String::new())
}

pub fn try_pick_combined_output(source: String, proposal: String) -> Result<String, String> {
    let name = std::path::Path::new(&source)
        .file_stem()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .unwrap_or("combined.bin");
    save_at("合并后保存为", &proposal, name)
}

pub fn pick_files_for_zip() -> Vec<String> {
    try_pick_files_for_zip().unwrap_or_default()
}

pub fn try_pick_files_for_zip() -> Result<Vec<String>, String> {
    selected_files(dialog(|| {
        rfd::FileDialog::new().set_title("选择文件").pick_files()
    })?)
}

#[cfg(test)]
mod tests {
    use super::{selected_file, selected_files, single};
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};

    #[test]
    fn picker_can_initialize_sta_from_an_mta_worker() {
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
        };
        std::thread::spawn(|| {
            // Use an owned worker so this test never changes the runner's apartment.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
            let result = super::dialog(|| {
                let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                if hr.is_ok() {
                    unsafe { CoUninitialize() };
                }
                hr
            });
            unsafe { CoUninitialize() };
            result.unwrap().unwrap();
        })
        .join()
        .unwrap();
    }

    #[test]
    fn picker_keeps_unicode_spelling_order_and_empty_cancellation() {
        assert_eq!(single(None).unwrap(), "");
        assert!(selected_files(None).unwrap().is_empty());
        assert_eq!(selected_file(None).unwrap(), None);
        let paths = [
            "D:\\归档\\e\u{301}🧭.zip",
            "D:\\工具\\真实\u{fffd}字符.exe",
            "D:\\资料\\ a\u{3000}",
        ];
        let group = paths.into_iter().map(PathBuf::from).collect();
        assert_eq!(selected_files(Some(group)).unwrap(), paths);
        for path in paths {
            assert_eq!(single(Some(path.into())).unwrap(), path);
        }
    }

    #[test]
    fn picker_rejects_an_entire_malformed_group_without_a_lossy_alias() {
        for bad in [0xd800, 0xdfff] {
            let mut units: Vec<_> = "D:\\工具\\选中".encode_utf16().collect();
            units.push(bad);
            units.extend(".exe".encode_utf16());
            let malformed = PathBuf::from(OsString::from_wide(&units));
            let alias = PathBuf::from("D:\\工具\\选中\u{fffd}.exe");
            assert!(selected_file(Some(malformed.clone())).is_err());
            assert!(selected_files(Some(vec![alias.clone(), malformed, alias])).is_err());
        }
        for invalid in ["", "D:\\a\nb", "D:\\a\"b", "D:\\a\0b"] {
            assert!(single(Some(invalid.into())).is_err());
        }
    }
}
