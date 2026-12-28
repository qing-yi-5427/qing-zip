//! Queue archive arguments before notifying the WebView, including startup races.
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{Emitter, Manager};
static PENDING_FOLDERS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PENDING_FILE_GROUPS: Mutex<Vec<Result<Vec<String>, String>>> = Mutex::new(Vec::new());
static PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PENDING_EXTRACTIONS: Mutex<Vec<ShellExtraction>> = Mutex::new(Vec::new());
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ShellExtraction {
    path: String,
    dest: String,
    smart: bool,
    quick: bool,
    keep_initial: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum StartupMode { Open, CompressFolders, CompressFiles, SmartExtract, ExtractHere, QuickExtract, QuickExtractKeep, LimitNotice }

const SHELL_LIMIT: usize = 128;
const LIMIT_MESSAGE: &str = "右键入口最多接收 128 项，路径总长度也有限制。未处理这批文件。请减少选择，或拖入「新建压缩包」。";

fn notify_limit() {
    let mut groups = PENDING_FILE_GROUPS.lock().unwrap_or_else(|e| e.into_inner());
    if groups.len() <= SHELL_LIMIT && !groups.iter().any(|group| matches!(group, Err(message) if message == LIMIT_MESSAGE)) {
        groups.push(Err(LIMIT_MESSAGE.to_owned()));
    }
}

// If the queue is already occupied, reject the whole new group. A partial
// command is especially surprising for folder compression and extraction.
fn extend_group<T: PartialEq>(queue: &mut Vec<T>, group: Vec<T>) -> bool {
    let mut incoming = Vec::new();
    for item in group {
        if !queue.contains(&item) && !incoming.contains(&item) {
            incoming.push(item);
            if queue.len() + incoming.len() > SHELL_LIMIT {
                return false;
            }
        }
    }
    queue.extend(incoming);
    true
}
fn startup_mode(args: &[String]) -> StartupMode {
    match args.get(1).map(String::as_str) {
        Some("--selection-limit") => StartupMode::LimitNotice,
        Some("--compress-folder") => StartupMode::CompressFolders,
        Some("--compress-files") => StartupMode::CompressFiles,
        Some("--smart-extract") => StartupMode::SmartExtract,
        Some("--extract-here") => StartupMode::ExtractHere,
        Some("--quick-extract") => StartupMode::QuickExtract,
        Some("--quick-extract-keep") => StartupMode::QuickExtractKeep,
        _ => StartupMode::Open,
    }
}
#[tauri::command]
pub fn canonical_archive_path(path: String) -> Result<String, String> {
    if path.is_empty()
        || path.contains('\0')
        || path.starts_with(r"\\.\")
        || path.starts_with(r"\\?\")
    {
        return Err("无效的归档路径".into());
    }
    canonical_spelling(Path::new(&path), false)
}

use crate::desktop::canonical_spelling;
fn paths(args: impl IntoIterator<Item = String>, cwd: &Path, folders: bool) -> Vec<String> {
    let mut result = Vec::new();
    for arg in args.into_iter().skip(1) {
        if arg.is_empty()
            || arg.starts_with('-')
            || arg.contains(['\0', '\r', '\n'])
            || arg.contains("://")
            || arg.starts_with(r"\\.\")
            || arg.starts_with(r"\\?\")
        {
            continue;
        }
        let path = PathBuf::from(&arg);
        let path = if path.is_absolute() {
            path
        } else {
            cwd.join(path)
        };
        if folders && path.file_name().is_none() { continue; }
        let Ok(path) = canonical_spelling(&path, folders) else { continue };
        if !result.contains(&path) {
            result.push(path);
        }
    }
    result
}
pub fn startup_paths() -> Vec<String> {
    if startup_mode(&std::env::args().collect::<Vec<_>>()) != StartupMode::Open {return Vec::new();}
    paths(
        std::env::args(),
        &std::env::current_dir().unwrap_or_default(), false,
    )
}
fn enqueue(paths: &[String]) {
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    for path in paths {
        if !pending.contains(path) {
            pending.push(path.clone());
        }
    }
}
pub fn queue_startup() {
    let args:Vec<String>=std::env::args().collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    if startup_mode(&args) == StartupMode::Open && args.len()<=1025 {
        let paths = paths(args, &cwd, false);
        enqueue(&paths);
        if let Some(path) = paths.into_iter().next() {
            crate::startup_listing::prepare(path);
        }
    } else {
        queue_arguments(args, &cwd);
    }
}
pub fn receive(app: &tauri::AppHandle, args: Vec<String>, cwd: String) {
    queue_arguments(args, Path::new(&cwd));
    // The event is a wakeup; the frontend drains the queue once after listener setup.
    let _ = app.emit("open-archives", ());
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
fn extraction_requests(paths: Vec<String>, mode: StartupMode) -> Vec<ShellExtraction> {
    let quick = matches!(mode, StartupMode::QuickExtract | StartupMode::QuickExtractKeep);
    let smart = quick || mode == StartupMode::SmartExtract;
    let keep_initial = mode != StartupMode::QuickExtract;
    paths.into_iter().filter_map(|path| {
        // Reuse the same canonicalization and ancestor reparse checks as tabs.
        let path = canonical_archive_path(path).ok()?;
        let dest = Path::new(&path).parent()?.to_string_lossy().into_owned();
        Some(ShellExtraction { path, dest, smart, quick, keep_initial })
    }).collect()
}
fn queue_arguments(args: Vec<String>, cwd: &Path) {
    let mode = startup_mode(&args);
    if (mode == StartupMode::Open && args.len() > 1025)
        || (mode != StartupMode::Open && args.len() > SHELL_LIMIT + 2)
    {
        notify_limit();
        return;
    }
    match mode {
        StartupMode::LimitNotice => notify_limit(),
        StartupMode::Open => enqueue(&paths(args, cwd, false)),
        StartupMode::CompressFolders => queue_folders(paths(args, cwd, true)),
        StartupMode::CompressFiles => {
            let selection = compression_files(&args[2..], cwd);
            let mut pending = PENDING_FILE_GROUPS.lock().unwrap_or_else(|e| e.into_inner());
            if pending.len() < 128 {
                pending.push(selection);
            } else if pending.len() == 128 {
                pending.push(Err("待处理的压缩任务已满，请稍后重试".into()));
            }
        }
        StartupMode::SmartExtract | StartupMode::ExtractHere | StartupMode::QuickExtract | StartupMode::QuickExtractKeep => {
            let paths = paths(args, cwd, false);
            let mut pending = PENDING_EXTRACTIONS.lock().unwrap_or_else(|e| e.into_inner());
            if !extend_group(&mut pending, extraction_requests(paths, mode)) {
                drop(pending);
                notify_limit();
            }
        }
    }
}
/// Unlike browsing an archive, one compression selection can contain both
/// directories and files. Validate again in the receiving app before queuing.
pub(crate) fn canonical_compression_path(path: &Path) -> Result<String, String> {
    let text = path.to_str().ok_or("无效的文件路径")?;
    if !path.is_absolute() || path.file_name().is_none()
        || text.starts_with(r"\\.\") || text.starts_with(r"\\?\")
        || text.contains(['\0', '\r', '\n', '"'])
        || path.components().any(|p| matches!(p, std::path::Component::Normal(s) if s.to_string_lossy().contains(':')))
    {
        return Err("请选择普通文件或文件夹".into());
    }
    let info = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    canonical_spelling(path, info.is_dir())
}
fn compression_files(args: &[String], cwd: &Path) -> Result<Vec<String>, String> {
    if !(1..=128).contains(&args.len()) {
        return Err(LIMIT_MESSAGE.into());
    }
    let mut files = Vec::new();
    for name in args {
        if name.is_empty() || name.contains(['\0', '\r', '\n']) || name.contains("://") {
            return Err("压缩来源包含无效文件路径".into());
        }
        let path = cwd.join(name);
        let path = canonical_compression_path(&path)?;
        if !files.contains(&path) { files.push(path); }
    }
    Ok(files)
}
#[tauri::command]
pub fn take_pending_compression_files() -> Vec<Result<Vec<String>, String>> {
    std::mem::take(&mut *PENDING_FILE_GROUPS.lock().unwrap_or_else(|e| e.into_inner()))
}
#[tauri::command]
pub fn take_pending_shell_extractions() -> Vec<ShellExtraction> {
    std::mem::take(&mut *PENDING_EXTRACTIONS.lock().unwrap_or_else(|e| e.into_inner()))
}
#[tauri::command]
pub fn take_pending_archives() -> Vec<String> {
    std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()))
}
fn queue_folders(paths:Vec<String>){
    let mut pending=PENDING_FOLDERS.lock().unwrap_or_else(|e|e.into_inner());
    if !extend_group(&mut pending, paths) {
        drop(pending);
        notify_limit();
    }
}
#[tauri::command]
pub fn take_pending_folders()->Vec<String>{std::mem::take(&mut *PENDING_FOLDERS.lock().unwrap_or_else(|e|e.into_inner()))}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extraction_switches_do_not_open_tabs_or_compress_folders() {
        for (arg, expected) in [("--smart-extract", StartupMode::SmartExtract), ("--extract-here", StartupMode::ExtractHere), ("--compress-folder", StartupMode::CompressFolders)] {
            assert_eq!(startup_mode(&["app.exe".into(), arg.into(), "a.zip".into()]), expected);
        }
        assert_eq!(startup_mode(&["app.exe".into(), "a.zip".into()]), StartupMode::Open);
    }
    #[test]
    fn excess_shell_selections_are_atomic() {
        let mut queued = vec![0];
        assert!(extend_group(&mut queued, (0..128).collect()));
        assert_eq!(queued.len(), 128);
        assert!(!extend_group(&mut queued, vec![128]));
        let mut one = vec![0];
        assert!(!extend_group(&mut one, (1..129).collect()));
        assert_eq!(one, [0]);
        assert_eq!(startup_mode(&["app.exe".into(), "--selection-limit".into()]), StartupMode::LimitNotice);
    }
    #[test]
    fn shell_extraction_queue_retains_mode_destination_and_deduplicates() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("archive.zip");
        std::fs::write(&file, b"data").unwrap();
        let _ = take_pending_shell_extractions();
        for switch in ["--smart-extract", "--smart-extract", "--extract-here", "--quick-extract", "--quick-extract-keep"] {
            queue_arguments(["app.exe", switch, "archive.zip", "missing.zip", "."].map(str::to_string).to_vec(), root.path());
        }
        let pending = take_pending_shell_extractions();
        assert_eq!(pending.len(), 4);
        assert!(pending[0].smart);
        assert!(!pending[1].smart);
        assert!(!pending[0].quick && pending[0].keep_initial);
        assert!(pending[2].quick && !pending[2].keep_initial);
        assert!(pending[3].quick && pending[3].keep_initial);
        assert_eq!(pending[0].path, canonical_archive_path(file.to_string_lossy().into_owned()).unwrap());
        assert_eq!(Path::new(&pending[0].path).parent().unwrap(), Path::new(&pending[0].dest));
        assert!(take_pending_shell_extractions().is_empty());
        assert!(take_pending_folders().is_empty());
    }
    #[test]
    fn extraction_requests_reject_directories_and_missing_paths() {
        let root = tempfile::tempdir().unwrap();
        assert!(extraction_requests(vec![root.path().display().to_string(), root.path().join("missing.zip").display().to_string()], StartupMode::QuickExtract).is_empty());
    }
    #[test]
    fn mixed_compression_preserves_both_orders_and_rejects_incomplete_groups() {
        let temp=tempfile::tempdir().unwrap();
        let dir=temp.path().join("相册 1");
        let file=temp.path().join("说明.txt");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(&file,b"readme").unwrap();
        let mut names=vec!["相册 1".to_string(),"说明.txt".to_string()];
        let mut expected=vec![canonical_spelling(&dir,true).unwrap(),canonical_spelling(&file,false).unwrap()];
        for _ in 0..2 {
            assert_eq!(compression_files(&names,temp.path()).unwrap(),expected);
            names.reverse();
            expected.reverse();
        }
        names.push("missing".into());
        assert!(compression_files(&names,temp.path()).is_err());
        assert!(canonical_archive_path(dir.display().to_string()).is_err());
    }
    #[test]
    fn compression_arguments_accept_folders_only(){
        let root=tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("中文 folder")).unwrap();
        std::fs::write(root.path().join("file.zip"),b"data").unwrap();
        let found=paths(["app.exe","--compress-folder","中文 folder","file.zip","missing"].map(str::to_string),root.path(),true);
        assert_eq!(found.len(),1);assert!(found[0].ends_with("中文 folder"));
    }
    #[test]
    fn file_compression_requests_keep_each_selection_together() {
        let temp = tempfile::tempdir().unwrap();
        for name in ["one.txt", "文件 二.txt"] { std::fs::write(temp.path().join(name), b"x").unwrap(); }
        let submit = |items: &[&str]| {
            let args = ["qing-zip.exe", "--compress-files"].into_iter()
                .chain(items.iter().copied()).map(str::to_string).collect();
            queue_arguments(args, temp.path());
        };
        submit(&["one.txt", "文件 二.txt", "one.txt"]);
        submit(&["one.txt", "missing.txt"]);
        submit(&["文件 二.txt"]);
        let groups = take_pending_compression_files();
        assert_eq!(groups.len(), 3);
        let expected: Vec<_> = ["one.txt", "文件 二.txt"].iter().map(|name|
            canonical_archive_path(temp.path().join(name).display().to_string()).unwrap()).collect();
        assert_eq!(groups[0].as_ref().unwrap(), &expected);
        assert!(groups[1].is_err());
        assert_eq!(groups[2].as_ref().unwrap(), &expected[1..]);
        assert!(take_pending_compression_files().is_empty());
        assert!(compression_files(&vec!["one.txt".into();129], temp.path()).is_err());
    }
    #[test]
    fn arguments_only_select_existing_regular_files() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a.zip"), b"test").unwrap();
        let result = paths(
            [
                "app.exe",
                "a.zip",
                "A.zip",
                "--help",
                "https://example.invalid/x.zip",
                "missing.zip",
                ".",
            ]
            .map(str::to_string),
            root.path(), false,
        );
        assert_eq!(result.len(), 1);
        assert!(result[0].ends_with("a.zip"));
    }
    #[test]
    fn shell_paths_do_not_resolve_through_a_junction() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("real");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("sample.zip"), b"x").unwrap();
        let link = root.path().join("link");
        let made = std::process::Command::new("cmd.exe").args(["/D", "/C", "mklink", "/J"])
            .arg(&link).arg(&target).output().unwrap();
        assert!(made.status.success());
        assert!(canonical_spelling(&link, true).is_err());
        assert!(canonical_archive_path(link.join("sample.zip").display().to_string()).is_err());
        assert!(paths(["app", "link/sample.zip"].map(str::to_owned), root.path(), false).is_empty());
    }
    #[test]
    fn separate_case_sensitive_archives_survive_argument_collection() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path();
        let enabled = std::process::Command::new("fsutil").args(["file", "setCaseSensitiveInfo"])
            .arg(path).arg("enable").output().unwrap();
        if !enabled.status.success() { return; } // Host volume does not support per-directory case sensitivity.
        std::fs::write(path.join("Pack.zip"), b"upper").unwrap();
        std::fs::File::create_new(path.join("pack.zip")).unwrap();
        let found = paths(["app", "Pack.zip", "pack.zip", "Pack.zip"].map(str::to_owned), path, false);
        assert_eq!(found.len(), 2);
        let requests = extraction_requests(found, StartupMode::ExtractHere);
        assert_eq!(requests.len(), 2);
        assert_ne!(requests[0].path, requests[1].path);
    }
    #[test]
    fn pending_arguments_survive_until_drained_once() {
        let _ = take_pending_archives();
        enqueue(&["C:\\one.zip".into()]);
        enqueue(&["C:\\one.zip".into(), "C:\\two.7z".into()]);
        assert_eq!(take_pending_archives().len(), 2);
        assert!(take_pending_archives().is_empty());
    }
    #[test]
    fn canonical_paths_normalize_aliases_but_reject_nonfiles() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("sample.zip");
        std::fs::write(&file, b"test").unwrap();
        let alias = root.path().join(".").join("sample.zip");
        assert_eq!(
            canonical_archive_path(file.to_string_lossy().into_owned()).unwrap(),
            canonical_archive_path(alias.to_string_lossy().into_owned()).unwrap()
        );
        assert!(canonical_archive_path(root.path().to_string_lossy().into_owned()).is_err());
        assert!(canonical_archive_path("https://example.invalid/archive.zip".into()).is_err());
    }
}
