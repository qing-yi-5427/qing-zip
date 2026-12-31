//! Queue archive arguments before notifying the workspace, including startup races.
mod delivery;
mod handoff;
mod opens;
mod pipe;
mod selection;
mod shell;
pub use delivery::Deliveries;
pub use handoff::{claim_or_forward, InitialOpen, Primary};
use opens::{enqueue_from, Origin};
pub use opens::{take_pending_archives, take_pending_opens};
use selection::{alert, collect};
pub use selection::{take_pending_launch_issues, PartialCompression};
pub use shell::{queue_extractions, same_path as same_resolved_path};
use std::{path::Path, sync::Mutex};
static PENDING_FOLDERS: Mutex<Vec<String>> = Mutex::new(Vec::new());
struct FileGroups {
    ready: Vec<Result<Vec<String>, String>>,
    partial: Vec<PartialCompression>,
}
static PENDING_FILE_GROUPS: Mutex<FileGroups> = Mutex::new(FileGroups {
    ready: Vec::new(),
    partial: Vec::new(),
});
static PENDING_EXTRACTIONS: Mutex<Vec<ShellExtraction>> = Mutex::new(Vec::new());
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ShellExtraction {
    pub path: String,
    pub dest: String,
    pub smart: bool,
    pub quick: bool,
    pub keep_initial: bool,
    // Read identity survives a decision to retain the original. It is not
    // authority to recycle anything. Always derive it in the receiving process.
    #[serde(skip)]
    pub queued_revision: Option<String>,
    // Local evidence only. Never accept an identity or approval over IPC.
    #[serde(skip)]
    pub reviewed: Option<crate::deep_extract::ReviewedSources>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum StartupMode {
    Open,
    CompressFolders,
    CompressFiles,
    SmartExtract,
    ExtractHere,
    QuickExtract,
    QuickExtractKeep,
    LimitNotice,
}

const OPEN_LIMIT: usize = 1024;
const QUICK_KEEP: &str = "--quick-extract-keep";
const OPEN_LIMIT_MESSAGE: &str = "每次最多打开 1024 个压缩包。未打开本次选择，请分批重试。";
pub const SHELL_LIMIT: usize = 128;
const EXTRACT_LIMIT: &str = "右键解压一次最多接收 128 项。未处理这批文件，请分批重试。";
const LIMIT_MESSAGE: &str = "右键入口最多接收 128 项，路径总长度也有限制。未处理这批文件。请减少选择，或拖入「新建压缩包」。";

// If the queue is already occupied, reject the whole new group. A partial
// command is especially surprising for folder compression and extraction.
fn extend_group<T: PartialEq>(queue: &mut Vec<T>, group: Vec<T>) -> bool {
    extend_to(queue, group, SHELL_LIMIT)
}
fn extend_to<T: PartialEq>(queue: &mut Vec<T>, group: Vec<T>, limit: usize) -> bool {
    let mut incoming = Vec::new();
    for item in group {
        if !queue.contains(&item) && !incoming.contains(&item) {
            incoming.push(item);
            if queue.len() + incoming.len() > limit {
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
        Some(QUICK_KEEP) => StartupMode::QuickExtractKeep,
        _ => StartupMode::Open,
    }
}
pub fn canonical_archive_path(path: String) -> Result<String, String> {
    if path.is_empty()
        || path.chars().any(char::is_control)
        || path.contains('"')
        || selection::device_or_url(&path)
    {
        return Err("无效的归档路径".into());
    }
    canonical_spelling(Path::new(&path), false)
}

use crate::desktop::canonical_spelling;
fn current_args() -> Vec<String> {
    launch_args(std::env::args_os())
}
fn launch_args(args: impl Iterator<Item = std::ffi::OsString>) -> Vec<String> {
    // Empty placeholders preserve selection size and position. Never use lossy
    // Unicode conversion to open a different file with a similar name.
    args.map(|arg| arg.into_string().unwrap_or_default())
        .collect()
}
/// Normalize paths selected by the workbench with exactly the same filtering
/// and limits as the ordinary launch route. Keep valid siblings of a bad path.
pub fn resolve_archives(args: &[String]) -> Result<(Vec<String>, Option<String>), String> {
    if args.len() > OPEN_LIMIT {
        return Err(format!("一次最多打开 {OPEN_LIMIT} 个文件。请分组后重试。"));
    }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let (paths, issues) = collect(args, &cwd, StartupMode::Open);
    Ok((paths, issues.message(StartupMode::Open)))
}

pub fn startup_paths() -> Vec<String> {
    let args = current_args();
    if startup_mode(&args) != StartupMode::Open || args.len() > OPEN_LIMIT + 1 {
        return Vec::new();
    }
    collect(
        args.get(1..).unwrap_or_default(),
        &std::env::current_dir().unwrap_or_default(),
        StartupMode::Open,
    )
    .0
}

pub fn queue_startup(initial: Option<InitialOpen>) {
    let pending = crate::startup_listing::begin();
    let first = match initial {
        Some(request) => request.enqueue(),
        None => queue_arguments(current_args(), &std::env::current_dir().unwrap_or_default()),
    };
    if let Some(path) = first {
        pending.prepare(path);
    }
}
/// Explorer actions may run in a separate compact task window.
pub fn shell_mode() -> bool {
    startup_mode(&launch_args(std::env::args_os().take(2))) != StartupMode::Open
}

/// Only the keep-original verb can share a compact extraction queue.
pub fn shared_keep_mode() -> bool {
    std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(QUICK_KEEP))
}

/// Only an oversized *compression* selection may offer to start from an
/// empty form. The offer carries no paths and requires an explicit click.
/// Read the original verb and count, never classify a localized error string.
pub fn offer_empty_compression() -> bool {
    let mut args = std::env::args_os();
    let verb = startup_mode(&launch_args(args.by_ref().take(2)));
    rejected_compression(verb, args.take(SHELL_LIMIT + 1).count())
}

fn rejected_compression(verb: StartupMode, count: usize) -> bool {
    match verb {
        StartupMode::CompressFolders | StartupMode::CompressFiles => count > SHELL_LIMIT,
        StartupMode::LimitNotice => true,
        _ => false,
    }
}

fn extraction_requests(paths: Vec<String>, mode: StartupMode) -> Vec<ShellExtraction> {
    let quick = matches!(
        mode,
        StartupMode::QuickExtract | StartupMode::QuickExtractKeep
    );
    let smart = quick || mode == StartupMode::SmartExtract;
    let keep_initial = mode != StartupMode::QuickExtract;
    paths
        .into_iter()
        .filter_map(|path| {
            // Reuse the same canonicalization and ancestor reparse checks as tabs.
            let path = canonical_archive_path(path)
                .map_err(|reason| alert(format!("无法再次核对解压来源。{reason}")))
                .ok()?;
            let dest = Path::new(&path).parent()?.to_string_lossy().into_owned();
            // Capture before entering either queue, outside the pending lock.
            // A delayed worker must not treat a replacement as the original.
            let reviewed = if keep_initial {
                None
            } else {
                let control = qzip_core::engine::JobControl::new();
                Some(
                    crate::deep_extract::ReviewedSources::capture([path.as_str()], &control)
                        .map_err(|reason| alert(format!("未加入快捷解压队列。{reason}")))
                        .ok()?,
                )
            };
            let queued_revision = if let Some(sources) = &reviewed {
                sources.single_revision(&path).map(str::to_owned)
            } else if quick {
                let control = qzip_core::engine::JobControl::new();
                let input = qzip_core::engine::ReviewedInput::capture(Path::new(&path), &control)
                    .map_err(|e| alert(format!("无法核对快捷解压来源 {path}，未加入队列。{e}")))
                    .ok()?;
                Some(input.revision().to_owned())
            } else {
                None
            };
            Some(ShellExtraction {
                queued_revision,
                reviewed,
                path,
                dest,
                smart,
                quick,
                keep_initial,
            })
        })
        .collect()
}
fn queue_arguments(args: Vec<String>, cwd: &Path) -> Option<String> {
    queue_from(args, cwd, Origin::Startup)
}
fn queue_from(args: Vec<String>, cwd: &Path, origin: Origin) -> Option<String> {
    let mode = startup_mode(&args);
    let first = if mode == StartupMode::Open { 1 } else { 2 };
    let selected = args.get(first..).unwrap_or_default();
    if mode == StartupMode::Open && selected.len() > OPEN_LIMIT {
        alert(OPEN_LIMIT_MESSAGE);
        return None;
    }
    if rejected_compression(mode, selected.len()) {
        alert(LIMIT_MESSAGE);
        return None;
    }
    if mode != StartupMode::Open && selected.len() > SHELL_LIMIT {
        let protected = if mode == StartupMode::QuickExtractKeep {
            let mut pending = PENDING_EXTRACTIONS
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            shell::preserve_oversized(&mut pending, selected, cwd)
        } else {
            0
        };
        if protected > 0 {
            alert(format!(
                "一次最多接收 128 项。未新增这批任务，已有 {protected} 项改为保留原包。"
            ));
        } else {
            alert(EXTRACT_LIMIT);
        }
        return None;
    }
    if selected.is_empty() && mode != StartupMode::Open {
        alert("未收到文件路径。请重新选择来源后重试。");
        return None;
    }
    if mode == StartupMode::CompressFiles {
        let selection = compression_files(selected, cwd);
        let mut queue = PENDING_FILE_GROUPS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if queue.ready.len() + queue.partial.len() >= SHELL_LIMIT {
            alert("待处理的压缩任务已满。未添加这批文件，请稍后重试。");
        } else {
            match selection {
                Ok(files) => queue.ready.push(Ok(files)),
                Err(draft) if draft.inputs.is_empty() => queue.ready.push(Err(draft.reason)),
                Err(draft) => queue.partial.push(draft),
            }
        }
        return None;
    }
    let (files, problems) = collect(selected, cwd, mode);
    let issue = problems.message(mode);
    match mode {
        StartupMode::Open => {
            let first = files.first().cloned();
            if enqueue_from(files, origin) {
                if let Some(reason) = issue {
                    alert(reason);
                }
                return first;
            }
            alert("待打开的压缩包已满。未打开本次选择，请稍后分批重试。");
            return None;
        }
        StartupMode::CompressFolders => queue_folders(files),
        StartupMode::SmartExtract
        | StartupMode::ExtractHere
        | StartupMode::QuickExtract
        | StartupMode::QuickExtractKeep => {
            let requests = extraction_requests(files, mode);
            let mut pending = PENDING_EXTRACTIONS
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let action = shell::enqueue(&mut pending, requests);
            drop(pending);
            if let Some(reason) = action.message() {
                alert(reason);
            }
        }
        StartupMode::LimitNotice | StartupMode::CompressFiles => unreachable!(),
    }
    if let Some(reason) = issue {
        alert(reason);
    }
    None
}
/// Unlike browsing an archive, one compression selection can contain both
/// directories and files. Validate again in the receiving app before queuing.
pub fn canonical_compression_path(path: &Path) -> Result<String, String> {
    let text = path.to_str().ok_or("无效的文件路径")?;
    if !path.is_absolute()
        || path.file_name().is_none()
        || selection::device_or_url(text)
        || text.contains('"')
        || text.chars().any(char::is_control)
        || path.components().any(
            |p| matches!(p, std::path::Component::Normal(s) if s.to_string_lossy().contains(':')),
        )
    {
        return Err("请选择普通文件或文件夹".into());
    }
    let info = std::fs::symlink_metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => {
            "来源不存在或已移动。".to_string()
        }
        std::io::ErrorKind::PermissionDenied => {
            "无法读取来源，请检查访问权限或文件是否被占用。".to_string()
        }
        _ => format!("无法核对文件或文件夹。{e}"),
    })?;
    canonical_spelling(path, info.is_dir())
}
fn compression_files(args: &[String], cwd: &Path) -> Result<Vec<String>, PartialCompression> {
    if !(1..=SHELL_LIMIT).contains(&args.len()) {
        return Err(PartialCompression {
            inputs: Vec::new(),
            reason: LIMIT_MESSAGE.into(),
        });
    }
    let (inputs, issues) = collect(args, cwd, StartupMode::CompressFiles);
    if let Some(reason) = issues.message(StartupMode::CompressFiles) {
        Err(PartialCompression { inputs, reason })
    } else {
        Ok(inputs)
    }
}
pub fn take_pending_compression_files() -> Vec<Result<Vec<String>, String>> {
    std::mem::take(
        &mut PENDING_FILE_GROUPS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ready,
    )
}
pub fn take_pending_partial_compressions() -> Vec<PartialCompression> {
    std::mem::take(
        &mut PENDING_FILE_GROUPS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .partial,
    )
}
pub fn take_pending_shell_extractions() -> Vec<ShellExtraction> {
    std::mem::take(
        &mut *PENDING_EXTRACTIONS
            .lock()
            .unwrap_or_else(|e| e.into_inner()),
    )
}
fn queue_folders(paths: Vec<String>) {
    let mut pending = PENDING_FOLDERS.lock().unwrap_or_else(|e| e.into_inner());
    if !extend_group(&mut pending, paths) {
        alert("压缩文件夹队列已满。未处理这批文件，请稍后分批重试。");
    }
}
pub fn take_pending_folders() -> Vec<String> {
    std::mem::take(&mut *PENDING_FOLDERS.lock().unwrap_or_else(|e| e.into_inner()))
}
#[cfg(test)]
mod tests;
