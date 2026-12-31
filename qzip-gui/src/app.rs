use crate::{
    associations, batch_resume, desktop, instance, jobs, nested, password_book, shell_compress,
    startup_listing, verification,
};
use qzip_core::engine::{self, EngineOptions};
use serde::Serialize;
use std::time::{Duration, Instant};

pub fn start_operation(
    mut request: qzip_core::operations::Request,
    recycle_after: Option<bool>,
    remember_password: Option<bool>,
    use_password_book: Option<bool>,
) -> Result<u64, String> {
    password_book::require_explicit_selection(use_password_book)?;
    if remember_password == Some(true) {
        password_book::track_extraction(&mut request);
    }
    jobs::start_desktop_operation(request, recycle_after.unwrap_or(false))
}

/// Batch confirmation and queued Explorer recycle requests bind the original sources.
/// Resume keeps the session's existing guards and can never add consent.
pub fn start_reviewed_deep_operation(
    mut request: qzip_core::operations::Request,
    sources: crate::deep_extract::ReviewedSources,
    remember_password: bool,
) -> Result<u64, String> {
    if std::env::var_os("QING_ZIP_ISOLATED").is_some() {
        return Err("隔离运行时不回收原包。".into());
    }
    if request.operation != "deep-extract"
        || request.inputs.is_empty()
        || !request.options.selected.is_empty()
        || request.options.overwrite == "skip"
    {
        return Err("当前选择不符合整组深度解压回收条件。".into());
    }
    if remember_password {
        password_book::track_extraction(&mut request);
    }
    jobs::start_reviewed_deep_operation(request, sources)
}

#[derive(Serialize)]
pub struct EntryView {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    pub crc: String,
    pub note: String,
}

#[derive(Serialize)]
pub struct ArchiveView {
    pub kind: String,
    pub path: String,
    pub entries: Vec<EntryView>,
}

fn load_view(path: &str) -> Result<ArchiveView, String> {
    let entries = qzip_core::operations::list_archive(path, &EngineOptions::default())?;
    let kind = if entries.iter().any(|e| e.method == "7z payload") {
        "专用安装包"
    } else {
        "归档"
    }
    .to_string();
    Ok(ArchiveView {
        kind,
        path: path.to_owned(),
        entries: entries
            .into_iter()
            .map(|e| EntryView {
                name: e.name,
                size: e.size,
                is_dir: e.is_dir,
                crc: e.crc,
                note: if e.encrypted {
                    format!("{} · 加密", e.method)
                } else {
                    e.method
                },
            })
            .collect(),
    })
}

pub fn browse_local(
    path: String,
    cursor: Option<qzip_core::engine::file_workspace::BrowseCursor>,
) -> Result<qzip_core::engine::file_workspace::Directory, String> {
    qzip_core::engine::file_workspace::browse_page(&path, cursor)
}

pub fn probe_local_directory(
    path: String,
    names: Vec<String>,
) -> Result<qzip_core::engine::file_workspace::DirectoryStamp, String> {
    qzip_core::engine::file_workspace::directory_stamp(&path, &names)
}

pub fn plan_compression_outputs(
    paths: Vec<String>,
    format: String,
    volume_bytes: Option<u64>,
    sources: Vec<Vec<String>>,
) -> Result<Vec<String>, String> {
    engine::plan_compression_outputs(&paths, &format, volume_bytes, &sources)
}

pub fn project_extraction(
    path: String,
    smart: bool,
    roots: Vec<(String, bool)>,
    member: Option<String>,
) -> Result<String, String> {
    qzip_core::operations::projected_extraction_location(&path, smart, &roots, member.as_deref())
}

/// Return up to eight names, preferring non-ASCII examples. Use one
/// sampling rule for an open listing and a fresh interpretation.
pub fn archive_name_examples(
    entries: &[engine::Entry],
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for batch in entries.chunks(256) {
        if cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return Err("已取消文件名预览。".into());
        }
        for entry in batch {
            if !entry.name.is_ascii() {
                names.push(entry.name.clone());
                if names.len() == 8 {
                    return Ok(names);
                }
            }
        }
    }
    if names.is_empty() {
        names.extend(entries.iter().take(8).map(|e| e.name.clone()));
    }
    Ok(names)
}

pub fn preview_archive_names(path: String, options: EngineOptions) -> Result<Vec<String>, String> {
    let control = options.control.clone().unwrap_or_default();
    let pin = engine::ReviewedInput::checked(
        std::path::Path::new(&path),
        options.reviewed_archive.as_deref(),
        &control,
    )?;
    let multi_volume = pin
        .as_ref()
        .is_some_and(engine::ReviewedInput::is_multi_volume);
    let (entries, _) = engine::browse::list(&path, &options, multi_volume, false)?;
    archive_name_examples(&entries, &control.cancelled)
}

pub fn preview_extract_conflicts(
    path: String,
    dest: String,
    smart: bool,
    options: EngineOptions,
) -> Result<engine::operation_preview::ConflictPreview, String> {
    engine::operation_preview::conflicts(&path, &dest, smart, &options)
}

pub fn preview_sync_deletions(
    path: String,
    dest: String,
    inputs: Vec<String>,
    options: EngineOptions,
) -> Result<engine::operation_preview::SyncPreview, String> {
    engine::operation_preview::sync(&path, &dest, &inputs, &options)
}

pub fn local_streams(path: String) -> Result<engine::file_workspace::StreamInventory, String> {
    engine::file_workspace::list_streams(&path)
}

pub fn open_archive(path: String) -> Result<ArchiveView, String> {
    load_view(&path)
}

pub fn extract_archive(path: String, dest: String) -> Result<String, String> {
    let t0 = Instant::now();
    let n = qzip_core::operations::extract_archive(&path, &dest, &EngineOptions::default())?;
    Ok(format!(
        "已解压 {n} 个文件 · {:.2}s",
        t0.elapsed().as_secs_f64()
    ))
}

pub fn create_zip(out: String, inputs: Vec<String>) -> Result<String, String> {
    let files = engine::create(&out, &inputs, "zip", &EngineOptions::default())?;
    Ok(format!("已创建 {}", files.join("、")))
}

pub fn startup_path() -> Option<String> {
    instance::startup_paths().into_iter().next()
}

pub fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

pub fn checksum_algorithms() -> Result<Vec<qzip_core::checksum::Algorithm>, String> {
    qzip_core::checksum::algorithms(&EngineOptions::default())
}

pub fn current_executable() -> Result<String, String> {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .map_err(|e| e.to_string())
}

pub fn recycle_paths(paths: Vec<String>, reviewed_archive: String) -> Result<usize, String> {
    verification::revoke();
    std::thread::spawn(move || {
        nested::manual_recycle(paths, |paths| {
            desktop::recycle_reviewed(paths, &reviewed_archive)
        })
    })
    .join()
    .map_err(|_| "回收站操作线程异常".to_string())?
}

pub fn dropped(path: String) -> Result<ArchiveView, String> {
    open_archive(path)
}

/// Run before creating any application window. COM registration and installer
/// commands must be handled in this process and not sent to a running instance.
pub fn early_action() -> Option<Result<(), String>> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if let Some(result) = associations::setup::action(&args)
        .or_else(|| associations::settings::installer_open_menu(&args))
    {
        return Some(result);
    }
    let early_action = if matches!(args.as_slice(), [arg] if arg == "--unregister-owned-associations")
    {
        Some(associations::unregister_for_uninstall())
    } else if matches!(args.as_slice(), [arg] if arg == "--install-open-with") {
        Some(associations::open_with::install())
    } else if matches!(args.as_slice(), [arg] if arg == "--upgrade-folder-menu") {
        Some(associations::folder_menu::configure(true, true))
    } else if matches!(args.as_slice(), [arg] if arg == "--unregister-folder-menu") {
        Some(associations::folder_menu::configure(false, false))
    } else if matches!(args.as_slice(), [arg] if arg == "--register-compression-menus") {
        Some(associations::enable_compression_menus())
    } else if matches!(args.as_slice(), [arg] if arg == "--register-quick-menu" || arg == "--unregister-quick-menu")
    {
        Some(
            associations::quick_menu::set_quick_extraction(
                Some(args[0] == "--register-quick-menu"),
                None,
            )
            .map(|_| ()),
        )
    } else {
        associations::shortcuts::configure(&args).or_else(|| {
            shell_compress::startup(&args).map(|result| result.map_err(|error| error.to_string()))
        })
    };
    #[cfg(target_arch = "x86_64")]
    let early_action = early_action.or_else(|| associations::retired_install::configure(&args));
    early_action
}

/// Returns false while a job, batch handoff or unresolved edit owns state.
pub fn try_close() -> bool {
    startup_listing::discard_unclaimed();
    if batch_resume::running() || nested::cleanup_if_idle() != Some(true) {
        return false;
    }
    verification::revoke();
    true
}

/// The caller first stops admitting new jobs (including the next batch item).
/// This function never discards an unresolved edit or exits the process.
pub fn cancel_and_close() -> Result<bool, String> {
    startup_listing::discard_unclaimed();
    jobs::cancel_all();
    for _ in 0..300 {
        if !batch_resume::running() {
            if let Some(closed) = nested::cleanup_if_idle() {
                return Ok(closed);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("任务正在安全停止，请稍后再关闭窗口。".into())
}
